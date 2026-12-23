//! Windows with recognised text (SC-REQ-810–824), beside the picture it was
//! read from. Both stay in this process and go when the window closes.
mod confirm;
mod copy;
mod focus;
mod picture;
#[cfg(test)]
mod tests;
mod window;

pub use copy::{adapter, Commit};
pub use window::message_font;

use ft_screenshot::pin::PinImage;
use ft_shot_core::{notice::Notice, region::Point, wire::State};
use std::sync::Mutex;
use window::ResultWindow;
use windows::{
    core::PCWSTR,
    Win32::{Foundation::HWND, UI::WindowsAndMessaging::*},
};

struct Class(Mutex<bool>);

impl Class {
    const fn new() -> Self {
        Self(Mutex::new(false))
    }
    /// Also tells a second click from two single ones. The class is shared, so
    /// once would be enough.
    // https://learn.microsoft.com/en-us/windows/win32/winmsg/window-class-styles
    fn double_clicks(h: HWND) {
        unsafe { SetClassLongPtrW(h, GCL_STYLE, CS_DBLCLKS.0 as isize) };
    }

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

/// Where a result comes from and where the focus goes.
pub struct Origin {
    /// Centre of the picture on the desktop.
    pub center: Point,
    /// The capture or the pin. The result takes the focus only from this
    /// window. In any other one the user is busy.
    pub from: HWND,
    /// Gets the focus back when the result closes in the foreground.
    pub back: HWND,
}

pub struct Results {
    windows: Vec<ResultWindow>,
    commit: Commit,
}

impl Results {
    pub fn new(commit: Commit) -> Self {
        Self {
            windows: Vec::new(),
            commit,
        }
    }

    /// Nothing is visible if this fails.
    pub fn open(&mut self, text: Vec<u16>, image: PinImage, origin: &Origin) -> Result<(), Notice> {
        self.windows
            .try_reserve(1)
            .map_err(|_| Notice::OutOfMemory)?;
        let window = ResultWindow::new(text, image, origin)?;
        // Unit tests must not get in anyone's way. The walks cover this.
        if !cfg!(test) {
            window.show(origin.from);
        }
        self.windows.push(window);
        Ok(())
    }

    /// Call before translating a message. True if a prompt used it.
    pub fn prompt_message(&self, msg: &MSG) -> bool {
        self.windows.iter().any(|w| w.prompt_message(msg))
    }

    /// Call after every dispatch. True while a copy waits for the clipboard.
    pub fn poll(&mut self, now: u64, notify: &mut dyn FnMut(Notice)) -> bool {
        self.windows.retain_mut(|w| w.poll(notify));
        // In the order of the requests, so that the clipboard ends up with
        // the last one. The others wait while an earlier one is retried.
        while let Some((_, window)) = self
            .windows
            .iter_mut()
            .filter_map(|w| Some((w.turn()?, w)))
            .min_by_key(|(turn, _)| *turn)
        {
            if window.write(now, &mut self.commit, notify) {
                return true;
            }
        }
        false
    }

    pub fn merge_state(&self, mut state: State) -> State {
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        state.results += count(self.windows.len());
        state.dirty_results += count(self.windows.iter().filter(|w| w.dirty()).count());
        state
    }
}
