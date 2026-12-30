//! Save operations for the overlay and pin window entry points.
mod disk;
mod picker;

use crate::{made, platform::report};
use ft_screenshot::output::{
    capture::SaveJob,
    dialog::{Action, Destination, Saved},
    Cancellation, Error, Image,
};
use ft_shot_core::{
    notice::SaveError,
    output::LocalTime,
    wire::{FromHelper, SaveFolder, SaveOptions, Taken},
};
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc, LazyLock, Mutex,
    },
    time::{Duration, Instant},
};
use windows::Win32::{Foundation::HWND, System::SystemInformation::GetLocalTime};

type Context = (Option<SaveFolder>, Option<SaveOptions>);
static WAITING: LazyLock<Mutex<HashMap<u64, Sender<Context>>>> = LazyLock::new(Mutex::default);
static DIALOGS: AtomicUsize = AtomicUsize::new(0);

pub(super) fn dialog_open() -> bool {
    DIALOGS.load(Ordering::Acquire) != 0
}

pub(super) fn with_dialog<T>(pick: impl FnOnce() -> T) -> T {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            DIALOGS.fetch_sub(1, Ordering::Release);
        }
    }
    DIALOGS.fetch_add(1, Ordering::Release);
    let _guard = Guard;
    pick()
}

// Called by the pipe reader. Never post paths in window messages.
pub(super) fn receive(id: u64, previous: Option<SaveFolder>, options: Option<SaveOptions>) {
    if let Some(tx) = WAITING.lock().unwrap().remove(&id) {
        let _ = tx.send((previous, options));
    }
}

fn context(
    cancel: &Cancellation,
    timeout: Duration,
    send: impl FnOnce(FromHelper),
) -> Result<Context, Error> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel();
    WAITING.lock().unwrap().insert(id, tx);
    send(FromHelper::RequestSaveContext { id });
    let start = Instant::now();
    let result = loop {
        if cancel.is_cancelled() {
            break Err(Error::Cancelled);
        }
        let remaining = timeout.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            break Err(Error::Failed(SaveError::Write));
        }
        match rx.recv_timeout(remaining.min(Duration::from_millis(50))) {
            Ok(value) => break Ok(value),
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                break Err(Error::Failed(SaveError::Write))
            }
        }
    };
    WAITING.lock().unwrap().remove(&id);
    result
}

pub enum Source {
    Capture(SaveOptions),
    Pin,
}

impl Source {
    fn options(self, latest: Option<SaveOptions>) -> Result<SaveOptions, Error> {
        match self {
            Self::Capture(snapshot) => Ok(snapshot),
            Self::Pin => latest.ok_or(Error::Failed(SaveError::Write)),
        }
    }
}

pub struct Request<P = Arc<[u8]>> {
    pub source: Source,
    /// None if the picture is not of the screen.
    pub taken: Option<Taken>,
    pub action: Action,
    pub width: u32,
    pub height: u32,
    pub bgra: P,
}

/// The overlay/pin owns this job until the completion is consumed. Only
/// Ok(()) completes an overlay. Pins and failed or cancelled edits stay put.
pub struct Job {
    cancel: Arc<Cancellation>,
    done: Receiver<Result<(), Error>>,
}

impl Job {
    pub fn cancel(&self) -> bool {
        self.cancel.cancel()
    }

    pub fn try_finish(&self) -> Result<Result<(), Error>, mpsc::TryRecvError> {
        self.done.try_recv()
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl SaveJob for Job {
    type Owner = (HWND, Taken);
    type Pixels = Vec<u8>;

    fn launch(
        (owner, taken): &Self::Owner,
        options: SaveOptions,
        action: Action,
        rect: ft_shot_core::region::DesktopRect,
        bgra: Self::Pixels,
    ) -> std::io::Result<Self> {
        Request {
            source: Source::Capture(options),
            taken: Some(taken.clone()),
            action,
            width: rect.right.abs_diff(rect.left),
            height: rect.bottom.abs_diff(rect.top),
            bgra,
        }
        .start(*owner)
    }

    fn poll(&self) -> Result<Result<(), Error>, mpsc::TryRecvError> {
        self.try_finish()
    }
}

fn said(saved: &Saved, taken: Option<&Taken>) -> impl Iterator<Item = FromHelper> {
    let Saved { folder, file_name } = saved.clone();
    let made = taken.map(|taken| {
        let file = Path::new(folder.path()).join(file_name.as_str());
        made::saved(taken, &file, None)
    });
    std::iter::once(FromHelper::Saved { folder, file_name }).chain(made)
}

impl<P: AsRef<[u8]> + Send + 'static> Request<P> {
    pub fn start(self, owner: HWND) -> std::io::Result<Job> {
        self.start_reporting(owner, report)
    }

    pub(crate) fn start_reporting(
        self,
        owner: HWND,
        report: impl Fn(FromHelper) + Send + 'static,
    ) -> std::io::Result<Job> {
        // SAFETY: the OS supplies a local calendar value by value.
        let now = unsafe { GetLocalTime() };
        let time = LocalTime {
            year: now.wYear,
            month: now.wMonth as u8,
            day: now.wDay as u8,
            hour: now.wHour as u8,
            minute: now.wMinute as u8,
            second: now.wSecond as u8,
        };
        let owner = owner.0 as usize;
        let cancel = Arc::new(Cancellation::default());
        let worker = Arc::clone(&cancel);
        let (tx, done) = mpsc::channel();
        std::thread::Builder::new()
            .name("shot-save".into())
            .spawn(move || {
                let taken = self.taken.clone();
                let result = self.run(HWND(owner as *mut _), time, worker, &report);
                match &result {
                    Ok(saved) => said(saved, taken.as_ref()).for_each(report),
                    Err(error) => {
                        if let Some(notice) = error.notice() {
                            report(FromHelper::Notice(notice));
                        }
                    }
                }
                let _ = tx.send(result.map(|_| ()));
            })?;
        Ok(Job { cancel, done })
    }

    fn run(
        self,
        owner: HWND,
        time: LocalTime,
        cancel: Arc<Cancellation>,
        report: impl FnOnce(FromHelper),
    ) -> Result<Saved, Error> {
        let timeout = Duration::from_millis(ft_shot_core::watch::STARTUP_TIMEOUT);
        let (previous, latest) = context(&cancel, timeout, report)?;
        let options = self.source.options(latest)?;
        let dest = Destination::choose(
            &options,
            previous.as_ref(),
            self.action,
            time,
            disk::pictures,
            |prompt| {
                if cancel.is_cancelled() {
                    return Ok(None);
                }
                with_dialog(|| picker::pick(owner, prompt, Arc::clone(&cancel)))
            },
        )?;
        dest.write(
            Image {
                width: self.width,
                height: self.height,
                bgra: self.bgra.as_ref(),
            },
            &cancel,
            &disk::System,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_shot_core::settings::{Format, SaveMode};

    fn options(quality: u8) -> SaveOptions {
        SaveOptions {
            save_mode: SaveMode::Ask,
            folder: r"C:\Pictures".into(),
            format: Format::Jpeg,
            quality,
        }
    }

    #[test]
    fn capture_keeps_run_settings_and_pin_requires_fresh_settings() {
        let latest = Some(options(95));
        assert_eq!(
            Source::Capture(options(80)).options(latest.clone()),
            Ok(options(80))
        );
        assert_eq!(Source::Pin.options(latest), Ok(options(95)));
        assert_eq!(
            Source::Pin.options(None),
            Err(Error::Failed(SaveError::Write))
        );
    }

    /// 15's REQ-1505, by the settings and by the dialog.
    #[test]
    fn a_saved_picture_of_the_screen_is_told_with_its_whole_path() {
        use ft_screenshot::output::dialog::Choice;
        use ft_shot_core::wire::{Kind, Out, ProgramName};
        use std::os::windows::ffi::OsStrExt;
        struct Folder(std::path::PathBuf);
        impl Drop for Folder {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let leaf = format!("ft-said-{}", std::process::id());
        let path = std::env::temp_dir().join(leaf);
        std::fs::create_dir(&path).unwrap();
        // Only now, because it deletes what is there.
        let folder = Folder(path);
        let taken = Taken {
            kind: Kind::Shot,
            program: Some(ProgramName("Browser".into())),
        };
        let time = LocalTime {
            year: 2026,
            month: 12,
            day: 31,
            hour: 1,
            minute: 2,
            second: 3,
        };
        let image = || Image {
            width: 1,
            height: 1,
            bgra: &[1, 2, 3, 255],
        };
        let mut seen = 0;
        for save_mode in [SaveMode::Automatic, SaveMode::Ask] {
            let options = SaveOptions {
                save_mode,
                folder: folder.0.to_str().unwrap().into(),
                ..options(85)
            };
            let pick = |_: &ft_screenshot::output::dialog::Prompt<'_>| {
                Ok(Some(Choice {
                    path: folder.0.join("選的.png"),
                    format: Format::Png,
                }))
            };
            let dest =
                Destination::choose(&options, None, Action::Save, time, || None, pick).unwrap();
            let cancel = Cancellation::default();
            let saved = dest.write(image(), &cancel, &disk::System).unwrap();
            let told: Vec<_> = said(&saved, Some(&taken)).collect();
            let [FromHelper::Saved { .. }, FromHelper::Made(made)] = &told[..] else {
                panic!("{told:?}")
            };
            assert_eq!((made.kind, &made.program), (Kind::Shot, &taken.program));
            assert!(made.at > 0 && made.length_ms.is_none());
            let files = std::fs::read_dir(&folder.0).unwrap();
            let files: Vec<_> = files.map(|e| e.unwrap().path()).collect();
            seen += 1;
            assert_eq!(files.len(), seen);
            let is = |file: &std::path::PathBuf| {
                made.out == Out::Saved(file.as_os_str().encode_wide().collect())
            };
            assert_eq!(files.iter().filter(|file| is(file)).count(), 1);
            assert_eq!(said(&saved, None).count(), 1);
        }
    }

    #[test]
    fn cancelled_or_expired_requests_cannot_deliver_to_a_later_save() {
        let cancel = Cancellation::default();
        let mut expired = 0;
        assert_eq!(
            context(&cancel, Duration::ZERO, |msg| {
                let FromHelper::RequestSaveContext { id } = msg else {
                    panic!()
                };
                expired = id;
            }),
            Err(Error::Failed(SaveError::Write))
        );
        assert!(!WAITING.lock().unwrap().contains_key(&expired));
        let result = context(&cancel, Duration::from_secs(1), |msg| {
            let FromHelper::RequestSaveContext { id } = msg else {
                panic!()
            };
            receive(expired, None, Some(options(70)));
            receive(id, None, Some(options(95)));
        });
        assert_eq!(result, Ok((None, Some(options(95)))));
        let result = context(&cancel, Duration::from_secs(1), |msg| {
            let FromHelper::RequestSaveContext { id } = msg else {
                panic!()
            };
            expired = id;
            cancel.cancel();
        });
        assert_eq!(result, Err(Error::Cancelled));
        assert!(!WAITING.lock().unwrap().contains_key(&expired));
    }
}
