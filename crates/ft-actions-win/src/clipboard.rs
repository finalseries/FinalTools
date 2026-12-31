//! Copy path's own clipboard write, used only after the clipboard history's engine is known to have failed to
//! start, so no listener of this program sees it (REQ-331, SAFE-305); and the write of a note's picture (11-notes'
//! REQ-1120). Runs on a thread of its own: the clipboard is
//! opened by a message-only window that thread creates, since `SetClipboardData` fails with no owner window.

use windows::core::w;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardOwner, GetClipboardSequenceNumber, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{CF_DIB, CF_UNICODETEXT};
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE};

use crate::{Failure, Outcome};

/// What a direct write saw, for a test build's state; a normal build ignores it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// `OpenClipboard` failed: another program held the clipboard.
    OpenFailed,
    /// Right after the text was set, whether the clipboard's owner was the writer's own window.
    Owner(bool),
}

/// Puts `text` on the clipboard as Unicode text. `go` is asked before each try to open the clipboard (every 10 ms)
/// and before emptying it; once it says no, nothing more is done. Every early exit frees the text block and closes
/// a clipboard it opened, and the window is destroyed on every path.
///
/// `TooLate` when `go` said no before the clipboard was ever refused to it; `ClipboardBusy` when the window, the
/// block, an open or the emptying failed, the clipboard unchanged; `ClipboardEmptied` when setting the text failed
/// after the clipboard was emptied, which leaves it empty (SAFE-305's exception).
///
/// With `Done` comes the clipboard's number for this write, or `None` when something else is there already.
pub fn write_text(text: &str, go: &dyn Fn() -> bool, seen: &dyn Fn(Seen)) -> (Outcome, Option<u32>) {
    let bytes: Vec<u8> = text.encode_utf16().chain(std::iter::once(0)).flat_map(u16::to_le_bytes).collect();
    write(CF_UNICODETEXT.0 as u32, &bytes, go, seen)
}

/// [`write_text`] for a picture: a packed bitmap, its header first (`CF_DIB`).
pub fn write_bitmap(dib: &[u8], go: &dyn Fn() -> bool) -> (Outcome, Option<u32>) {
    write(CF_DIB.0 as u32, dib, go, &|_| ())
}

fn write(format: u32, bytes: &[u8], go: &dyn Fn() -> bool, seen: &dyn Fn(Seen)) -> (Outcome, Option<u32>) {
    // SAFETY: a message-only window of a system class, destroyed below on every path.
    let window = unsafe {
        CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None)
    };
    let Ok(window) = window else { return (Outcome::Failed(Failure::ClipboardBusy), None) };
    let outcome = match block(bytes) {
        Some(block) => {
            let outcome = hand_over(window, format, block, go, seen);
            if outcome != Outcome::Done {
                // SAFETY: the block was not handed to the clipboard, so it is still ours to free, once.
                unsafe {
                    let _ = GlobalFree(Some(block));
                }
            }
            outcome
        }
        None => Outcome::Failed(Failure::ClipboardBusy),
    };
    let number = (outcome == Outcome::Done).then(|| number_of(window)).flatten();
    // SAFETY: our own window, created above on this thread.
    unsafe {
        let _ = DestroyWindow(window);
    }
    (outcome, number)
}

/// The clipboard's number while it holds what `window` put there. Closing the clipboard still changes the number, so it is read
/// after that; and `window` owns the clipboard until it is emptied for another, so the number was its own if it does after it.
fn number_of(window: HWND) -> Option<u32> {
    // SAFETY: plain queries.
    unsafe {
        let number = GetClipboardSequenceNumber();
        GetClipboardOwner().is_ok_and(|owner| owner == window).then_some(number)
    }
}

/// The bytes in a movable global block, or `None` when it cannot be made.
fn block(bytes: &[u8]) -> Option<HGLOBAL> {
    // SAFETY: the block is locked only while it is filled, with exactly its size, and freed if it cannot be locked.
    unsafe {
        let block = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
        let at = GlobalLock(block) as *mut u8;
        if at.is_null() {
            let _ = GlobalFree(Some(block));
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len());
        let _ = GlobalUnlock(block);
        Some(block)
    }
}

/// Opens the clipboard for `window`, empties it and gives it `block`; `Done` once the clipboard owns the block.
fn hand_over(window: HWND, format: u32, block: HGLOBAL, go: &dyn Fn() -> bool, seen: &dyn Fn(Seen)) -> Outcome {
    let mut refused = false;
    loop {
        if !go() {
            return Outcome::Failed(if refused { Failure::ClipboardBusy } else { Failure::TooLate });
        }
        // SAFETY: plain call with our own window.
        if unsafe { OpenClipboard(Some(window)) }.is_ok() {
            break;
        }
        refused = true;
        seen(Seen::OpenFailed);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let outcome = if !go() {
        Outcome::Failed(Failure::TooLate)
    // SAFETY: the clipboard is open for our window.
    } else if unsafe { EmptyClipboard() }.is_err() {
        Outcome::Failed(Failure::ClipboardBusy)
    // SAFETY: the clipboard is open and empty; on success it owns the block.
    } else if unsafe { SetClipboardData(format, Some(HANDLE(block.0))) }.is_ok() {
        // SAFETY: plain query while the clipboard is still open.
        seen(Seen::Owner(unsafe { GetClipboardOwner() }.is_ok_and(|o| o == window)));
        Outcome::Done
    } else {
        Outcome::Failed(Failure::ClipboardEmptied)
    };
    // SAFETY: we opened it above.
    unsafe {
        let _ = CloseClipboard();
    }
    outcome
}
