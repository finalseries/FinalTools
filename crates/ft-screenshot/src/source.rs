//! Pins from the clipboard, on the UI thread. Everything slow happens on
//! threads of its own. No picture reaches the host or the disk (SC-SAFE-15).
#[cfg(not(feature = "shot-test-actions"))]
mod clipboard;
#[cfg(not(feature = "shot-test-actions"))]
pub mod reader;
#[cfg(test)]
mod tests;

use crate::{capture::input_desktop, pin_window::PinBoard};
use ft_screenshot::pin::PinImage;
use ft_shot_core::{
    notice::Notice,
    source::{JobId, Jobs, Pixels, Stage},
    wire::State,
};
use std::{
    collections::VecDeque,
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc,
    },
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

type Finished = (JobId, Result<Picture, Notice>);

pub struct Desk {
    clipboard: Reader,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// With "新贴图保持在最上层" as it was when the pin was asked for.
    jobs: Jobs<bool>,
    results: (Sender<Finished>, Receiver<Finished>),
    /// Complete, but a capture, the prompt to close all pins or the lock
    /// screen is open.
    waiting: VecDeque<(Picture, bool)>,
}

impl Desk {
    /// `wake` makes the owner call `poll`, from any thread.
    pub fn new(clipboard: Reader, wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            clipboard,
            wake: Arc::new(wake),
            jobs: Jobs::default(),
            results: mpsc::channel(),
            waiting: VecDeque::new(),
        }
    }

    /// Every call makes a pin of its own (SC-EDGE-913).
    pub fn pin_clipboard(&mut self, topmost: bool, now: u64) -> Result<(), Notice> {
        // The reader keeps the time limits, so none runs here.
        let id = self
            .jobs
            .start(topmost, Stage::Decoding, now)
            .map_err(|_| Notice::OutOfMemory)?;
        let (read, wake, results) = (
            self.clipboard.clone(),
            self.wake.clone(),
            self.results.0.clone(),
        );
        let started = std::thread::Builder::new()
            .name("shot-clipboard".into())
            .spawn(move || {
                let _ = results.send((id, read().and_then(Picture::new)));
                wake();
            });
        if started.is_err() {
            self.jobs.finish(id);
            return Err(Notice::OutOfMemory);
        }
        Ok(())
    }

    /// Instead of `poll`, to have it called after the next dispatch.
    pub fn poll_again(&self) {
        (self.wake)();
    }

    /// Call after every dispatch, once a finished capture has brought the pins
    /// it had hidden back. `capturing` holds new pins up, but no failure.
    pub fn poll(&mut self, board: &mut PinBoard, capturing: bool, notify: &mut dyn FnMut(Notice)) {
        while let Ok((id, result)) = self.results.1.try_recv() {
            let Some(topmost) = self.jobs.finish(id) else {
                continue;
            };
            let kept = result.and_then(|picture| {
                self.waiting
                    .try_reserve(1)
                    .map_err(|_| Notice::OutOfMemory)?;
                self.waiting.push_back((picture, topmost));
                Ok(())
            });
            if let Err(notice) = kept {
                notify(notice);
            }
        }
        // The board refuses new pins while its prompt is open. Without the
        // user's desktop, such as on the lock screen, there is no cursor to
        // place one by.
        while !self.waiting.is_empty() && !capturing && !board.dialog_open() && input_desktop() {
            let Some((picture, topmost)) = self.waiting.pop_front() else {
                break;
            };
            // It reports a failure itself.
            if board.create_centered(picture.image, topmost).is_ok() && picture.reduced {
                notify(Notice::PinReducedDepth);
            }
        }
    }

    pub fn merge_state(&self, mut state: State) -> State {
        state.loading |= self.jobs.active() || !self.waiting.is_empty();
        state
    }
}
