//! Pins from the clipboard or a file, on the UI thread. Everything slow happens on
//! threads of its own. No picture reaches the host or the disk (SC-SAFE-15).
#[cfg(not(feature = "shot-test-actions"))]
mod clipboard;
pub mod decode;
pub mod dialog;
mod file;
#[cfg(not(feature = "shot-test-actions"))]
pub mod reader;
#[cfg(test)]
mod tests;

use crate::{capture::input_desktop, pin_window::PinBoard};
use ft_screenshot::pin::PinImage;
use ft_shot_core::{
    notice::{Notice, PinError},
    source::{JobId, Jobs, Pixels, Stage},
    wire::{self, State, Taken},
};
use ft_shots_core::wire::Source;
use std::{
    cell::OnceCell,
    collections::VecDeque,
    ffi::OsString,
    os::windows::{ffi::OsStringExt, io::AsRawHandle},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread::JoinHandle,
};
use windows::Win32::{
    Foundation::{HANDLE, HWND},
    System::IO::CancelSynchronousIo,
};

const STALLED: Notice = Notice::PinFailed {
    reason: PinError::Unreadable,
};

/// Reads one picture and blocks until then. Called on other threads.
pub type Reader = Arc<dyn Fn() -> Result<Pixels, Notice> + Send + Sync>;

#[cfg(not(feature = "shot-test-actions"))]
pub fn system() -> Reader {
    use std::process::Command;
    keep_host_pipes();
    Arc::new(|| {
        let program = std::env::current_exe().map_err(|_| clipboard::UNREADABLE)?;
        let mut command = Command::new(program);
        command.arg(clipboard::ARGUMENT);
        clipboard::read(command)
    })
}

/// The host made these inheritable for this process, not for the ones it starts.
#[cfg(not(feature = "shot-test-actions"))]
fn keep_host_pipes() {
    use windows::Win32::{
        Foundation::{SetHandleInformation, HANDLE_FLAGS, HANDLE_FLAG_INHERIT},
        System::Console::{GetStdHandle, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
    };
    for name in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE] {
        // SAFETY: both stay open for the life of this process.
        unsafe {
            if let Ok(pipe) = GetStdHandle(name) {
                let _ = SetHandleInformation(pipe, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0));
            }
        }
    }
}

type Refused = Arc<dyn Fn() + Send + Sync>;
type Chosen = Result<Option<PathBuf>, Notice>;
type Choose = dyn Fn(Arc<dialog::Window>, HWND, Refused) -> Chosen + Send + Sync;
type Load =
    dyn Fn(&Path, &AtomicBool, &mut dyn FnMut(Stage)) -> Result<Pixels, Notice> + Send + Sync;

/// The two steps of a pin from a file, and the second for a picture that was
/// found and for a pixel file of the clipboard history. All block, on threads of their own.
#[derive(Clone)]
struct Files {
    choose: Arc<Choose>,
    load: Arc<Load>,
    load_found: Arc<Load>,
    load_pixels: Arc<Load>,
}

impl Files {
    fn new(setup: dialog::Setup) -> Self {
        Self {
            choose: Arc::new(move |window, back, refused| {
                dialog::choose(&setup, window, back, refused)
            }),
            load: Arc::new(|path, stop, enter| {
                #[cfg(feature = "shot-test-actions")]
                crate::acceptance::lose_file(path);
                file::load(path, stop, enter)
            }),
            load_found: Arc::new(file::load_found),
            load_pixels: Arc::new(file::load_pixels),
        }
    }
}

struct Picture {
    image: PinImage,
    reduced: bool,
}

impl Picture {
    fn new(pixels: Pixels) -> Result<Self, Notice> {
        let (width, height, reduced) = (pixels.width(), pixels.height(), pixels.reduced());
        let image = PinImage::from_vec(width, height, pixels.into_bgra())?;
        Ok(Self { image, reduced })
    }
}

enum Event {
    /// The dialog is closed.
    Chosen(Chosen),
    /// A web address was entered. The dialog is still open.
    Refused,
    /// At this time, however late it is heard of.
    Entered(JobId, Stage, u64),
    /// More arrived, but only after the time limit.
    Late(JobId),
    Finished(JobId, Result<Picture, Notice>),
}

struct Request {
    /// "新贴图保持在最上层" as it was when the pin was asked for.
    topmost: bool,
    /// Goes with the pin, for what is told of its copies.
    taken: Option<Taken>,
    _loading: Option<Loading>,
}

/// Goes with its job, usually when nothing is left to stop. A file that no
/// longer arrives may hold up the thread. This is an attempt to free it.
/// https://learn.microsoft.com/en-us/windows/win32/fileio/cancelsynchronousio-func
struct Loading {
    thread: Rc<OnceCell<JoinHandle<()>>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Loading {
    fn drop(&mut self) {
        // First, so that an interrupted call is not made again.
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.get() {
            // SAFETY: the thread is only told to give up its call.
            let _ = unsafe { CancelSynchronousIo(HANDLE(thread.as_raw_handle())) };
        }
    }
}

pub struct Desk {
    clipboard: Reader,
    files: Files,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// At most one, with the setting for its pin.
    dialog: Option<(Arc<dialog::Window>, bool)>,
    /// Asked for while the last dialog was already on its way out.
    again: Option<(bool, HWND)>,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    jobs: Jobs<Request>,
    events: (Sender<Event>, Receiver<Event>),
    /// Complete, but a capture, the prompt to close all pins or the lock
    /// screen is open.
    waiting: VecDeque<(Picture, Option<Taken>, bool)>,
}

impl Desk {
    /// `wake` makes the owner call `poll`, from any thread.
    pub fn new(
        clipboard: Reader,
        dialog: dialog::Setup,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self {
            clipboard,
            files: Files::new(dialog),
            wake: Arc::new(wake),
            dialog: None,
            again: None,
            clock: Arc::new(crate::now),
            jobs: Jobs::default(),
            events: mpsc::channel(),
            waiting: VecDeque::new(),
        }
    }

    /// Every call makes a pin of its own (SC-EDGE-913).
    pub fn pin_clipboard(&mut self, topmost: bool, now: u64) -> Result<(), Notice> {
        // The reader keeps the time limits, so none runs here.
        let read = self.clipboard.clone();
        let request = Request {
            topmost,
            taken: None,
            _loading: None,
        };
        self.start(request, Stage::Decoding, now, move |_| read())?;
        Ok(())
    }

    /// Opens the dialog, or brings the open one to the front. `back` is where
    /// the user was before (SC-REQ-910).
    pub fn pin_file(&mut self, topmost: bool, back: HWND) -> Result<(), Notice> {
        if self.again.is_some() {
            return Ok(());
        }
        if let Some((window, _)) = &self.dialog {
            if window.closed() {
                self.again = Some((topmost, back));
            } else {
                window.to_front();
            }
            return Ok(());
        }
        self.open(topmost, back)
    }

    fn open(&mut self, topmost: bool, back: HWND) -> Result<(), Notice> {
        let window = Arc::new(dialog::Window::default());
        let (choose, shared) = (self.files.choose.clone(), window.clone());
        let (refused, done) = (self.sender(), self.sender());
        let back = back.0 as isize;
        std::thread::Builder::new()
            .name("shot-open".into())
            .spawn(move || {
                let refused = Arc::new(move || refused(Event::Refused));
                let chosen = choose(shared.clone(), HWND(back as *mut _), refused);
                shared.close();
                done(Event::Chosen(chosen));
            })
            .map_err(|_| Notice::OutOfMemory)?;
        self.dialog = Some((window, topmost));
        Ok(())
    }

    /// Without a dialog. As with the clipboard, every call makes a pin.
    pub fn pin_picture(
        &mut self,
        wire::Picture(source): wire::Picture,
        taken: Option<Taken>,
        topmost: bool,
        now: u64,
    ) -> Result<(), Notice> {
        let (path, load) = match source {
            Source::File { path } => (path, &self.files.load_found),
            Source::Pixels { path } => (path, &self.files.load_pixels),
        };
        let load = load.clone();
        self.load(load, OsString::from_wide(&path).into(), taken, topmost, now)
    }

    fn load(
        &mut self,
        load: Arc<Load>,
        path: PathBuf,
        taken: Option<Taken>,
        topmost: bool,
        now: u64,
    ) -> Result<(), Notice> {
        let thread = Rc::new(OnceCell::new());
        let stop = Arc::new(AtomicBool::new(false));
        let request = Request {
            topmost,
            taken,
            _loading: Some(Loading {
                thread: thread.clone(),
                stop: stop.clone(),
            }),
        };
        let started = self.start(request, Stage::Loading, now, move |enter| {
            load(&path, &stop, enter)
        })?;
        let _ = thread.set(started);
        Ok(())
    }

    /// Reports from another thread.
    fn sender(&self) -> impl Fn(Event) + Send + Sync + 'static {
        let (events, wake) = (self.events.0.clone(), self.wake.clone());
        move |event| {
            let _ = events.send(event);
            wake();
        }
    }

    fn start(
        &mut self,
        request: Request,
        stage: Stage,
        now: u64,
        read: impl FnOnce(&mut dyn FnMut(Stage)) -> Result<Pixels, Notice> + Send + 'static,
    ) -> Result<JoinHandle<()>, Notice> {
        let id = self
            .jobs
            .start(request, stage, now)
            .map_err(|_| Notice::OutOfMemory)?;
        let (report, clock) = (self.sender(), self.clock.clone());
        let started = std::thread::Builder::new()
            .name("shot-source".into())
            .spawn(move || {
                // Kept here as well: the UI thread may hear of all this at once.
                let (mut stage, mut entered) = (stage, now);
                let read = read(&mut |next| {
                    let at = clock();
                    let limit = stage.limit().unwrap_or(u64::MAX);
                    if at.saturating_sub(entered) >= limit {
                        report(Event::Late(id));
                    } else {
                        report(Event::Entered(id, next, at));
                    }
                    (stage, entered) = (next, at);
                });
                report(Event::Finished(id, read.and_then(Picture::new)));
            });
        started.map_err(|_| {
            self.jobs.finish(id);
            Notice::OutOfMemory
        })
    }

    /// Instead of `poll`, to have it called after the next dispatch.
    pub fn poll_again(&self) {
        (self.wake)();
    }

    /// Call after every dispatch, once a finished capture has brought the pins
    /// it had hidden back. `capturing` holds new pins up, but no failure.
    pub fn poll(
        &mut self,
        board: &mut PinBoard,
        capturing: bool,
        now: u64,
        notify: &mut dyn FnMut(Notice),
    ) {
        while let Ok(event) = self.events.1.try_recv() {
            let outcome = match event {
                Event::Chosen(chosen) => {
                    let Some((_, topmost)) = self.dialog.take() else {
                        continue;
                    };
                    match chosen {
                        Ok(Some(path)) => {
                            let load = self.files.load.clone();
                            self.load(load, path, None, topmost, now)
                        }
                        Ok(None) => Ok(()),
                        Err(notice) => Err(notice),
                    }
                }
                Event::Refused => Err(Notice::PinFailed {
                    reason: PinError::WebAddress,
                }),
                Event::Entered(id, stage, at) => {
                    self.jobs.enter(id, stage, at);
                    Ok(())
                }
                Event::Late(id) => match self.jobs.finish(id) {
                    Some(_) => Err(STALLED),
                    None => Ok(()),
                },
                Event::Finished(id, result) => match self.jobs.finish(id) {
                    Some(request) => result
                        .and_then(|picture| self.keep(picture, request.taken, request.topmost)),
                    // Given up before.
                    None => Ok(()),
                },
            };
            if let Err(notice) = outcome {
                notify(notice);
            }
        }
        // Only a file that stopped arriving has a limit here (SC-EDGE-908).
        while self.jobs.expire(now).is_some() {
            notify(STALLED);
        }
        if !capturing && self.dialog.is_none() && !board.dialog_open() {
            if let Some((topmost, back)) = self.again.take() {
                if let Err(notice) = self.open(topmost, back) {
                    notify(notice);
                }
            }
        }
        // The board refuses new pins while its prompt is open. Without the
        // user's desktop, such as on the lock screen, there is no cursor to
        // place one by.
        while !self.waiting.is_empty() && !capturing && !board.dialog_open() && input_desktop() {
            let Some((picture, taken, topmost)) = self.waiting.pop_front() else {
                break;
            };
            // It reports a failure itself.
            let made = board.create_centered(picture.image, taken, topmost);
            if made.is_ok() && picture.reduced {
                notify(Notice::PinReducedDepth);
            }
        }
    }

    fn keep(
        &mut self,
        picture: Picture,
        taken: Option<Taken>,
        topmost: bool,
    ) -> Result<(), Notice> {
        self.waiting
            .try_reserve(1)
            .map_err(|_| Notice::OutOfMemory)?;
        self.waiting.push_back((picture, taken, topmost));
        Ok(())
    }

    pub fn merge_state(&self, mut state: State) -> State {
        state.dialog |= self.dialog.is_some() || self.again.is_some();
        state.loading |= self.jobs.active() || !self.waiting.is_empty();
        state
    }
}
