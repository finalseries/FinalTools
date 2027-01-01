//! A question before something is lost, in the look of the other windows of the
//! screenshot tool. It is modeless: the window procedure records a choice only,
//! and who asked reads it after dispatch, before the next queued message.
//!
//! The texts and the buttons are controls that this file draws, so the keyboard
//! and a screen reader find what Windows has always given them.
use crate::{
    annotate_win::gdi_text,
    labels::{keep, RENEWED},
    pin_window::Class,
    platform::draw_pixels,
    result_window::work_area,
    theme::Theme,
};
use ft_common::tr;
use ft_screenshot::{
    annotate::GlyphMask,
    glass::{icon, Canvas, Icon, Rect, Rgb, ACCENT, WHITE},
};
use ft_shot_core::{notice::Notice, region::DesktopRect, watch::Choice};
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

const CANCEL: usize = 2; // IDCANCEL, also sent for Escape
pub const TITLE: usize = 100;
pub const YES: usize = 101;
pub const DETAIL: usize = 102;

/// The button that loses something.
pub const DANGER: Rgb = [196, 43, 48];
/// What is drawn in that colour on the ground.
const WARNING: Rgb = [255, 122, 122];

/// In logical units: the least width and the height of the window, and what is
/// in it from the top.
const SIZE: (i32, i32) = (344, 212);
const SIDE: i32 = 20;
const TILE: (i32, i32) = (68, 50);
const TILE_GAP: i32 = 8;
/// The round place of an icon, and the icon.
const BADGE: (i32, i32) = (50, 26);
/// Pictures side by side. Of more the last place says how many.
const TILES: usize = 4;
const TITLE_AT: (i32, i32) = (84, 26);
const DETAIL_AT: (i32, i32) = (112, 20);
const BUTTON_AT: (i32, i32) = (154, 38);
const BUTTON_GAP: i32 = 10;
/// What is free beside the text of a button, at both sides together.
const BUTTON_ROOM: i32 = 32;
/// The size of each text, and whether it is bold.
const TITLE_TEXT: (i32, bool) = (17, true);
const DETAIL_TEXT: (i32, bool) = (13, false);
const YES_TEXT: (i32, bool) = (14, true);
const CANCEL_TEXT: (i32, bool) = (14, false);

/// What is asked for, in the language of the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Of the window. It is not seen, only read out.
    Name,
    Title,
    Detail,
    /// On the button that goes ahead.
    Yes,
}

/// Above the question.
pub enum Top<'a> {
    Icon(Icon),
    /// Makes pictures of at most this many pixels, for at most so many things,
    /// of which there are as many as the number says.
    Pictures(
        usize,
        &'a dyn Fn(usize, (i32, i32)) -> Result<Vec<Picture>, Notice>,
    ),
}

/// Premultiplied pixels and their width.
pub type Picture = (Vec<u8>, usize);

pub struct Ask<'a, S> {
    pub class: (&'static Class, PCWSTR),
    pub owner: Option<HWND>,
    pub topmost: bool,
    /// In the middle of this, but completely in `work`.
    pub over: RECT,
    pub work: DesktopRect,
    pub top: Top<'a>,
    pub says: S,
    pub visible: bool,
}

struct Window(HWND);

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

/// An open question.
pub struct Question {
    // Before the state it points to.
    window: Window,
    state: Rc<State>,
}

enum Shown {
    Icon(Icon),
    /// And of how many things there is none here.
    Pictures(Vec<Picture>, usize),
}

struct State {
    choice: Cell<Option<Choice>>,
    /// The button under the pointer.
    hot: Cell<HWND>,
    /// That of the window, or less where it would not fit on the screen.
    dpi: Cell<i32>,
    shown: Shown,
    says: Rc<dyn Fn(Part) -> String>,
    texts: RefCell<HashMap<(String, i32, bool), GlyphMask>>,
}

fn rect((x, y): (i32, i32), (width, height): (i32, i32)) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
    }
}

fn px(n: i32, dpi: i32) -> i32 {
    (n * dpi + 48) / 96
}

fn float(r: RECT) -> Rect {
    Rect::new(
        r.left as f32,
        r.top as f32,
        (r.right - r.left) as f32,
        (r.bottom - r.top) as f32,
    )
}

fn cancel() -> String {
    tr!("取消", "Cancel").to_owned()
}

/// Centred on `over`, but completely in `work`. What it is over may have been
/// dragged almost out of sight, and may be locked while the question is open.
pub fn beside(work: DesktopRect, over: RECT, width: i32, height: i32) -> (i32, i32) {
    let x = over.left.midpoint(over.right) - width / 2;
    let y = over.top.midpoint(over.bottom) - height / 2;
    (
        x.min(work.right - width).max(work.left),
        y.min(work.bottom - height).max(work.top),
    )
}

/// How wide the window is, in logical units: nothing that is said is cut off.
fn width(says: &dyn Fn(Part) -> String, dpi: i32) -> Result<i32, Notice> {
    // At the very size it is drawn: a text does not grow evenly with it.
    let of = |text: &str, (size, bold): (i32, bool)| {
        let mask = gdi_text::label(text, px(size, dpi).max(1) as u32, bold)?;
        Ok::<_, Notice>(mask.width as i32 * 96 / dpi + 2)
    };
    let yes = of(&says(Part::Yes), YES_TEXT)?;
    let button = yes.max(of(&cancel(), CANCEL_TEXT)?) + BUTTON_ROOM;
    let title = of(&says(Part::Title), TITLE_TEXT)?;
    let detail = of(&says(Part::Detail), DETAIL_TEXT)?;
    let inside = title.max(detail).max(2 * button + BUTTON_GAP);
    Ok((inside + 2 * SIDE).max(SIZE.0))
}

/// The scale at which all of the window is on the screen: the buttons too, in
/// the largest sizes of a small one.
fn fit(says: &dyn Fn(Part) -> String, dpi: i32, work: DesktopRect) -> Result<i32, Notice> {
    let mut dpi = dpi.min(work.height() * 96 / SIZE.1);
    while dpi > 0 {
        let wide = width(says, dpi)?;
        if px(wide, dpi) <= work.width() {
            return Ok(dpi);
        }
        // Smaller texts can be a little wider for their size.
        dpi = (work.width() * 96 / wide).min(dpi - 1);
    }
    Err(Notice::OutOfMemory)
}

impl<S: Fn(Part) -> String + 'static> Ask<'_, S> {
    /// It has the keyboard, and Enter takes nothing away.
    pub fn open(self) -> Result<Question, Notice> {
        let (class, name) = self.class;
        class.register(name, Some(proc))?;
        let oom = |_| Notice::OutOfMemory;
        let says: Rc<dyn Fn(Part) -> String> = Rc::new(self.says);
        unsafe {
            let instance = GetModuleHandleW(None).map_err(oom)?.into();
            let mut extra = WS_EX_TOOLWINDOW;
            if self.topmost {
                extra |= WS_EX_TOPMOST;
            }
            // Created where it will be, so it starts with the right scale.
            let (x, y) = beside(self.work, self.over, 1, 1);
            let h = CreateWindowExW(
                extra,
                name,
                &HSTRING::from(says(Part::Name)),
                WS_POPUP | WS_SYSMENU | WS_CLIPCHILDREN,
                x,
                y,
                1,
                1,
                self.owner,
                None,
                Some(instance),
                None,
            )
            .map_err(oom)?;
            // From here on the window goes when something below fails.
            let window = Window(h);
            let dpi = fit(&*says, GetDpiForWindow(h) as i32, self.work)?;
            let shown = match self.top {
                Top::Icon(icon) => Shown::Icon(icon),
                Top::Pictures(count, make) => {
                    let most = if count > TILES { TILES - 1 } else { TILES };
                    let pictures = make(most, (px(TILE.0 - 8, dpi), px(TILE.1 - 8, dpi)))?;
                    let more = count.saturating_sub(pictures.len());
                    Shown::Pictures(pictures, more)
                }
            };
            let question = Question {
                window,
                state: Rc::new(State {
                    choice: Cell::new(None),
                    hot: Cell::default(),
                    dpi: Cell::new(dpi),
                    shown,
                    says: says.clone(),
                    texts: RefCell::default(),
                }),
            };
            let named = says.clone();
            keep(h, move || named(Part::Name));
            // Not before Windows 11, where it is a plain rectangle.
            // https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute
            let (dark, round) = (BOOL::from(!Theme::now().plain), DWMWCP_ROUND);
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
            // SAFETY: UI thread only. The allocation outlives the window.
            let data = Rc::as_ptr(&question.state) as isize;
            SetWindowLongPtrW(h, GWLP_USERDATA, data);
            if GetWindowLongPtrW(h, GWLP_USERDATA) != data {
                return Err(Notice::OutOfMemory);
            }

            // Each gets its place below.
            let child = |id: usize, class: PCWSTR, label: Box<dyn Fn() -> String>, style: u32| {
                let control = CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    class,
                    &HSTRING::from(label()),
                    WS_VISIBLE | WS_CHILD | WINDOW_STYLE(style),
                    0,
                    0,
                    0,
                    0,
                    Some(h),
                    Some(HMENU(id as *mut _)),
                    Some(instance),
                    None,
                )
                .map_err(oom)?;
                keep(control, label);
                Ok::<_, Notice>(control)
            };
            let said = |part| {
                let says = says.clone();
                Box::new(move || says(part)) as Box<dyn Fn() -> String>
            };
            child(TITLE, w!("STATIC"), said(Part::Title), SS_OWNERDRAW.0)?;
            child(DETAIL, w!("STATIC"), said(Part::Detail), SS_OWNERDRAW.0)?;
            let button = |id, label| {
                let style = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
                let control = child(id, w!("BUTTON"), label, style)?;
                // Without it the button only does not light up.
                let _ = SetWindowSubclass(control, Some(lit), 0, data as usize);
                Ok::<_, Notice>(control)
            };
            let cancel = button(CANCEL, Box::new(cancel))?;
            button(YES, said(Part::Yes))?;
            question.state.arrange(h, self.over, self.work)?;

            if self.visible {
                let _ = ShowWindow(h, SW_SHOW);
                question.raise();
            }
            let _ = SetFocus(Some(cancel));
            Ok(question)
        }
    }
}

impl Question {
    pub fn hwnd(&self) -> HWND {
        self.window.0
    }

    pub fn raise(&self) {
        unsafe {
            let _ = SetForegroundWindow(self.window.0);
        }
    }

    pub fn choice(&self) -> Option<Choice> {
        self.state.choice.get()
    }
}

impl State {
    fn px(&self, n: i32) -> i32 {
        px(n, self.dpi.get())
    }

    /// Gives the window the room its texts need, and everything its place.
    fn arrange(&self, h: HWND, over: RECT, work: DesktopRect) -> Result<(), Notice> {
        let own = unsafe { GetDpiForWindow(h) } as i32;
        self.dpi.set(fit(&*self.says, own, work)?);
        let wide = width(&*self.says, self.dpi.get())?;
        let whole = wide - 2 * SIDE;
        let half = (whole - BUTTON_GAP) / 2;
        let places = [
            (TITLE, rect((SIDE, TITLE_AT.0), (whole, TITLE_AT.1))),
            (DETAIL, rect((SIDE, DETAIL_AT.0), (whole, DETAIL_AT.1))),
            (CANCEL, rect((SIDE, BUTTON_AT.0), (half, BUTTON_AT.1))),
            (
                YES,
                rect((wide - SIDE - half, BUTTON_AT.0), (half, BUTTON_AT.1)),
            ),
        ];
        let (width, height) = (self.px(wide), self.px(SIZE.1));
        let (x, y) = beside(work, over, width, height);
        let flags = SWP_NOZORDER | SWP_NOACTIVATE;
        let oom = |_| Notice::OutOfMemory;
        unsafe {
            SetWindowPos(h, None, x, y, width, height, flags).map_err(oom)?;
            for (id, at) in places {
                let control = GetDlgItem(Some(h), id as i32).map_err(oom)?;
                let (x, y) = (self.px(at.left), self.px(at.top));
                let (right, bottom) = (self.px(at.right), self.px(at.bottom));
                SetWindowPos(control, None, x, y, right - x, bottom - y, flags).map_err(oom)?;
            }
            let _ = RedrawWindow(Some(h), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN);
        }
        Ok(())
    }

    /// Paints `width` by `height` pixels of the window's ground, and on them
    /// what `on` does.
    fn draw(
        &self,
        dc: HDC,
        (width, height): (i32, i32),
        on: impl FnOnce(&mut Canvas, &Theme) -> Result<(), Notice>,
    ) {
        let theme = Theme::now();
        let [r, g, b] = theme.ground;
        let (w, h) = (width.max(0) as usize, height.max(0) as usize);
        let mut pixels = [b, g, r, 255].repeat(w * h);
        let Some(mut canvas) = Canvas::new(w, h, &mut pixels) else {
            return;
        };
        // What could not be drawn is missing; the question is there all the same.
        let _ = on(&mut canvas, &theme);
        draw_pixels(dc, width, height, &pixels);
    }

    /// In the middle of `r`.
    fn write(
        &self,
        canvas: &mut Canvas,
        r: RECT,
        text: &str,
        (size, bold): (i32, bool),
        color: Rgb,
    ) -> Result<(), Notice> {
        let px = self.px(size).max(1);
        let mut texts = self.texts.borrow_mut();
        let key = (text.to_owned(), px, bold);
        if !texts.contains_key(&key) {
            texts.insert(key.clone(), gdi_text::label(text, px as u32, bold)?);
        }
        let mask = &texts[&key];
        let x = (r.left + r.right - mask.width as i32) / 2;
        let y = (r.top + r.bottom - mask.height as i32) / 2;
        canvas.text(x, y, mask, color, 1.);
        Ok(())
    }

    /// Everything that is no control: what is above the question.
    fn paint(&self, frame: HWND) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(frame, &mut ps);
            if dc.is_invalid() {
                return;
            }
            let mut all = RECT::default();
            let _ = GetClientRect(frame, &mut all);
            self.draw(dc, (all.right, all.bottom), |canvas, theme| {
                match &self.shown {
                    Shown::Icon(which) => {
                        self.badge(canvas, all.right, *which, theme);
                        Ok(())
                    }
                    Shown::Pictures(pictures, more) => {
                        self.tiles(canvas, all.right, pictures, *more, theme)
                    }
                }
            });
            let _ = EndPaint(frame, &ps);
        }
    }

    fn badge(&self, canvas: &mut Canvas, width: i32, which: Icon, theme: &Theme) {
        let square = |size: i32| {
            let (size, middle) = (self.px(size), self.px(SIDE) + self.px(BADGE.0) / 2);
            float(rect(((width - size) / 2, middle - size / 2), (size, size)))
        };
        let round = square(BADGE.0);
        let color = if theme.plain { theme.text } else { WARNING };
        if theme.plain {
            canvas.outline(round, round.w / 2., 1., color, 1.);
        } else {
            canvas.fill(round, round.w / 2., DANGER, 0.3);
        }
        icon(canvas, which, square(BADGE.1), color, 1.);
    }

    /// The pictures in the middle of a row.
    fn tiles(
        &self,
        canvas: &mut Canvas,
        width: i32,
        pictures: &[Picture],
        more: usize,
        theme: &Theme,
    ) -> Result<(), Notice> {
        let tiles = (pictures.len() + usize::from(more > 0)) as i32;
        let (wide, high, gap) = (self.px(TILE.0), self.px(TILE.1), self.px(TILE_GAP));
        let left = (width - tiles * wide - (tiles - 1) * gap) / 2;
        for i in 0..tiles {
            let (x, y) = (left + i * (wide + gap), self.px(SIDE));
            let tile = rect((x, y), (wide, high));
            let round = self.px(9) as f32;
            if theme.plain {
                canvas.outline(float(tile), round, 1., theme.text, 1.);
            } else {
                canvas.fill(float(tile), round, WHITE, 0.08);
            }
            match pictures.get(i as usize) {
                Some((pixels, width)) => {
                    let height = (pixels.len() / 4 / width) as i32;
                    let at = (x + (wide - *width as i32) / 2, y + (high - height) / 2);
                    canvas.picture(at.0, at.1, *width, pixels, 1.);
                }
                None => self.write(canvas, tile, &format!("+{more}"), (15, true), theme.text)?,
            }
        }
        Ok(())
    }

    fn item(&self, d: &DRAWITEMSTRUCT) {
        let (at, id) = (d.rcItem, d.CtlID as usize);
        let is = |state| d.itemState.0 & state != 0;
        let mut text = [0; 256];
        let len = unsafe { GetWindowTextW(d.hwndItem, &mut text) } as usize;
        let text = String::from_utf16_lossy(&text[..len]);
        self.draw(d.hDC, (at.right, at.bottom), |canvas, theme| {
            let style = match id {
                TITLE => return self.write(canvas, at, &text, TITLE_TEXT, theme.text),
                DETAIL => return self.write(canvas, at, &text, DETAIL_TEXT, theme.quiet),
                YES => YES_TEXT,
                _ => CANCEL_TEXT,
            };
            let (hot, down) = (self.hot.get() == d.hwndItem, is(ODS_SELECTED.0));
            // Windows says so once the keyboard is used.
            let focus = is(ODS_FOCUS.0) && !is(ODS_NOFOCUSRECT.0);
            let ink = self.button(canvas, float(at), theme, id == YES, (hot, down, focus));
            self.write(canvas, at, &text, style, ink)
        });
    }

    /// Returns the colour of its text.
    fn button(
        &self,
        canvas: &mut Canvas,
        at: Rect,
        theme: &Theme,
        yes: bool,
        (hot, down, focus): (bool, bool, bool),
    ) -> Rgb {
        let scale = self.dpi.get() as f32 / 96.;
        let (round, thick) = (10. * scale, 2. * scale);
        // The system's colours only, without shades between them.
        if theme.plain {
            let lit = hot || down;
            if lit {
                canvas.fill(at, round, theme.accent, 1.);
            }
            let ink = if lit { theme.on_accent } else { theme.text };
            canvas.outline(at, round, scale.max(1.), theme.text, 1.);
            if focus {
                canvas.outline(at.inset(3. * scale), round - 3. * scale, thick, ink, 1.);
            }
            return ink;
        }
        if yes {
            canvas.fill(at, round, DANGER, 1.);
            if hot {
                canvas.fill(at, round, WHITE, 0.08);
            }
        } else {
            canvas.fill(at, round, WHITE, if hot { 0.2 } else { 0.11 });
        }
        if down {
            canvas.fill(at, round, [0; 3], 0.2);
        }
        if focus {
            canvas.outline(at, round, thick, if yes { WHITE } else { ACCENT }, 1.);
        }
        theme.on_accent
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
        // https://learn.microsoft.com/en-us/windows/win32/dlgbox/dm-getdefid
        DM_GETDEFID => {
            let on = GetDlgItem(Some(h), YES as i32).is_ok_and(|b| b == GetFocus());
            let id = if on { YES } else { CANCEL };
            return LRESULT(((DC_HASDEFID as isize) << 16) | id as isize);
        }
        WM_CLOSE | WM_COMMAND => {
            let choice = match (m, w.0) {
                (WM_CLOSE, _) | (_, CANCEL) => Choice::Cancel,
                (_, YES) => Choice::Confirm,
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
        // The texts are written anew and can be longer.
        RENEWED => {
            let mut at = RECT::default();
            let monitor = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
            if let (Ok(()), Some(work)) = (GetWindowRect(h, &mut at), work_area(monitor)) {
                let _ = s.arrange(h, at, work);
            }
        }
        // To a high contrast theme, or back.
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
            let _ = RedrawWindow(Some(h), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN);
            return crate::session_message(h, m, w, l);
        }
        _ => return crate::session_message(h, m, w, l),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing of it is cut off, and a short one is no smaller than the others.
    #[test]
    fn a_question_is_as_wide_as_what_it_says() {
        let wide = |long| {
            let says = |part| "W".repeat(if part == long { 40 } else { 1 });
            width(&says, 120).unwrap()
        };
        // The name is not seen.
        assert_eq!(wide(Part::Name), SIZE.0);
        let [title, detail, yes] = [Part::Title, Part::Detail, Part::Yes].map(wide);
        assert!(SIZE.0 < detail && detail < title && title < yes);
    }

    #[test]
    fn all_of_a_question_is_on_a_small_screen() {
        let says = |_| String::from("Is there room for a text that is as long as this?");
        let of = |dpi, width, height| {
            let work = DesktopRect {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            };
            fit(&says, dpi, work).unwrap()
        };
        assert_eq!(of(144, 2560, 1400), 144);
        for (wide, high) in [(1920, 840), (1000, 2000)] {
            let dpi = of(480, wide, high);
            assert!((96..480).contains(&dpi), "{dpi}");
            assert!(px(SIZE.1, dpi) <= high);
            assert!(px(width(&says, dpi).unwrap(), dpi) <= wide);
        }
    }

    #[test]
    fn a_high_contrast_theme_has_no_colours_of_our_own() {
        let theme = Theme::system();
        let state = State {
            choice: Cell::new(None),
            hot: Cell::default(),
            dpi: Cell::new(96),
            shown: Shown::Icon(Icon::Again),
            says: Rc::new(|_| String::new()),
            texts: RefCell::default(),
        };
        let [r, g, b] = theme.ground;
        for lit in [false, true] {
            let mut pixels = [b, g, r, 255].repeat(100 * 38);
            let mut canvas = Canvas::new(100, 38, &mut pixels).unwrap();
            let all = Rect::new(0., 0., 100., 38.);
            let ink = state.button(&mut canvas, all, &theme, true, (lit, false, false));
            let (ground, text) = if lit {
                (theme.accent, theme.on_accent)
            } else {
                (theme.ground, theme.text)
            };
            let at = (19 * 100 + 50) * 4;
            assert_eq!(
                [pixels[at + 2], pixels[at + 1], pixels[at]],
                ground,
                "{lit}"
            );
            assert_eq!(ink, text, "{lit}");
        }
    }
}
