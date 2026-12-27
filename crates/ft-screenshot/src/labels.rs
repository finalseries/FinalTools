//! The texts Windows keeps for the open windows: titles and controls. They are
//! written anew when the language of the interface changes (04's REQ-442).
//! What the windows draw themselves is in the new language with the next frame.
use std::cell::RefCell;
use windows::{
    core::HSTRING,
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{RedrawWindow, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE},
        UI::{
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{
                GetAncestor, SendMessageW, SetWindowTextW, GA_ROOT, WM_APP, WM_NCDESTROY,
            },
        },
    },
};

/// To a top-level window whose texts were just written anew: what it works out
/// from the language, or lays out around the texts, is out of date.
pub const RENEWED: u32 = WM_APP + 0x3f0;

struct Label {
    window: HWND,
    says: Box<dyn Fn() -> String>,
}

thread_local! {
    static KEPT: RefCell<Vec<Label>> = const { RefCell::new(Vec::new()) };
}

/// The subclass of this file on a window.
const SUBCLASS: usize = 0x4c61_6265;

/// Takes a kept window out as it goes: Windows gives its handle again.
unsafe extern "system" fn until_gone(
    window: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if message == WM_NCDESTROY {
        // What was kept is dropped after the borrow, and not at all as the
        // thread ends.
        let _gone = KEPT.try_with(|kept| {
            let mut kept = kept.try_borrow_mut().ok()?;
            let at = kept.iter().position(|l| l.window == window)?;
            Some(kept.swap_remove(at))
        });
        let _ = RemoveWindowSubclass(window, Some(until_gone), SUBCLASS);
    }
    DefSubclassProc(window, message, wp, lp)
}

/// `window`, made with the text `says` gives now, goes along with the language.
pub fn keep(window: HWND, says: impl Fn() -> String + 'static) {
    // One that cannot be watched keeps the text it has.
    if !unsafe { SetWindowSubclass(window, Some(until_gone), SUBCLASS, 0) }.as_bool() {
        return;
    }
    KEPT.with_borrow_mut(|kept| {
        kept.retain(|l| l.window != window);
        kept.push(Label {
            window,
            says: Box::new(says),
        });
    });
}

/// After a change of the language. UI thread only.
pub fn renew() {
    let texts: Vec<(HWND, String)> =
        KEPT.with_borrow(|kept| kept.iter().map(|l| (l.window, (l.says)())).collect());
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
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetWindowTextW, HWND_MESSAGE,
    };

    fn text(window: HWND) -> String {
        let mut text = [0u16; 16];
        let n = unsafe { GetWindowTextW(window, &mut text) };
        String::from_utf16_lossy(&text[..n as usize])
    }

    /// Windows gives handles again: a new window with the handle of one that was
    /// kept is left alone.
    #[test]
    fn a_window_is_kept_until_it_is_gone() {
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
        keep(other, || "newer".into());
        renew();
        assert_eq!([text(kept), text(other)], ["new", "newer"]);
        let there = || KEPT.with_borrow(|k| k.iter().map(|l| l.window).collect::<Vec<_>>());
        unsafe { DestroyWindow(kept).unwrap() };
        assert_eq!(there(), [other]);
        unsafe { DestroyWindow(other).unwrap() };
        assert!(there().is_empty());
    }
}
