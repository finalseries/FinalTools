//! The border around a window that is kept on top (03's REQ-364): a strip for each side, in a window of its own that takes
//! no click and no focus and is left out of every capture. Four strips, because one window the size of a screen costs the
//! memory of a screen. They stand right over the window in the order of the windows, so that whatever covers the window
//! covers its border too.

use std::cell::Cell;
use std::sync::OnceLock;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    BLENDFUNCTION, DIB_RGB_COLORS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::theme::{windows_build, Rgb};
use crate::util::log;

/// The class of the strips.
pub const CLASS: PCWSTR = w!("FinalTools.PinnedBorder");

/// How thick it is, and how much of that is outside the window: the rest covers the line Windows draws around a window.
const THICK_DIP: u32 = 2;
const OUTSIDE_DIP: u32 = 1;
/// How round Windows 11 makes the corners of a window.
const CORNER_DIP: u32 = 8;

fn px(dpi: u32, dip: u32) -> i32 {
    ft_launcher_core::placement::Dpi(dpi).px(dip)
}

/// A frame: its outside, how thick it is and how round its corners are on the outside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ring {
    outer: RECT,
    thick: i32,
    radius: i32,
}

impl Ring {
    /// Around a window that shows as `frame` where windows have `work` to themselves. `round`: its corners are. `None`
    /// where there is no room for one.
    pub fn around(frame: RECT, work: RECT, dpi: u32, round: bool) -> Option<Ring> {
        let (thick, out) = (px(dpi, THICK_DIP), px(dpi, OUTSIDE_DIP));
        // A side at the edge of the screen goes inside the window: outside, it would be out of sight, or on the next screen.
        let near = |gap: i32| gap > -thick && gap < out;
        let sides = [frame.left - work.left, frame.top - work.top, work.right - frame.right, work.bottom - frame.bottom].map(near);
        let side = |at: usize, inside: i32, outside: i32| if sides[at] { inside } else { outside };
        let outer = RECT {
            left: side(0, work.left, frame.left - out),
            top: side(1, work.top, frame.top - out),
            right: side(2, work.right, frame.right + out),
            bottom: side(3, work.bottom, frame.bottom + out),
        };
        if outer.right - outer.left <= 2 * thick || outer.bottom - outer.top <= 2 * thick {
            return None;
        }
        // Windows gives a window that stands at an edge square corners.
        let corner = if round && !sides.contains(&true) { px(dpi, CORNER_DIP) + out } else { 0 };
        // Two corners have a low or narrow window between them.
        let radius = corner.min((outer.right - outer.left) / 2).min((outer.bottom - outer.top) / 2);
        Some(Ring { outer, thick, radius })
    }

    /// The strips it is drawn in: the top and the bottom with the corners, then what is left of the two sides.
    fn strips(&self) -> [RECT; 4] {
        let o = self.outer;
        let end = self.radius.max(self.thick).min((o.bottom - o.top) / 2);
        let (top, bottom) = (o.top + end, o.bottom - end);
        [
            RECT { bottom: top, ..o },
            RECT { top: bottom, ..o },
            RECT { top, bottom, right: o.left + self.thick, ..o },
            RECT { top, bottom, left: o.right - self.thick, ..o },
        ]
    }

    /// How much of the pixel at (`x`, `y`) it covers, of 255.
    fn covers(&self, x: i32, y: i32) -> u8 {
        let within = |by: i32, radius: i32| {
            let (o, radius) = (self.outer, radius.max(0) as f32);
            let side = |at: i32, from: i32, to: i32| {
                let (half, middle) = ((to - from) as f32 / 2.0 - by as f32, (from + to) as f32 / 2.0);
                (at as f32 + 0.5 - middle).abs() - half + radius
            };
            let (dx, dy) = (side(x, o.left, o.right), side(y, o.top, o.bottom));
            let away = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
            (0.5 - away).clamp(0.0, 1.0)
        };
        let part = within(0, self.radius) - within(self.thick, self.radius - self.thick);
        (part.clamp(0.0, 1.0) * 255.0).round() as u8
    }
}

/// The first Windows that leaves a window out of a picture (Windows 10 2004). An earlier one takes the same call, and puts a
/// black patch in its place.
const LEAVES_OUT: u32 = 19_041;

fn leaves_out(build: Option<u32>) -> bool {
    build.is_some_and(|b| b >= LEAVES_OUT)
}

/// Whether this Windows can keep a border out of everybody's pictures (REQ-364); where it cannot there is none.
pub fn possible() -> bool {
    static POSSIBLE: OnceLock<bool> = OnceLock::new();
    *POSSIBLE.get_or_init(|| {
        let is = leaves_out(windows_build());
        if !is {
            log("on top: no borders, this Windows would have them in pictures");
        }
        is
    })
}

/// What a strip has on it: it is drawn again only when this changes, not when it moves.
type Drawn = (i32, i32, i32, i32, Rgb);

struct Strip {
    hwnd: HWND,
    /// Where it shows; `None` while it does not.
    at: Option<RECT>,
    drawn: Option<Drawn>,
}

impl Strip {
    fn hide(&mut self) {
        if self.at.take().is_some() {
            // SAFETY: our own window, on its thread.
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    /// Shows it with what `ring` has at `at`, right under `over`, or in the order it has. What did not work is tried again the
    /// next time; until then it does not show what it had before.
    fn show(&mut self, ring: &Ring, at: RECT, colour: Rgb, over: Option<HWND>) {
        let size = (at.right - at.left, at.bottom - at.top);
        // The corners take all of a low window.
        if size.0 <= 0 || size.1 <= 0 {
            return self.hide();
        }
        let drawn = (size.0, size.1, ring.radius, ring.thick, colour);
        let draws = self.drawn != Some(drawn);
        if draws {
            self.drawn = upload(self.hwnd, ring, at, colour).then_some(drawn);
            if self.drawn.is_none() {
                return self.hide();
            }
        }
        if self.at == Some(at) && !draws && over.is_none() {
            return;
        }
        let order = if over.is_some() { SET_WINDOW_POS_FLAGS(0) } else { SWP_NOZORDER };
        // SAFETY: as above. The window over ours may be gone by now.
        let placed = unsafe { SetWindowPos(self.hwnd, over, at.left, at.top, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW | order) };
        match placed {
            Ok(()) => self.at = Some(at),
            Err(_) => {
                // It may show at the place it had.
                self.at.get_or_insert(at);
                self.hide();
            }
        }
    }
}

/// The border of one window. Dropping it takes it off the screen.
pub struct Border {
    strips: [Strip; 4],
}

impl Border {
    /// `None` when a window could not be made, or could not be left out of captures: it would be in the person's pictures.
    pub fn new() -> Option<Border> {
        let mut made: Vec<Strip> = Vec::with_capacity(4);
        for _ in 0..4 {
            match strip_window() {
                Some(hwnd) => made.push(Strip { hwnd, at: None, drawn: None }),
                None => {
                    for s in made {
                        close(s.hwnd);
                    }
                    return None;
                }
            }
        }
        made.try_into().ok().map(|strips| Border { strips })
    }

    fn has(&self, hwnd: HWND) -> bool {
        self.strips.iter().any(|s| s.hwnd == hwnd)
    }

    pub fn hide(&mut self) {
        self.strips.iter_mut().for_each(Strip::hide);
    }

    /// Shows it as `ring`, right over `window`. What is as it should be is left alone.
    pub fn show(&mut self, ring: &Ring, colour: Rgb, window: HWND) {
        let over = self.over(window);
        for (s, at) in self.strips.iter_mut().zip(ring.strips()) {
            s.show(ring, at, colour, over);
        }
    }

    /// The window the strips go under so that they stand right over `window`; `None` when they stand there already.
    fn over(&self, window: HWND) -> Option<HWND> {
        // SAFETY: plain queries; a window that is gone meanwhile ends the walk.
        let above = |w: &HWND| unsafe { GetWindow(*w, GW_HWNDPREV) }.ok().filter(|w| !w.is_invalid());
        let mut own = 0;
        for w in std::iter::successors(above(&window), above).take(10_000) {
            if !self.has(w) {
                return (own < self.strips.len()).then_some(w);
            }
            own += 1;
        }
        (own < self.strips.len()).then_some(HWND_TOPMOST)
    }

    /// Where its strips are, while it shows.
    #[cfg(any(test, feature = "desktop-tests"))]
    pub fn strips(&self) -> Vec<(HWND, RECT)> {
        self.strips.iter().filter_map(|s| Some((s.hwnd, s.at?))).collect()
    }
}

impl Drop for Border {
    fn drop(&mut self) {
        for s in &self.strips {
            close(s.hwnd);
        }
    }
}

fn close(hwnd: HWND) {
    // SAFETY: our own window, on its thread.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

fn strip_window() -> Option<HWND> {
    thread_local! {
        static REGISTERED: Cell<bool> = const { Cell::new(false) };
    }
    // A layered window that is transparent lets every click through to what is under it.
    let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
    // SAFETY: a class of this module, and a window of it on this thread, which stays hidden.
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        if !REGISTERED.with(Cell::get) {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(strip_proc),
                hInstance: module.into(),
                lpszClassName: CLASS,
                ..Default::default()
            };
            REGISTERED.with(|r| r.set(RegisterClassExW(&class) != 0));
        }
        let hwnd = CreateWindowExW(ex, CLASS, None, WS_POPUP, 0, 0, 0, 0, None, None, Some(module.into()), None).ok()?;
        if SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE).is_err() {
            close(hwnd);
            return None;
        }
        Some(hwnd)
    }
}

unsafe extern "system" fn strip_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // It is placed for the display its window is on, and is not to be scaled as well.
        WM_DPICHANGED => LRESULT(0),
        // SAFETY: default handling of a message for our window.
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Draws what `ring` has at `at` onto the strip. Whether it could.
fn upload(hwnd: HWND, ring: &Ring, at: RECT, colour: Rgb) -> bool {
    let (wide, high) = (at.right - at.left, at.bottom - at.top);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: wide,
            biHeight: -high,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: the bitmap is `wide` by `high` pixels of four bytes, alive until it is deleted below; everything made here is
    // put back and freed here.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut bits = std::ptr::null_mut();
        let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            return false;
        };
        let pixels = std::slice::from_raw_parts_mut(bits.cast::<u32>(), wide as usize * high as usize);
        for (pixel, n) in pixels.iter_mut().zip(0..) {
            let alpha = u32::from(ring.covers(at.left + n % wide, at.top + n / wide));
            let part = |c: u8| (u32::from(c) * alpha + 127) / 255;
            *pixel = alpha << 24 | part(colour.0) << 16 | part(colour.1) << 8 | part(colour.2);
        }
        let old = SelectObject(dc, bitmap.into());
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        let (to, size, from) = (POINT { x: at.left, y: at.top }, SIZE { cx: wide, cy: high }, POINT::default());
        let drew = UpdateLayeredWindow(hwnd, None, Some(&to), Some(&size), Some(dc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA).is_ok();
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        drew
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: RECT = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    /// The strips are the whole of the ring, and no pixel is in two of them.
    fn whole(ring: &Ring) -> usize {
        let (o, strips) = (ring.outer, ring.strips());
        let mut covered = 0;
        for y in o.top - 1..=o.bottom {
            for x in o.left - 1..=o.right {
                let inside = strips.iter().filter(|s| x >= s.left && x < s.right && y >= s.top && y < s.bottom).count();
                assert!(inside <= 1, "({x}, {y}) is in {inside} strips");
                if ring.covers(x, y) > 0 {
                    assert_eq!(inside, 1, "({x}, {y}) is in no strip");
                    covered += 1;
                }
            }
        }
        covered
    }

    #[test]
    fn k_57_the_ring_goes_around_the_window_at_every_scale() {
        for (dpi, thick, out) in [(96, 2, 1), (144, 3, 2), (192, 4, 2)] {
            let frame = rect(300, 200, 460, 290);
            let ring = Ring::around(frame, WORK, dpi, true).unwrap();
            assert_eq!(ring.outer, rect(300 - out, 200 - out, 460 + out, 290 + out));
            assert_eq!(ring.thick, thick);
            assert!(whole(&ring) > 0);
            assert_eq!(ring.covers(ring.outer.left, 245), 255, "a side");
            assert_eq!(ring.covers(ring.outer.left + thick, 245), 0, "the window itself");
            assert_eq!(ring.covers(ring.outer.left, ring.outer.top), 0, "the corner is round");
            let square = Ring::around(frame, WORK, dpi, false).unwrap();
            assert_eq!(square.covers(square.outer.left, square.outer.top), 255);
            // Nothing of it is missing at a corner.
            let (w, h) = (160 + 2 * out, 90 + 2 * out);
            assert_eq!(whole(&square) as i32, w * h - (w - 2 * thick) * (h - 2 * thick));
        }
    }

    /// Maximised, or at one half of the screen: the border stays on this screen.
    #[test]
    fn k_57_a_side_at_the_edge_of_the_screen_is_inside_the_window() {
        let full = Ring::around(WORK, WORK, 96, true).unwrap();
        assert_eq!((full.outer, full.radius), (WORK, 0));
        let half = Ring::around(rect(0, 0, 960, 1040), WORK, 96, true).unwrap();
        assert_eq!((half.outer, half.radius), (rect(0, 0, 961, 1040), 0));
        // Half out of the screen, it is out of sight there, as the window is.
        let off = Ring::around(rect(-300, 100, 300, 400), WORK, 96, true).unwrap();
        assert_eq!(off.outer, rect(-301, 99, 301, 401));
        assert!(off.radius > 0);
    }

    #[test]
    fn req_364_there_is_no_border_where_it_would_be_in_pictures() {
        assert_eq!([None, Some(18_363), Some(19_041), Some(26_300)].map(leaves_out), [false, false, true, true]);
        assert_eq!(possible(), leaves_out(windows_build()));
    }

    #[test]
    fn a_window_with_no_room_for_a_border_has_none() {
        assert_eq!(Ring::around(rect(10, 10, 12, 500), WORK, 96, true), None);
        let low = Ring::around(rect(10, 10, 200, 18), WORK, 96, true).unwrap();
        assert!(low.strips()[2].bottom <= low.strips()[2].top, "its corners are all of it");
        for dpi in [96, 120, 144, 192] {
            for side in 5..60 {
                for frame in [rect(10, 10, 200, 10 + side), rect(10, 10, 10 + side, 200), rect(10, 10, 10 + side, 11 + side)] {
                    if let Some(ring) = Ring::around(frame, WORK, dpi, true) {
                        whole(&ring);
                    }
                }
            }
        }
    }

    const BLUE: Rgb = Rgb(0, 0x78, 0xD4);

    fn is_visible(strip: &Strip) -> bool {
        // SAFETY: a plain query of our own window.
        unsafe { IsWindowVisible(strip.hwnd) }.as_bool()
    }

    /// Four windows far off every screen.
    fn shown(ring: &Ring) -> Border {
        let mut border = Border::new().unwrap();
        border.strips.iter_mut().zip(ring.strips()).for_each(|(s, at)| s.show(ring, at, BLUE, None));
        assert!(border.strips.iter().all(is_visible));
        border
    }

    #[test]
    fn k_57_a_strip_that_cannot_be_drawn_does_not_show_what_it_had() {
        let ring = Ring::around(rect(-12_000, 100, -11_800, 300), WORK, 96, true).unwrap();
        let mut border = shown(&ring);
        // No picture has room for it.
        let [top, ..] = &mut border.strips;
        top.show(&ring, rect(-12_000, 100, 1_000_000_000, 200), BLUE, None);
        assert!(!is_visible(top) && top.at.is_none() && top.drawn.is_none());
        top.show(&ring, ring.strips()[0], BLUE, None);
        assert!(is_visible(top) && top.at == Some(ring.strips()[0]));
    }

    /// The window over it closed between the look and the move.
    #[test]
    fn k_57_a_strip_that_could_not_be_placed_is_placed_the_next_time() {
        let ring = Ring::around(rect(-12_000, 100, -11_800, 300), WORK, 96, true).unwrap();
        let moved = Ring::around(rect(-11_000, 200, -10_800, 400), WORK, 96, true).unwrap();
        let mut border = shown(&ring);
        let gone = HWND(0x7FFF_FFF0 as *mut _);
        for (s, at) in border.strips.iter_mut().zip(moved.strips()) {
            s.show(&moved, at, BLUE, Some(gone));
            assert!(!is_visible(s) && s.at.is_none());
            s.show(&moved, at, BLUE, None);
            let mut now = RECT::default();
            // SAFETY: a plain query of our own window.
            unsafe { GetWindowRect(s.hwnd, &mut now) }.unwrap();
            assert!(is_visible(s) && now == at);
        }
    }
}
