//! A GPUI window's native handle.

use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// The window's `HWND`, as a number; `None` off Windows or before the window exists.
pub(crate) fn hwnd(window: &Window) -> Option<isize> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}
