//! The input window (01-launcher, with 03's actions, chip and confirm step): the input row with the brand logo,
//! the chip of what is attached and the input box, then the result lines.
//!
//! The window draws what its host says and decides nothing: each frame asks the host for the [`Scene`], and what
//! the person does is told to the host as an [`InputEvent`]. The host owns the session, places and sizes the native
//! window, and shows and hides it; the window is made hidden once and kept for the life of the program.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use ft_common::placement::LAUNCHER_SURFACE;
use ft_prefs_core::palette::Palette;
use gpui::{
    canvas, div, img, point, prelude::*, px, size, AnyElement, App, AsyncApp, Bounds, Context, DispatchPhase, Entity, FontWeight,
    Focusable, HighlightStyle, Hsla, ImageSource, KeyDownEvent, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, SharedString, StyledText,
    Subscription, Window, WindowBounds, WindowControlArea, WindowHandle, WindowKind, WindowOptions,
};

use crate::picture::Picture;
use crate::text_field::{FieldColours, TextField, TextFieldEvent};
use crate::theme::{self, Theme, GLYPH_FONT, UI_FONT};

/// The input row's height and a result line's, in logical units: 01's placement, which the host sizes the window by.
pub const INPUT_HEIGHT: f32 = LAUNCHER_SURFACE.input_height_dip as f32;
pub const LINE_HEIGHT: f32 = LAUNCHER_SURFACE.line_height_dip as f32;
/// The space left and right of the input row and of every line.
pub const MARGIN: f32 = 16.0;
/// An entry's icon and an action's glyph box.
pub const ICON: f32 = 32.0;
/// Where a line's texts start.
const TEXT_LEFT: f32 = 60.0;
/// The brand logo's side, and the gap after it and after the chip.
pub const LOGO: f32 = 28.0;
const GAP: f32 = 8.0;
/// The input box: its height and font.
const FIELD_HEIGHT: f32 = 32.0;
const FIELD_FONT: f32 = 20.0;
/// The input box's narrowest width with the logo beside it: ten characters of its font. A narrower window (a work
/// area narrower than the launcher, WIN-06) shows no logo.
const LOGO_MIN_FIELD: f32 = 10.0 * FIELD_FONT;
/// The chip: its widest box and the space inside it left and right of its label.
const CHIP_MAX: f32 = 160.0;
const CHIP_PAD: f32 = 8.0;
const NAME_FONT: f32 = 15.0;
const SMALL_FONT: f32 = 12.0;
const GLYPH_SIZE: f32 = 20.0;

/// A text and the characters to mark in it (01's REQ-51), by character index.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marked {
    pub text: String,
    pub marks: Vec<u32>,
}

impl Marked {
    pub fn plain(text: impl Into<String>) -> Marked {
        Marked { text: text.into(), marks: Vec::new() }
    }
}

/// One result line.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    /// A section's heading; empty for a section without one.
    Header(String),
    /// A text for the whole line: the empty state, the guide, a confirm step's question.
    Status(String),
    /// An entry: its icon (`None` draws the placeholder, REQ-25), its name, and under it the alias the match went
    /// through or the detail that tells same-named entries apart.
    Row { selected: bool, name: Marked, second: Option<Marked>, flag: Option<String>, icon: Option<Picture> },
    /// An action (03's REQ-304): a glyph of the system's icon font where an entry has its icon.
    Action { selected: bool, name: Marked, second: Option<Marked>, glyph: char },
}

/// What a frame showed that the host waits to hear about (03's REQ-311: a confirm step can be chosen only once it
/// was on screen): tokens the host gave with the [`Scene`], handed back in [`InputEvent::Presented`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub step: Option<u64>,
    pub front: Option<(u64, u8)>,
    /// A showing the host is timing: handed back with the first frame drawn after the window was shown.
    pub showing: Option<u64>,
}

impl Shown {
    fn any(&self) -> bool {
        self.step.is_some() || self.front.is_some() || self.showing.is_some()
    }
}

/// Everything one frame draws below and beside the input box.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub lines: Vec<Line>,
    /// The label of what is attached (03's REQ-329).
    pub chip: Option<String>,
    pub shown: Shown,
}

/// A key the window hands to the host instead of the input box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Enter,
    Escape,
    /// Backspace on an empty box with something attached (03's REQ-330).
    Backspace,
}

/// What the person did. Points are physical pixels from the window's top left.
#[derive(Clone, Debug, PartialEq)]
pub enum InputEvent {
    /// The committed text of the input box changed by the person's hand.
    TextChanged(String),
    Key { key: Key, composing: bool, held: bool },
    /// Alt+F4, which the host takes as it sees fit; the window is never closed by it.
    CloseKey { held: bool },
    /// The menu key or Shift+F10: the selected row's menu.
    RowMenuKey,
    /// Ctrl+M: the window's menu.
    WindowMenuKey,
    /// A paste key outside a composition; `files` is the host's own answer to [`InputHost::clipboard_offers_files`].
    /// With files the box pastes nothing; without, it pastes the clipboard's text itself.
    PasteKey { files: bool },
    LeftDown { x: i32, y: i32, double: bool },
    LeftUp { x: i32, y: i32 },
    RightUp { x: i32, y: i32 },
    /// A click on the brand logo.
    LogoClicked,
    /// A frame that drew these was put on the screen.
    Presented(Shown),
}

/// The other side of the window: the session and the system services.
pub trait InputHost {
    /// What to draw now, for a client area of this many physical pixels at this scale.
    fn scene(&self, width_px: i32, height_px: i32, scale: f32) -> Scene;
    /// Called from inside GPUI's handling of an input message: the host must not show, hide, move, size or
    /// activate a window before it returns (queue the event and act on it from its own message).
    fn event(&self, event: InputEvent);
    /// Whether a paste key would attach files (03's REQ-328).
    fn clipboard_offers_files(&self) -> bool;
    /// The brand logo for a box `side_px` physical pixels wide.
    fn logo(&self, side_px: u32) -> Option<Picture>;
}

/// What the host and the window both see, without either borrowing GPUI's state.
#[derive(Default)]
struct Shared {
    /// The committed text, as the window last had it.
    text: RefCell<String>,
    composing: Cell<bool>,
    /// A text the host wants in the box.
    pending_text: RefCell<Option<String>>,
    pending_palette: Cell<Option<Palette>>,
}

pub struct InputWindow {
    host: Rc<dyn InputHost>,
    shared: Rc<Shared>,
    field: Entity<TextField>,
    logo: Option<(u32, Picture)>,
    /// Something attached is shown: what Backspace on an empty box removes.
    chip: bool,
    _field_changes: Subscription,
}

/// The host's hold on the window. Main thread only.
#[derive(Clone)]
pub struct InputHandle {
    shared: Rc<Shared>,
    window: WindowHandle<InputWindow>,
    cx: AsyncApp,
    hwnd: isize,
}

impl InputHandle {
    /// The native window, for the host's placing, showing and hiding.
    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    /// The committed text of the input box.
    pub fn text(&self) -> String {
        self.shared.text.borrow().clone()
    }

    /// An input method holds uncommitted text in the box (01's REQ-54).
    pub fn composing(&self) -> bool {
        self.shared.composing.get()
    }

    /// Puts `text` in the box, caret at its end; no [`InputEvent::TextChanged`] comes back for it.
    pub fn set_text(&self, text: &str) {
        *self.shared.text.borrow_mut() = text.to_string();
        *self.shared.pending_text.borrow_mut() = Some(text.to_string());
        self.refresh();
    }

    /// The colours of every GPUI window from now on.
    pub fn set_palette(&self, palette: Palette) {
        self.shared.pending_palette.set(Some(palette));
        self.refresh();
    }

    /// Draws the window again: the host's scene changed. Safe from anywhere on the main thread: when GPUI is in the
    /// middle of a message, the redraw is asked for right after it.
    pub fn refresh(&self) {
        let window = self.window;
        let apply = move |cx: &mut AsyncApp| window.update(cx, |view, window, cx| view.apply_pending(window, cx)).is_ok();
        let mut cx = self.cx.clone();
        if !apply(&mut cx) {
            self.cx.spawn(async move |cx| {
                apply(cx);
            })
            .detach();
        }
    }
}

/// Makes the input window, hidden: a borderless tool window that stays on top and has no taskbar button (REQ-09).
/// GPUI opens windows from its own queue, so the window exists a moment later: `ready` gets the handle then, from
/// outside GPUI's state, and the host shows the window with the native handle whenever it is summoned.
pub fn open(cx: &mut App, host: Rc<dyn InputHost>, ready: impl FnOnce(gpui::Result<InputHandle>) + 'static) {
    let shared = Rc::new(Shared::default());
    let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(LAUNCHER_SURFACE.width_dip as f32), px(INPUT_HEIGHT + LINE_HEIGHT)));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: true,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    };
    let for_view = shared.clone();
    let opening = cx.open_window(options, move |window, cx| cx.new(|cx| InputWindow::new(host, for_view, window, cx)));
    cx.spawn(async move |cx| {
        let opened = opening.await.and_then(|window| {
            let hwnd = window.update(cx, |_, window, _| crate::native::hwnd(window))?;
            let hwnd = hwnd.ok_or_else(|| gpui::private::anyhow::anyhow!("the input window has no native handle"))?;
            Ok(InputHandle { shared, window, cx: cx.clone(), hwnd })
        });
        ready(opened);
    })
    .detach();
}

impl InputWindow {
    fn new(host: Rc<dyn InputHost>, shared: Rc<Shared>, window: &mut Window, cx: &mut Context<Self>) -> InputWindow {
        let field = cx.new(|cx| TextField::new("", px(FIELD_FONT), cx));
        window.focus(&field.focus_handle(cx), cx);
        let changes = cx.subscribe(&field, |this: &mut InputWindow, field, _: &TextFieldEvent, cx| {
            let (text, composing) = {
                let f = field.read(cx);
                (f.committed(), f.composing())
            };
            this.shared.composing.set(composing);
            let changed = *this.shared.text.borrow() != text;
            if changed {
                *this.shared.text.borrow_mut() = text.clone();
                this.host.event(InputEvent::TextChanged(text));
            }
        });
        InputWindow { host, shared, field, logo: None, chip: false, _field_changes: changes }
    }

    /// Takes what the host left in the shared state, then draws again.
    fn apply_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.shared.pending_text.borrow_mut().take() {
            self.field.update(cx, |f, cx| f.set_text(&text, cx));
            self.shared.composing.set(false);
            window.focus(&self.field.focus_handle(cx), cx);
        }
        if let Some(palette) = self.shared.pending_palette.take() {
            theme::set(cx, palette);
        }
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let (composing, empty) = {
            let f = self.field.read(cx);
            (f.composing(), f.text().is_empty())
        };
        self.shared.composing.set(composing);
        let m = event.keystroke.modifiers;
        let held = event.is_held;
        let key = match event.keystroke.key.as_str() {
            "up" => Some(Key::Up),
            "down" => Some(Key::Down),
            "enter" => Some(Key::Enter),
            "escape" => Some(Key::Escape),
            _ => None,
        };
        if let Some(key) = key {
            // During a composition the key is the input method's (REQ-54): the host is told so, and the key goes on.
            self.host.event(InputEvent::Key { key, composing, held });
            if !composing {
                cx.stop_propagation();
            }
            return;
        }
        match event.keystroke.key.as_str() {
            "backspace" if empty && self.chip && !composing && !m.control && !m.alt && !held => {
                self.host.event(InputEvent::Key { key: Key::Backspace, composing: false, held: false });
            }
            "f4" if m.alt => self.host.event(InputEvent::CloseKey { held }),
            "menu" => self.host.event(InputEvent::RowMenuKey),
            "f10" if m.shift => self.host.event(InputEvent::RowMenuKey),
            "m" if m.control && !m.shift && !m.alt => self.host.event(InputEvent::WindowMenuKey),
            "v" if m.control && !m.shift && !m.alt && !composing => return self.paste_key(cx),
            "insert" if m.shift && !m.control && !m.alt && !composing => return self.paste_key(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// A paste key: files on the clipboard are the host's to attach; text is the box's own.
    fn paste_key(&mut self, cx: &mut Context<Self>) {
        let files = self.host.clipboard_offers_files();
        self.host.event(InputEvent::PasteKey { files });
        if files {
            cx.stop_propagation();
        }
    }

    fn logo_for(&mut self, scale: f32) -> Option<Picture> {
        let side = (LOGO * scale).round().max(1.0) as u32;
        if self.logo.as_ref().map(|(s, _)| *s) != Some(side) {
            self.logo = self.host.logo(side).map(|p| (side, p));
        }
        self.logo.as_ref().map(|(_, p)| p.clone())
    }
}

/// Byte ranges of the marked characters, neighbours joined.
fn mark_ranges(text: &str, marks: &[u32]) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for (i, (at, c)) in text.char_indices().enumerate() {
        if marks.contains(&(i as u32)) {
            match ranges.last_mut() {
                Some(last) if last.end == at => last.end = at + c.len_utf8(),
                _ => ranges.push(at..at + c.len_utf8()),
            }
        }
    }
    ranges
}

/// A one-line text with its marked characters bold and in `mark`.
fn marked_text(m: &Marked, mark: Hsla) -> StyledText {
    let style = HighlightStyle { color: Some(mark), font_weight: Some(FontWeight::BOLD), ..Default::default() };
    let one_line: String = m.text.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
    let ranges = mark_ranges(&one_line, &m.marks);
    StyledText::new(SharedString::from(one_line)).with_highlights(ranges.into_iter().map(|r| (r, style)))
}

/// The name and, under it, the second text of an entry or action line.
fn texts(name: &Marked, flag: Option<&str>, second: Option<&Marked>, fg: Hsla, sec: Hsla, mark: Hsla) -> impl IntoElement {
    let mut shown = name.clone();
    if let Some(f) = flag {
        shown.text.push_str("  ");
        shown.text.push_str(f);
    }
    div()
        .flex()
        .flex_col()
        .justify_center()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .child(div().text_size(px(NAME_FONT)).line_height(px(21.0)).text_color(fg).whitespace_nowrap().overflow_hidden().child(marked_text(&shown, mark)))
        .children(second.map(|s| div().text_size(px(SMALL_FONT)).line_height(px(17.0)).text_color(sec).whitespace_nowrap().overflow_hidden().child(marked_text(s, mark))))
}

fn line(line: &Line, t: &Theme) -> AnyElement {
    let base = || div().w_full().h(px(LINE_HEIGHT)).flex_none().overflow_hidden();
    let colours = |selected: bool| -> (Hsla, Hsla, Hsla) {
        if selected {
            (t.selected_text.into(), t.selected_text.into(), t.selected_text.into())
        } else {
            (t.text.into(), t.mark.into(), t.secondary.into())
        }
    };
    let picked = |selected: bool| base().flex().flex_row().items_center().pl(px(MARGIN)).pr(px(MARGIN)).when(selected, |d| d.bg(t.selected_background));
    match line {
        Line::Header(text) => base()
            .flex()
            .items_end()
            .pl(px(MARGIN))
            .pr(px(MARGIN))
            .pb(px(6.0))
            .text_size(px(SMALL_FONT))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.secondary)
            .child(SharedString::from(text.clone()))
            .into_any_element(),
        Line::Status(text) => base()
            .flex()
            .items_center()
            .pl(px(MARGIN))
            .pr(px(MARGIN))
            .text_size(px(NAME_FONT))
            .text_color(t.secondary)
            .whitespace_nowrap()
            .child(SharedString::from(text.clone()))
            .into_any_element(),
        Line::Row { selected, name, second, flag, icon } => {
            let (fg, mark, sec) = colours(*selected);
            let picture = match icon {
                Some(p) => img(ImageSource::Render(p.0.clone())).size(px(ICON)).flex_none().into_any_element(),
                None => div().size(px(ICON)).flex_none().bg(t.placeholder).into_any_element(),
            };
            picked(*selected)
                .child(picture)
                .child(div().w(px(TEXT_LEFT - MARGIN - ICON)).flex_none())
                .child(texts(name, flag.as_deref(), second.as_ref(), fg, sec, mark))
                .into_any_element()
        }
        Line::Action { selected, name, second, glyph } => {
            let (fg, mark, sec) = colours(*selected);
            picked(*selected)
                .child(
                    div()
                        .size(px(ICON))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(GLYPH_FONT)
                        .text_size(px(GLYPH_SIZE))
                        .text_color(sec)
                        .child(SharedString::from(glyph.to_string())),
                )
                .child(div().w(px(TEXT_LEFT - MARGIN - ICON)).flex_none())
                .child(texts(name, None, second.as_ref(), fg, sec, mark))
                .into_any_element()
        }
    }
}

impl Render for InputWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::of(cx);
        let scale = window.scale_factor();
        let client = window.viewport_size();
        let to_px = move |v: Pixels| (f32::from(v) * scale).round() as i32;
        let scene = self.host.scene(to_px(client.width), to_px(client.height), scale);
        self.chip = scene.chip.is_some();
        if scene.shown.any() {
            // The next frame starts after this one was put on the screen.
            let (host, shown) = (self.host.clone(), scene.shown);
            window.on_next_frame(move |_, _| host.event(InputEvent::Presented(shown)));
        }
        let width = f32::from(client.width);
        let with_logo = width - 2.0 * MARGIN - (LOGO + GAP) >= LOGO_MIN_FIELD;
        let logo = if with_logo { self.logo_for(scale) } else { None };

        let mouse_host = self.host.clone();
        let mouse = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let at = move |p: gpui::Point<Pixels>| (to_px(p.x), to_px(p.y));
                let host = mouse_host.clone();
                window.on_mouse_event(move |e: &MouseDownEvent, phase, _, _| {
                    if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                        let (x, y) = at(e.position);
                        host.event(InputEvent::LeftDown { x, y, double: e.click_count >= 2 && e.click_count.is_multiple_of(2) });
                    }
                });
                let host = mouse_host.clone();
                window.on_mouse_event(move |e: &MouseUpEvent, phase, _, _| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let (x, y) = at(e.position);
                    match e.button {
                        MouseButton::Left => host.event(InputEvent::LeftUp { x, y }),
                        MouseButton::Right => host.event(InputEvent::RightUp { x, y }),
                        _ => {}
                    }
                });
            },
        )
        .absolute()
        .size_full();

        let field_colours =
            FieldColours { text: t.text.into(), placeholder: t.secondary.into(), selection: Hsla::from(t.selected_background).opacity(0.45), caret: t.text.into() };
        let logo_host = self.host.clone();
        let input_row = div()
            .relative()
            .w_full()
            .h(px(INPUT_HEIGHT))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .pl(px(MARGIN))
            .pr(px(MARGIN))
            .border_b_1()
            .border_color(t.border)
            // The row outside the box, the chip and the logo moves the window (REQ-11).
            .child(div().absolute().top_0().left_0().size_full().window_control_area(WindowControlArea::Drag))
            .children(logo.map(|p| {
                div()
                    .id("ft-logo")
                    .flex_none()
                    .mr(px(GAP))
                    .occlude()
                    .cursor_pointer()
                    .on_click(move |_, _, _| logo_host.event(InputEvent::LogoClicked))
                    .child(img(ImageSource::Render(p.0.clone())).size(px(LOGO)))
            }))
            .children(scene.chip.as_ref().map(|label| {
                div()
                    .flex_none()
                    .mr(px(GAP))
                    .occlude()
                    .h(px(FIELD_HEIGHT - 8.0))
                    .max_w(px(CHIP_MAX))
                    .px(px(CHIP_PAD))
                    .flex()
                    .items_center()
                    .bg(t.placeholder)
                    .border_1()
                    .border_color(t.border)
                    .text_size(px(SMALL_FONT))
                    .text_color(t.text)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(SharedString::from(label.clone()))
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(FIELD_HEIGHT))
                    .flex()
                    .items_center()
                    .occlude()
                    .text_size(px(FIELD_FONT))
                    .line_height(px(FIELD_HEIGHT - 4.0))
                    .child(TextField::element(&self.field, field_colours, cx)),
            );

        div()
            .id("ft-input-window")
            .key_context("FtInputWindow")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(t.background)
            .border_1()
            .border_color(t.border)
            .font_family(UI_FONT)
            .text_color(t.text)
            .capture_key_down(cx.listener(Self::on_key))
            .child(mouse)
            .child(input_row)
            .children(scene.lines.iter().map(|l| line(l, &t)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use ft_launcher_core::catalog::{CatalogBuilder, LaunchTarget, ScanOutcome, SOURCES};
    use ft_launcher_core::placement::{Dpi, MonitorInfo, PlaceInput, RectPx};
    use ft_launcher_core::session::{self, Command, Effect, Event, LaunchRequest, Session};
    use ft_launcher_core::settings::Settings;
    use ft_launcher_core::user::UserData;
    use gpui::TestAppContext;

    /// The host of the tests: 01's session itself, with what it asked for kept as it came. It draws rows and
    /// status lines only, which is all these tests look at.
    struct SessionHost {
        session: RefCell<Session>,
        now: Cell<u64>,
        effects: RefCell<Vec<Effect>>,
    }

    impl SessionHost {
        /// A session with every source scanned and these user items, summoned.
        fn summoned(items: &[&str]) -> Rc<SessionHost> {
            let bounds = RectPx { left: 0, top: 0, right: 1920, bottom: 1080 };
            let monitors = vec![MonitorInfo { primary: true, bounds, work: RectPx { bottom: 1032, ..bounds }, dpi: Dpi(96) }];
            let host = Rc::new(SessionHost {
                session: RefCell::new(Session::new(Settings::default(), UserData::default(), monitors)),
                now: Cell::new(0),
                effects: RefCell::new(Vec::new()),
            });
            let mut catalog = CatalogBuilder::new();
            for source in SOURCES {
                catalog.apply(source, ScanOutcome::Ok(Vec::new()));
            }
            host.tell(Event::CatalogReady(std::sync::Arc::new(catalog.build())));
            for path in items {
                host.tell(Event::Command(Command::AddUserItem { path: (*path).into(), is_dir: false }));
            }
            host.tell(Event::Hotkey { focused: false, at: PlaceInput { pointer_monitor: 0, foreground_monitor: 0 } });
            host.effects.borrow_mut().clear();
            host
        }

        fn tell(&self, event: Event) {
            self.now.set(self.now.get() + 1);
            let effects = self.session.borrow_mut().handle(self.now.get(), event);
            self.effects.borrow_mut().extend(effects);
        }

        /// What the session asked for since the last call.
        fn asked(&self) -> Vec<Effect> {
            std::mem::take(&mut *self.effects.borrow_mut())
        }

        /// The names of the rows drawn, the selected one in brackets.
        fn rows(&self) -> Vec<String> {
            let rows = self.scene(640, 400, 1.0).lines.into_iter().filter_map(|l| match l {
                Line::Row { selected: true, name, .. } => Some(format!("[{}]", name.text)),
                Line::Row { name, .. } => Some(name.text),
                _ => None,
            });
            rows.collect()
        }
    }

    impl InputHost for SessionHost {
        fn scene(&self, _: i32, _: i32, _: f32) -> Scene {
            let s = self.session.borrow();
            let view = s.view();
            let lines = view.lines.iter().enumerate().map(|(at, line)| match line {
                session::Line::Row(i) => Line::Row {
                    selected: view.pick_at_line(at) == view.selected,
                    name: Marked { text: view.rows[*i].entry.name.display.to_string(), marks: view.rows[*i].highlights.clone() },
                    second: None,
                    flag: None,
                    icon: None,
                },
                other => Line::Status(format!("{other:?}")),
            });
            Scene { lines: lines.collect(), chip: None, shown: Shown::default() }
        }

        fn event(&self, event: InputEvent) {
            match event {
                InputEvent::TextChanged(text) => self.tell(Event::TextChanged(text)),
                InputEvent::Key { key, composing, held } => {
                    let key = match key {
                        Key::Up => session::Key::Up,
                        Key::Down => session::Key::Down,
                        Key::Enter => session::Key::Enter,
                        Key::Escape => session::Key::Escape,
                        Key::Backspace => session::Key::Backspace,
                    };
                    self.tell(Event::KeyMade { key, composing, held, made: self.now.get() as u32 });
                }
                _ => {}
            }
        }

        fn clipboard_offers_files(&self) -> bool {
            false
        }

        fn logo(&self, _: u32) -> Option<Picture> {
            None
        }
    }

    /// The window as the program makes it, in a test window: its host, what the host shares with it, and the view.
    fn window(cx: &mut TestAppContext, host: &Rc<SessionHost>) -> (Rc<Shared>, Entity<InputWindow>, gpui::AnyWindowHandle) {
        cx.update(|cx| {
            theme::install(cx);
            crate::text_field::bind_keys(cx);
        });
        let shared = Rc::new(Shared::default());
        let (for_view, for_host) = (shared.clone(), host.clone() as Rc<dyn InputHost>);
        let window = cx.add_window(move |window, cx| InputWindow::new(for_host, for_view, window, cx));
        cx.run_until_parked();
        let view = window.root(cx).expect("the window's view");
        (shared, view, window.into())
    }

    /// What the host's `InputHandle::set_text` does, without a native window.
    fn set_text(cx: &mut TestAppContext, shared: &Rc<Shared>, view: &Entity<InputWindow>, window: gpui::AnyWindowHandle, text: &str) {
        *shared.text.borrow_mut() = text.to_string();
        *shared.pending_text.borrow_mut() = Some(text.to_string());
        cx.update_window(window, |_, window, cx| view.update(cx, |v, cx| v.apply_pending(window, cx))).expect("the window is there");
        cx.run_until_parked();
    }

    /// Typed text reaches the session as it is typed, the rows it finds are drawn with the first selected, the down
    /// key moves the selection, and Enter asks to open the selected entry (01's REQ-12, REQ-67, REQ-70).
    #[gpui::test]
    fn typing_finds_rows_and_enter_opens_the_selected_one(cx: &mut TestAppContext) {
        let host = SessionHost::summoned(&[r"C:\Tools\notes.exe", r"C:\Tools\notebook.exe", r"C:\Tools\paint.exe"]);
        let (shared, _view, window) = window(cx, &host);
        cx.simulate_keystrokes(window, "n o t e");
        assert_eq!(*shared.text.borrow(), "note");
        assert_eq!(host.session.borrow().text(), "note", "the session has every character");
        let rows = host.rows();
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert!(rows[0].starts_with('['), "the first row is selected: {rows:?}");
        assert_eq!(host.asked().iter().filter(|e| matches!(e, Effect::Launch { .. })).count(), 0, "typing opens nothing");

        cx.simulate_keystrokes(window, "down");
        let moved = host.rows();
        assert!(moved[1].starts_with('[') && !moved[0].starts_with('['), "the second row is selected: {moved:?}");
        let second = moved[1].trim_matches(|c| c == '[' || c == ']').to_string();

        cx.simulate_keystrokes(window, "enter");
        let asked = host.asked();
        let opened: Vec<&LaunchRequest> = asked.iter().filter_map(|e| if let Effect::Launch { request, .. } = e { Some(request) } else { None }).collect();
        assert_eq!(opened.len(), 1, "{asked:?}");
        let LaunchRequest::Open(LaunchTarget::ShellFile { file, .. }) = opened[0] else { panic!("{:?}", opened[0]) };
        assert!(file.to_lowercase().contains(&second.to_lowercase()), "the selected entry is the one opened: {file} for {second}");
        assert_eq!(*shared.text.borrow(), "note", "Enter is not typed into the box");
    }

    /// Esc with text clears the box and keeps the window; Esc on an empty box asks to hide it (01's REQ-04).
    #[gpui::test]
    fn escape_clears_then_hides(cx: &mut TestAppContext) {
        let host = SessionHost::summoned(&[r"C:\Tools\notes.exe"]);
        let (shared, view, window) = window(cx, &host);
        cx.simulate_keystrokes(window, "n o");
        assert_eq!(host.rows(), ["[notes.exe]"]);
        host.asked();

        cx.simulate_keystrokes(window, "escape");
        let asked = host.asked();
        assert!(asked.contains(&Effect::SetText(String::new())), "{asked:?}");
        assert!(!asked.iter().any(|e| matches!(e, Effect::Hide { .. })), "the first Esc does not hide: {asked:?}");
        set_text(cx, &shared, &view, window, "");
        assert_eq!(view.read_with(cx, |v, cx| v.field.read(cx).text().to_string()), "");
        assert_eq!(host.session.borrow().text(), "");
        assert_eq!(host.asked(), [], "a text the host puts in the box is not told back to it");

        cx.simulate_keystrokes(window, "escape");
        let asked = host.asked();
        assert!(asked.iter().any(|e| matches!(e, Effect::Hide { .. })), "{asked:?}");
        assert!(!host.session.borrow().visible());
    }

    #[test]
    fn marks_become_joined_byte_ranges() {
        assert_eq!(mark_ranges("微信", &[0, 1]), vec![0..6]);
        assert_eq!(mark_ranges("Visual Studio Code", &[0, 7, 14]), vec![0..1, 7..8, 14..15]);
        assert_eq!(mark_ranges("QQ音乐", &[0, 1, 2, 3]), vec![0..8]);
        assert_eq!(mark_ranges("abc", &[9]), Vec::<Range<usize>>::new());
    }
}
