//! Save operations for the overlay and pin window entry points.
mod picker;

use crate::platform::report;
use ft_screenshot::output::{
    capture::SaveJob,
    dialog::{Action, Destination, Saved},
    Cancellation, Error, Image,
};
use ft_shot_core::{
    notice::SaveError,
    output::LocalTime,
    wire::{FromHelper, SaveFolder, SaveOptions},
};
use std::{
    collections::HashMap,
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
    pub action: Action,
    pub width: u32,
    pub height: u32,
    pub bgra: P,
}

/// The overlay/pin owns this job until the completion is consumed. Only
/// Ok(()) completes an overlay. Pins and failed or cancelled edits stay put.
pub struct Job {
    cancel: Arc<Cancellation>,
    done: Receiver<(Result<(), Error>, bool)>,
}

impl Job {
    pub fn cancel(&self) -> bool {
        self.cancel.cancel()
    }

    pub fn try_finish(&self) -> Result<Result<(), Error>, mpsc::TryRecvError> {
        self.try_finish_with_mode().map(|(result, _)| result)
    }

    // Only an actual automatic attempt can enable recovery on this pin.
    pub(crate) fn try_finish_with_mode(
        &self,
    ) -> Result<(Result<(), Error>, bool), mpsc::TryRecvError> {
        self.done.try_recv()
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl SaveJob for Job {
    type Owner = HWND;
    type Pixels = Vec<u8>;

    fn launch(
        owner: &HWND,
        options: SaveOptions,
        action: Action,
        rect: ft_shot_core::region::DesktopRect,
        bgra: Self::Pixels,
    ) -> std::io::Result<Self> {
        Request {
            source: Source::Capture(options),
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
                let mut automatic = false;
                let result = self.run(HWND(owner as *mut _), time, worker, &report, &mut automatic);
                match &result {
                    Ok(Saved { folder, file_name }) => report(FromHelper::Saved {
                        folder: folder.clone(),
                        file_name: file_name.clone(),
                    }),
                    Err(error) => {
                        if let Some(notice) = error.notice() {
                            report(FromHelper::Notice(notice));
                        }
                    }
                }
                let _ = tx.send((result.map(|_| ()), automatic));
            })?;
        Ok(Job { cancel, done })
    }

    fn run(
        self,
        owner: HWND,
        time: LocalTime,
        cancel: Arc<Cancellation>,
        report: impl FnOnce(FromHelper),
        automatic: &mut bool,
    ) -> Result<Saved, Error> {
        let timeout = Duration::from_millis(ft_shot_core::watch::STARTUP_TIMEOUT);
        let (previous, latest) = context(&cancel, timeout, report)?;
        let options = self.source.options(latest)?;
        *automatic = self.action == Action::Save
            && options.save_mode == ft_shot_core::settings::SaveMode::Automatic;
        let dest = Destination::choose(&options, previous.as_ref(), self.action, time, |prompt| {
            if cancel.is_cancelled() {
                return Ok(None);
            }
            with_dialog(|| picker::pick(owner, prompt, Arc::clone(&cancel)))
        })?;
        dest.write(
            Image {
                width: self.width,
                height: self.height,
                bgra: self.bgra.as_ref(),
            },
            &cancel,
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
