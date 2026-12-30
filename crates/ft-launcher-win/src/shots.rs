//! Screenshots and recordings (15-shots): the thread that finds them, what it keeps on the drive, and when the text in
//! pictures is read. The window's thread only sends and receives; [`crate::app`] has its side of it.
//!
//! What the settings page needs is at the top: [`now`], [`apply`], [`read_again`], [`look`] and [`on_change`].

use std::cell::Cell;

use ft_launcher_core::settings::ShotSearch;
pub use ft_shots_core::index::Counts;
pub use ft_shots_core::wire::Language;

/// What the settings show (15's REQ-1526 and REQ-1531).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShotsNow {
    pub choice: ShotSearch,
    pub counts: Counts,
    /// Pictures whose text was read, those that cannot be read among them, and those still to be read.
    pub read: u64,
    pub left: u64,
    pub state: State,
    /// The installed languages. `None` until the reader was asked, which [`look`] does.
    pub languages: Option<Vec<Language>>,
    /// The one pictures are read in; `None` while that is not known, or where none can be used.
    pub language_in_use: Option<Language>,
}

/// 识别图里的文字 as it is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// It is switched off, or 搜索截图与录屏 is.
    Off,
    Reading,
    Waiting(Why),
    Done,
}

/// Why the next picture is not read yet (15's REQ-1528).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Capture,
    Recording,
    FullScreen,
    EnergySaver,
    /// Those from before wait for the power supply; new ones are read.
    Battery,
    /// No language can be used.
    NoLanguage,
    /// The program that reads them does not start, or ends each time.
    Stopped,
}

/// How the page reaches the app. The app puts them in before the message loop.
#[derive(Clone, Copy)]
pub(crate) struct Hooks {
    pub now: fn() -> Option<ShotsNow>,
    pub apply: fn(ShotSearch) -> Result<(), &'static str>,
    pub read_again: fn(),
    pub look: fn(),
}

thread_local! {
    static HOOKS: Cell<Option<Hooks>> = const { Cell::new(None) };
    static CHANGED: Cell<Option<fn()>> = const { Cell::new(None) };
}

#[allow(dead_code)] // Until the app installs them.
pub(crate) fn install(hooks: Hooks) {
    HOOKS.set(Some(hooks));
}

/// Something of [`now`] is another.
#[allow(dead_code)]
pub(crate) fn changed() {
    if let Some(told) = CHANGED.get() {
        told();
    }
}

/// What there is to show; `None` before the app is ready. Main thread only, as all of these.
pub fn now() -> Option<ShotsNow> {
    HOOKS.get().and_then(|h| (h.now)())
}

/// Saves these settings and has them in effect at once. What it says is why they were not saved.
pub fn apply(choice: ShotSearch) -> Result<(), &'static str> {
    HOOKS.get().map_or(Err(crate::centre::general::text::NOT_SAVED.s()), |h| (h.apply)(choice))
}

/// 重新识别
pub fn read_again() {
    if let Some(h) = HOOKS.get() {
        (h.read_again)();
    }
}

/// The page opened: the installed languages are asked for where they are not known yet, also while nothing is read.
pub fn look() {
    if let Some(h) = HOOKS.get() {
        (h.look)();
    }
}

/// Calls `told` on the main thread each time [`now`] says something else. One at a time: the last one given.
pub fn on_change(told: fn()) {
    CHANGED.set(Some(told));
}
