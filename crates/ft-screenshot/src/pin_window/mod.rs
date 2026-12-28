//! UI-thread adapters. The owner supplies the input sink and drives HUD expiry.
mod board;
mod confirm;
mod display;
mod glow;
mod hud;
mod manager;
mod menu;
mod surface;
#[cfg(test)]
mod tests;
mod window;

// Native tests share a process-wide HUD and GDI resource counters.
#[cfg(test)]
pub(crate) static NATIVE_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub use board::{MenuProvider, Original, PinBoard};
pub use display::{enumerate_displays, monitor_work_at_cursor, pin_from_shot};
pub use hud::Hud;
pub(crate) use surface::upload;
pub use window::PinWindow;

use ft_shot_core::notice::Notice;
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::HWND, System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*,
    },
};

pub(crate) struct Class(std::sync::Mutex<bool>);
impl Class {
    pub const fn new() -> Self {
        Self(std::sync::Mutex::new(false))
    }
    pub fn register(&self, name: PCWSTR, proc: WNDPROC) -> Result<(), Notice> {
        let mut registered = self.0.lock().map_err(|_| Notice::OutOfMemory)?;
        if !*registered {
            crate::register(name, proc).map_err(|_| Notice::OutOfMemory)?;
            *registered = true;
        }
        Ok(())
    }
}

pub(crate) struct Window(HWND);

impl Window {
    pub fn new(class: PCWSTR, extra: WINDOW_EX_STYLE) -> Result<Self, Notice> {
        // Hidden until the first successful upload. No private class DC.
        // https://learn.microsoft.com/windows/win32/winmsg/extended-window-styles
        unsafe {
            let instance = GetModuleHandleW(None).map_err(|_| Notice::OutOfMemory)?;
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE | extra,
                class,
                None,
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .map(Self)
            .map_err(|_| Notice::OutOfMemory)
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.0
    }

    pub fn show(&self, topmost: bool) -> Result<(), Notice> {
        let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
        // https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setwindowpos
        unsafe {
            if !topmost {
                SetWindowPos(self.0, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags)
                    .map_err(|_| Notice::OutOfMemory)?;
            }
            let z = if topmost { HWND_TOPMOST } else { HWND_TOP };
            SetWindowPos(self.0, Some(z), 0, 0, 0, 0, flags | SWP_SHOWWINDOW)
                .map_err(|_| Notice::OutOfMemory)
        }
    }

    pub fn hide(&self) {
        unsafe {
            let _ = ShowWindow(self.0, SW_HIDE);
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // HWND keeps the owner on its creating thread.
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
