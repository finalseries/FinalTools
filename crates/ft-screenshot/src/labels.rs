//! The texts Windows keeps for the open windows: titles and controls. They are
//! written anew when the language of the interface changes (04's REQ-442).
//! What the windows draw themselves is in the new language with the next frame.
use std::cell::{Cell, RefCell};
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, WPARAM},
        Graphics::Gdi::{RedrawWindow, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE},
        System::Threading::GetCurrentThreadId,
        UI::WindowsAndMessaging::{
            GetAncestor, GetPropW, GetWindowThreadProcessId, SendMessageW, SetPropW,
            SetWindowTextW, GA_ROOT, WM_APP,
        },
    },
};

/// To a top-level window whose texts were just written anew: what it works out
/// from the language, or lays out around the texts, is out of date.
pub const RENEWED: u32 = WM_APP + 0x3f0;

/// On a window kept here: the number it was kept under. It goes with the window,
/// so another one that gets the same handle later has none.
const MARK: PCWSTR = w!("FinalTools.Label");

struct Label {
    window: HWND,
    mark: usize,
    says: Box<dyn Fn() -> String>,
}

thread_local! {
    static KEPT: RefCell<Vec<Label>> = const { RefCell::new(Vec::new()) };
    static LAST_MARK: Cell<usize> = const { Cell::new(0) };
}

/// The window that was kept, not one that got the handle of a window long gone.
fn there(l: &Label) -> bool {
    unsafe {
        GetWindowThreadProcessId(l.window, None) == GetCurrentThreadId()
            && GetPropW(l.window, MARK).0 as usize == l.mark
    }
}

/// `window`, made with the text `says` gives now, goes along with the language.
pub fn keep(window: HWND, says: impl Fn() -> String + 'static) {
    let mark = LAST_MARK.get() + 1;
    LAST_MARK.set(mark);
    unsafe {
        let _ = SetPropW(window, MARK, Some(HANDLE(mark as *mut _)));
    }
    KEPT.with_borrow_mut(|kept| {
        kept.retain(|l| l.window != window && there(l));
        kept.push(Label {
            window,
            mark,
            says: Box::new(says),
        });
    });
}

/// After a change of the language. UI thread only.
pub fn renew() {
    let texts: Vec<(HWND, String)> = KEPT.with_borrow_mut(|kept| {
        kept.retain(there);
        kept.iter().map(|l| (l.window, (l.says)())).collect()
    });
    let mut frames = Vec::new();
    for (window, text) in texts {
        // No borrow is held here: the window procedures are called.
        unsafe {
            let _ = SetWindowTextW(window, &HSTRING::from(text));
            let frame = GetAncestor(window, GA_ROOT);
            if !frame.is_invalid() && !frames.contains(&frame) {
                frames.push(frame);
            }
        }
    }
    for frame in frames {
        unsafe {
            SendMessageW(frame, RENEWED, Some(WPARAM(0)), Some(LPARAM(0)));
            let flags = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN;
            let _ = RedrawWindow(Some(frame), None, None, flags);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetWindowTextW, RemovePropW, HWND_MESSAGE,
    };

    fn text(window: HWND) -> String {
        let mut text = [0u16; 16];
        let n = unsafe { GetWindowTextW(window, &mut text) };
        String::from_utf16_lossy(&text[..n as usize])
    }

    /// Windows gives handles again: a window that has the handle of one that
    /// was kept, but was not kept itself, is left alone.
    #[test]
    fn only_the_window_that_was_kept_is_written_anew() {
        let _guard = crate::pin_window::NATIVE_TEST
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let make = || unsafe {
            let (style, parent) = (Default::default(), Some(HWND_MESSAGE));
            CreateWindowExW(
                style,
                w!("STATIC"),
                w!("was"),
                Default::default(),
                0,
                0,
                1,
                1,
                parent,
                None,
                None,
                None,
            )
            .unwrap()
        };
        let (kept, other) = (make(), make());
        keep(kept, || "new".into());
        keep(other, || "new".into());
        // As a new window with the same handle is.
        unsafe { RemovePropW(other, MARK).unwrap() };
        renew();
        assert_eq!([text(kept), text(other)], ["new", "was"]);
        unsafe {
            DestroyWindow(kept).unwrap();
            DestroyWindow(other).unwrap();
        }
    }
}
