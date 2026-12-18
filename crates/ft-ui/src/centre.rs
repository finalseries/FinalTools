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
    div, img, point, prelude::*, px, size, uniform_list, AnyElement, App, AsyncApp, Bounds, Context, Div, Entity, ExternalPaths, FocusHandle,
    FontWeight, Focusable, Hsla, ImageSource, KeyDownEvent, ScrollHandle, ScrollStrategy, SharedString, Stateful, Subscription, TitlebarOptions,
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
    /// person types in between stays (the host hears it as [`Event::Typed`]). `hint` stands beside it. `limit` is
    /// the field's length in UTF-16 units: an insertion past it is refused whole and told as [`Event::Cut`].
    Field { id: Id, label: String, value: String, epoch: u32, placeholder: String, hint: String, wide: bool, limit: Option<u32> },
    /// A hotkey field: a click (or Enter on it) is [`Event::Click`]; the host records the keys itself.
    Hotkey { id: Id, label: String, text: String, recording: bool },
    Buttons(Vec<Button>),
    /// A list with its own scrolling, `visible` rows high. With no row it shows `empty`. A `sortable` list lets a
    /// row be dragged to another place: a line between the rows shows where it would land, and letting go there is
    /// [`Event::Dragged`]; Esc, or letting go outside the list, drops nothing.
    List { id: Id, rows: Vec<Row>, selected: Option<usize>, visible: u8, two_lines: bool, empty: String, sortable: bool },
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
    /// The button to give the keyboard to and bring into view, once for each new number: a confirm row's 取消, as
    /// the row appears.
    pub focus: Option<(Id, u32)>,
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
    /// Row `from` of a sortable list let go so that it stands at `to` (the list's indices after the move); never
    /// told for a drag that ends where it began.
    Dragged { id: Id, from: usize, to: usize },
    /// The committed text of a field, after the person changed it.
    Typed(Id, String),
    /// A field refused an insertion that would have taken its text past its length (as a Win32 edit control's
    /// `EN_MAXTEXT` told of one); the text is as it was.
    Cut(Id),
    /// Enter in a field, outside a composition.
    Enter(Id),
    /// Esc in a field, outside a composition.
    Escape(Id),
    /// A field got the keyboard.
    Focus(Id),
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
    _listeners: [Subscription; 3],
}

/// A row of a sortable list under the pointer: which list, which row, and its first line for the picture that
/// follows the pointer.
#[derive(Clone)]
struct DragRow {
    id: Id,
    from: usize,
    text: SharedString,
}

/// A drag in progress: the row it took, and the slot it would land in (between rows `slot - 1` and `slot`), none while
/// the pointer is outside the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Dragging {
    id: Id,
    from: usize,
    slot: Option<usize>,
}

/// The picture of the row that follows the pointer.
struct Ghost {
    text: SharedString,
    look: Look,
}

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.look.t;
        div()
            .h(px(ROW))
            .px(px(10.0))
            .flex()
            .items_center()
            .rounded(px(4.0))
            .border_1()
            .border_color(self.look.accent)
            .bg(t.background)
            .font_family(UI_FONT)
            .text_size(px(FONT))
            .line_height(px(LINE))
            .text_color(t.text)
            .whitespace_nowrap()
            .child(self.text.clone())
    }
}

pub struct Centre {
    host: Rc<dyn CentreHost>,
    page: u32,
    fields: HashMap<Id, FieldSlot>,
    lists: HashMap<Id, (UniformListScrollHandle, Option<usize>)>,
    /// The buttons of the page, so that the host can name one to give the keyboard to.
    buttons: HashMap<Id, FocusHandle>,
    /// The last [`Scene::focus`] carried out: its number and its button, which draws as the one the keyboard is on
    /// for as long as it is.
    focus_given: Option<(Id, u32)>,
    scroll: ScrollHandle,
    avatar: Option<(u32, Picture)>,
    /// A row of a sortable list being dragged.
    drag: Option<Dragging>,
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

/// The keyboard's place for a button: a Tab stop, as every pressable is.
fn button_focus(cx: &mut Context<Centre>) -> FocusHandle {
    cx.focus_handle().tab_index(0).tab_stop(true)
}

impl Centre {
    pub fn new(host: Rc<dyn CentreHost>) -> Centre {
        Centre {
            host,
            page: u32::MAX,
            fields: HashMap::new(),
            lists: HashMap::new(),
            buttons: HashMap::new(),
            focus_given: None,
            scroll: ScrollHandle::new(),
            avatar: None,
            drag: None,
        }
    }

    /// The pointer moved during a drag of row `from` of list `id`: it would land in `slot` (none: outside the list).
    fn drag_to(&mut self, id: Id, from: usize, slot: Option<usize>, cx: &mut Context<Self>) {
        let next = Some(Dragging { id, from, slot });
        if self.drag != next {
            self.drag = next;
            cx.notify();
        }
    }

    /// Row `from` of list `id`, `count` rows long, let go over the list: the host hears where it lands, unless that is
    /// where it was.
    fn dropped(&mut self, id: Id, from: usize, count: usize, cx: &mut Context<Self>) {
        let slot = self.drag.take().filter(|d| d.id == id && d.from == from).and_then(|d| d.slot);
        cx.notify();
        let Some(slot) = slot else { return };
        let to = if slot > from { slot - 1 } else { slot };
        if to != from && to < count {
            self.host.event(Event::Dragged { id, from, to });
        }
    }

    /// Esc during a drag: nothing lands.
    fn cancel_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.drag.is_none() {
            return false;
        }
        self.drag = None;
        cx.stop_active_drag(window);
        cx.notify();
        true
    }

    /// Every field of the scene exists and holds what the host last put in it.
    fn sync_fields(&mut self, scene: &Scene, window: &mut Window, cx: &mut Context<Self>) {
        for item in &scene.items {
            let Item::Field { id, value, epoch, placeholder, limit, .. } = item else { continue };
            let id = *id;
            match self.fields.get_mut(&id) {
                Some(slot) => {
                    if slot.epoch != *epoch {
                        slot.epoch = *epoch;
                        slot.field.update(cx, |f, cx| f.set_text(value, cx));
                    }
                }
                None => {
                    let limit = *limit;
                    let field = cx.new(|cx| {
                        let mut f = TextField::new(shared(placeholder), px(FONT), cx).tab_stop();
                        if let Some(units) = limit {
                            f = f.limit(units as usize);
                        }
                        f.set_text(value, cx);
                        f
                    });
                    let host = self.host.clone();
                    let typed = cx.subscribe(&field, move |_: &mut Centre, field, event: &TextFieldEvent, cx| match event {
                        TextFieldEvent::Changed => host.event(Event::Typed(id, field.read(cx).committed())),
                        TextFieldEvent::Refused => host.event(Event::Cut(id)),
                    });
                    let focus = field.focus_handle(cx);
                    let host = self.host.clone();
                    let got = cx.on_focus(&focus, window, move |_: &mut Centre, _, _| host.event(Event::Focus(id)));
                    let host = self.host.clone();
                    let blur = cx.on_blur(&focus, window, move |_: &mut Centre, _, _| host.event(Event::Blur(id)));
                    self.fields.insert(id, FieldSlot { field, epoch: *epoch, _listeners: [typed, got, blur] });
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
                let mut made = Vec::with_capacity(buttons.len());
                for b in buttons {
                    let host = host.clone();
                    let id = b.id;
                    let base = |d: Stateful<Div>| {
                        d.h(px(CONTROL)).flex_none().flex().items_center().justify_center().px(px(14.0)).rounded(px(4.0)).border_1().whitespace_nowrap()
                    };
                    made.push(if b.enabled {
                        // Its own focus handle, a Tab stop as every pressable is: the host can name the button.
                        let focus = self.buttons.entry(id).or_insert_with(|| button_focus(cx)).clone();
                        // The button the host gave the keyboard to shows it, however the keyboard got there: Enter
                        // presses it.
                        let named = self.focus_given.is_some_and(|(given, _)| given == id) && focus.is_focused(window);
                        base(pressable(("ft-button", id as usize), look, move |_| host.event(Event::Click(id))))
                            .track_focus(&focus)
                            .border_color(if named { look.accent } else { t.border.into() })
                            .text_color(t.text)
                            .hover(|s| s.bg(look.hover))
                            .child(shared(&b.label))
                    } else {
                        base(div().id(("ft-button", id as usize))).border_color(t.border).text_color(t.disabled).child(shared(&b.label))
                    });
                }
                div().flex().flex_row().flex_wrap().gap(px(8.0)).children(made).into_any_element()
            }
            Item::List { id, rows, selected, visible, two_lines, empty, sortable } => {
                let (id, selected, two_lines, sortable) = (*id, *selected, *two_lines, *sortable);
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
                // The drag of this list, if one is on.
                let dragging = self.drag.filter(|d| d.id == id);
                let view = cx.entity();
                let for_drop = view.clone();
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
                            // Where the dragged row would land: a line along this row's top edge, or along the last
                            // row's bottom edge for the slot after it.
                            let marker = |top: bool| div().absolute().left_0().right_0().h(px(2.0)).bg(look.accent).when(top, |d| d.top_0()).when(!top, |d| d.bottom_0());
                            let lands_above = dragging.is_some_and(|d| d.slot == Some(r));
                            let lands_below = r + 1 == count && dragging.is_some_and(|d| d.slot == Some(count));
                            let taken = dragging.is_some_and(|d| d.from == r);
                            let view = view.clone();
                            Some(
                                div()
                                    .id(("ft-list-row", r))
                                    .relative()
                                    .w_full()
                                    .h(px(row_height))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .px(px(10.0))
                                    .cursor_pointer()
                                    .when(chosen, |d| d.bg(look.accent))
                                    .when(!chosen && !taken, |d| d.hover(|s| s.bg(look.hover)))
                                    .when(taken, |d| d.bg(look.hover))
                                    .on_click(move |_, _, _| host.event(Event::Select(id, r)))
                                    .when(sortable, |d| {
                                        d.on_drag(DragRow { id, from: r, text: shared(&row.first) }, move |d, _, _, cx| cx.new(|_| Ghost { text: d.text.clone(), look }))
                                            // The row under the pointer names the slot: its upper half the slot
                                            // before it, its lower half the one after. Runs after the list's own
                                            // listener (a parent's listeners come first in this phase).
                                            .on_drag_move::<DragRow>(move |e, _, cx| {
                                                let d = e.drag(cx);
                                                let at = e.event.position;
                                                if d.id != id || !e.bounds.contains(&at) {
                                                    return;
                                                }
                                                let slot = if at.y < e.bounds.origin.y + e.bounds.size.height / 2.0 { r } else { r + 1 };
                                                let from = d.from;
                                                view.update(cx, |this, cx| this.drag_to(id, from, Some(slot), cx));
                                            })
                                    })
                                    .when(lands_above, |d| d.child(marker(true)))
                                    .when(lands_below, |d| d.child(marker(false)))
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
                    .when(sortable, |d| {
                        let for_move = for_drop.clone();
                        // Inside the list but on no row (under the last one): the slot after the last row; outside
                        // the list: no slot, so letting go there drops nothing.
                        d.on_drag_move::<DragRow>(move |e, _, cx| {
                            let d = e.drag(cx);
                            if d.id != id {
                                return;
                            }
                            let (from, inside) = (d.from, e.bounds.contains(&e.event.position));
                            for_move.update(cx, |this, cx| this.drag_to(id, from, inside.then_some(count), cx));
                        })
                        .can_drop(move |value, _, _| value.downcast_ref::<DragRow>().is_some_and(|d| d.id == id))
                        .on_drop::<DragRow>(move |d, _, cx| {
                            let from = d.from;
                            for_drop.update(cx, |this, cx| this.dropped(id, from, count, cx));
                        })
                    })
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
        // A drag that ended with nothing dropped (let go outside the list, or GPUI ended it) is over.
        if self.drag.is_some() && !cx.has_active_drag() {
            self.drag = None;
        }
        if scene.page != self.page {
            // Another page: its fields are made new, and it starts at its top.
            self.page = scene.page;
            self.fields.clear();
            self.lists.clear();
            self.buttons.clear();
            self.scroll = ScrollHandle::new();
        }
        self.fields.retain(|id, _| scene.items.iter().any(|i| matches!(i, Item::Field { id: shown, .. } if shown == id)));
        self.sync_fields(&scene, window, cx);
        let rail = self.rail(&scene, &look, window.scale_factor());
        let tabs = self.tabs(&scene, &look);
        // A button the host names for the first time gets the keyboard before the items are made, so that it draws
        // with it in this frame.
        let asked = scene.focus.is_some_and(|(_, number)| self.focus_given.is_none_or(|(_, given)| given != number));
        if let (true, Some((id, number))) = (asked, scene.focus) {
            self.focus_given = Some((id, number));
            let shown = scene.items.iter().any(|i| matches!(i, Item::Buttons(buttons) if buttons.iter().any(|b| b.id == id && b.enabled)));
            if shown {
                let focus = self.buttons.entry(id).or_insert_with(|| button_focus(cx)).clone();
                window.focus(&focus, cx);
            }
        }
        // The page's children, top to bottom: the title, then each item that draws something. The scroll handle
        // names them by their place.
        let title = (!scene.title.is_empty()).then(|| div().pb(px(6.0)).text_size(px(20.0)).line_height(px(28.0)).font_weight(FontWeight::SEMIBOLD).child(shared(&scene.title)).into_any_element());
        let mut wanted = None;
        let mut children: Vec<AnyElement> = title.into_iter().collect();
        for at in 0..scene.items.len() {
            let Some(item) = self.item(at, &scene, &look, window, cx) else { continue };
            if let (Some((id, _)), Item::Buttons(buttons)) = (scene.focus, &scene.items[at]) {
                if buttons.iter().any(|b| b.id == id) {
                    wanted = Some(children.len());
                }
            }
            children.push(item);
        }
        if let (true, Some(child)) = (asked, wanted) {
            self.scroll.scroll_to_item(child);
        }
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
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(PAGE_PAD))
            .children(children.into_iter().map(|child| div().w_full().max_w(px(760.0)).flex_none().child(child)));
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
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let m = event.keystroke.modifiers;
                if event.keystroke.key == "escape" && !m.modified() && this.cancel_drag(window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "tab" && !m.control && !m.alt && !m.platform {
                    if m.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                    cx.stop_propagation();
                }
            }))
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
        focus: Cell<Option<(Id, u32)>>,
        told: RefCell<Vec<Event>>,
    }

    const SWITCH: Id = 7;
    const FIELD: Id = 8;
    const CANCEL: Id = 9;
    const OK: Id = 10;

    impl CentreHost for Pages {
        fn scene(&self) -> Rc<Scene> {
            let rail = ["指令", "剪贴板历史", "插件", "设置"];
            let rail = rail.iter().enumerate().map(|(i, l)| Rail { glyph: '\u{E713}', label: (*l).to_string(), selected: i == self.rail.get() }).collect();
            let tabs = if self.rail.get() == 3 { ["常规", "关于"].iter().enumerate().map(|(i, l)| Tab { label: (*l).to_string(), selected: i == self.tab.get() }).collect() } else { Vec::new() };
            let items = vec![
                Item::Field { id: FIELD, label: String::new(), value: String::new(), epoch: 0, placeholder: String::new(), hint: String::new(), wide: true, limit: Some(3) },
                Item::Switch { id: SWITCH, label: "开关".to_string(), on: self.on.get() },
                Item::Buttons(vec![Button::new(CANCEL, "取消"), Button::new(OK, "移除")]),
            ];
            Rc::new(Scene { rail, tabs, page: self.visit.get(), title: "页".to_string(), items, focus: self.focus.get() })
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

    /// The window of the tests, on the first function (no page column), drawn once.
    fn shown(cx: &mut TestAppContext) -> (Rc<Pages>, gpui::Entity<Centre>, VisualTestContext) {
        cx.update(|cx| {
            crate::theme::install(cx);
            crate::text_field::bind_keys(cx);
        });
        let host = Rc::new(Pages::default());
        let for_view = host.clone() as Rc<dyn CentreHost>;
        let window = cx.add_window(move |_, _| Centre::new(for_view));
        let view = window.root(cx).expect("the window's view");
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        // In front, as a window in use is: a window that is not tells nobody where its keyboard went.
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (host, view, cx)
    }

    /// Enter, down and up: a button is pressed when the key is let go.
    fn enter(cx: &mut VisualTestContext) {
        cx.simulate_keystrokes("enter");
        cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").expect("a key") });
        cx.run_until_parked();
    }

    /// A text field that gets the keyboard tells the host (which ends a hotkey recording then, so that what is typed
    /// is the field's), and what is typed in it is told as its text.
    #[gpui::test]
    fn a_field_that_gets_the_keyboard_tells_the_host(cx: &mut TestAppContext) {
        let (host, _view, mut cx) = shown(cx);
        // The field is the page's first item: under the title, inside the page's padding.
        let at = point(px(RAIL + PAGE_PAD + 60.0), px(PAGE_PAD + 34.0 + 10.0 + CONTROL / 2.0));
        cx.simulate_click(at, Modifiers::default());
        assert!(host.told().contains(&Event::Focus(FIELD)), "the field said it has the keyboard");
        cx.simulate_input("ab");
        assert_eq!(host.told().last(), Some(&Event::Typed(FIELD, "ab".to_string())));
        // The field is three units long: a paste that would make five is refused whole and told as a cut; a typed
        // character at the limit too, and the text stays.
        cx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("cde".to_string())));
        cx.simulate_keystrokes("ctrl-v");
        assert_eq!(host.told(), [Event::Cut(FIELD)]);
        cx.simulate_input("cd");
        assert_eq!(host.told(), [Event::Typed(FIELD, "abc".to_string()), Event::Cut(FIELD)]);
    }

    /// A host with one sortable list of four rows, the only item of its page; it reorders them as it is told.
    struct Sorted {
        rows: RefCell<Vec<String>>,
        told: RefCell<Vec<Event>>,
    }

    const LIST: Id = 11;

    impl CentreHost for Sorted {
        fn scene(&self) -> Rc<Scene> {
            let rows = self.rows.borrow().iter().map(|r| Row::plain(r.clone())).collect();
            let items = vec![Item::List { id: LIST, rows, selected: None, visible: 5, two_lines: false, empty: String::new(), sortable: true }];
            Rc::new(Scene { rail: vec![Rail { glyph: '\u{E713}', label: "指令".to_string(), selected: true }], tabs: Vec::new(), page: 0, title: "页".to_string(), items, focus: None })
        }

        fn event(&self, event: Event) {
            if let Event::Dragged { id: LIST, from, to } = event {
                let mut rows = self.rows.borrow_mut();
                let row = rows.remove(from);
                rows.insert(to, row);
            }
            self.told.borrow_mut().push(event);
        }

        fn avatar(&self, _: u32) -> Option<Picture> {
            None
        }
    }

    impl Sorted {
        fn told(&self) -> Vec<Event> {
            std::mem::take(&mut *self.told.borrow_mut())
        }

        fn rows(&self) -> Vec<String> {
            self.rows.borrow().clone()
        }
    }

    /// The window of the sortable list's tests, drawn once, and the centre of row `r` of the list: the list is the
    /// page's first item, under the title, inside the page's padding and the list's border.
    fn sorted(cx: &mut TestAppContext) -> (Rc<Sorted>, gpui::Entity<Centre>, VisualTestContext) {
        cx.update(|cx| {
            crate::theme::install(cx);
            crate::text_field::bind_keys(cx);
        });
        let host = Rc::new(Sorted { rows: RefCell::new(["甲", "乙", "丙", "丁"].map(str::to_string).to_vec()), told: RefCell::new(Vec::new()) });
        let for_view = host.clone() as Rc<dyn CentreHost>;
        let window = cx.add_window(move |_, _| Centre::new(for_view));
        let view = window.root(cx).expect("the window's view");
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (host, view, cx)
    }

    /// The top edge of row `r` of the sortable list, and a point `dy` below it.
    fn row_point(r: usize, dy: f32) -> gpui::Point<gpui::Pixels> {
        point(px(RAIL + PAGE_PAD + 100.0), px(PAGE_PAD + 34.0 + 10.0 + 1.0 + ROW * r as f32 + dy))
    }

    /// The left button pressed at `from` and moved past the drag threshold, then to `to`, held.
    fn drag(cx: &mut VisualTestContext, from: gpui::Point<gpui::Pixels>, to: gpui::Point<gpui::Pixels>) {
        cx.simulate_mouse_down(from, gpui::MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(point(from.x, from.y + px(6.0)), gpui::MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(to, gpui::MouseButton::Left, Modifiers::default());
    }

    fn release(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>) {
        cx.simulate_mouse_up(at, gpui::MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
    }

    /// A row dragged to the upper half of another lands before it, one dragged below the last row lands last; the
    /// slot shows while the pointer is over the list; the host is told the row's index after the move, and the list
    /// then draws the host's new order.
    #[gpui::test]
    fn a_row_dragged_to_another_place_is_placed_there(cx: &mut TestAppContext) {
        let (host, view, mut cx) = sorted(cx);
        // 丙 (row 2) to the upper half of 甲 (row 0).
        let above_first = row_point(0, 5.0);
        drag(&mut cx, row_point(2, 15.0), above_first);
        assert_eq!(view.update(&mut cx, |this, _| this.drag), Some(Dragging { id: LIST, from: 2, slot: Some(0) }), "the slot before 甲 is shown");
        release(&mut cx, above_first);
        assert_eq!(host.told(), [Event::Dragged { id: LIST, from: 2, to: 0 }]);
        assert_eq!(host.rows(), ["丙", "甲", "乙", "丁"]);
        assert_eq!(view.update(&mut cx, |this, _| this.drag), None, "the drag is over");
        view.update(&mut cx, |_, cx| cx.notify());
        cx.run_until_parked();
        // 丙 (now row 0) to the empty space under 丁 (row 3), still inside the list's five rows.
        let below_last = row_point(4, 15.0);
        drag(&mut cx, row_point(0, 15.0), below_last);
        assert_eq!(view.update(&mut cx, |this, _| this.drag), Some(Dragging { id: LIST, from: 0, slot: Some(4) }), "the slot after 丁");
        release(&mut cx, below_last);
        assert_eq!(host.told(), [Event::Dragged { id: LIST, from: 0, to: 3 }]);
        assert_eq!(host.rows(), ["甲", "乙", "丁", "丙"]);
        // The lower half of a row is the slot after it; a drop there that is where the row was tells nothing.
        view.update(&mut cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let under_first = row_point(0, 25.0);
        drag(&mut cx, row_point(1, 15.0), under_first);
        assert_eq!(view.update(&mut cx, |this, _| this.drag), Some(Dragging { id: LIST, from: 1, slot: Some(1) }));
        release(&mut cx, under_first);
        assert_eq!(host.told(), [], "乙 let go where it was");
    }

    /// Esc during a drag drops nothing, and so does letting go outside the list; the release after Esc is no click;
    /// a press and release on a row without a move is still a selection.
    #[gpui::test]
    fn escape_and_a_release_outside_the_list_drop_nothing(cx: &mut TestAppContext) {
        let (host, view, mut cx) = sorted(cx);
        let above_first = row_point(0, 5.0);
        drag(&mut cx, row_point(2, 15.0), above_first);
        assert!(view.update(&mut cx, |this, _| this.drag.is_some()), "a drag is on");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(view.update(&mut cx, |this, _| this.drag), None, "Esc ended it");
        release(&mut cx, above_first);
        assert_eq!(host.told(), [], "nothing dropped, nothing clicked");
        assert_eq!(host.rows(), ["甲", "乙", "丙", "丁"]);
        // Out of the list (below its frame), the slot goes; letting go there drops nothing.
        let outside = row_point(8, 15.0);
        drag(&mut cx, row_point(2, 15.0), above_first);
        assert_eq!(view.update(&mut cx, |this, _| this.drag.and_then(|d| d.slot)), Some(0));
        cx.simulate_mouse_move(outside, gpui::MouseButton::Left, Modifiers::default());
        assert_eq!(view.update(&mut cx, |this, _| this.drag.and_then(|d| d.slot)), None, "no slot outside the list");
        release(&mut cx, outside);
        assert_eq!(host.told(), []);
        assert_eq!(host.rows(), ["甲", "乙", "丙", "丁"]);
        assert_eq!(view.update(&mut cx, |this, _| this.drag), None);
        // A click is a click.
        cx.simulate_click(row_point(1, 15.0), Modifiers::default());
        assert_eq!(host.told(), [Event::Select(LIST, 1)]);
    }

    /// The button the host names gets the keyboard, once for each ask: Enter then presses it (a confirm row's 取消
    /// is its default, SAFE-404), and an ask already carried out does not take the keyboard back.
    #[gpui::test]
    fn the_button_the_host_names_gets_the_keyboard(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shown(cx);
        enter(&mut cx);
        assert_eq!(host.told(), [], "nothing has the keyboard yet");
        host.focus.set(Some((CANCEL, 1)));
        view.update(&mut cx, |_, cx| cx.notify());
        cx.run_until_parked();
        enter(&mut cx);
        assert_eq!(host.told(), [Event::Click(CANCEL)], "Enter presses 取消");
        // The next button by Tab; the same ask, drawn again, leaves the keyboard there.
        cx.simulate_keystrokes("tab");
        view.update(&mut cx, |_, cx| cx.notify());
        cx.run_until_parked();
        enter(&mut cx);
        assert_eq!(host.told(), [Event::Click(OK)]);
    }
}
