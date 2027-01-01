//! Windows with recognised text (SC-REQ-810–824), beside the picture it was
//! read from. Both stay in this process and go when the window closes.
mod confirm;
mod copy;
mod focus;
mod picture;
#[cfg(test)]
mod tests;
mod tools;
mod window;

pub use copy::{adapter, Commit};
pub use window::{message_font, work_area};

use crate::ocr::recognizer::Read;
use ft_screenshot::pin::PinImage;
use ft_shot_core::{notice::Notice, ocr::Recognition, region::Point, wire::State};
use std::{cell::RefCell, rc::Rc, sync::Mutex};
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
    /// Shared with the windows, which change them.
    prefs: Rc<RefCell<Recognition>>,
    last: u64,
}

impl Results {
    pub fn new(commit: Commit) -> Self {
        Self {
            windows: Vec::new(),
            commit,
            prefs: Rc::default(),
            last: 0,
        }
    }

    pub fn prefs(&self) -> Recognition {
        self.prefs.borrow().clone()
    }

    /// For the windows from now on. Those that are open keep their look.
    pub fn set_prefs(&mut self, prefs: Recognition) {
        self.prefs.replace(prefs);
    }

    /// Nothing is visible if this fails.
    pub fn open(&mut self, read: Read, image: PinImage, origin: &Origin) -> Result<(), Notice> {
        self.windows
            .try_reserve(1)
            .map_err(|_| Notice::OutOfMemory)?;
        self.last += 1;
        let window = ResultWindow::new(self.last, read, image, origin, self.prefs.clone())?;
        // Unit tests must not get in anyone's way. The walks cover this.
        if !cfg!(test) {
            window.show(origin.from);
        }
        window.copy_if_wanted();
        self.windows.push(window);
        Ok(())
    }

    /// As if the user had chosen this in the last window.
    #[cfg(test)]
    pub fn ask(&self, language: Option<&str>) {
        let window = self.windows.last().expect("a window");
        let language = language.map(str::to_owned);
        window.state().act(tools::Act::Language(language));
    }

    /// As if the user had closed all of them.
    #[cfg(test)]
    pub fn close_all(&mut self) {
        self.windows.clear();
    }

    fn find(&mut self, id: u64) -> Option<&mut ResultWindow> {
        self.windows.iter_mut().find(|w| w.id == id)
    }

    pub fn contains(&self, id: u64) -> bool {
        self.windows.iter().any(|w| w.id == id)
    }

    /// A window whose picture is to be read again, in which language, and the
    /// picture. Call until None. Each one waits for `reread` or `unread`.
    pub fn asked(&mut self) -> Option<(u64, Option<String>, &PinImage)> {
        let window = self.windows.iter_mut().find(|w| w.asked.is_some())?;
        let language = window.asked.take()?;
        Some((window.id, language, window.image()))
    }

    /// Nothing was started for it. The text stays as it is.
    pub fn unread(&mut self, id: u64) {
        if let Some(window) = self.find(id) {
            window.read_ended();
        }
    }

    pub fn reread(
        &mut self,
        id: u64,
        result: Result<Read, Notice>,
        notify: &mut dyn FnMut(Notice),
    ) {
        let Some(window) = self.find(id) else { return };
        window.read_ended();
        match result {
            Ok(read) => window.read(read),
            Err(notice) => notify(notice),
        }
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
