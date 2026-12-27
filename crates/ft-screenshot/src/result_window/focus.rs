//! Who gets the focus (SC-REQ-810, 819). Never forces its way to the front.
use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};

/// True while the user is still where the recognition began. Prompts, file
/// dialogs and other results count as somewhere else.
pub(super) fn takes(front: HWND, from: HWND) -> bool {
    front.is_invalid() || front == from
}

pub(super) fn show(window: HWND, from: HWND) {
    unsafe {
        let front = GetForegroundWindow();
        if takes(front, from) {
            let _ = ShowWindow(window, SW_SHOW);
            let _ = SetForegroundWindow(window);
        } else {
            // Right after a topmost window it would become topmost itself.
            // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowpos
            let topmost = GetWindowLongW(front, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
            let after = if topmost { HWND_TOP } else { front };
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
            if SetWindowPos(window, Some(after), 0, 0, 0, 0, flags).is_err() {
                // The other window went away or refuses neighbours.
                let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            }
        }
        if GetForegroundWindow() != window {
            // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-flashwindowex
            let _ = FlashWindowEx(&FLASHWINFO {
                cbSize: size_of::<FLASHWINFO>() as u32,
                hwnd: window,
                dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
                ..Default::default()
            });
        }
    }
}

/// Call just before the window goes. Leaves the foreground alone if the user
/// is already elsewhere. Windows decides if the target is gone or refuses.
pub(super) fn give_back(window: HWND, back: HWND) {
    unsafe {
        if GetForegroundWindow() == window && IsWindow(Some(back)).as_bool() {
            let _ = SetForegroundWindow(back);
        }
    }
}
