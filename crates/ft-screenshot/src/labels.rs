//! The texts Windows keeps for the open windows: titles and controls. They are
//! written anew when the language of the interface changes (04's REQ-442).
//! What the windows draw themselves is in the new language with the next frame.
use std::cell::RefCell;
use windows::{
    core::HSTRING,
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        Graphics::Gdi::{RedrawWindow, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE},
        System::Threading::GetCurrentThreadId,
        UI::WindowsAndMessaging::{
            GetAncestor, GetWindowThreadProcessId, SendMessageW, SetWindowTextW, GA_ROOT, WM_APP,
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

/// A window of this thread, not one that got the handle of a window long gone.
fn ours(window: HWND) -> bool {
    unsafe { GetWindowThreadProcessId(window, None) == GetCurrentThreadId() }
}

/// `window`, made with the text `says` gives now, goes along with the language.
pub fn keep(window: HWND, says: impl Fn() -> String + 'static) {
    KEPT.with_borrow_mut(|kept| {
        kept.retain(|l| l.window != window && ours(l.window));
        kept.push(Label {
            window,
            says: Box::new(says),
        });
    });
}

/// After a change of the language. UI thread only.
pub fn renew() {
    let texts: Vec<(HWND, String)> = KEPT.with_borrow_mut(|kept| {
        kept.retain(|l| ours(l.window));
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
