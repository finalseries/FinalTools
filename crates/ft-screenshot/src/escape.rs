//! Esc for a bar beside a screen that stays live. The program below has the
//! keyboard, so the key comes this way while it is wanted. Another program can
//! hold it already: then there is only the button, and it does not name the key.
// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-registerhotkey
use crate::platform::{escape_to_host, host_in_front};
use windows::Win32::{
    Foundation::{HWND, WPARAM},
    UI::Input::KeyboardAndMouse::*,
};

pub const ID: i32 = 1;

pub struct Escape {
    bar: HWND,
    held: bool,
    /// Whether it was last asked for.
    wanted: bool,
}

impl Escape {
    /// Drop it before the bar.
    pub fn new(bar: HWND) -> Self {
        Self {
            bar,
            held: false,
            wanted: false,
        }
    }

    pub fn held(&self) -> bool {
        self.held
    }

    /// While the host is in front the key is for that: its prompt about this
    /// very work takes Esc for itself. True if the bar has the key now and had
    /// not before, or the other way round.
    pub fn follow(&mut self, wanted: bool) -> bool {
        let wanted = wanted && !host_in_front();
        if wanted == self.wanted {
            return false;
        }
        self.wanted = wanted;
        let before = self.held;
        if wanted {
            let key = VK_ESCAPE.0.into();
            self.held = unsafe { RegisterHotKey(Some(self.bar), ID, MOD_NOREPEAT, key) }.is_ok();
        } else {
            self.leave();
        }
        self.held != before
    }

    fn leave(&mut self) {
        if std::mem::take(&mut self.held) {
            unsafe {
                let _ = UnregisterHotKey(Some(self.bar), ID);
            }
        }
    }
}

impl Drop for Escape {
    fn drop(&mut self) {
        self.leave();
    }
}

/// Whether this `WM_HOTKEY` is an Esc for the bar. The host can have come to
/// the front since the last look. With its window in front, Esc is for that
/// (SC-REQ-1009, 1108).
pub fn pressed(id: WPARAM) -> bool {
    if id.0 != ID as usize {
        return false;
    }
    let ours = !host_in_front();
    if !ours {
        escape_to_host();
    }
    ours
}
