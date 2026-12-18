//! The management centre (04-preferences' settings centre, grown into one window for every function): a narrow rail of
//! icons on the far left, one function each, with the avatar under them; beside it the function shown, with a column
//! of its pages when it has more than one.
//!
//! As the input window, this window draws what its host says and decides nothing. A page is a list of plain
//! [`Item`]s: texts, switches, choices, text fields, lists, buttons. Each frame asks the host for the [`Scene`]; what
//! the person does goes back as an [`Event`]. The host places, shows and hides the native window; the window is made
//! hidden once and kept for the life of the program.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    div, img, point, prelude::*, px, size, uniform_list, AnyElement, App, AsyncApp, Bounds, Context, Div, Entity, ExternalPaths, FontWeight,
    Focusable, Hsla, ImageSource, KeyDownEvent, ScrollHandle, ScrollStrategy, SharedString, Stateful, Subscription, TitlebarOptions,
    UniformListScrollHandle, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions,
};

use crate::picture::Picture;
use crate::text_field::{FieldColours, TextField, TextFieldEvent};
use crate::theme::{Theme, GLYPH_FONT, UI_FONT};

/// The rail's width and the height of one of its icons, in logical units.
pub const RAIL: f32 = 64.0;
pub const RAIL_ITEM: f32 = 60.0;
/// The column of a function's pages: its width and a row's height.
pub const TABS: f32 = 148.0;
pub const TAB_ITEM: f32 = 34.0;
/// The space around the page.
pub const PAGE_PAD: f32 = 24.0;
/// The avatar's side.
pub const AVATAR: f32 = 36.0;
/// The window's size when first shown, and its smallest.
pub const DEFAULT_SIZE: (f32, f32) = (920.0, 640.0);
pub const MIN_SIZE: (f32, f32) = (640.0, 420.0);

const FONT: f32 = 14.0;
const SMALL: f32 = 12.0;
const LINE: f32 = 22.0;
const CONTROL: f32 = 30.0;
const ROW: f32 = 30.0;
const ROW_TWO: f32 = 46.0;
const FIELD_WIDTH: f32 = 240.0;

/// What names a control of a page to the host.
pub type Id = u32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Text,
    /// A note: a range, a hint, a readout.
    Secondary,
    /// Why something was refused.
    Warning,
}

/// One option of a [`Item::Choice`]; `swatch` draws a dot of that colour before the label.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Opt {
    pub label: String,
    pub swatch: Option<(u8, u8, u8)>,
}

impl Opt {
    pub fn plain(label: impl Into<String>) -> Opt {
        Opt { label: label.into(), swatch: None }
    }
}

/// One row of a [`Item::List`]: its text, a second line under it (two-line lists), and a mark after the text that
/// is never cut.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub first: String,
    pub second: String,
    pub mark: String,
}

impl Row {
    pub fn plain(first: impl Into<String>) -> Row {
        Row { first: first.into(), ..Row::default() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    pub id: Id,
    pub label: String,
    pub enabled: bool,
}

impl Button {
    pub fn new(id: Id, label: impl Into<String>) -> Button {
        Button { id, label: label.into(), enabled: true }
    }
}

/// One thing on a page, top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// A block's title.
    Heading(String),
    /// A text that wraps; an empty one takes no room.
    Text { text: String, tone: Tone },
    /// Space between blocks.
    Gap,
    Switch { id: Id, label: String, on: bool },
    /// One of a few options, all shown.
    Choice { id: Id, label: String, options: Vec<Opt>, selected: Option<usize> },
    /// A one-line text field. The window puts `value` in it when it is made and whenever `epoch` changes; what the
    /// person types in between stays (the host hears it as [`Event::Typed`]). `hint` stands beside it.
    Field { id: Id, label: String, value: String, epoch: u32, placeholder: String, hint: String, wide: bool },
    /// A hotkey field: a click (or Enter on it) is [`Event::Click`]; the host records the keys itself.
    Hotkey { id: Id, label: String, text: String, recording: bool },
    Buttons(Vec<Button>),
    /// A list with its own scrolling, `visible` rows high. With no row it shows `empty`.
    List { id: Id, rows: Vec<Row>, selected: Option<usize>, visible: u8, two_lines: bool, empty: String },
    /// A text to read, in a box `rows` lines high that scrolls.
    Box { text: String, rows: u8 },
}

/// One function on the rail: a glyph of the system's icon font and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rail {
    pub glyph: char,
    pub label: String,
    pub selected: bool,
}

/// One page of the function shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub label: String,
    pub selected: bool,
}

/// Everything one frame draws.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scene {
    pub rail: Vec<Rail>,
    /// The pages of the function shown; none when it has one page only.
    pub tabs: Vec<Tab>,
    /// Which page this is: text fields and scroll positions belong to one page and go with it.
    pub page: u32,
    pub title: String,
    pub items: Vec<Item>,
}

/// What the person did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Rail(usize),
    Tab(usize),
    Avatar,
    /// A switch, a button or a hotkey field.
    Click(Id),
    /// Option `usize` of a choice.
    Choose(Id, usize),
    /// Row `usize` of a list.
    Select(Id, usize),
    /// The committed text of a field, after the person changed it.
    Typed(Id, String),
    /// Enter in a field, outside a composition.
    Enter(Id),
    /// Esc in a field, outside a composition.
    Escape(Id),
    /// A field lost the keyboard.
    Blur(Id),
    /// Files or folders dropped on the page.
    Dropped(Vec<String>),
}

/// The other side of the window.
pub trait CentreHost {
    /// What to draw now.
    fn scene(&self) -> Rc<Scene>;
    /// Called from inside GPUI's handling of an input message: the host must not show, hide, move, size or
    /// activate a window, or open a dialog, before it returns (queue the event and act on it from its own message).
    fn event(&self, event: Event);
    /// The avatar for a box `side_px` physical pixels wide.
    fn avatar(&self, side_px: u32) -> Option<Picture>;
}

struct FieldSlot {
    field: Entity<TextField>,
    epoch: u32,
    _listeners: [Subscription; 2],
}

pub struct Centre {
    host: Rc<dyn CentreHost>,
    page: u32,
    fields: HashMap<Id, FieldSlot>,
    lists: HashMap<Id, (UniformListScrollHandle, Option<usize>)>,
    scroll: ScrollHandle,
    avatar: Option<(u32, Picture)>,
}

/// The host's hold on the window. Main thread only.
#[derive(Clone)]
pub struct CentreHandle {
    window: WindowHandle<Centre>,
    cx: AsyncApp,
    hwnd: isize,
}

impl CentreHandle {
    /// The native window, for the host's placing, showing and hiding.
    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    /// Draws the window again: the host's scene changed. Safe from anywhere on the main thread: when GPUI is in the
    /// middle of a message, the redraw is asked for right after it.
    pub fn refresh(&self) {
        let window = self.window;
        let apply = move |cx: &mut AsyncApp| window.update(cx, |_, _, cx| cx.notify()).is_ok();
        let mut cx = self.cx.clone();
        if !apply(&mut cx) {
            self.cx
                .spawn(async move |cx| {
                    apply(cx);
                })
                .detach();
        }
    }
}

/// Makes the management centre, hidden: an ordinary window with the system's title bar (04's REQ-402). As the input
/// window, it exists a moment later: `ready` gets the handle then, and the host shows the window with the native
/// handle. A close asked of it is the host's to take (the window is never closed by GPUI).
pub fn open(cx: &mut App, host: Rc<dyn CentreHost>, title: &str, ready: impl FnOnce(gpui::Result<CentreHandle>) + 'static) {
    let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(DEFAULT_SIZE.0), px(DEFAULT_SIZE.1)));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions { title: Some(SharedString::from(title.to_string())), appears_transparent: false, traffic_light_position: None }),
        focus: false,
        show: false,
        kind: WindowKind::Normal,
        is_movable: true,
        is_resizable: true,
        is_minimizable: true,
        window_min_size: Some(size(px(MIN_SIZE.0), px(MIN_SIZE.1))),
        ..Default::default()
    };
    let opening = cx.open_window(options, move |window, cx| {
        window.on_window_should_close(cx, |_, _| false);
        cx.new(|_| Centre::new(host))
    });
    cx.spawn(async move |cx| {
        let opened = opening.await.and_then(|window| {
            let hwnd = window.update(cx, |_, window, _| crate::native::hwnd(window))?;
            let hwnd = hwnd.ok_or_else(|| gpui::private::anyhow::anyhow!("the management centre has no native handle"))?;
            Ok(CentreHandle { window, cx: cx.clone(), hwnd })
        });
        ready(opened);
    })
    .detach();
}

/// The colours one frame draws with.
#[derive(Clone, Copy)]
struct Look {
    t: Theme,
    accent: Hsla,
    on_accent: Hsla,
    hover: Hsla,
    panel: Hsla,
}

impl Look {
    fn of(t: Theme) -> Look {
        Look {
            t,
            accent: t.selected_background.into(),
            on_accent: t.selected_text.into(),
            hover: Hsla::from(t.text).opacity(0.08),
            panel: Hsla::from(t.text).opacity(0.04),
        }
    }
}

fn shared(text: &str) -> SharedString {
    SharedString::from(text.to_string())
}

/// A control the Tab key stops at and a click (or Enter, or Space) acts on.
fn pressable(id: (&'static str, usize), look: &Look, act: impl Fn(&mut App) + 'static) -> Stateful<Div> {
    let accent = look.accent;
    div().id(id).tab_index(0).cursor_pointer().focus_visible(move |s| s.border_color(accent)).on_click(move |_, _, cx| act(cx))
}

impl Centre {
    pub fn new(host: Rc<dyn CentreHost>) -> Centre {
        Centre { host, page: u32::MAX, fields: HashMap::new(), lists: HashMap::new(), scroll: ScrollHandle::new(), avatar: None }
    }

    /// Every field of the scene exists and holds what the host last put in it.
    fn sync_fields(&mut self, scene: &Scene, window: &mut Window, cx: &mut Context<Self>) {
        for item in &scene.items {
            let Item::Field { id, value, epoch, placeholder, .. } = item else { continue };
            let id = *id;
            match self.fields.get_mut(&id) {
                Some(slot) => {
                    if slot.epoch != *epoch {
                        slot.epoch = *epoch;
                        slot.field.update(cx, |f, cx| f.set_text(value, cx));
                    }
                }
                None => {
                    let field = cx.new(|cx| {
                        let mut f = TextField::new(shared(placeholder), px(FONT), cx).tab_stop();
                        f.set_text(value, cx);
                        f
                    });
                    let host = self.host.clone();
                    let typed = cx.subscribe(&field, move |_: &mut Centre, field, _: &TextFieldEvent, cx| {
                        host.event(Event::Typed(id, field.read(cx).committed()));
                    });
                    let host = self.host.clone();
                    let focus = field.focus_handle(cx);
                    let blur = cx.on_blur(&focus, window, move |_: &mut Centre, _, _| host.event(Event::Blur(id)));
                    self.fields.insert(id, FieldSlot { field, epoch: *epoch, _listeners: [typed, blur] });
                }
            }
        }
    }

    fn avatar_for(&mut self, scale: f32) -> Option<Picture> {
        let side = (AVATAR * scale).round().max(1.0) as u32;
        if self.avatar.as_ref().map(|(s, _)| *s) != Some(side) {
            self.avatar = self.host.avatar(side).map(|p| (side, p));
        }
        self.avatar.as_ref().map(|(_, p)| p.clone())
    }

    fn rail(&mut self, scene: &Scene, look: &Look, scale: f32) -> impl IntoElement {
        let t = look.t;
        let avatar = self.avatar_for(scale);
        let host = self.host.clone();
        let icons = scene.rail.iter().enumerate().map(|(i, r)| {
            let host = self.host.clone();
            pressable(("ft-rail", i), look, move |_| host.event(Event::Rail(i)))
                .w_full()
                .h(px(RAIL_ITEM))
                .flex_none()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(2.0))
                .border_1()
                .border_color(gpui::transparent_black())
                .when(r.selected, |d| d.bg(look.accent).text_color(look.on_accent))
                .when(!r.selected, |d| d.text_color(t.secondary).hover(|s| s.bg(look.hover)))
                .child(div().font_family(GLYPH_FONT).text_size(px(20.0)).line_height(px(24.0)).child(SharedString::from(r.glyph.to_string())))
                .child(div().text_size(px(11.0)).line_height(px(14.0)).whitespace_nowrap().child(shared(&r.label)))
        });
        div()
            .w(px(RAIL))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(look.panel)
            .border_r_1()
            .border_color(t.border)
            .children(icons)
            .child(div().flex_1())
            .child(
                pressable(("ft-avatar", 0), look, move |_| host.event(Event::Avatar))
                    .w_full()
                    .h(px(RAIL_ITEM))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .hover(|s| s.bg(look.hover))
                    .child(match avatar {
                        Some(p) => img(ImageSource::Render(p.0.clone())).size(px(AVATAR)).rounded_full().into_any_element(),
                        None => div().size(px(AVATAR)).rounded_full().bg(t.placeholder).into_any_element(),
                    }),
            )
    }

    fn tabs(&self, scene: &Scene, look: &Look) -> Option<impl IntoElement> {
        if scene.tabs.is_empty() {
            return None;
        }
        let t = look.t;
        let rows = scene.tabs.iter().enumerate().map(|(i, tab)| {
            let host = self.host.clone();
            pressable(("ft-tab", i), look, move |_| host.event(Event::Tab(i)))
                .h(px(TAB_ITEM))
                .flex_none()
                .flex()
                .items_center()
                .px(px(12.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(gpui::transparent_black())
                .whitespace_nowrap()
                .when(tab.selected, |d| d.bg(look.accent).text_color(look.on_accent))
                .when(!tab.selected, |d| d.text_color(t.text).hover(|s| s.bg(look.hover)))
                .child(shared(&tab.label))
        });
        Some(div().w(px(TABS)).h_full().flex_none().flex().flex_col().gap(px(2.0)).p(px(8.0)).border_r_1().border_color(t.border).children(rows))
    }

    fn label(text: &str, look: &Look) -> Option<Div> {
        (!text.is_empty()).then(|| div().text_color(look.t.text).child(shared(text)))
    }

    fn item(&mut self, at: usize, scene: &Rc<Scene>, look: &Look, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = look.t;
        let host = self.host.clone();
        let made = match &scene.items[at] {
            Item::Heading(text) => div().pt(px(4.0)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(shared(text)).into_any_element(),
            Item::Text { text, tone } => {
                if text.is_empty() {
                    return None;
                }
                let colour = match tone {
                    Tone::Text => t.text,
                    Tone::Secondary => t.secondary,
                    Tone::Warning => t.warning,
                };
                div().w_full().text_color(colour).child(shared(text)).into_any_element()
            }
            Item::Gap => div().h(px(10.0)).flex_none().into_any_element(),
            Item::Switch { id, label, on } => {
                let (id, on) = (*id, *on);
                let knob = div().size(px(14.0)).rounded_full().bg(if on { look.on_accent } else { Hsla::from(t.background) });
                let track = div()
                    .w(px(36.0))
                    .h(px(20.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .px(px(3.0))
                    .rounded_full()
                    .border_1()
                    .border_color(if on { look.accent } else { Hsla::from(t.secondary) })
                    .bg(if on { look.accent } else { Hsla::from(t.secondary) })
                    .when(on, |d| d.justify_end())
                    .child(knob);
                pressable(("ft-switch", id as usize), look, move |_| host.event(Event::Click(id)))
                    .min_h(px(CONTROL))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .child(track)
                    .child(div().text_color(t.text).child(shared(label)))
                    .into_any_element()
            }
            Item::Choice { id, label, options, selected } => {
                let id = *id;
                let pills = options.iter().enumerate().map(|(i, o)| {
                    let host = host.clone();
                    let chosen = *selected == Some(i);
                    pressable(("ft-choice", (id as usize) << 8 | i), look, move |_| host.event(Event::Choose(id, i)))
                        .h(px(CONTROL))
                        .flex_none()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .px(px(12.0))
                        .rounded(px(4.0))
                        .border_1()
                        .whitespace_nowrap()
                        .when(chosen, |d| d.bg(look.accent).border_color(look.accent).text_color(look.on_accent))
                        .when(!chosen, |d| d.border_color(t.border).text_color(t.text).hover(|s| s.bg(look.hover)))
                        .children(o.swatch.map(|(r, g, b)| {
                            div().size(px(12.0)).flex_none().rounded_full().border_1().border_color(t.border).bg(gpui::rgb(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)))
                        }))
                        .child(shared(&o.label))
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .children(Self::label(label, look))
                    .child(div().flex().flex_row().flex_wrap().gap(px(6.0)).children(pills))
                    .into_any_element()
            }
            Item::Field { id, label, hint, wide, .. } => {
                let id = *id;
                let slot = self.fields.get(&id)?;
                let field = slot.field.clone();
                let colours =
                    FieldColours { text: t.text.into(), placeholder: t.secondary.into(), selection: look.accent.opacity(0.45), caret: t.text.into() };
                let focused = field.focus_handle(cx).is_focused(window);
                let keys = field.clone();
                let boxed = div()
                    .h(px(CONTROL))
                    .flex()
                    .items_center()
                    .px(px(8.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(if focused { look.accent } else { Hsla::from(t.border) })
                    .bg(t.background)
                    .text_size(px(FONT))
                    .line_height(px(20.0))
                    .when(*wide, |d| d.w_full())
                    .when(!*wide, |d| d.w(px(FIELD_WIDTH)).flex_none())
                    .on_key_down(move |event: &KeyDownEvent, _, cx| {
                        // A key during a composition is the input method's.
                        if keys.read(cx).composing() || event.keystroke.modifiers.modified() {
                            return;
                        }
                        match event.keystroke.key.as_str() {
                            "enter" => host.event(Event::Enter(id)),
                            "escape" => host.event(Event::Escape(id)),
                            _ => return,
                        }
                        cx.stop_propagation();
                    })
                    .child(TextField::element(&field, colours, cx));
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .children(Self::label(label, look))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(boxed)
                            .children((!hint.is_empty()).then(|| div().flex_none().text_color(t.secondary).child(shared(hint)))),
                    )
                    .into_any_element()
            }
            Item::Hotkey { id, label, text, recording } => {
                let id = *id;
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .children(Self::label(label, look))
                    .child(
                        pressable(("ft-hotkey", id as usize), look, move |_| host.event(Event::Click(id)))
                            .w(px(FIELD_WIDTH))
                            .h(px(CONTROL))
                            .flex()
                            .items_center()
                            .px(px(8.0))
                            .rounded(px(4.0))
                            .border_1()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .bg(t.background)
                            .when(*recording, |d| d.border_color(look.accent).text_color(t.secondary))
                            .when(!*recording, |d| d.border_color(t.border).text_color(t.text).hover(|s| s.bg(look.hover)))
                            .child(shared(text)),
                    )
                    .into_any_element()
            }
            Item::Buttons(buttons) => {
                let made = buttons.iter().map(|b| {
                    let host = host.clone();
                    let id = b.id;
                    let base = |d: Stateful<Div>| {
                        d.h(px(CONTROL)).flex_none().flex().items_center().justify_center().px(px(14.0)).rounded(px(4.0)).border_1().whitespace_nowrap()
                    };
                    if b.enabled {
                        base(pressable(("ft-button", id as usize), look, move |_| host.event(Event::Click(id))))
                            .border_color(t.border)
                            .text_color(t.text)
                            .hover(|s| s.bg(look.hover))
                            .child(shared(&b.label))
                    } else {
                        base(div().id(("ft-button", id as usize))).border_color(t.border).text_color(t.disabled).child(shared(&b.label))
                    }
                });
                div().flex().flex_row().flex_wrap().gap(px(8.0)).children(made).into_any_element()
            }
            Item::List { id, rows, selected, visible, two_lines, empty } => {
                let (id, selected, two_lines) = (*id, *selected, *two_lines);
                let row_height = if two_lines { ROW_TWO } else { ROW };
                let height = row_height * f32::from((*visible).max(1)) + 2.0;
                let frame = |d: Stateful<Div>| d.w_full().h(px(height)).flex_none().rounded(px(4.0)).border_1().border_color(t.border).bg(t.background).overflow_hidden();
                if rows.is_empty() {
                    return Some(
                        frame(div().id(("ft-list-empty", id as usize)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(t.secondary)
                            .child(shared(empty))
                            .into_any_element(),
                    );
                }
                let count = rows.len();
                let (handle, shown) = self.lists.entry(id).or_insert_with(|| (UniformListScrollHandle::new(), None));
                // A selection that moved comes into view; one that stayed leaves the list where the person scrolled it.
                if *shown != selected {
                    *shown = selected;
                    if let Some(row) = selected {
                        handle.scroll_to_item(row, ScrollStrategy::Nearest);
                    }
                }
                let handle = handle.clone();
                let (for_rows, for_keys) = (scene.clone(), host.clone());
                let look = *look;
                let list = uniform_list(("ft-list-rows", id as usize), count, move |range, _, _| {
                    let Some(Item::List { rows, .. }) = for_rows.items.get(at) else { return Vec::new() };
                    range
                        .filter_map(|r| {
                            let row = rows.get(r)?;
                            let host = host.clone();
                            let chosen = selected == Some(r);
                            let (first, second) = if chosen { (look.on_accent, look.on_accent) } else { (look.t.text.into(), look.t.secondary.into()) };
                            let line = |text: &str, colour: Hsla, size: f32| {
                                div().text_size(px(size)).text_color(colour).whitespace_nowrap().overflow_hidden().text_ellipsis().child(shared(text))
                            };
                            Some(
                                div()
                                    .id(("ft-list-row", r))
                                    .w_full()
                                    .h(px(row_height))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .px(px(10.0))
                                    .cursor_pointer()
                                    .when(chosen, |d| d.bg(look.accent))
                                    .when(!chosen, |d| d.hover(|s| s.bg(look.hover)))
                                    .on_click(move |_, _, _| host.event(Event::Select(id, r)))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .justify_center()
                                            .child(line(&row.first, first, FONT))
                                            .children((two_lines && !row.second.is_empty()).then(|| line(&row.second, second, SMALL))),
                                    )
                                    .children((!row.mark.is_empty()).then(|| div().flex_none().text_size(px(SMALL)).text_color(second).child(shared(&row.mark)))),
                            )
                        })
                        .collect()
                })
                .track_scroll(&handle)
                .size_full();
                frame(pressable(("ft-list", id as usize), &look, |_| {}))
                    .cursor_default()
                    .on_key_down(move |event: &KeyDownEvent, _, cx| {
                        let to = match (event.keystroke.key.as_str(), selected) {
                            ("down", None) | ("home", _) => 0,
                            ("down", Some(s)) => (s + 1).min(count - 1),
                            ("up", Some(s)) => s.saturating_sub(1),
                            ("end", _) => count - 1,
                            _ => return,
                        };
                        cx.stop_propagation();
                        if selected != Some(to) {
                            for_keys.event(Event::Select(id, to));
                        }
                    })
                    .child(list)
                    .into_any_element()
            }
            Item::Box { text, rows } => div()
                .id(("ft-box", at))
                .w_full()
                .h(px(LINE * f32::from((*rows).max(1)) + 14.0))
                .flex_none()
                .p(px(6.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(t.border)
                .overflow_y_scroll()
                .text_size(px(SMALL))
                .line_height(px(18.0))
                .text_color(t.secondary)
                .child(shared(text))
                .into_any_element(),
        };
        Some(made)
    }
}

impl Render for Centre {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = Look::of(Theme::of(cx));
        let t = look.t;
        let scene = self.host.scene();
        if scene.page != self.page {
            // Another page: its fields are made new, and it starts at its top.
            self.page = scene.page;
            self.fields.clear();
            self.lists.clear();
            self.scroll = ScrollHandle::new();
        }
        self.fields.retain(|id, _| scene.items.iter().any(|i| matches!(i, Item::Field { id: shown, .. } if shown == id)));
        self.sync_fields(&scene, window, cx);
        let rail = self.rail(&scene, &look, window.scale_factor());
        let tabs = self.tabs(&scene, &look);
        let items: Vec<AnyElement> = (0..scene.items.len()).filter_map(|at| self.item(at, &scene, &look, window, cx)).collect();
        let host = self.host.clone();
        let page = div()
            .id(("ft-page", scene.page as usize))
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_drop(move |paths: &ExternalPaths, _, _| {
                host.event(Event::Dropped(paths.paths().iter().map(|p| p.to_string_lossy().into_owned()).collect()));
            })
            .child(
                div()
                    .w_full()
                    .max_w(px(760.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .p(px(PAGE_PAD))
                    .children((!scene.title.is_empty()).then(|| div().pb(px(6.0)).text_size(px(20.0)).line_height(px(28.0)).font_weight(FontWeight::SEMIBOLD).child(shared(&scene.title))))
                    .children(items),
            );
        div()
            .id("ft-centre")
            .key_context("FtCentre")
            .size_full()
            .flex()
            .flex_row()
            .overflow_hidden()
            .bg(t.background)
            .font_family(UI_FONT)
            .text_size(px(FONT))
            .line_height(px(LINE))
            .text_color(t.text)
            .on_key_down(|event: &KeyDownEvent, window, cx| {
                let m = event.keystroke.modifiers;
                if event.keystroke.key == "tab" && !m.control && !m.alt && !m.platform {
                    if m.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                    cx.stop_propagation();
                }
            })
            .child(rail)
            .children(tabs)
            .child(page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::cell::{Cell, RefCell};

    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    /// A host with four functions, the last with two pages. It shows what it is told to, as the program's host does.
    #[derive(Default)]
    struct Pages {
        rail: Cell<usize>,
        tab: Cell<usize>,
        visit: Cell<u32>,
        on: Cell<bool>,
        told: RefCell<Vec<Event>>,
    }

    const SWITCH: Id = 7;

    impl CentreHost for Pages {
        fn scene(&self) -> Rc<Scene> {
            let rail = ["指令", "剪贴板历史", "插件", "设置"];
            let rail = rail.iter().enumerate().map(|(i, l)| Rail { glyph: '\u{E713}', label: (*l).to_string(), selected: i == self.rail.get() }).collect();
            let tabs = if self.rail.get() == 3 { ["常规", "关于"].iter().enumerate().map(|(i, l)| Tab { label: (*l).to_string(), selected: i == self.tab.get() }).collect() } else { Vec::new() };
            let items = vec![Item::Switch { id: SWITCH, label: "开关".to_string(), on: self.on.get() }];
            Rc::new(Scene { rail, tabs, page: self.visit.get(), title: "页".to_string(), items })
        }

        fn event(&self, event: Event) {
            match &event {
                Event::Rail(i) => {
                    self.rail.set(*i);
                    self.tab.set(0);
                    self.visit.set(self.visit.get() + 1);
                }
                Event::Tab(i) => {
                    self.tab.set(*i);
                    self.visit.set(self.visit.get() + 1);
                }
                Event::Click(SWITCH) => self.on.set(!self.on.get()),
                _ => {}
            }
            self.told.borrow_mut().push(event);
        }

        fn avatar(&self, _: u32) -> Option<Picture> {
            None
        }
    }

    impl Pages {
        fn told(&self) -> Vec<Event> {
            std::mem::take(&mut *self.told.borrow_mut())
        }
    }

    /// A click on a function of the rail, on a page of the page column and on the avatar each reach the host as that
    /// event, and the window then draws what the host shows: the page column comes with a function of several pages
    /// and goes with one of a single page.
    #[gpui::test]
    fn clicks_on_the_rail_the_pages_and_the_avatar_reach_the_host(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::theme::install(cx);
            crate::text_field::bind_keys(cx);
        });
        let host = Rc::new(Pages::default());
        let for_view = host.clone() as Rc<dyn CentreHost>;
        let window = cx.add_window(move |_, _| Centre::new(for_view));
        let view = window.root(cx).expect("the window's view");
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        let height = cx.update(|window, _| window.viewport_size().height);
        let rail_at = |i: usize| point(px(RAIL / 2.0), px(RAIL_ITEM * i as f32 + RAIL_ITEM / 2.0));

        // 设置, the fourth function: its two pages are listed.
        cx.simulate_click(rail_at(3), Modifiers::default());
        assert_eq!(host.told(), [Event::Rail(3)]);
        view.update(&mut cx, |_, cx| cx.notify());
        cx.run_until_parked();

        // The second page of its column: under the first, beside the rail.
        cx.simulate_click(point(px(RAIL + 8.0 + 20.0), px(8.0 + TAB_ITEM + 2.0 + TAB_ITEM / 2.0)), Modifiers::default());
        assert_eq!(host.told(), [Event::Tab(1)]);
        view.update(&mut cx, |_, cx| cx.notify());
        cx.run_until_parked();

        // 插件 has one page: the column is gone, and the same spot is now the page itself, where nothing is to click.
        cx.simulate_click(rail_at(2), Modifiers::default());
        assert_eq!(host.told(), [Event::Rail(2)]);
        view.update(&mut cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.simulate_click(point(px(RAIL + 8.0 + 20.0), px(8.0 + TAB_ITEM + 2.0 + TAB_ITEM / 2.0)), Modifiers::default());
        assert_eq!(host.told(), [], "no page column with a single page");

        // The avatar, at the foot of the rail.
        cx.simulate_click(point(px(RAIL / 2.0), height - px(RAIL_ITEM / 2.0)), Modifiers::default());
        assert_eq!(host.told(), [Event::Avatar]);
    }
}
