//! What a recognition needs from the system. The real one is `winrt`. Tests
//! and acceptance runs use `fake`, so they depend on no installed language.
use ft_shot_core::ocr::{Languages, Page};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

/// Tightly packed, top-down BGRA8. Never scaled, cut or enhanced on the way.
pub struct Picture {
    width: u32,
    height: u32,
    /// A cropped selection, or the shared original of a pin.
    bgra: Box<dyn AsRef<[u8]> + Send>,
}

impl Picture {
    /// None if the size does not match the pixels.
    pub fn new(width: u32, height: u32, bgra: impl AsRef<[u8]> + Send + 'static) -> Option<Self> {
        let len = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        (len != 0 && len == bgra.as_ref().len()).then(|| Self {
            width,
            height,
            bgra: Box::new(bgra),
        })
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn bgra(&self) -> &[u8] {
        (*self.bgra).as_ref()
    }
}

/// Carries no system error text (SC-SAFE-15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Memory,
    Failed,
}

pub struct Installed {
    pub languages: Languages,
    /// The first entry of the Windows language list that the system can
    /// recognise, as a position in `languages`.
    pub preferred: Option<usize>,
    /// The longest side the engine takes, in pixels.
    pub max: u32,
}

/// Called on short-lived threads only, several at once.
pub trait Engine: Send + Sync + 'static {
    /// None if the system cannot say, for whatever reason.
    fn installed(&self) -> Option<Installed>;

    /// Drop the picture as soon as the system has its own copy. After
    /// `stop.request()` the result is unwanted, so return early if possible.
    fn recognize(
        &self,
        language: &str,
        picture: Picture,
        stop: &Arc<Stop>,
    ) -> Result<Page, Failure>;
}

#[derive(Default)]
struct Progress {
    requested: bool,
    done: bool,
}

/// Lets the UI thread ask for a stop without waiting for it.
#[derive(Default)]
pub struct Stop {
    progress: Mutex<Progress>,
    changed: Condvar,
}

impl Stop {
    // A poisoned lock still holds two valid flags.
    fn lock(&self) -> MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn request(&self) {
        self.lock().requested = true;
        self.changed.notify_all();
    }

    pub fn requested(&self) -> bool {
        self.lock().requested
    }

    /// The system finished, in whatever way.
    pub fn finish(&self) {
        self.lock().done = true;
        self.changed.notify_all();
    }

    /// Waits for either. True if the system has not finished yet.
    pub fn wait(&self) -> bool {
        let progress = self
            .changed
            .wait_while(self.lock(), |p| !p.requested && !p.done);
        !progress.unwrap_or_else(|e| e.into_inner()).done
    }

    pub fn wait_done(&self) {
        drop(self.changed.wait_while(self.lock(), |p| !p.done));
    }
}
