//! The question before every pin is closed, in the look of the window that lists
//! them and with the pictures that would go. It is modeless: the window
//! procedure records a choice only. The board consumes it after dispatch, before
//! the next queued message.
//!
//! The texts and the buttons are controls that this file draws, so the keyboard
//! and a screen reader find what Windows has always given them.
use super::{
    manager::{shrink, Brush, DANGER, GROUND},
    monitor_work_at_cursor, Class, Notice, Window,
};
use crate::{labels::keep, platform::draw_pixels};
use ft_common::{tr, trf, wtr};
use ft_screenshot::{
    annotate::GlyphMask,
    glass::{Canvas, ACCENT, WHITE},
    pin::PinImage,
};
use ft_shot_core::watch::Choice;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};
use windows::{
    core::{w, BOOL, HSTRING, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{Dwm::*, Gdi::*},
        System::{LibraryLoader::GetModuleHandleW, SystemServices::SS_OWNERDRAW},
        UI::{
            Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED, WM_MOUSELEAVE},
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{
                GetFocus, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
            },
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
};

const CLASS: PCWSTR = w!("FinalTools.Screenshot.PinConfirm");
const CANCEL: usize = 2; // IDCANCEL, also sent for Escape
pub(super) const CLOSE_ALL: usize = 101;
pub(super) const TITLE: usize = 100;
const DETAIL: usize = 102;

/// In logical units: the window, and what is in it from the top.
const SIZE: (i32, i32) = (344, 212);
const SIDE: i32 = 20;
const TILE: (i32, i32) = (68, 50);
const TILE_GAP: i32 = 8;
/// Pictures side by side. Of more pins the last place says how many.
const TILES: usize = 4;
const TITLE_AT: (i32, i32) = (84, 26);
const DETAIL_AT: (i32, i32) = (112, 20);
const BUTTON_AT: (i32, i32) = (154, 38);
const BUTTON_GAP: i32 = 10;

struct State {
    choice: Cell<Option<Choice>>,
    /// The button under the pointer.
    hot: Cell<HWND>,
    dpi: i32,
    /// Premultiplied pixels and their width.
    pictures: Vec<(Vec<u8>, usize)>,
    /// Pins that have no picture here.
    more: usize,
    texts: RefCell<HashMap<(String, u32), GlyphMask>>,
}

pub(super) struct Confirm {
    // Before the state it points to.
    window: Window,
    state: Rc<State>,
    trigger: u64,
}

pub(super) fn restore(trigger: u64) {
    let target = HWND(trigger as *mut _);
    unsafe {
        if trigger != 0 && GetForegroundWindow() != target && IsWindow(Some(target)).as_bool() {
            let _ = SetForegroundWindow(target);
        }
    }
}

fn rect((x, y): (i32, i32), (width, height): (i32, i32)) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
    }
}

fn title(count: u32) -> String {
    match count {
        1 => tr!("关闭这张贴图？", "Close this pin?").to_owned(),
        _ => trf!("关闭全部 {count} 张贴图？", "Close all {count} pins?"),
    }
}

fn detail() -> String {
    tr!(
        "关闭后不能恢复，没有保存的修改会丢失",
        "This can’t be undone. Unsaved changes are lost."
    )
    .to_owned()
}

fn yes(count: u32) -> String {
    match count {
        1 => tr!("关闭", "Close"),
        _ => tr!("全部关闭", "Close All"),
    }
    .to_owned()
}

impl Confirm {
    /// `images` are those of the pins, the first shown first. In the middle of
    /// the window `over`, or of the screen the pointer is on.
    pub fn open<'a>(
        count: u32,
        images: impl Iterator<Item = &'a PinImage>,
        over: Option<HWND>,
        trigger: u64,
    ) -> Result<Self, Notice> {
        static REGISTERED: Class = Class::new();
        REGISTERED.register(CLASS, Some(proc))?;
        let work = monitor_work_at_cursor()?;
        let mut middle = (
            work.left.midpoint(work.right),
            work.top.midpoint(work.bottom),
        );
        let oom = |_| Notice::OutOfMemory;
        unsafe {
            let mut at = RECT::default();
            if over.is_some_and(|h| !IsIconic(h).as_bool() && GetWindowRect(h, &mut at).is_ok()) {
                middle = (at.left.midpoint(at.right), at.top.midpoint(at.bottom));
            }
            let instance = GetModuleHandleW(None).map_err(oom)?.into();
            let h = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                CLASS,
                wtr!("关闭所有贴图", "Close All Pins"),
                WS_POPUP | WS_SYSMENU | WS_CLIPCHILDREN,
                middle.0,
                middle.1,
                1,
                1,
                None,
                None,
                Some(instance),
                None,
            )
            .map_err(oom)?;
            let window = Window(h);
            keep(h, || tr!("关闭所有贴图", "Close All Pins").to_owned());
            // Not before Windows 11, where it is a plain rectangle.
            // https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute
            let (dark, round) = (BOOL::from(true), DWMWCP_ROUND);
            let _ = DwmSetWindowAttribute(
                h,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                std::ptr::from_ref(&dark).cast(),
                size_of_val(&dark) as u32,
            );
            let _ = DwmSetWindowAttribute(
                h,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                std::ptr::from_ref(&round).cast(),
                size_of_val(&round) as u32,
            );
            let dpi = GetDpiForWindow(h) as i32;
            if dpi == 0 {
                return Err(Notice::OutOfMemory);
            }
            let px = |n: i32| (n * dpi + 48) / 96;

            let shown = if count as usize > TILES {
                TILES - 1
            } else {
                TILES
            };
            let inner = (px(TILE.0 - 8), px(TILE.1 - 8));
            let pictures: Vec<_> = images
                .take(shown)
                .map(|i| shrink(i, inner.0, inner.1))
                .collect::<Result<_, _>>()?;
            let state = Rc::new(State {
                choice: Cell::new(None),
                hot: Cell::default(),
                dpi,
                more: (count as usize).saturating_sub(pictures.len()),
                pictures,
                texts: RefCell::default(),
            });
            // From here on the window goes first, also when something below fails.
            let dialog = Self {
                window,
                state,
                trigger,
            };
            // SAFETY: UI thread only. The allocation outlives the window.
            let data = Rc::as_ptr(&dialog.state) as isize;
            SetWindowLongPtrW(h, GWLP_USERDATA, data);
            if GetWindowLongPtrW(h, GWLP_USERDATA) != data {
                return Err(Notice::OutOfMemory);
            }

            let (width, height) = (px(SIZE.0), px(SIZE.1));
            // Whole on its screen, also where the window it is over is not.
            let fit = |middle: i32, size: i32, start: i32, end: i32| {
                (middle - size / 2).min(end - size).max(start)
            };
            let mut screen = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut screen)
                .ok()
                .map_err(oom)?;
            let work = screen.rcWork;
            SetWindowPos(
                h,
                None,
                fit(middle.0, width, work.left, work.right),
                fit(middle.1, height, work.top, work.bottom),
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .map_err(oom)?;

            let child =
                |id: usize, class: PCWSTR, label: Box<dyn Fn() -> String>, style: u32, at: RECT| {
                    let control = CreateWindowExW(
                        WINDOW_EX_STYLE::default(),
                        class,
                        &HSTRING::from(label()),
                        WS_VISIBLE | WS_CHILD | WINDOW_STYLE(style),
                        px(at.left),
                        px(at.top),
                        px(at.right - at.left),
                        px(at.bottom - at.top),
                        Some(h),
                        Some(HMENU(id as *mut _)),
                        Some(instance),
                        None,
                    )
                    .map_err(oom)?;
                    keep(control, label);
                    Ok::<_, Notice>(control)
                };
            let whole = SIZE.0 - 2 * SIDE;
            let line = |(top, height): (i32, i32)| rect((SIDE, top), (whole, height));
            let text = SS_OWNERDRAW.0;
            child(
                TITLE,
                w!("STATIC"),
                Box::new(move || title(count)),
                text,
                line(TITLE_AT),
            )?;
            child(
                DETAIL,
                w!("STATIC"),
                Box::new(detail),
                text,
                line(DETAIL_AT),
            )?;
            let half = (whole - BUTTON_GAP) / 2;
            let button = |id, label, left| {
                let style = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
                let at = rect((left, BUTTON_AT.0), (half, BUTTON_AT.1));
                let control = child(id, w!("BUTTON"), label, style, at)?;
                // Without it the button only does not light up.
                let _ = SetWindowSubclass(control, Some(lit), 0, data as usize);
                Ok::<_, Notice>(control)
            };
            let cancel = button(CANCEL, Box::new(|| tr!("取消", "Cancel").to_owned()), SIDE)?;
            button(
                CLOSE_ALL,
                Box::new(move || yes(count)),
                SIDE + half + BUTTON_GAP,
            )?;

            let _ = ShowWindow(h, SW_SHOW);
            dialog.raise();
            let _ = SetFocus(Some(cancel));
            Ok(dialog)
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.window.0
    }

    pub fn raise(&self) {
        unsafe {
            let _ = SetForegroundWindow(self.hwnd());
        }
    }

    pub fn choice(&self) -> Option<Choice> {
        self.state.choice.get()
    }
}

impl Drop for Confirm {
    fn drop(&mut self) {
        if unsafe { GetForegroundWindow() } == self.hwnd() {
            restore(self.trigger);
        }
    }
}

impl State {
    fn px(&self, n: i32) -> i32 {
        (n * self.dpi + 48) / 96
    }

    /// Paints `width` by `height` pixels of the window's ground, and on them
    /// what `on` does.
    fn draw(
        &self,
        dc: HDC,
        (width, height): (i32, i32),
        on: impl FnOnce(&mut Brush) -> Result<(), Notice>,
    ) {
        let [r, g, b] = GROUND;
        let (w, h) = (width.max(0) as usize, height.max(0) as usize);
        let mut pixels = [b, g, r, 255].repeat(w * h);
        let Some(canvas) = Canvas::new(w, h, &mut pixels) else {
            return;
        };
        let mut brush = Brush {
            canvas,
            texts: &mut self.texts.borrow_mut(),
            scale: self.dpi as f32 / 96.,
        };
        // What could not be drawn is missing; the question is there all the same.
        let _ = on(&mut brush);
        draw_pixels(dc, width, height, &pixels);
    }

    /// Everything that is no control: the pictures in the middle of a row.
    fn paint(&self, frame: HWND) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(frame, &mut ps);
            if dc.is_invalid() {
                return;
            }
            let mut all = RECT::default();
            let _ = GetClientRect(frame, &mut all);
            self.draw(dc, (all.right, all.bottom), |brush| {
                let tiles = (self.pictures.len() + usize::from(self.more > 0)) as i32;
                let (wide, high, gap) = (self.px(TILE.0), self.px(TILE.1), self.px(TILE_GAP));
                let left = (all.right - tiles * wide - (tiles - 1) * gap) / 2;
                for i in 0..tiles {
                    let (x, y) = (left + i * (wide + gap), self.px(SIDE));
                    let tile = rect((x, y), (wide, high));
                    brush.fill(tile, 9., WHITE, 0.08);
                    match self.pictures.get(i as usize) {
                        Some((pixels, width)) => {
                            let height = (pixels.len() / 4 / width) as i32;
                            let at = (x + (wide - *width as i32) / 2, y + (high - height) / 2);
                            brush.canvas.picture(at.0, at.1, *width, pixels, 1.);
                        }
                        None => {
                            brush.text(tile, &format!("+{}", self.more), 15., true, 0.8, true)?
                        }
                    }
                }
                Ok(())
            });
            let _ = EndPaint(frame, &ps);
        }
    }

    fn item(&self, d: &DRAWITEMSTRUCT) {
        let (at, id) = (d.rcItem, d.CtlID as usize);
        let is = |state| d.itemState.0 & state != 0;
        let mut text = [0; 128];
        let len = unsafe { GetWindowTextW(d.hwndItem, &mut text) } as usize;
        let text = String::from_utf16_lossy(&text[..len]);
        self.draw(d.hDC, (at.right, at.bottom), |brush| match id {
            TITLE => brush.text(at, &text, 17., true, 1., true),
            DETAIL => brush.text(at, &text, 13., false, 0.72, true),
            _ => {
                let hot = self.hot.get() == d.hwndItem;
                match id {
                    CLOSE_ALL => {
                        brush.fill(at, 10., DANGER, 1.);
                        if hot {
                            brush.fill(at, 10., WHITE, 0.08);
                        }
                    }
                    _ => brush.fill(at, 10., WHITE, if hot { 0.2 } else { 0.11 }),
                }
                if is(ODS_SELECTED.0) {
                    brush.fill(at, 10., [0; 3], 0.2);
                }
                // Windows says so once the keyboard is used.
                if is(ODS_FOCUS.0) && !is(ODS_NOFOCUSRECT.0) {
                    brush.outline(at, 10., if id == CLOSE_ALL { WHITE } else { ACCENT });
                }
                brush.text(at, &text, 14., id == CLOSE_ALL, 1., true)
            }
        });
    }

    fn light(&self, button: HWND) {
        let was = self.hot.replace(button);
        for h in [was, button] {
            if was != button && !h.is_invalid() {
                unsafe {
                    let _ = InvalidateRect(Some(h), None, false);
                }
            }
        }
    }
}

/// On the buttons, which do not say by themselves that the pointer is there.
unsafe extern "system" fn lit(
    h: HWND,
    m: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    state: usize,
) -> LRESULT {
    // SAFETY: the state outlives the window, and that its buttons.
    let state = &*(state as *const State);
    match m {
        WM_MOUSEMOVE => {
            state.light(h);
            // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-trackmouseevent
            let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: h,
                dwHoverTime: 0,
            });
        }
        WM_MOUSELEAVE => state.light(HWND::default()),
        // Every pixel of it is drawn.
        WM_ERASEBKGND => return LRESULT(1),
        _ => (),
    }
    DefSubclassProc(h, m, w, l)
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(s) = (GetWindowLongPtrW(h, GWLP_USERDATA) as *const State).as_ref() else {
        return crate::session_message(h, m, w, l);
    };
    match m {
        // Enter presses the button that has the focus. Windows does not know a
        // drawn one for a button that can be pressed so, and asks for the default.
        DM_GETDEFID => {
            let on = GetDlgItem(Some(h), CLOSE_ALL as i32).is_ok_and(|b| b == GetFocus());
            let id = if on { CLOSE_ALL } else { CANCEL };
            return LRESULT(((DC_HASDEFID as isize) << 16) | id as isize);
        }
        WM_CLOSE | WM_COMMAND => {
            let choice = match (m, w.0) {
                (WM_CLOSE, _) | (_, CANCEL) => Choice::Cancel,
                (_, CLOSE_ALL) => Choice::Confirm,
                _ => return LRESULT(0),
            };
            if s.choice.get().is_none() {
                s.choice.set(Some(choice));
            }
        }
        WM_PAINT => s.paint(h),
        WM_DRAWITEM => {
            s.item(&*(l.0 as *const DRAWITEMSTRUCT));
            return LRESULT(1);
        }
        WM_ERASEBKGND => return LRESULT(1),
        // It has no title bar: it is moved by whatever is no button.
        WM_NCHITTEST => return LRESULT(HTCAPTION as isize),
        _ => return crate::session_message(h, m, w, l),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotate_win::gdi_text;
    use ft_common::lang::{with, Lang};

    #[test]
    fn the_question_has_room_on_its_line() {
        for lang in [Lang::Zh, Lang::En] {
            let texts = with(lang, || [(title(99), 17, true), (detail(), 13, false)]);
            for (text, size, bold) in texts {
                // Three times the size, so rounding does not count.
                let mask = gdi_text::label(&text, 3 * size, bold).unwrap();
                let room = 3 * (SIZE.0 - 2 * SIDE);
                assert!(mask.width as i32 <= room, "{text}: {}", mask.width);
            }
        }
    }
}
