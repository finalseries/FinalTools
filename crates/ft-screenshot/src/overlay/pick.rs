//! Ctrl+Shift+C in the aiming phase (06). Decide, retry and report here, on
//! the overlay's own message loop. The key is never a global hotkey.
#[cfg_attr(feature = "shot-test-actions", allow(dead_code))]
pub(crate) mod clipboard;

use super::*;
use ft_screenshot::output::copy::{Attempt, Pending, Progress};
use ft_shot_core::loupe::{ColorCode, Picker, Press};

pub(super) const TIMER: usize = 1;

/// `Cleared` is the one failure that may cost the user the old clipboard
/// contents. Every other failed attempt leaves the clipboard unchanged.
pub(super) enum Outcome {
    Attempt(Attempt<ColorCode>),
    Cleared,
}

impl From<Attempt<ColorCode>> for Outcome {
    fn from(attempt: Attempt<ColorCode>) -> Self {
        Self::Attempt(attempt)
    }
}

pub(super) type Commit = Box<dyn FnMut(ColorCode) -> Outcome>;

/// The key does nothing without `commit`. Only `Overlay::open` provides the
/// real one, so no unit test can reach the system clipboard by accident.
#[derive(Default)]
pub(super) struct Pick {
    picker: Picker,
    writing: Option<(ColorCode, Pending<ColorCode>)>,
    pub commit: Option<Commit>,
}

/// Acceptance builds walk the same flow without touching the clipboard.
#[cfg(feature = "shot-test-actions")]
pub(super) fn adapter(_: HWND) -> Commit {
    Box::new(|_| Attempt::Committed.into())
}

#[cfg(not(feature = "shot-test-actions"))]
pub(super) fn adapter(owner: HWND) -> Commit {
    Box::new(move |color| clipboard::write(&mut clipboard::System(owner), color))
}

/// Read inside WM_KEYDOWN, for the state that belongs to that message.
// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getkeystate
fn down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(key.0 as i32) < 0 }
}

pub(super) fn chord() -> bool {
    down(VK_CONTROL) && down(VK_SHIFT) && ![VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(down)
}

pub(super) fn mouse_down() -> bool {
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2]
        .into_iter()
        .any(down)
}

impl<F: Background> Overlay<F> {
    pub(super) fn picking(&self) -> bool {
        self.pick.borrow().picker.writing()
    }

    /// True starts one write. The colour is that of the loupe on screen at
    /// this moment, wherever the cursor goes during the retries.
    pub(super) fn pick_color(&self, repeat: bool, mouse_down: bool) -> bool {
        if self.close.get() || self.busy() {
            return false;
        }
        let shown = self
            .loupe
            .as_ref()
            .filter(|_| self.allows_loupe())
            .and_then(|l| Some((l, l.shown.get()?.target)));
        let color = shown.and_then(|(loupe, target)| Some(loupe.color(self.frozen.pixel(target)?)));
        let mut pick = self.pick.borrow_mut();
        let (Some(color), true) = (color, pick.commit.is_some()) else {
            return false;
        };
        let start = pick.picker.press(Press {
            visible: true,
            mouse_down,
            repeat,
            purpose: self.purpose,
        });
        if start {
            pick.writing = Some((color, Pending::new(color)));
        }
        start
    }

    /// One attempt at most. Dropping the overlay cancels without a notice.
    pub(super) fn poll_pick(&self, now: u64) -> Option<Notice> {
        let mut pick = self.pick.borrow_mut();
        let Pick {
            picker,
            writing,
            commit,
        } = &mut *pick;
        let (color, pending) = writing.take()?;
        let commit = commit.as_mut()?;
        let mut cleared = false;
        let progress = pending.poll(now, |color| match commit(color) {
            Outcome::Attempt(attempt) => attempt,
            Outcome::Cleared => {
                cleared = true;
                Attempt::Failed
            }
        });
        let notice = match progress {
            Progress::Retry { pending, .. } => {
                *writing = Some((color, pending));
                return None;
            }
            Progress::Finished(Notice::Copied) => Notice::ColorCopied { color },
            Progress::Finished(_) if cleared => Notice::ColorFailedCleared,
            Progress::Finished(Notice::CopyFailed) => Notice::ColorFailed,
            Progress::Finished(notice) => notice,
        };
        picker.finish(matches!(notice, Notice::ColorCopied { .. }));
        Some(notice)
    }
}
