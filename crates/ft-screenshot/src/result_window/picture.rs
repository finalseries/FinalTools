//! The left side of a result: the picture that was read. It is moved with the
//! pointer and scaled with the wheel, so that a text can be compared with where
//! it came from. The pixels are shared with the pin, if there is one.
use super::{Class, Notice};
use crate::labels::keep;
use crate::platform::draw_pixels;
use crate::theme::{colour, Theme};
use ft_common::{tr, wtr};
use ft_screenshot::{
    glass::{Canvas, Rect},
    pin::{render_viewport, PinImage},
};
use ft_shot_core::{
    ocr::Area,
    pin::{Borders, Viewport},
    region::DesktopRect,
};
use std::cell::{Cell, RefCell};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::WM_MOUSELEAVE, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
};

const CLASS: PCWSTR = w!("FinalTools.Screenshot.OcrPicture");
/// A key the pane has no use for, for the window around it: the key in wParam.
pub(super) const UNUSED_KEY: u32 = WM_APP + 1;

const LARGEST: f64 = 16.;
const STEP: f64 = 1.25;

/// How a picture lies in its pane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct View {
    size: (f64, f64),
    pane: (f64, f64),
    scale: f64,
    /// The place of the picture that is in the middle of the pane.
    middle: (f64, f64),
    /// Follows the size of the pane until the user picks a scale.
    fitted: bool,
}

impl View {
    pub fn new(width: u32, height: u32) -> Self {
        let size = (f64::from(width), f64::from(height));
        Self {
            size,
            pane: (1., 1.),
            scale: 1.,
            middle: (size.0 / 2., size.1 / 2.),
            fitted: true,
        }
    }

    /// Everything in sight. A small picture is not blown up.
    fn whole(&self) -> f64 {
        (self.pane.0 / self.size.0)
            .min(self.pane.1 / self.size.1)
            .min(1.)
    }

    pub fn resize(&mut self, width: i32, height: i32) {
        self.pane = (f64::from(width.max(1)), f64::from(height.max(1)));
        if self.fitted {
            self.fit();
        } else {
            self.settle();
        }
    }

    pub fn fit(&mut self) {
        self.fitted = true;
        self.scale = self.whole();
        self.settle();
    }

    /// What is under this point of the pane stays there.
    pub fn scale_to(&mut self, scale: f64, (x, y): (f64, f64)) {
        // A pane that grew must not make a smaller scale larger.
        let least = self.whole().min(0.1).min(self.scale);
        let scale = scale.clamp(least, LARGEST);
        let off = (x - self.pane.0 / 2., y - self.pane.1 / 2.);
        let by = 1. / self.scale - 1. / scale;
        self.middle.0 += off.0 * by;
        self.middle.1 += off.1 * by;
        self.scale = scale;
        self.fitted = false;
        self.settle();
    }

    pub fn zoom(&mut self, steps: f64, at: (f64, f64)) {
        let from = self.scale;
        let to = from * STEP.powf(steps);
        // Stop at the real size on the way past it.
        let to = if (from - 1.) * (to - 1.) < 0. { 1. } else { to };
        self.scale_to(to, at);
    }

    pub fn pan(&mut self, dx: f64, dy: f64) {
        self.middle.0 -= dx / self.scale;
        self.middle.1 -= dy / self.scale;
        self.settle();
    }

    /// No further than the edges. A picture smaller than the pane is centred.
    fn settle(&mut self) {
        let axis = |middle: f64, size: f64, pane: f64| {
            let half = pane / 2. / self.scale;
            if 2. * half >= size {
                size / 2.
            } else {
                middle.clamp(half, size - half)
            }
        };
        self.middle = (
            axis(self.middle.0, self.size.0, self.pane.0),
            axis(self.middle.1, self.size.1, self.pane.1),
        );
    }

    /// Where the whole picture is, from the upper left corner of the pane.
    pub fn content(&self) -> DesktopRect {
        let axis = |middle: f64, size: f64, pane: f64| {
            let start = (pane / 2. - middle * self.scale).round() as i32;
            (start, start + ((size * self.scale).round() as i32).max(1))
        };
        let (left, right) = axis(self.middle.0, self.size.0, self.pane.0);
        let (top, bottom) = axis(self.middle.1, self.size.1, self.pane.1);
        DesktopRect {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn percent(&self) -> i32 {
        (self.scale * 100.).round() as i32
    }

    fn centre(&self) -> (f64, f64) {
        (self.pane.0 / 2., self.pane.1 / 2.)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Out,
    Percent,
    In,
    Fit,
    Real,
}

/// Their widths in logical pixels, from the left.
const CONTROLS: [(Control, i32); 5] = [
    (Control::Out, 32),
    (Control::Percent, 56),
    (Control::In, 32),
    (Control::Fit, 72),
    (Control::Real, 72),
];
/// What the controls need side by side, in logical pixels.
pub(super) const LEAST: i32 = {
    let (mut sum, mut i) = (0, 0);
    while i < CONTROLS.len() {
        sum += CONTROLS[i].1;
        i += 1;
    }
    sum
};
/// A line of controls in the strip below the picture, and the space around it.
const LINE: i32 = 28;
const SPACE: i32 = 3;

/// The controls in a pane this wide, in logical pixels from the upper left
/// corner of their strip, and the height of the strip. Those that do not fit
/// go on the next line.
fn flow(width: i32) -> ([(Control, RECT); 5], i32) {
    let (mut left, mut top) = (0, SPACE);
    let placed = CONTROLS.map(|(control, wide)| {
        if left > 0 && left + wide > width {
            (left, top) = (0, top + LINE + SPACE);
        }
        let r = RECT {
            left,
            top,
            right: left + wide,
            bottom: top + LINE,
        };
        left += wide;
        (control, r)
    });
    (placed, top + LINE + SPACE)
}

pub(super) struct Picture {
    image: PinImage,
    view: Cell<View>,
    /// The picture as it was painted last, for the same view.
    painted: RefCell<Option<(View, Vec<u8>)>>,
    drag: Cell<Option<POINT>>,
    hover: Cell<Option<Control>>,
    wheel: Cell<i32>,
    font: Cell<HFONT>,
    theme: Cell<Theme>,
    /// Where the words are, and whether that is shown.
    words: RefCell<Vec<Area>>,
    marked: Cell<bool>,
}

impl Picture {
    pub fn new(image: PinImage, theme: Theme) -> Self {
        let size = image.as_output_image();
        Self {
            view: Cell::new(View::new(size.width, size.height)),
            image,
            painted: RefCell::default(),
            drag: Cell::new(None),
            hover: Cell::new(None),
            wheel: Cell::new(0),
            font: Cell::default(),
            theme: Cell::new(theme),
            words: RefCell::default(),
            marked: Cell::new(false),
        }
    }

    pub fn image(&self) -> &PinImage {
        &self.image
    }

    pub fn set_words(&self, h: HWND, words: Vec<Area>) {
        self.words.replace(words);
        self.repaint(h);
    }

    pub fn marked(&self) -> bool {
        self.marked.get()
    }

    /// Whether the words are marked in the picture.
    pub fn mark(&self, h: HWND, on: bool) {
        self.marked.set(on);
        self.repaint(h);
    }

    pub fn set_theme(&self, h: HWND, theme: Theme) {
        self.theme.set(theme);
        self.repaint(h);
    }

    /// Everything, also what was painted before for the same view.
    fn repaint(&self, h: HWND) {
        self.painted.replace(None);
        unsafe {
            let _ = InvalidateRect(Some(h), None, false);
        }
    }

    #[cfg(test)]
    pub fn view(&self) -> View {
        self.view.get()
    }

    /// The child window. `self` has to outlive it.
    pub fn window(&self, frame: HWND) -> Result<HWND, Notice> {
        static REGISTERED: Class = Class::new();
        REGISTERED.register(CLASS, Some(proc))?;
        // SAFETY: UI thread only. The caller keeps the state in an allocation
        // that lives longer than the frame.
        unsafe {
            let instance = GetModuleHandleW(None).map_err(|_| Notice::OutOfMemory)?;
            let h = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                CLASS,
                wtr!("识别的画面", "Recognized image"),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                0,
                0,
                0,
                0,
                Some(frame),
                None,
                Some(instance.into()),
                None,
            )
            .map_err(|_| Notice::OutOfMemory)?;
            keep(h, || tr!("识别的画面", "Recognized image").to_owned());
            Class::double_clicks(h);
            let data = std::ptr::from_ref(self) as isize;
            SetWindowLongPtrW(h, GWLP_USERDATA, data);
            if GetWindowLongPtrW(h, GWLP_USERDATA) != data {
                return Err(Notice::OutOfMemory);
            }
            Ok(h)
        }
    }

    pub fn set_font(&self, h: HWND, font: HFONT) {
        self.font.set(font);
        unsafe {
            let _ = InvalidateRect(Some(h), None, false);
        }
    }

    fn change(&self, h: HWND, change: impl FnOnce(&mut View)) {
        let mut view = self.view.get();
        change(&mut view);
        if view != self.view.replace(view) {
            unsafe {
                let _ = InvalidateRect(Some(h), None, false);
            }
        }
    }

    fn act(&self, h: HWND, control: Control) {
        self.change(h, |v| match control {
            Control::Out => v.zoom(-1., v.centre()),
            Control::In => v.zoom(1., v.centre()),
            Control::Fit => v.fit(),
            Control::Real => v.scale_to(1., v.centre()),
            Control::Percent => (),
        });
    }

    fn key(&self, h: HWND, vk: VIRTUAL_KEY) -> bool {
        let by = 48.;
        match vk {
            VK_ADD | VK_OEM_PLUS => self.act(h, Control::In),
            VK_SUBTRACT | VK_OEM_MINUS => self.act(h, Control::Out),
            VK_0 | VK_NUMPAD0 => self.act(h, Control::Fit),
            VK_1 | VK_NUMPAD1 => self.act(h, Control::Real),
            VK_LEFT => self.change(h, |v| v.pan(by, 0.)),
            VK_RIGHT => self.change(h, |v| v.pan(-by, 0.)),
            VK_UP => self.change(h, |v| v.pan(0., by)),
            VK_DOWN => self.change(h, |v| v.pan(0., -by)),
            _ => return false,
        }
        true
    }

    /// The part of the pane above the controls, in physical pixels.
    fn resized(&self, h: HWND) {
        let (r, strip) = (client(h), slots(h).1);
        self.change(h, |v| v.resize(r.right, r.bottom - strip));
    }

    /// The picture over the ground, for `view`.
    fn render(&self, view: View, ground: [u8; 3]) -> Result<Vec<u8>, Notice> {
        let window = DesktopRect {
            left: 0,
            top: 0,
            right: view.pane.0 as i32,
            bottom: view.pane.1 as i32,
        };
        let content = view.content();
        let destination = content.intersection(window);
        let surface = render_viewport(
            &self.image,
            &Viewport {
                outer: window,
                window,
                content,
                destination,
                source: None,
                borders: Borders {
                    left: false,
                    top: false,
                    right: false,
                    bottom: false,
                },
            },
        )?;
        let mut out = surface.into_bgra();
        let [r, g, b] = ground;
        let ground = [b, g, r, 255];
        let pixels = out.as_chunks_mut::<4>().0;
        for (y, row) in (0..window.bottom).zip(pixels.chunks_exact_mut(window.right as usize)) {
            // Without pin borders the margins are transparent.
            let Some(d) = destination.filter(|d| (d.top..d.bottom).contains(&y)) else {
                row.fill(ground);
                continue;
            };
            row[..d.left as usize].fill(ground);
            row[d.right as usize..].fill(ground);
            // The picture is premultiplied. Adding the missing alpha to every
            // channel composites it over white and makes the result opaque.
            for pixel in &mut row[d.left as usize..d.right as usize] {
                let white = 255 - pixel[3];
                if white != 0 {
                    *pixel = pixel.map(|c| c.saturating_add(white));
                }
            }
        }
        if self.marked.get() {
            self.draw_words(&view, content, &mut out);
        }
        Ok(out)
    }

    /// A tinted frame around each word.
    fn draw_words(&self, view: &View, content: DesktopRect, pixels: &mut [u8]) {
        let (width, height) = (view.pane.0 as usize, view.pane.1 as usize);
        let Some(mut canvas) = Canvas::new(width, height, pixels) else {
            return;
        };
        let accent = self.theme.get().accent;
        for word in &*self.words.borrow() {
            let at = |n: f32, from: i32| from as f32 + n * view.scale as f32;
            let (x, y) = (at(word.left, content.left), at(word.top, content.top));
            let (w, h) = (
                at(word.right, content.left) - x,
                at(word.bottom, content.top) - y,
            );
            let r = Rect::new(x - 1., y - 1., w + 2., h + 2.);
            canvas.fill(r, 2., accent, 0.2);
            canvas.outline(r, 2., 1., accent, 0.95);
        }
    }

    fn control_at(&self, h: HWND, at: POINT) -> Option<Control> {
        (slots(h).0.into_iter())
            .find(|(_, r)| unsafe { PtInRect(r, at) }.as_bool())
            .map(|(c, _)| c)
            .filter(|c| *c != Control::Percent)
    }

    fn hover(&self, h: HWND, at: Option<POINT>) {
        let new = at.and_then(|at| self.control_at(h, at));
        if new != self.hover.replace(new) {
            unsafe {
                let _ = InvalidateRect(Some(h), None, false);
            }
        }
    }

    // https://learn.microsoft.com/en-us/windows/win32/gdi/using-the-wm-paint-message
    fn paint(&self, h: HWND) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            if !dc.is_invalid() {
                self.draw(h, dc);
                let _ = EndPaint(h, &ps);
            }
        }
    }

    unsafe fn draw(&self, h: HWND, dc: HDC) {
        let area = client(h);
        let view = self.view.get();
        let (width, height) = (view.pane.0 as i32, view.pane.1 as i32);
        let theme = self.theme.get();
        let mut painted = self.painted.borrow_mut();
        if painted.as_ref().is_none_or(|(of, _)| *of != view) {
            *painted = self.render(view, theme.field).ok().map(|p| (view, p));
        }
        if let Some((_, pixels)) = &*painted {
            draw_pixels(dc, width, height, pixels);
        } else {
            let all = RECT {
                bottom: height,
                ..area
            };
            theme.fill(dc, &all, theme.field);
        }
        let strip = RECT {
            top: height,
            ..area
        };
        theme.fill(dc, &strip, theme.ground);
        let old = SelectObject(dc, self.font.get().into());
        SetBkMode(dc, TRANSPARENT);
        for (control, mut r) in slots(h).0 {
            let hot = self.hover.get() == Some(control);
            if hot {
                theme.fill(dc, &r, theme.accent);
            }
            SetTextColor(dc, colour(if hot { theme.on_accent } else { theme.text }));
            let text = label(control, view.percent());
            let mut text: Vec<u16> = text.encode_utf16().collect();
            DrawTextW(
                dc,
                &mut text,
                &mut r,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
        if GetFocus() == h {
            // The pattern is drawn by inverting, so set what it starts from.
            SetTextColor(dc, colour(theme.text));
            SetBkColor(dc, colour(theme.ground));
            let _ = DrawFocusRect(dc, &area);
        }
        if !old.is_invalid() {
            SelectObject(dc, old);
        }
    }
}

fn label(control: Control, percent: i32) -> String {
    match control {
        Control::Out => "－".to_owned(),
        Control::Percent => format!("{percent}%"),
        Control::In => "＋".to_owned(),
        Control::Fit => tr!("适应窗口", "Zoom to Fit").to_owned(),
        Control::Real => tr!("原始大小", "Actual Size").to_owned(),
    }
}

fn client(h: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(h, &mut r);
    }
    r
}

/// The controls at the foot of the pane and the height of their strip, in
/// physical pixels.
fn slots(h: HWND) -> ([(Control, RECT); 5], i32) {
    let (area, dpi) = (client(h), unsafe { GetDpiForWindow(h) }.max(96) as i32);
    let px = |n: i32| (n * dpi + 48) / 96;
    let (placed, height) = flow((area.right * 96 + dpi / 2) / dpi);
    let top = area.bottom - px(height);
    let placed = placed.map(|(control, r)| {
        let r = RECT {
            left: px(r.left),
            top: top + px(r.top),
            right: px(r.right),
            bottom: top + px(r.bottom),
        };
        (control, r)
    });
    (placed, px(height))
}

fn point(l: LPARAM) -> POINT {
    POINT {
        x: l.0 as i16 as i32,
        y: (l.0 >> 16) as i16 as i32,
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(p) = (GetWindowLongPtrW(h, GWLP_USERDATA) as *const Picture).as_ref() else {
        return DefWindowProcW(h, m, w, l);
    };
    match m {
        WM_PAINT => p.paint(h),
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => p.resized(h),
        WM_SETFOCUS | WM_KILLFOCUS => _ = InvalidateRect(Some(h), None, false),
        WM_SYSCOLORCHANGE | WM_THEMECHANGED => p.painted.replace(None).map_or((), drop),
        WM_LBUTTONDOWN => {
            let _ = SetFocus(Some(h));
            let at = point(l);
            if let Some(control) = p.control_at(h, at) {
                p.act(h, control);
            } else if f64::from(at.y) < p.view.get().pane.1 {
                SetCapture(h);
                p.drag.set(Some(at));
            }
        }
        // The other way of looking: everything, or every pixel.
        WM_LBUTTONDBLCLK => {
            let at = point(l);
            if let Some(control) = p.control_at(h, at) {
                p.act(h, control);
            } else if f64::from(at.y) < p.view.get().pane.1 {
                p.change(h, |v| {
                    if v.fitted {
                        v.scale_to(1., (f64::from(at.x), f64::from(at.y)));
                    } else {
                        v.fit();
                    }
                });
            }
        }
        WM_MOUSEMOVE => {
            let at = point(l);
            if let Some(from) = p.drag.get() {
                p.drag.set(Some(at));
                let (dx, dy) = (f64::from(at.x - from.x), f64::from(at.y - from.y));
                p.change(h, |v| v.pan(dx, dy));
            } else {
                p.hover(h, Some(at));
                // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-trackmouseevent
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                });
            }
        }
        WM_MOUSELEAVE => p.hover(h, None),
        WM_LBUTTONUP if p.drag.take().is_some() => _ = ReleaseCapture(),
        WM_CAPTURECHANGED => p.drag.set(None),
        // https://learn.microsoft.com/en-us/windows/win32/inputdev/wm-mousewheel
        WM_MOUSEWHEEL => {
            let mut at = point(l);
            let _ = ScreenToClient(h, &mut at);
            let turned = p.wheel.get() + i32::from((w.0 >> 16) as i16);
            let steps = turned / WHEEL_DELTA as i32;
            p.wheel.set(turned % WHEEL_DELTA as i32);
            if steps != 0 {
                p.change(h, |v| {
                    v.zoom(f64::from(steps), (f64::from(at.x), f64::from(at.y)));
                });
            }
        }
        WM_SETCURSOR if (l.0 as u32 & 0xffff) == HTCLIENT => {
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            let _ = ScreenToClient(h, &mut at);
            let shape = if f64::from(at.y) < p.view.get().pane.1 {
                IDC_SIZEALL
            } else {
                IDC_ARROW
            };
            if let Ok(cursor) = LoadCursorW(None, shape) {
                SetCursor(Some(cursor));
            }
            return LRESULT(1);
        }
        WM_KEYDOWN if !p.key(h, VIRTUAL_KEY(w.0 as u16)) => {
            if let Ok(frame) = GetParent(h) {
                SendMessageW(frame, UNUSED_KEY, Some(w), Some(l));
            }
        }
        WM_KEYDOWN => (),
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotate_win::gdi_text;
    use crate::theme::DARK;
    use ft_common::lang::{with, Lang};

    #[test]
    fn a_picture_is_whole_at_first_and_follows_the_pane() {
        let mut v = View::new(2000, 1000);
        v.resize(500, 500);
        assert_eq!(v.percent(), 25);
        let r = v.content();
        assert_eq!((r.left, r.top, r.width(), r.height()), (0, 125, 500, 250));
        v.resize(1000, 800);
        assert_eq!((v.percent(), v.content().width()), (50, 1000));
        // A small one keeps its size, in the middle.
        let mut v = View::new(100, 40);
        v.resize(500, 500);
        let r = v.content();
        assert_eq!((v.percent(), r.left, r.top), (100, 200, 230));
    }

    #[test]
    fn zooming_keeps_the_place_under_the_pointer() {
        let mut v = View::new(2000, 2000);
        v.resize(500, 500);
        v.scale_to(1., (250., 250.));
        let place = |v: &View, x: f64| (x - f64::from(v.content().left)) / v.scale;
        let before = place(&v, 400.);
        v.zoom(3., (400., 250.));
        assert!((place(&v, 400.) - before).abs() < 1.);
        // A size of its own stays when the pane changes.
        let percent = v.percent();
        v.resize(600, 300);
        assert_eq!(v.percent(), percent);
        v.zoom(100., (0., 0.));
        assert_eq!(v.percent(), 1600);
        v.zoom(-100., (0., 0.));
        assert!((1..=100).contains(&v.percent()));
        v.fit();
        assert_eq!(v.percent(), 15);
    }

    #[test]
    fn every_control_has_room_for_its_text() {
        for lang in [Lang::Zh, Lang::En] {
            for (control, width) in CONTROLS {
                let text = with(lang, || label(control, 1600));
                // Three times the size of a message, so rounding does not count.
                let mask = gdi_text::label(&text, 36, false).unwrap();
                assert!(mask.width as i32 <= 3 * width, "{text}: {}", mask.width);
            }
        }
    }

    /// Half of an upright screen of 1080 pixels at 300 percent, and less.
    #[test]
    fn controls_that_do_not_fit_go_on_the_next_line() {
        assert_eq!(flow(LEAST).1, LINE + 2 * SPACE);
        for (width, lines) in [(LEAST, 1), (LEAST - 1, 2), (173, 2), (143, 3), (72, 5)] {
            let (placed, height) = flow(width);
            assert_eq!(height, lines * (LINE + SPACE) + SPACE, "{width}");
            for (i, (_, r)) in placed.iter().enumerate() {
                assert!(r.left >= 0 && r.right <= width && r.bottom < height);
                let apart = |(_, o): &(Control, RECT)| r.left >= o.right || r.top >= o.bottom;
                assert!(placed[..i].iter().all(apart));
            }
        }
    }

    #[test]
    fn zooming_out_never_enlarges() {
        let mut v = View::new(6000, 600);
        v.resize(300, 300);
        v.zoom(1., (150., 150.));
        let before = v.scale;
        v.resize(540, 300);
        v.zoom(-1., (270., 150.));
        assert!(v.scale <= before);
        v.zoom(1., (270., 150.));
        assert!(v.scale > before);
    }

    #[test]
    fn the_real_size_is_not_skipped() {
        let mut v = View::new(2000, 2000);
        v.resize(900, 900);
        for _ in 0..9 {
            v.zoom(1., v.centre());
            if v.percent() == 100 {
                return;
            }
        }
        panic!("skipped");
    }

    #[test]
    fn panning_stops_at_the_edges() {
        let mut v = View::new(1000, 100);
        v.resize(500, 500);
        v.scale_to(1., (250., 250.));
        v.pan(9999., 9999.);
        assert_eq!((v.content().left, v.content().top), (0, 200));
        v.pan(-9999., 0.);
        assert_eq!(v.content().right, 500);
    }

    #[test]
    fn what_shows_through_is_white_and_the_rest_is_ground() {
        let image = PinImage::from_vec(2, 1, vec![1, 2, 3, 255, 9, 9, 9, 0]).unwrap();
        let p = Picture::new(image, DARK);
        let mut v = p.view.get();
        v.resize(4, 1);
        let pixels = p.render(v, [7, 8, 9]).unwrap();
        let ground = [9, 8, 7, 255];
        // The pin renderer raises zero alpha to one to keep pixels clickable.
        let expected = [ground, [1, 2, 3, 255], [254, 254, 254, 255], ground].concat();
        assert_eq!(pixels, expected);
    }

    #[test]
    fn a_panned_picture_composites_only_the_visible_pixels_over_white() {
        let image =
            PinImage::from_vec(3, 1, vec![0, 0, 0, 255, 255, 128, 1, 128, 4, 5, 6, 255]).unwrap();
        let p = Picture::new(image, DARK);
        let mut v = p.view.get();
        v.resize(2, 3);
        v.scale_to(1., v.centre());
        v.pan(-10., 0.);
        let ground = [9, 8, 7, 255];
        let expected = [
            ground,
            ground,
            [255, 191, 128, 255],
            [4, 5, 6, 255],
            ground,
            ground,
        ];
        assert_eq!(p.render(v, [7, 8, 9]).unwrap(), expected.concat());
    }

    #[test]
    fn an_oversized_pane_reports_allocation_failure() {
        let image = PinImage::from_vec(1, 1, vec![0; 4]).unwrap();
        let p = Picture::new(image, DARK);
        let mut v = p.view.get();
        v.resize(i32::MAX, i32::MAX);
        assert!(matches!(p.render(v, [0; 3]), Err(Notice::OutOfMemory)));
    }

    #[test]
    fn marked_words_are_tinted_where_they_are() {
        let image = PinImage::from_vec(40, 20, vec![255; 40 * 20 * 4]).unwrap();
        let p = Picture::new(image, DARK);
        p.words.replace(vec![Area {
            left: 10.,
            top: 5.,
            right: 20.,
            bottom: 15.,
        }]);
        let mut v = p.view.get();
        v.resize(40, 20);
        let at = |pixels: &[u8], x: usize, y: usize| pixels[(y * 40 + x) * 4 + 2];
        assert_eq!(at(&p.render(v, [0; 3]).unwrap(), 15, 10), 255);
        p.marked.set(true);
        let pixels = p.render(v, [0; 3]).unwrap();
        assert!(at(&pixels, 15, 10) < 230 && at(&pixels, 15, 10) > 100);
        assert_eq!((at(&pixels, 5, 10), at(&pixels, 30, 10)), (255, 255));
    }
}
