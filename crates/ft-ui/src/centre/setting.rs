//! A page of settings as groups of rows: what is set on the left, how it stands on the right, and over a group what its rows
//! come to, drawn as it will be ([`Stage`]). The program's own settings are drawn with these, and so are a plug-in's
//! (`docs/08-plugins/native.md`, section 3).
//!
//! What moves (a switch's knob, the mark under a segment, a page that comes) moves once, from where it stood; under the
//! system's switch for animations it is there at once.

use std::sync::Arc;
use std::time::Duration;

use ft_plugin_core::blocks::Layout;
use ft_plugin_core::protocol::Level;
use ft_plugin_core::settings::Place;
use gpui::{linear_color_stop, linear_gradient, Canvas, NavigationDirection, ObjectFit};

pub use super::sketch::Sketch;
use super::roster::{keycaps, menu_at};
use super::*;
use crate::blocks::{self, Local};
use crate::gauge::{self, Gauge};
use crate::input_window::PLACEHOLDER;
use crate::moving::Moving;
use crate::pace::{Again, Move, Moves};
use crate::slide::Slides;

/// A row's height, the space beside its texts, and how far its light under the pointer stays from the card's edge.
const HIGH: f32 = 44.0;
const PAD: f32 = 16.0;
const INSET: f32 = 3.0;
/// The least a segment is wide, and its height.
const SEGMENT: f32 = 48.0;
const SEGMENT_HIGH: f32 = 26.0;
/// The widest a value may be on its row's line, as estimated; a longer one stands under the title.
const VALUE_WIDE: f32 = 260.0;
/// How long a knob or a mark takes, and a page.
const MOVES: Duration = Duration::from_millis(220);
const COMES: Duration = Duration::from_millis(260);
/// The turns of the window drawn for its width: no row has this number.
const SKETCHED: Id = SEARCH - 1;
/// How long the row looked for stays lit.
const SOUGHT: Duration = Duration::from_millis(1800);
/// How far a page comes from.
const FROM: f32 = 40.0;
/// The bar over a page with a way back, and over one without: where that has its title, then how far the page is scrolled
/// when what it is about stands there in the title's place, its head being gone.
const BAR: f32 = 44.0;
const TITLE_BAR: (f32, f32) = (56.0, 16.0);
const HEAD_GONE: (f32, f32) = (28.0, 52.0);
/// The widest of what stands on a stage, the row of the input window there, and the highest a picture is.
pub(super) const STAGE_WIDE: f32 = 560.0;
const STAGE_ROW: f32 = 50.0;
const STAGE_PICTURE: f32 = 220.0;
/// Wide enough for a number of five or six digits.
const SHORT_FIELD: f32 = 88.0;
/// A colour to choose, and the room for the ring round the one chosen.
const DOT: f32 = 18.0;
const DOT_ROOM: f32 = 26.0;
/// The least widths of a look to choose: a gauge, a picture, a strip.
const TILE: f32 = 92.0;
const TILE_PICTURE: f32 = 150.0;
/// Three of them side by side in the narrowest window.
const TILE_SKETCH: f32 = 134.0;
const TILE_STRIP: f32 = 250.0;

/// Rows on one card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Group {
    /// Over the card.
    pub title: String,
    pub stage: Option<Stage>,
    pub rows: Vec<Setting>,
    /// Under the card, and there too, before it, why something was not done.
    pub note: String,
    pub warns: String,
}

/// One row of a [`Group`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Setting {
    pub id: Id,
    pub title: String,
    /// Smaller, under the title.
    pub detail: String,
    /// Under that: why what was asked of it was not done, or what is wrong with it.
    pub warns: String,
    /// Puts back the value it came with: a small button that says this, before how it is set ([`Event::Press`] with 1). Empty
    /// while that is the value it has.
    pub undo: String,
    /// It stands there and cannot be used.
    pub off: bool,
    pub set: Set,
}

/// How a row is set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Set {
    /// [`Event::Click`].
    Switch(bool),
    /// A few short options side by side: [`Event::Choose`].
    Segments(Vec<String>, Option<usize>),
    /// What is chosen, with a menu behind it: [`Event::Menu`].
    Menu(String),
    /// The same for a few options that are all known here: the host puts up the menu and takes what is chosen as
    /// [`Event::Choose`].
    Popup(Vec<String>, Option<usize>),
    /// Each option on a line of its own: [`Event::Choose`].
    Listed(Vec<String>, Option<usize>),
    /// The same, each with what it does and what it costs: [`Event::Choose`].
    Offers(Vec<Offer>, Option<usize>),
    /// Colours, each a dot; one without is the person's own: [`Event::Choose`].
    Swatches(Vec<Opt>, Option<usize>),
    /// Each option drawn as it will be: [`Event::Choose`].
    Styles(Vec<(String, Option<Stage>)>, Option<usize>),
    /// An [`Item::Field`], with buttons after it. A `masked` one shows no letter of what it holds; `clears`: a cross takes
    /// away what is there ([`Event::Press`]). A `short` one is as wide as a number needs, a wide one has the line under the name, its buttons behind it.
    Field { field: Box<Item>, masked: bool, clears: bool, short: bool, buttons: Vec<Button> },
    /// [`Event::Click`] has the host record keys, and the cross, where they may be taken away, is [`Event::Press`]. `says`
    /// stands there while there are none.
    Hotkey { keys: Vec<String>, says: String, recording: bool, clears: bool },
    /// [`Event::Click`]. Without a label the whole row is the button.
    Button { label: String, danger: bool, busy: bool },
    /// Several, each with its own [`Event::Click`].
    Buttons(Vec<Button>),
    /// An [`Item::List`] over the card's whole width, with what is done to its rows under it.
    List { list: Box<Item>, buttons: Vec<Button> },
    /// A text to read, so many lines high, that scrolls.
    Box(String, u8),
    /// Leads to another page: [`Event::Click`].
    Link(String, Level),
    Info(String, Level),
}

impl Default for Set {
    fn default() -> Set {
        Set::Info(String::new(), Level::Info)
    }
}

/// What settings come to, with what will be around it. Nothing on it can be pressed.
#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    pub place: Place,
    pub view: View,
}

#[derive(Clone, Debug, PartialEq)]
pub enum View {
    /// A strip, with the pictures it names by their number, and the colour the first gives it ([`Picture::tint`]).
    Layout { tree: Arc<Layout>, images: Arc<[Option<Picture>]>, tint: Option<(f32, f32)> },
    Gauge(Box<Gauge>),
    /// A picture, and another for the dark theme.
    Picture(Picture, Option<Picture>),
    Moving(Moving),
    Sketch(Sketch),
}

// No number in it is ever not a number: they come out of JSON, which has none.
impl Eq for Stage {}

/// Over a page and not scrolled with it: the way back, with the name of where it leads, and the page's own name. Without a
/// way back it is the title and the buttons beside it, and the name takes the title's place once the page's head is
/// scrolled away.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bar {
    /// [`Event::Click`]; Alt+Left and the mouse's own button for it are the same.
    pub back: Option<(Id, String)>,
    pub title: String,
    pub picture: Option<Picture>,
}

/// From which side a page comes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Comes {
    #[default]
    There,
    /// It was gone to.
    Right,
    /// It was gone back to.
    Left,
}

/// What the rows of a page keep between two frames.
#[derive(Default)]
pub(super) struct Rows {
    /// By row, what was chosen before and what is now, and how often that changed.
    turns: HashMap<Id, (usize, usize, usize)>,
    /// What the stages keep of their strips.
    local: Local,
    slides: Slides,
    /// The next frame of what moves.
    again: Again,
    /// The number of the last [`Scene::seek`] whose row was brought into sight, and whether one waits for that: its row may
    /// come after it.
    sought: Option<u32>,
    pub(super) brings: bool,
}

impl Rows {
    /// Where `now` was before, and how often it was another.
    fn turned(&mut self, id: Id, now: usize) -> (usize, usize) {
        let turn = self.turns.entry(id).or_insert((now, now, 0));
        if turn.1 != now {
            *turn = (turn.1, now, turn.2 + 1);
        }
        (turn.0, turn.2)
    }

    /// The row `asked` for, once for each new number.
    pub(super) fn seek(&mut self, asked: Option<&(Sought, u32)>) {
        let number = asked.map(|(_, number)| *number);
        self.brings = number.is_some() && self.sought != number;
        if number.is_none() {
            self.sought = None;
        }
    }

    /// Another page shows.
    pub(super) fn page_turned(&mut self) {
        self.turns.clear();
    }

    /// The frame is made: pictures no stage has any more leave GPUI's atlas.
    pub(super) fn finish_frame(&mut self, window: &mut Window) {
        self.local.finish_frame(|p| {
            let _ = window.drop_image(p.0);
        });
    }
}

/// Which row is looked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sought {
    /// The one with this title, or the first of the group with it.
    Titled(String),
    /// Of rows that may have the same title.
    Row(Id),
}

impl Sought {
    fn is(&self, row: &Setting, group: &Group) -> bool {
        match self {
            Sought::Titled(title) => *title == row.title || !group.title.is_empty() && *title == group.title && row.id == group.rows[0].id,
            Sought::Row(id) => *id == row.id,
        }
    }
}

impl Group {
    /// The fields on it.
    pub(super) fn fields(&self) -> impl Iterator<Item = &Item> {
        self.rows.iter().filter_map(|r| if let Set::Field { field, .. } = &r.set { Some(&**field) } else { None })
    }

    pub(super) fn masks(&self, id: Id) -> bool {
        self.rows.iter().any(|r| matches!(&r.set, Set::Field { field, masked: true, .. } if matches!(**field, Item::Field { id: f, .. } if f == id)))
    }

    /// The buttons on it, without those of a row that is off.
    pub(super) fn all_buttons(&self) -> Vec<&Button> {
        fn of(set: &Set) -> &[Button] {
            match set {
                Set::Field { buttons, .. } | Set::Buttons(buttons) | Set::List { buttons, .. } => buttons,
                _ => &[],
            }
        }
        self.rows.iter().filter(|r| !r.off).flat_map(|r| of(&r.set)).collect()
    }

    /// The lists on it.
    pub(super) fn lists(&self) -> impl Iterator<Item = &Item> {
        self.rows.iter().filter_map(|r| if let Set::List { list, .. } = &r.set { Some(&**list) } else { None })
    }
}

/// The buttons of a row: none can be pressed in one that is off.
fn of_row(buttons: &[Button], off: bool) -> Vec<Button> {
    buttons.iter().map(|b| Button { enabled: b.enabled && !off, ..b.clone() }).collect()
}

/// The colour of a value.
fn tone(level: Level, t: &Theme) -> Hsla {
    match level {
        Level::Info => t.secondary.into(),
        _ => gauge::colour(level, t),
    }
}

/// What takes something away is said in this.
fn red(t: &Theme) -> Hsla {
    gauge::colour(Level::Error, t)
}

/// A shape on its way from place `was` to place `is`, the `n`th time; at `is` when it was never elsewhere.
fn moving(name: &'static str, id: Id, (was, is, n): (f32, f32, usize), made: impl Fn(f32) -> Div + 'static) -> AnyElement {
    if n == 0 {
        return made(is).into_any_element();
    }
    let name = SharedString::from(format!("{name}-{id}-{n}"));
    div().moves(name, Move::once(MOVES).eased(), move |d, k| d.child(made(was + (is - was) * k))).into_any_element()
}

impl Centre {
    pub(super) fn group(&mut self, group: &Group, scene: &Rc<Scene>, look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let small = |text: &str| div().px(px(PAD)).text_size(px(NOTE)).line_height(px(NOTE_LINE)).child(shared(text));
        let mut lines: Vec<AnyElement> = Vec::new();
        // The lines of the row that is brought into sight, with those of the rows after it that have no title and so are its.
        let mut brought: Option<std::ops::Range<usize>> = None;
        for row in &group.rows {
            let first = lines.len();
            self.setting(row, scene, look, window, cx, &mut lines);
            if let Some(b) = brought.as_mut().filter(|b| b.end == first && row.title.is_empty()) {
                b.end = lines.len();
            }
            if let Some((_, number)) = scene.seek.as_ref().filter(|(what, _)| what.is(row, group)) {
                // What the person looked for is brought into sight, and lit until they have seen which it is.
                if std::mem::take(&mut self.rows.brings) && lines.len() > first {
                    self.rows.sought = Some(*number);
                    brought = Some(first..lines.len());
                }
                let glow = div().absolute().inset_0().rounded(px(glass::ROW_RADIUS)).bg(look.accent).moves(("ft-sought", *number as usize), Move::once(SOUGHT), |d, k| d.opacity(0.22 * (1.0 - k * k)));
                if let Some(line) = lines.get_mut(first) {
                    let made = std::mem::replace(line, div().into_any_element());
                    *line = div().debug_selector(|| "ft-sought".into()).relative().w_full().child(glow).child(made).into_any_element();
                }
            }
        }
        let mut made: Vec<AnyElement> = Vec::new();
        for (i, line) in lines.into_iter().enumerate() {
            let between = (i > 0).then(|| glass::hairline(&t, PAD).right_0().top_0());
            made.push(div().relative().w_full().px(px(INSET)).py(px(INSET)).children(between).child(line).into_any_element());
        }
        if let Some(b) = brought {
            let at = b.start;
            let whole = div().relative().w_full().flex().flex_col().children(made.drain(b).collect::<Vec<_>>()).child(into_sight(&self.scroll));
            made.insert(at, whole.into_any_element());
        }
        let stage = group.stage.as_ref().map(|s| self.stage(s, look, window, cx));
        let card = (stage.is_some() || !group.rows.is_empty()).then(|| {
            div().w_full().flex().flex_col().rounded(px(glass::CARD_RADIUS)).raised(&t).children(stage).children(made)
        });
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children((!group.title.is_empty()).then(|| small(&group.title).text_color(t.secondary)))
            .children(card)
            .children((!group.warns.is_empty()).then(|| small(&group.warns).debug_selector(|| "ft-group-warns".into()).text_color(t.warning)))
            .children((!group.note.is_empty()).then(|| small(&group.note).text_color(t.secondary)))
            .into_any_element()
    }

    /// The lines of one row: a list of options has one for each.
    fn setting(&mut self, row: &Setting, scene: &Rc<Scene>, look: &Look, window: &Window, cx: &mut Context<Self>, out: &mut Vec<AnyElement>) {
        let t = look.t;
        let id = row.id;
        let text = |colour: Hsla, value: Option<(&str, Level)>| {
            // What is too long to stand beside the title stands under it.
            let under = value.filter(|(v, _)| about_wide(v) > VALUE_WIDE);
            let detail = |text: &str, colour: Hsla| div().text_size(px(NOTE)).line_height(px(17.0)).text_color(colour).child(shared(text));
            div()
                .flex_1()
                .min_w(px(96.0))
                .child(div().text_color(colour).child(shared(&row.title)))
                .children((!row.detail.is_empty()).then(|| detail(&row.detail, t.secondary.into())))
                .children(under.map(|(v, level)| detail(v, tone(level, &t))))
                .children((!row.warns.is_empty()).then(|| detail(&row.warns, t.warning.into()).debug_selector(move || format!("ft-warns-{id}"))))
        };
        let undo = (!row.undo.is_empty() && !row.off).then(|| {
            let host = self.host.clone();
            pressable(("ft-undo", id as usize), look, move |_| host.event(Event::Press(id, 1)))
                .debug_selector(move || format!("ft-undo-{id}"))
                // A press on it is not one on the row under it.
                .occlude()
                .flex_none()
                .h(px(22.0))
                .px(px(8.0))
                .flex()
                .items_center()
                .rounded_full()
                .border_1()
                .border_color(gpui::transparent_black())
                .whitespace_nowrap()
                .text_size(px(NOTE))
                .line_height(px(NOTE_LINE))
                .text_color(t.mark)
                .hover(|s| glass::lit(s, &t, look.hover))
                .child(shared(&row.undo))
        });
        let plain: Hsla = if row.off { t.disabled.into() } else { t.text.into() };
        let line = |d: Stateful<Div>| {
            d.w_full().min_h(px(HIGH)).px(px(PAD - INSET - 1.0)).py(px(5.0)).flex().flex_row().items_center().gap(px(12.0)).rounded(px(glass::ROW_RADIUS)).border_1().border_color(gpui::transparent_black())
        };
        let still = |d: Div| line(d.id(("ft-setting", id as usize)));
        // The whole row is what is pressed.
        let press = |this: &Self, event: fn(Id) -> Event| {
            let host = this.host.clone();
            if row.off {
                return still(div());
            }
            line(pressable(("ft-setting", id as usize), look, move |_| host.event(event(id)))).debug_selector(move || format!("ft-item-{id}")).hover(|s| glass::lit(s, &t, look.hover))
        };
        let value = |v: &str, level: Level| (!v.is_empty() && about_wide(v) <= VALUE_WIDE).then(|| div().flex_none().text_color(tone(level, &t)).child(shared(v)));
        match &row.set {
            Set::Switch(on) => {
                let (was, n) = self.rows.turned(id, usize::from(*on));
                let (on, look, off) = (*on, *look, row.off);
                let knob = moving("ft-knob", id, (was as f32, f32::from(u8::from(on)), n), move |at| Self::track_at(on, at, &look).when(off, |d| d.opacity(0.5)));
                out.push(press(self, Event::Click).child(text(plain, None)).children(undo).child(knob).into_any_element());
            }
            Set::Segments(options, chosen) => {
                let made = self.segments(id, options, *chosen, row.off, look);
                let wide = options.len() as f32 * segment_wide(options) > SEGMENTS_WIDE;
                out.push(still(div()).when(wide, |d| d.flex_col().items_start().gap(px(8.0)).pb(px(8.0))).child(text(plain, None)).children(undo).child(made).into_any_element());
            }
            Set::Menu(_) | Set::Popup(..) => {
                let chosen = match &row.set {
                    Set::Menu(chosen) => chosen.as_str(),
                    Set::Popup(options, chosen) => chosen.and_then(|at| options.get(at)).map_or("", String::as_str),
                    _ => return,
                };
                let host = self.host.clone();
                let base = if row.off { still(div()) } else {
                    line(pressable_at(("ft-setting", id as usize), look, move |place, window, _| host.event(Event::Menu { id, row: 0, at: menu_at(place, window.scale_factor()) })))
                        .debug_selector(move || format!("ft-item-{id}"))
                        .hover(|s| glass::lit(s, &t, look.hover))
                };
                let chosen = roster::cut(chosen).max_w(px(VALUE_WIDE)).text_color(t.secondary);
                // ChevronUp and ChevronDown, one over the other.
                let marks = div().flex_none().w(px(10.0)).flex().flex_col().items_center().text_color(t.secondary).children(["\u{E70E}", "\u{E70D}"].map(|g| Self::glyph(g, 7.0).line_height(px(7.0))));
                out.push(base.child(text(plain, None)).children(undo).child(chosen).child(marks).into_any_element());
            }
            Set::Listed(options, chosen) => {
                if !row.title.is_empty() {
                    out.push(still(div()).child(text(plain, None)).into_any_element());
                }
                for (i, option) in options.iter().enumerate() {
                    let (host, on) = (self.host.clone(), *chosen == Some(i));
                    let name = ("ft-listed", (id as usize) << 8 | i);
                    let base = if row.off { line(div().id(name)) } else { line(pressable(name, look, move |_| host.event(Event::Choose(id, i)))).hover(|s| glass::lit(s, &t, look.hover)) };
                    let mark = div().flex_none().w(px(16.0)).text_color(t.mark).children(on.then(|| Self::glyph("\u{E73E}", 13.0)));
                    out.push(base.debug_selector(move || format!("ft-option-{id}-{i}")).child(div().flex_1().min_w_0().text_color(plain).child(shared(option))).child(mark).into_any_element());
                }
            }
            Set::Offers(options, chosen) => {
                if !row.title.is_empty() {
                    out.push(still(div()).child(text(plain, None)).into_any_element());
                }
                for (i, option) in options.iter().enumerate() {
                    let (host, on) = (self.host.clone(), *chosen == Some(i));
                    let name = ("ft-listed", (id as usize) << 8 | i);
                    let base = if row.off { line(div().id(name)) } else { line(pressable(name, look, move |_| host.event(Event::Choose(id, i)))).hover(|s| glass::lit(s, &t, look.hover)) };
                    out.push(base.debug_selector(move || format!("ft-option-{id}-{i}")).py(px(7.0)).children(Self::offer(option, on, row.off, look)).into_any_element());
                }
            }
            Set::Swatches(options, chosen) => {
                let dots = options.iter().enumerate().map(|(i, option)| self.dot((id, i), option, (*chosen == Some(i), row.off), look));
                let dots = div().flex_none().max_w_full().flex().flex_row().flex_wrap().gap(px(2.0)).children(dots);
                out.push(still(div()).flex_wrap().child(text(plain, None)).children(undo).child(dots).into_any_element());
            }
            Set::Styles(options, chosen) => {
                let title = (!row.title.is_empty()).then(|| div().px(px(PAD - 8.0)).pt(px(3.0)).pb(px(6.0)).child(text(plain, None)));
                let tiles: Vec<AnyElement> = options.iter().enumerate().map(|(i, (name, stage))| self.style((id, i), (name, stage.as_ref()), (*chosen == Some(i), row.off), look, window, cx)).collect();
                out.push(div().w_full().p(px(8.0 - INSET)).children(title).child(div().w_full().flex().flex_row().flex_wrap().gap(px(4.0)).children(tiles)).into_any_element());
            }
            Set::Field { field, clears, short, buttons, .. } => {
                let Item::Field { id: field, wide, .. } = **field else { return };
                let boxed = if row.off { self.field_seen(field, look, cx) } else { self.field_box(field, false, true, look, window, cx) }.map(|d| d.when(*short, |d| d.w(px(SHORT_FIELD))));
                let buttons = self.buttons_as(&of_row(buttons, row.off), Kind::Card, look, window, cx);
                let cross = (*clears && !row.off).then(|| self.cross(id, look));
                if wide {
                    let under = div().w_full().pb(px(4.0)).flex().flex_row().items_center().gap(px(8.0)).children(boxed.map(|d| d.flex_1().min_w_0())).children(cross).children(buttons);
                    let named = div().w_full().flex().flex_row().items_center().gap(px(12.0)).child(text(plain, None)).children(undo);
                    out.push(still(div()).flex_col().gap(px(6.0)).child(named).child(under).into_any_element());
                    return;
                }
                out.push(still(div()).flex_wrap().child(text(plain, None)).children(undo).children(buttons).children(boxed).children(cross).into_any_element());
            }
            Set::Hotkey { keys, says, recording, clears } => {
                let shown = if keys.is_empty() || *recording {
                    div().flex_none().text_color(if *recording { t.mark } else { t.secondary }).child(shared(says))
                } else {
                    keycaps(keys, plain, t.edge)
                };
                let cross = (*clears && !keys.is_empty() && !*recording && !row.off).then(|| self.cross(id, look));
                out.push(press(self, Event::Click).when(*recording, |d| d.border_color(look.accent)).child(text(plain, None)).children(undo.filter(|_| !*recording)).child(shown).children(cross).into_any_element());
            }
            Set::Button { label, danger, busy } => {
                let colour = if *danger { red(&t) } else { t.mark.into() };
                let ring = busy.then(|| div().flex_none().text_color(t.mark).child(Sign::Busy.drawn(18.0, &t)));
                if label.is_empty() {
                    let base = if *busy { still(div()) } else { press(self, Event::Click) };
                    out.push(base.child(text(if row.off { plain } else { colour }, None)).children(ring).into_any_element());
                    return;
                }
                let host = self.host.clone();
                let name = ("ft-button", id as usize);
                let base = |d: Stateful<Div>| d.debug_selector(move || format!("ft-item-{id}")).flex_none().h(px(CARD_BUTTON)).px(px(12.0)).flex().items_center().rounded_full().whitespace_nowrap().text_size(px(NOTE)).line_height(px(NOTE_LINE)).border_1();
                let made = if row.off || *busy {
                    base(div().id(name)).border_color(t.line).text_color(t.disabled)
                } else {
                    base(pressable(name, look, move |_| host.event(Event::Click(id)))).border_color(t.edge).text_color(if *danger { colour } else { t.text.into() }).hover(|s| glass::lit(s, &t, look.hover))
                };
                out.push(still(div()).child(text(plain, None)).children(ring).child(made.child(shared(label))).into_any_element());
            }
            Set::Buttons(buttons) => {
                let buttons = self.buttons_as(&of_row(buttons, row.off), Kind::Card, look, window, cx);
                let buttons = div().flex_none().max_w_full().flex().flex_row().flex_wrap().justify_end().gap(px(6.0)).children(buttons);
                // Without a title to stand under, what there is to say stands under the buttons.
                let said = (row.title.is_empty() && !(row.warns.is_empty() && row.detail.is_empty())).then(|| text(plain, None).flex_none().w_full());
                out.push(still(div()).flex_wrap().when(row.title.is_empty(), |d| d.justify_start()).when(!row.title.is_empty(), |d| d.child(text(plain, None))).children(undo).child(buttons).children(said).into_any_element());
            }
            Set::List { list, buttons } => {
                if !row.title.is_empty() {
                    out.push(still(div()).child(text(plain, None)).into_any_element());
                }
                out.extend(self.list(list, (true, row.off), scene, look, cx));
                let says = row.title.is_empty() && !(row.warns.is_empty() && row.detail.is_empty());
                if !buttons.is_empty() || says {
                    let buttons = self.buttons_as(&of_row(buttons, row.off), Kind::Card, look, window, cx);
                    let said = says.then(|| text(plain, None).flex_none().w_full());
                    out.push(still(div()).flex_wrap().gap(px(6.0)).children(buttons).children(said).into_any_element());
                }
            }
            Set::Box(text, rows) => out.push(
                div()
                    .id(("ft-setting", id as usize))
                    .w_full()
                    .h(px(NOTE_LINE * f32::from((*rows).max(1)) + 14.0))
                    .px(px(PAD - INSET))
                    .py(px(7.0))
                    .overflow_y_scroll()
                    .text_size(px(SMALL))
                    .line_height(px(NOTE_LINE))
                    .text_color(t.secondary)
                    .child(shared(text))
                    .into_any_element(),
            ),
            // ChevronRight.
            Set::Link(v, level) => out.push(press(self, Event::Click).child(text(plain, Some((v, *level)))).children(value(v, *level)).child(Self::glyph("\u{E76C}", 10.0).text_color(t.secondary)).into_any_element()),
            Set::Info(v, level) => out.push(still(div()).child(text(plain, Some((v, *level)))).children(value(v, *level)).into_any_element()),
        }
    }

    /// A colour to choose, with its name over it once a pointer rests there.
    fn dot(&self, (id, i): (Id, usize), option: &Opt, (on, off): (bool, bool), look: &Look) -> AnyElement {
        let t = look.t;
        let host = self.host.clone();
        let name = ("ft-dot", (id as usize) << 8 | i);
        let tip = self.tells(&option.label).map(|label| sign::Told(shared(label)));
        let dot = div().size(px(DOT)).rounded_full().border_1().border_color(t.edge);
        let dot = match option.swatch {
            Some((r, g, b)) => dot.bg(gpui::rgb(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b))),
            // The person's own, before they have one: many colours.
            None => dot.bg(linear_gradient(135.0, linear_color_stop(gpui::rgb(0xf2994a), 0.0), linear_color_stop(gpui::rgb(0x7b61ff), 1.0))),
        };
        if off { div().id(name).opacity(0.5) } else { pressable(name, look, move |_| host.event(Event::Choose(id, i))) }
            .debug_selector(move || format!("ft-option-{id}-{i}"))
            .relative()
            .flex_none()
            .size(px(DOT_ROOM))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_2()
            .border_color(if on { t.mark.into() } else { gpui::transparent_black() })
            .when(!on && !off, |d| d.hover(|s| s.border_color(t.edge)))
            .child(dot)
            .children(tip)
            .into_any_element()
    }

    /// The switch in a page's head.
    pub(super) fn head_switch(&mut self, id: Id, says: &str, (on, enabled): (bool, bool), look: &Look) -> AnyElement {
        let t = look.t;
        let (was, n) = self.rows.turned(id, usize::from(on));
        let host = self.host.clone();
        let look = *look;
        let knob = moving("ft-knob", id, (was as f32, f32::from(u8::from(on)), n), move |at| Self::track_at(on, at, &look));
        let name = ("ft-setting", id as usize);
        if enabled { pressable(name, &look, move |_| host.event(Event::Click(id))) } else { div().id(name).opacity(0.5) }
            .debug_selector(move || format!("ft-item-{id}"))
            .flex_none()
            .h(px(30.0))
            .px(px(6.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(9.0))
            .rounded(px(glass::ROW_RADIUS))
            .border_1()
            .border_color(gpui::transparent_black())
            .text_size(px(NOTE))
            .text_color(t.secondary)
            .child(shared(says))
            .child(knob)
            .into_any_element()
    }

    /// A field that is not set now: what it holds, or what it says while it holds nothing.
    fn field_seen(&self, id: Id, look: &Look, cx: &App) -> Option<Div> {
        let field = self.fields.get(&id)?.field.read(cx);
        let says = if field.text().is_empty() { shared(field.placeholder()) } else { field.shown().into() };
        let d = div().debug_selector(move || format!("ft-seen-{id}")).flex_none().w(px(FIELD_WIDTH)).h(px(CONTROL)).px(px(8.0)).flex().items_center().rounded(px(FIELD_RADIUS));
        Some(Self::shape(d, true, &look.t).text_size(px(FONT)).line_height(px(20.0)).text_color(look.t.disabled).child(div().min_w_0().truncate().child(says)))
    }

    /// Takes away what a row holds.
    fn cross(&self, id: Id, look: &Look) -> AnyElement {
        let t = look.t;
        let host = self.host.clone();
        pressable(("ft-cross", id as usize), look, move |_| host.event(Event::Press(id, 0)))
            .debug_selector(move || format!("ft-cross-{id}"))
            // A press on it is not one on the row under it.
            .occlude()
            .flex_none()
            .size(px(22.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(gpui::transparent_black())
            .text_color(t.secondary)
            .hover(|s| glass::lit(s, &t, look.hover))
            .child(Self::glyph("\u{E711}", 9.0))
            .into_any_element()
    }

    /// Options side by side in one trough, with a mark under the one chosen that goes to the next. All are as wide as the widest
    /// needs, or share the card's width where that is less.
    pub(super) fn segments(&mut self, id: Id, options: &[String], chosen: Option<usize>, off: bool, look: &Look) -> AnyElement {
        let t = look.t;
        let (part, wide) = (1.0 / options.len().max(1) as f32, options.len() as f32 * segment_wide(options));
        let mark = chosen.map(|at| {
            let (was, n) = self.rows.turned(id, at);
            let mark = moving("ft-segment", id, (was as f32, at as f32, n), move |at| {
                let mark = div().absolute().top_0().left(relative(at * part)).w(relative(part)).h(px(SEGMENT_HIGH)).rounded(px(7.0));
                if t.high_contrast {
                    return mark.bg(t.selected_background);
                }
                let shade = vec![BoxShadow::new(px(0.0), px(1.0), t.shadow).blur_radius(px(3.0)), BoxShadow::new(px(0.0), px(0.0), gpui::black().opacity(0.07)).spread_radius(px(0.5))];
                mark.bg(if t.dark { gpui::white().opacity(0.17) } else { gpui::white() }).when(!t.dark, |d| d.shadow(shade))
            });
            div().absolute().top_0().left_0().w_full().child(mark)
        });
        let made = options.iter().enumerate().map(|(i, label)| {
            let (host, on) = (self.host.clone(), chosen == Some(i));
            let name = ("ft-choice", (id as usize) << 8 | i);
            if off { div().id(name) } else { pressable(name, look, move |_| host.event(Event::Choose(id, i))) }
                .debug_selector(move || format!("ft-option-{id}-{i}"))
                .relative()
                .w(relative(part))
                .h(px(SEGMENT_HIGH))
                .flex_none()
                .px(px(4.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.0))
                .border_1()
                .border_color(gpui::transparent_black())
                .text_size(px(NOTE))
                .line_height(px(NOTE_LINE))
                .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
                .text_color(if on && t.high_contrast { t.selected_text } else { t.text })
                .child(div().min_w_0().truncate().child(shared(label)))
        });
        div()
            .w(px(wide + 4.0))
            .min_w_0()
            .max_w_full()
            .p(px(2.0))
            .rounded(px(9.0))
            .bg(t.blank)
            .when(t.high_contrast, |d| d.border_1().border_color(t.edge))
            .when(off, |d| d.opacity(0.5))
            .child(div().relative().w_full().flex().flex_row().children(mark).children(made))
            .into_any_element()
    }

    /// One look to choose, with its name under it.
    fn style(&mut self, (id, i): (Id, usize), (name, stage): (&str, Option<&Stage>), (on, off): (bool, bool), look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let least = match stage.map(|s| &s.view) {
            Some(View::Layout { .. }) => TILE_STRIP,
            Some(View::Picture(..) | View::Moving(_)) => TILE_PICTURE,
            Some(View::Sketch(_)) => TILE_SKETCH,
            _ => TILE,
        };
        let seen = stage.map(|s| self.view(&s.view, look, window, cx));
        let host = self.host.clone();
        let over = ("ft-style", (id as usize) << 8 | i);
        // It lies over what it is a look of, so that nothing of that takes the pointer.
        let over = if off { div().id(over).block_mouse_except_scroll() } else { pressable(over, look, move |_| host.event(Event::Choose(id, i))) }
            .debug_selector(move || format!("ft-option-{id}-{i}"))
            .absolute()
            .inset_0()
            .rounded(px(10.0))
            .border_2()
            .border_color(if on { look.accent } else { gpui::transparent_black() })
            .when(!on && !off, |d| d.hover(|s| glass::lit(s, &t, look.hover)));
        div()
            .relative()
            .flex_1()
            .min_w(px(least))
            .px(px(8.0))
            .pt(px(12.0))
            .pb(px(7.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.0))
            .when(off, |d| d.opacity(0.5))
            .child(div().w_full().min_h(px(40.0)).flex_1().flex().items_center().justify_center().children(seen))
            .child(div().text_size(px(NOTE)).line_height(px(NOTE_LINE)).when(on, |d| d.font_weight(FontWeight::SEMIBOLD)).text_color(if on { t.text } else { t.secondary }).child(shared(name)))
            .child(over)
            .into_any_element()
    }

    /// What a group's rows come to, on a ground of its own at the top of the card.
    fn stage(&mut self, stage: &Stage, look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let seen = self.view(&stage.view, look, window, cx);
        let shape = |d: Div| d.w_full().bg(t.background).border_1().border_color(t.edge).when(!t.high_contrast, |d| d.shadow(vec![BoxShadow::new(px(0.0), px(6.0), gpui::black().opacity(0.10)).blur_radius(px(18.0))]));
        let logo = (stage.place != Place::Plain).then(|| self.logo_for(window.scale_factor())).flatten();
        let row = |end: Option<AnyElement>| {
            shape(div())
                .h(px(STAGE_ROW))
                .rounded(px(glass::CARD_RADIUS))
                .px(px(14.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .children(logo.map(|p| img(ImageSource::Render(p.0)).flex_none().size(px(bar::LOGO))))
                .child(roster::cut(PLACEHOLDER.s()).flex_1().text_size(px(15.0)).text_color(t.secondary))
                .children(end)
        };
        let made = match stage.place {
            Place::InputRow => row(Some(seen)),
            Place::AboveInput => div().w_full().flex().flex_col().gap(px(8.0)).child(seen).child(row(None).when(!t.high_contrast, |d| d.opacity(0.55))),
            Place::Plain => div().w_full().flex().justify_center().child(seen),
        };
        let (from, to) = if t.dark { (0x26344a, 0x4a3a37) } else { (0xd9e4f4, 0xf0e2da) };
        div()
            .debug_selector(|| "ft-stage".into())
            .relative()
            .w_full()
            .px(px(28.0))
            .py(px(24.0))
            .flex()
            .justify_center()
            .rounded_t(px(glass::CARD_RADIUS - 1.0))
            .overflow_hidden()
            .map(|d| if t.high_contrast { d.bg(t.background).border_b_1().border_color(t.edge) } else { d.bg(linear_gradient(110.0, linear_color_stop(gpui::rgb(from), 0.0), linear_color_stop(gpui::rgb(to), 1.0))) })
            .child(div().w_full().max_w(px(STAGE_WIDE)).child(made))
            .child(div().absolute().inset_0().block_mouse_except_scroll())
            .into_any_element()
    }

    /// Has what is drawn there drawn again `after` a while: as long as it is in sight, and the window is the one in use.
    fn plays(&self, after: Duration, cx: &mut Context<Self>) -> Canvas<()> {
        let this = cx.weak_entity();
        let look = move |bounds: Bounds<Pixels>, _, window: &mut Window, cx: &mut App| {
            if window.is_window_active() && bounds.intersects(&window.content_mask().bounds) {
                let _ = this.update(cx, |this, cx| this.rows.again.after(after, window, cx));
            }
        };
        canvas(|_, _, _| (), look).absolute().inset_0().size_full()
    }

    fn view(&mut self, view: &View, look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let scale = window.scale_factor();
        let still = cx.reduce_motion();
        let shape = |picture: &Picture| {
            let (w, h) = picture.size();
            let high = STAGE_PICTURE.min(h as f32);
            (high * w as f32 / h.max(1) as f32, high)
        };
        match view {
            // It grows and shrinks to what was chosen.
            View::Sketch(Sketch::Wide(wide)) => {
                let (was, n) = self.rows.turned(SKETCHED, *wide as usize);
                if n == 0 {
                    return Sketch::Wide(*wide).drawn(look);
                }
                let (from, to, look) = (was as f32, *wide as f32, *look);
                let name = SharedString::from(format!("ft-wide-{n}"));
                div().w_full().moves(name, Move::once(MOVES).eased(), move |d, k| d.child(sketch::as_wide(from + (to - from) * k, &look))).into_any_element()
            }
            View::Sketch(sketch) => sketch.drawn(look),
            View::Gauge(g) => {
                let plays = gauge::pace(g, &t, still).map(|after| self.plays(after, cx));
                gauge::draw(g, &t, scale, still, 1.0).children(plays).into_any_element()
            }
            View::Moving(m) => {
                let (wide, high) = shape(m.picture(&t));
                let plays = m.pace(still, &t).map(|after| self.plays(after, cx));
                div().relative().max_w_full().w(px(wide)).h(px(high)).child(m.draw(still, &t).size_full()).children(plays).into_any_element()
            }
            View::Picture(light, dark) => {
                let picture = dark.as_ref().filter(|_| t.dark).unwrap_or(light);
                let (wide, high) = shape(picture);
                img(ImageSource::Render(picture.drawn_at((wide * scale).round() as u32).0)).max_w_full().w(px(wide)).h(px(high)).object_fit(ObjectFit::Contain).into_any_element()
            }
            View::Layout { tree, images, tint } => {
                let accent = match tint.filter(|_| !t.high_contrast) {
                    Some(tint) => crate::strip::tinted(tint, &t),
                    None => t.selected_background.into(),
                };
                let mut scene = blocks::Scene {
                    tree,
                    local: &mut self.rows.local,
                    slides: &self.rows.slides,
                    images,
                    scale,
                    theme: &t,
                    accent,
                    at: tree.progress.map_or(0, |p| p.at),
                    send: Rc::new(|_, _| ()),
                    list_open: false,
                    second: None,
                    legacy: false,
                    quiet: None,
                    glide: Default::default(),
                    fade: None,
                    serial: 0,
                    bar_visible: false,
                    lines_visible: false,
                    still,
                    moves: None,
                };
                let content = scene.node(&tree.root, false, false);
                let edge = scene.edge();
                let plays = scene.moves.map(|after| self.plays(after, cx));
                div()
                    .relative()
                    .w_full()
                    .h(px(tree.height as f32))
                    .overflow_hidden()
                    .rounded(px(9.0))
                    .bg(t.background)
                    .border_1()
                    .border_color(t.edge)
                    .children(tint.filter(|_| !t.high_contrast).map(|_| div().absolute().inset_0().bg(linear_gradient(90.0, linear_color_stop(accent.opacity(0.10), 0.0), linear_color_stop(accent.opacity(0.02), 1.0)))))
                    .child(div().relative().size_full().flex().flex_col().child(content))
                    .children(edge)
                    .children(plays)
                    .into_any_element()
            }
        }
    }

    /// The bar over a page; `title` and `lead` are what stands on one without a way back.
    pub(super) fn page_bar(&self, bar: &Bar, title: &str, lead: Vec<AnyElement>, look: &Look, scale: f32) -> AnyElement {
        let t = look.t;
        let name = div().flex_none().max_w(px(320.0)).flex().flex_row().items_center().gap(px(8.0)).children(bar.picture.as_ref().map(|p| shop::tile(Some(p), 20.0, look, scale))).child(roster::cut(&bar.title).text_size(px(14.0)).font_weight(FontWeight::SEMIBOLD));
        let base = div().h(px(BAR)).w_full().flex_none().px(px(PAGE_PAD)).flex().flex_row().items_center().justify_center();
        let Some((id, back)) = &bar.back else {
            let gone = -f32::from(self.scroll.offset().y);
            let seen = ((gone - HEAD_GONE.0) / (HEAD_GONE.1 - HEAD_GONE.0)).clamp(0.0, 1.0);
            let title = super::page_title(title).opacity(1.0 - seen);
            let name = (seen > 0.0).then(|| div().debug_selector(|| "ft-bar-name".into()).absolute().inset_0().flex().items_center().justify_center().opacity(seen).child(name));
            let row = div().relative().w_full().max_w(px(PAGE_WIDE)).flex().flex_row().items_center().gap(px(8.0)).child(title).children(lead).children(name);
            return base
                .debug_selector(|| "ft-bar".into())
                .relative()
                .h(px(TITLE_BAR.0))
                .pt(px(TITLE_BAR.1))
                .justify_start()
                .child(row)
                .children((seen > 0.0).then(|| glass::hairline(&t, 0.0).right_0().bottom_0().opacity(seen)))
                .into_any_element();
        };
        let (host, id) = (self.host.clone(), *id);
        let back = pressable(("ft-back", id as usize), look, move |_| host.event(Event::Click(id)))
            .debug_selector(move || format!("ft-item-{id}"))
            .ml(px(-8.0))
            .h(px(CONTROL))
            .px(px(8.0))
            .max_w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .rounded(px(glass::ROW_RADIUS))
            .border_1()
            .border_color(gpui::transparent_black())
            .text_color(t.mark)
            .hover(|s| glass::lit(s, &t, look.hover))
            // ChevronLeft.
            .child(Self::glyph("\u{E76B}", 12.0))
            .child(roster::cut(back));
        let side = || div().flex_1().min_w_0().flex();
        base.debug_selector(|| "ft-bar".into()).relative().child(side().child(back)).child(name).child(side()).into_any_element()
    }

    /// The page's parts, coming from the side it was gone to.
    pub(super) fn coming(page: u32, comes: Comes, parts: Vec<Div>) -> Vec<AnyElement> {
        let from = match comes {
            Comes::There => return parts.into_iter().map(IntoElement::into_any_element).collect(),
            Comes::Right => FROM,
            Comes::Left => -FROM,
        };
        let all = div().relative().flex_none().w_full().flex().flex_col().gap(px(10.0)).children(parts);
        vec![all.moves(("ft-comes", page as usize), Move::once(COMES).eased(), move |d, k| d.left(px(from * (1.0 - k))).opacity(k)).into_any_element()]
    }

    /// Back by the keyboard or by the mouse's own button for it.
    pub(super) fn goes_back(d: Stateful<Div>, bar: Option<&Bar>, host: &Rc<dyn CentreHost>) -> Stateful<Div> {
        let Some((id, _)) = bar.and_then(|b| b.back.as_ref()) else { return d };
        let (id, by_key, by_mouse) = (*id, host.clone(), host.clone());
        d.capture_key_down(move |event: &KeyDownEvent, _, cx| {
            let m = event.keystroke.modifiers;
            if event.keystroke.key == "left" && m.alt && !m.control && !m.shift && !m.platform {
                by_key.event(Event::Click(id));
                cx.stop_propagation();
            }
        })
        .on_mouse_down(MouseButton::Navigate(NavigationDirection::Back), move |_, _, cx| {
            by_mouse.event(Event::Click(id));
            cx.stop_propagation();
        })
    }
}

/// How wide each segment is: the widest's, so that the mark keeps its shape on its way.
fn segment_wide(options: &[String]) -> f32 {
    options.iter().map(|o| about_wide(o) * NOTE / FONT + 26.0).fold(SEGMENT, f32::max).ceil()
}

#[cfg(test)]
mod tests;
