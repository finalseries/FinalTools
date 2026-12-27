//! "正在识别…" beside a pin, with a way to cancel (SC-REQ-808, 809). It never
//! takes the focus. The pin owns it, so it stays above the pin and only there.
use crate::result_window::message_font;
use ft_common::lang::Text;
use ft_common::wtr;
use ft_shot_core::{notice::Notice, region::DesktopRect};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Mutex,
};
use windows::{
    core::{w, Owned, PCWSTR},
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

const CLASS: PCWSTR = w!("FinalTools.Screenshot.OcrHint");
const TEXT: Text = Text::new("正在识别…", "Recognizing…");
const CANCEL: Text = Text::new("取消", "Cancel");

/// Where a pin is, for a window beside it.
pub struct Place {
    pub window: HWND,
    pub content: DesktopRect,
    pub visible: bool,
    /// The work area and scale of the screen that shows most of it.
    pub area: DesktopRect,
    pub dpi: u32,
}

pub struct Hint {
    window: HWND,
    state: Rc<State>,
}

#[derive(Default)]
struct State {
    /// The pin takes the window with it when it closes.
    gone: Cell<bool>,
    cancelled: Cell<bool>,
    pressed: Cell<bool>,
    look: RefCell<Option<Look>>,
    at: Cell<Option<DesktopRect>>,
}

/// Everything that depends on the scale of the screen.
struct Look {
    dpi: u32,
    font: Owned<HFONT>,
    size: SIZE,
    text: RECT,
    button: RECT,
}

/// Below the picture, or above it, or at the edge of the screen.
fn beside(content: DesktopRect, area: DesktopRect, size: SIZE, gap: i32) -> DesktopRect {
    let clamp = |at: i32, start: i32, end: i32, len: i32| at.min(end - len).max(start);
    let left = content.left.midpoint(content.right) - size.cx / 2;
    let left = clamp(left, area.left, area.right, size.cx);
    let below = content.bottom.saturating_add(gap);
    let above = content.top.saturating_sub(gap + size.cy);
    let fits = |top: i32| top >= area.top && top <= area.bottom - size.cy;
    let top = [below, above]
        .into_iter()
        .find(|&top| fits(top))
        .unwrap_or_else(|| clamp(below, area.top, area.bottom, size.cy));
    DesktopRect {
        left,
        top,
        right: left + size.cx,
        bottom: top + size.cy,
    }
}

fn scaled(n: i32, dpi: u32) -> i32 {
    (n * dpi as i32 + 48) / 96
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

impl Look {
    fn new(window: HWND, dpi: u32) -> Result<Self, Notice> {
        let font = message_font(dpi)?;
        let (mut text, mut cancel) = (SIZE::default(), SIZE::default());
        let measured = unsafe {
            let dc = GetDC(Some(window));
            if dc.is_invalid() {
                return Err(Notice::OutOfMemory);
            }
            let old = SelectObject(dc, (*font).into());
            let measured = GetTextExtentPoint32W(dc, &wide(TEXT.s()), &mut text).as_bool()
                && GetTextExtentPoint32W(dc, &wide(CANCEL.s()), &mut cancel).as_bool();
            SelectObject(dc, old);
            ReleaseDC(Some(window), dc);
            measured
        };
        if !measured {
            return Err(Notice::OutOfMemory);
        }
        let px = |n| scaled(n, dpi);
        let inner = text.cy.max(cancel.cy) + px(8);
        let height = inner + px(12);
        let left = px(12) + text.cx + px(12);
        let button = RECT {
            left,
            top: px(6),
            right: left + cancel.cx + px(20),
            bottom: px(6) + inner,
        };
        Ok(Self {
            dpi,
            font,
            size: SIZE {
                cx: button.right + px(6),
                cy: height,
            },
            text: RECT {
                left: px(12),
                top: 0,
                right: px(12) + text.cx,
                bottom: height,
            },
            button,
        })
    }
}

impl Hint {
    /// Hidden until `follow`.
    // https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features#owned-windows
    pub fn new(pin: HWND) -> Result<Self, Notice> {
        static REGISTERED: Mutex<bool> = Mutex::new(false);
        let oom = |_| Notice::OutOfMemory;
        let mut registered = REGISTERED.lock().unwrap_or_else(|e| e.into_inner());
        if !*registered {
            crate::register(CLASS, Some(proc)).map_err(oom)?;
            *registered = true;
        }
        drop(registered);
        unsafe {
            let instance = GetModuleHandleW(None).map_err(oom)?.into();
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                CLASS,
                wtr!("正在识别…", "Recognizing…"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                Some(pin),
                None,
                Some(instance),
                None,
            )
            .map_err(oom)?;
            let hint = Self {
                window,
                state: Rc::default(),
            };
            // SAFETY: UI thread only. The state outlives the window: either
            // WM_NCDESTROY removes the pointer, or Drop destroys the window.
            let data = Rc::as_ptr(&hint.state) as isize;
            SetWindowLongPtrW(window, GWLP_USERDATA, data);
            if GetWindowLongPtrW(window, GWLP_USERDATA) != data {
                return Err(Notice::OutOfMemory);
            }
            Ok(hint)
        }
    }

    /// Call whenever the pin may have moved, changed its size or been hidden.
    pub fn follow(&self, pin: &Place) -> Result<(), Notice> {
        if self.state.gone.get() {
            return Ok(());
        }
        if !pin.visible {
            if self.state.at.take().is_some() {
                let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
            }
            return Ok(());
        }
        let known = self.state.look.borrow().as_ref().map(|l| (l.dpi, l.size));
        let size = match known {
            Some((dpi, size)) if dpi == pin.dpi => size,
            _ => {
                let look = Look::new(self.window, pin.dpi)?;
                let size = look.size;
                let old = self.state.look.replace(Some(look));
                drop(old);
                let _ = unsafe { InvalidateRect(Some(self.window), None, false) };
                size
            }
        };
        let to = beside(pin.content, pin.area, size, scaled(8, pin.dpi));
        if self.state.at.get() == Some(to) {
            return Ok(());
        }
        // The order stays as it is: a capture may have been opened on top.
        let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_SHOWWINDOW;
        unsafe { SetWindowPos(self.window, None, to.left, to.top, size.cx, size.cy, flags) }
            .map_err(|_| Notice::OutOfMemory)?;
        self.state.at.set(Some(to));
        Ok(())
    }

    /// The user does not want the result any more.
    pub fn cancelled(&self) -> bool {
        self.state.cancelled.get()
    }

    #[cfg(test)]
    pub fn hwnd(&self) -> HWND {
        self.window
    }
}

impl Drop for Hint {
    fn drop(&mut self) {
        if !self.state.gone.get() {
            let _ = unsafe { DestroyWindow(self.window) };
        }
    }
}

fn paint(h: HWND, state: &State) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        if let Some(look) = &*state.look.borrow() {
            let fill = |r: &RECT, color| {
                let brush = CreateSolidBrush(COLORREF(color));
                FillRect(dc, r, brush);
                let _ = DeleteObject(brush.into());
            };
            let all = RECT {
                right: look.size.cx,
                bottom: look.size.cy,
                ..Default::default()
            };
            fill(&all, 0x202020);
            let pressed = state.pressed.get();
            fill(&look.button, if pressed { 0x707070 } else { 0x505050 });
            let old = SelectObject(dc, (*look.font).into());
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, COLORREF(0xffffff));
            let flags = DT_SINGLELINE | DT_CENTER | DT_VCENTER | DT_NOPREFIX;
            for (text, mut r) in [(TEXT, look.text), (CANCEL, look.button)] {
                DrawTextW(dc, &mut wide(text.s()), &mut r, flags);
            }
            SelectObject(dc, old);
        }
        let _ = EndPaint(h, &ps);
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // https://learn.microsoft.com/en-us/windows/win32/inputdev/wm-mouseactivate
    if m == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    let Some(state) = (GetWindowLongPtrW(h, GWLP_USERDATA) as *const State).as_ref() else {
        return crate::session_message(h, m, w, l);
    };
    let on_button = || {
        let at = POINT {
            x: l.0 as i16 as i32,
            y: (l.0 >> 16) as i16 as i32,
        };
        let look = state.look.borrow();
        look.as_ref()
            .is_some_and(|look| PtInRect(&look.button, at).as_bool())
    };
    let press = |pressed| {
        state.pressed.set(pressed);
        let _ = InvalidateRect(Some(h), None, false);
    };
    match m {
        WM_LBUTTONDOWN if on_button() => {
            SetCapture(h);
            press(true);
        }
        WM_LBUTTONUP => {
            if state.pressed.get() {
                state.cancelled.set(state.cancelled.get() || on_button());
                let _ = ReleaseCapture();
            }
        }
        WM_CAPTURECHANGED => press(false),
        WM_CLOSE => state.cancelled.set(true),
        // The position and the scale both come from the pin.
        WM_DPICHANGED | WM_LBUTTONDOWN => {}
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => paint(h, state),
        WM_NCDESTROY => {
            state.gone.set(true);
            SetWindowLongPtrW(h, GWLP_USERDATA, 0);
            return DefWindowProcW(h, m, w, l);
        }
        _ => return crate::session_message(h, m, w, l),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_sits_below_the_picture_or_above_or_at_the_edge() {
        let area = DesktopRect {
            left: -1000,
            top: 0,
            right: 1000,
            bottom: 800,
        };
        let size = SIZE { cx: 200, cy: 40 };
        let at = |left, top, right, bottom| {
            let content = DesktopRect {
                left,
                top,
                right,
                bottom,
            };
            let r = beside(content, area, size, 8);
            assert_eq!((r.width(), r.height()), (200, 40));
            assert!(r.left >= area.left && r.right <= area.right);
            assert!(r.top >= area.top && r.bottom <= area.bottom);
            (r.left, r.top)
        };
        assert_eq!(at(0, 100, 400, 300), (100, 308));
        // The last position that still fits below, and the first that does not.
        assert_eq!(at(0, 100, 400, 752), (100, 760));
        assert_eq!(at(0, 100, 400, 753), (100, 52));
        // No room on either side.
        assert_eq!(at(0, 0, 400, 800), (100, 760));
        // Mostly outside to the left, the right, the top and the bottom.
        assert_eq!(at(-1500, 100, -990, 300), (-1000, 308));
        assert_eq!(at(990, 100, 1500, 300), (800, 308));
        assert_eq!(at(0, -500, 400, 1), (100, 9));
        assert_eq!(at(0, 799, 400, 1500), (100, 751));
        assert_eq!(at(0, -900, 400, -100), (100, 0));
    }
}
