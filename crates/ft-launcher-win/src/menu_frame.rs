//! The window of a popup menu of ours, which the system makes and draws a frame around: here it gets rounded corners, a border
//! in the palette, and the menu's own background where the system's frame would be. And the rounded shape of its chosen item.

use windows::core::BOOL;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DEFAULT, DWMWCP_ROUND, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, CreateSolidBrush, DeleteObject, ExcludeClipRect, FillRect, GetWindowDC, ReleaseDC, RestoreDC, SaveDC, SetPixelV, HDC,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, GetClassNameW, GetClientRect, GetWindowRect, IsWindow, WM_NCDESTROY, WM_NCPAINT, WM_PRINT};

use crate::theme::Rgb;

/// The system's class of every popup menu.
const CLASS: &str = "#32768";
const SUBCLASS: usize = 1;
/// `DWMWA_COLOR_DEFAULT`.
const COLOUR_DEFAULT: u32 = u32::MAX;

/// A menu's window that looks as ours do, until this is dropped.
pub struct Frame(HWND);

impl Frame {
    /// Of the menu this thread shows now; `None` while it has no window yet.
    pub fn of_open_menu(background: Rgb, border: Rgb) -> Option<Frame> {
        let mut found = HWND::default();
        // SAFETY: the callback runs within the call, and `found` outlives it.
        unsafe {
            let _ = EnumThreadWindows(GetCurrentThreadId(), Some(menu_window), LPARAM(&raw mut found as isize));
        }
        if found.is_invalid() {
            return None;
        }
        let back = background.colorref().0;
        // SAFETY: a window of this thread; the subclass keeps no pointer, only a colour.
        if !unsafe { SetWindowSubclass(found, Some(frame_proc), SUBCLASS, back as usize) }.as_bool() {
            return None;
        }
        // Before Windows 11 both calls fail, and the menu has square corners.
        set(found, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND);
        set(found, DWMWA_BORDER_COLOR, &border.colorref().0);
        // The system drew its frame before the first item.
        // SAFETY: the window's own device context, released here.
        unsafe {
            let hdc = GetWindowDC(Some(found));
            paint(found, hdc, COLORREF(back));
            ReleaseDC(Some(found), hdc);
        }
        Some(Frame(found))
    }
}

impl Drop for Frame {
    /// The system may use the window again, for a menu that is not ours.
    fn drop(&mut self) {
        // SAFETY: a window of this thread; one that is gone is left alone.
        unsafe {
            if !IsWindow(Some(self.0)).as_bool() {
                return;
            }
            let _ = RemoveWindowSubclass(self.0, Some(frame_proc), SUBCLASS);
        }
        set(self.0, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_DEFAULT);
        set(self.0, DWMWA_BORDER_COLOR, &COLOUR_DEFAULT);
    }
}

fn set<T>(hwnd: HWND, what: DWMWINDOWATTRIBUTE, value: &T) {
    // SAFETY: the value outlives the call, which is told its size.
    let _ = unsafe { DwmSetWindowAttribute(hwnd, what, std::ptr::from_ref(value).cast(), std::mem::size_of::<T>() as u32) };
}

unsafe extern "system" fn menu_window(hwnd: HWND, found: LPARAM) -> BOOL {
    let mut name = [0u16; 16];
    // SAFETY: the buffer is ours; `found` is the `HWND` of the caller, which waits for this.
    unsafe {
        let n = GetClassNameW(hwnd, &mut name) as usize;
        if String::from_utf16_lossy(&name[..n]) != CLASS {
            return true.into();
        }
        *(found.0 as *mut HWND) = hwnd;
    }
    false.into()
}

unsafe extern "system" fn frame_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, back: usize) -> LRESULT {
    // SAFETY: the chain this procedure is in, on the window's thread.
    let r = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
    match msg {
        // SAFETY: the window's own device context, released here.
        WM_NCPAINT => unsafe {
            let hdc = GetWindowDC(Some(hwnd));
            paint(hwnd, hdc, COLORREF(back as u32));
            ReleaseDC(Some(hwnd), hdc);
        },
        // While it fades in.
        WM_PRINT => paint(hwnd, HDC(wp.0 as *mut _), COLORREF(back as u32)),
        // SAFETY: taken off the window as it goes, as a subclass is to be.
        WM_NCDESTROY => unsafe {
            let _ = RemoveWindowSubclass(hwnd, Some(frame_proc), SUBCLASS);
        },
        _ => {}
    }
    r
}

/// All around the items, on a device context of the whole window.
fn paint(hwnd: HWND, hdc: HDC, back: COLORREF) {
    if hdc.is_invalid() {
        return;
    }
    let (mut all, mut items) = (RECT::default(), RECT::default());
    let mut corner = windows::Win32::Foundation::POINT::default();
    // SAFETY: plain queries of the window, then drawing with a brush made and deleted here; the clip is put back.
    unsafe {
        if GetWindowRect(hwnd, &mut all).is_err() || GetClientRect(hwnd, &mut items).is_err() || !ClientToScreen(hwnd, &mut corner).as_bool() {
            return;
        }
        let (x, y) = (corner.x - all.left, corner.y - all.top);
        let saved = SaveDC(hdc);
        ExcludeClipRect(hdc, x, y, x + items.right, y + items.bottom);
        let brush = CreateSolidBrush(back);
        FillRect(hdc, &RECT { left: 0, top: 0, right: all.right - all.left, bottom: all.bottom - all.top }, brush);
        let _ = DeleteObject(brush.into());
        let _ = RestoreDC(hdc, saved);
    }
}

/// `of` over `under`, `part` of 255 of it.
pub fn mix(of: Rgb, under: Rgb, part: u8) -> Rgb {
    let one = |a: u8, b: u8| ((u32::from(a) * u32::from(part) + u32::from(b) * (255 - u32::from(part)) + 127) / 255) as u8;
    Rgb(one(of.0, under.0), one(of.1, under.1), one(of.2, under.2))
}

/// A rectangle with corners of radius `radius`, smooth against `under`, which is there already.
pub fn fill_round(hdc: HDC, r: &RECT, radius: i32, colour: Rgb, under: Rgb) {
    let radius = radius.min((r.right - r.left) / 2).min((r.bottom - r.top) / 2).max(0);
    // SAFETY: a brush made and deleted here, on the caller's device context.
    unsafe {
        let brush = CreateSolidBrush(colour.colorref());
        FillRect(hdc, r, brush);
        let _ = DeleteObject(brush.into());
        for y in 0..radius {
            for x in 0..radius {
                let part = covered(x, y, radius);
                if part == 255 {
                    continue;
                }
                let c = mix(colour, under, part).colorref();
                for (px, py) in [(r.left + x, r.top + y), (r.right - 1 - x, r.top + y), (r.left + x, r.bottom - 1 - y), (r.right - 1 - x, r.bottom - 1 - y)] {
                    let _ = SetPixelV(hdc, px, py, c);
                }
            }
        }
    }
}

/// How much, of 255, of the pixel `x`, `y` from the corner lies inside the round of `radius`.
fn covered(x: i32, y: i32, radius: i32) -> u8 {
    const PARTS: i32 = 4;
    // In eighths of a pixel, at the middle of each part.
    let at = |p: i32, part: i32| (radius - p) * 2 * PARTS - (2 * part + 1);
    let whole = (radius * 2 * PARTS).pow(2);
    let inside = (0..PARTS * PARTS).filter(|n| at(x, n % PARTS).pow(2) + at(y, n / PARTS).pow(2) <= whole).count() as i32;
    (inside * 255 / (PARTS * PARTS)) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_corner_is_round_and_smooth() {
        assert_eq!(covered(0, 0, 8), 0, "its tip is cut off");
        assert_eq!(covered(7, 7, 8), 255);
        assert_eq!(covered(0, 7, 8), 255, "the edge goes on straight from here");
        assert!((1..255).contains(&covered(2, 2, 8)), "{}", covered(2, 2, 8));
        assert!((0..8).all(|x| (0..8).all(|y| covered(x, y, 8) == covered(y, x, 8))));
    }

    #[test]
    fn a_mix_goes_from_one_colour_to_the_other() {
        let (ink, paper) = (Rgb(0, 10, 255), Rgb(255, 250, 1));
        assert_eq!((mix(ink, paper, 0), mix(ink, paper, 255)), (paper, ink));
        assert_eq!(mix(Rgb(0, 0, 0), Rgb(255, 255, 255), 51), Rgb(204, 204, 204));
    }
}
