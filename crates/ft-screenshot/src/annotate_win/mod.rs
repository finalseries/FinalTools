//! Native annotation components. The overlay consumes events after dispatch.
pub mod color_picker;
pub mod discard_confirm;
pub mod gdi_text;
pub mod text_edit;

#[cfg(test)]
mod tests;

use ft_shot_core::notice::Notice;
use std::sync::Mutex;
use windows::{
    core::PCWSTR,
    Win32::{Foundation::HWND, UI::WindowsAndMessaging::*},
};

struct Class(Mutex<bool>);

impl Class {
    fn register(&self, name: PCWSTR, proc: WNDPROC) -> Result<(), Notice> {
        let mut registered = self.0.lock().map_err(|_| Notice::OutOfMemory)?;
        if !*registered {
            crate::register(name, proc).map_err(|_| Notice::OutOfMemory)?;
            *registered = true;
        }
        Ok(())
    }
}

struct Window(HWND);

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
