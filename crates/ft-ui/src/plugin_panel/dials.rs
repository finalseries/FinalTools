//! Cards about things of which a part is left ([`ui::Dial`]): rings around a sign, a number, what it is of, and what can be
//! done about it. Three or more stand side by side; one or two lie, the rings beside the words. Those there are too many of are
//! small, four side by side under them, and the ones above are then less high.

use std::collections::HashSet;
use std::time::Instant;

use ft_plugin_core::protocol::{Level, MAX_RINGS};
use ft_plugin_core::ui::{self, Dial, DialButton};
use gpui::{div, img, prelude::*, px, AnyElement, BoxShadow, Context, Div, ElementId, FontWeight, Hsla, ImageSource, SharedString, Window};

use super::{one_line, recorder, tile_of, Look, Panel, PanelEvent, PanelScene, BODY_FONT, GAP, SMALL_FONT, SMALL_LINE, TITLE_FONT, TITLE_LINE};
use crate::glass::{self, Glassy};
use crate::glow;
use crate::input_window::{InputEvent, InputHost, InputWindow};
use crate::{gauge, theme::Theme};

/// The most that lie.
const LYING: usize = 2;
/// Around what is on a card: beside it, above and below. One that lies has the same on every side.
const SIDES: f32 = 10.0;
const ABOVE: f32 = 16.0;
const BELOW: f32 = 14.0;
const AROUND: f32 = 18.0;
const NAME_LINE: f32 = 18.0;
const TINY_FONT: f32 = 11.0;
const TINY_LINE: f32 = 15.0;
const NUMBER_FONT: f32 = 30.0;
const NUMBER_LINE: f32 = 36.0;
const UNIT_FONT: f32 = 17.0;
const BUTTON: f32 = 26.0;
/// Between the parts of a card, and on both sides of the line over its foot.
const APART: f32 = 10.0;
/// A ring that goes out from a button ends before what stands under it.
const FOOT_APART: f32 = 7.0;
/// How long a ring turns to a new number.
const TURN: f32 = 0.7;
const PALE: f32 = 0.55;
/// The rings of one card alone where the panel is high, and what is then left over and under them together.
const LARGE: f32 = 172.0;
const ROOMY: f32 = 36.0;

/// The rings of a card with small ones under it, what is around it, above and below, between its parts, and its number.
const TIGHT_SIDE: f32 = 58.0;
const TIGHT_ABOVE: f32 = 9.0;
const TIGHT_BELOW: f32 = 8.0;
const TIGHT_APART: f32 = 4.0;
const TIGHT_NUMBER: (f32, f32, f32) = (24.0, 28.0, 14.0);
/// Small cards side by side, how high one is, between two, its rings, and its number.
const ACROSS: usize = 4;
const SMALL_CARD: f32 = 48.0;
const SMALL_GAP: f32 = 6.0;
const SMALL_SIDE: f32 = 32.0;
const SMALL_NUMBER: f32 = 14.5;

/// How the cards of one component are.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Lies,
    Stands,
    /// With small ones under it.
    Tight,
}

impl Way {
    fn of(dials: &[Dial], rest: &[Dial]) -> Way {
        match () {
            _ if !rest.is_empty() => Way::Tight,
            _ if dials.len() <= LYING => Way::Lies,
            _ => Way::Stands,
        }
    }

    fn side(self, count: usize) -> f32 {
        if self == Way::Tight { TIGHT_SIDE } else { side(count) }
    }

    /// Between the parts of a card.
    fn apart(self) -> f32 {
        if self == Way::Tight { TIGHT_APART } else { APART }
    }

    /// The letters of the number, its line, and the letters of its unit.
    fn number(self) -> (f32, f32, f32) {
        if self == Way::Tight { TIGHT_NUMBER } else { (NUMBER_FONT, NUMBER_LINE, UNIT_FONT) }
    }
}

/// A ring on its way from one number to another.
pub(super) struct Turn {
    from: f32,
    to: f32,
    since: Instant,
}

impl Turn {
    /// Where it is so many seconds after it began: fast at first.
    fn at(&self, seconds: f32) -> f32 {
        let left = 1.0 - (seconds / TURN).min(1.0);
        self.from + (self.to - self.from) * (1.0 - left.powi(3))
    }
}

/// How wide and high the rings are.
fn side(count: usize) -> f32 {
    match count {
        1 => 128.0,
        2 => 104.0,
        3 | 4 => 92.0,
        _ => 80.0,
    }
}

fn lines(text: &str) -> f32 {
    if text.is_empty() {
        0.0
    } else {
        text.split('\n').count() as f32
    }
}

fn title_line(dial: &Dial, lies: bool) -> f32 {
    if lies && dial.value.is_empty() {
        TITLE_LINE
    } else {
        NAME_LINE
    }
}

fn words_height(dial: &Dial, way: Way) -> f32 {
    let lies = way == Way::Lies;
    let number = if dial.value.is_empty() { 0.0 } else { way.number().1 };
    let below = if dial.lines.is_empty() { 0.0 } else { 2.0 * APART + 1.0 + dial.lines.len() as f32 * SMALL_LINE };
    let rows = if lies { dial.buttons.len().min(1) } else { dial.buttons.len() } as f32;
    let foot = if dial.foot.is_empty() { 0.0 } else { FOOT_APART + TINY_LINE };
    let gap = if lies && dial.value.is_empty() { APART } else { 0.0 };
    lines(&dial.title) * title_line(dial, lies) + lines(&dial.subtitle) * TINY_LINE + gap + number + lines(&dial.label) * NAME_LINE + lines(&dial.note) * SMALL_LINE + below + rows * (way.apart() + BUTTON) + foot
}

/// The height of all of them.
pub(super) fn height(dials: &[Dial], rest: &[Dial]) -> f32 {
    let rows = rest.len().div_ceil(ACROSS) as f32;
    cards_height(dials, Way::of(dials, rest)) + if rest.is_empty() { 0.0 } else { GAP + rows * (SMALL_CARD + SMALL_GAP) - SMALL_GAP }
}

/// The height of the large ones: the highest one's, for all.
fn cards_height(dials: &[Dial], way: Way) -> f32 {
    let of = |d: &Dial| {
        let (words, side) = (words_height(d, way), way.side(dials.len()));
        match way {
            Way::Lies => words.max(side) + 2.0 * AROUND,
            Way::Stands => ABOVE + side + APART + words + BELOW,
            Way::Tight => TIGHT_ABOVE + side + TIGHT_APART + words + TIGHT_BELOW,
        }
    };
    dials.iter().map(of).fold(0.0, f32::max)
}

/// What ring `k` of a dial is remembered under.
fn ring_of(id: &str, dial: &str, k: usize) -> String {
    tile_of(&tile_of(id, dial), &k.to_string())
}

/// The rings under `node`, as they are remembered.
pub(super) fn rings_under(node: &ui::Node, out: &mut HashSet<String>) {
    match &node.kind {
        ui::Kind::Column { children } | ui::Kind::Row { children } => children.iter().for_each(|c| rings_under(c, out)),
        ui::Kind::Dials { dials, rest, .. } => out.extend(dials.iter().chain(rest).flat_map(|d| (0..d.rings.len()).map(|k| ring_of(&node.id, &d.id, k)))),
        ui::Kind::Switches { switches, .. } => out.extend(switches.iter().map(|s| super::switches::ring_of(&node.id, &s.id))),
        _ => {}
    }
}

/// What a button is recorded and focused under.
pub(super) fn button_of(id: &str, dial: &str, button: &str) -> String {
    tile_of(&tile_of(id, dial), button)
}

/// The keys of what can be pressed, in order: the buttons, and the small cards.
pub(super) fn buttons<'a>(id: &'a str, dials: &'a [Dial], rest: &'a [Dial]) -> impl Iterator<Item = String> + 'a {
    let buttons = dials.iter().flat_map(move |d| d.buttons.iter().filter(|b| b.enabled).map(move |b| button_of(id, &d.id, &b.id)));
    buttons.chain(rest.iter().map(move |d| tile_of(id, &d.id)))
}

/// Between two pictures of what moves on them for as long as they are there, or none.
pub(super) fn pace(dials: &[Dial], rest: &[Dial], still: bool) -> Option<std::time::Duration> {
    let glows = dials.iter().flat_map(|d| &d.buttons).filter(|b| b.enabled).filter_map(|b| glow::pace(b.glow, still));
    glows.chain(dials.iter().chain(rest).filter_map(|d| glow::halo_pace(d.halo, still))).min()
}

/// The button with this key as an event says it.
pub(super) fn pressed(key: &str) -> Option<ui::Event> {
    let (list, rest) = key.split_once('/')?;
    let (row, button) = rest.split_once('/')?;
    Some(ui::Event::RowButton { list: list.into(), row: row.into(), button: button.into() })
}

/// Lines of text in one style, each cut off where the card ends.
fn text(of: &str, font: f32, line: f32, colour: Hsla) -> Vec<Div> {
    let one = |text: &str| div().w_full().text_size(px(font)).line_height(px(line)).h(px(line)).text_color(colour).whitespace_nowrap().overflow_hidden().text_ellipsis().child(SharedString::from(text.to_string()));
    if of.is_empty() {
        Vec::new()
    } else {
        of.split('\n').map(one).collect()
    }
}

fn number_colour(level: Level, t: &Theme) -> Hsla {
    match level {
        Level::Error => gauge::colour(level, t),
        Level::Info | Level::Warning => t.text.into(),
    }
}

impl Panel {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn dials(&mut self, id: &str, (dials, rest): (&[Dial], &[Dial]), more: f32, scene: &PanelScene, host: &std::rc::Rc<dyn InputHost>, look: &Look, window: &mut Window, cx: &mut Context<InputWindow>, animate: &mut bool) -> AnyElement {
        let way = Way::of(dials, rest);
        let high = cards_height(dials, way) + more;
        let cards: Vec<AnyElement> = dials.iter().map(|d| self.dial(id, d, (dials.len(), high), way, scene, host, look, window, cx, animate).h(px(high)).into_any_element()).collect();
        let cards = div().w_full().grid().grid_cols(dials.len().max(1) as u16).gap(px(GAP)).children(cards);
        if rest.is_empty() {
            return cards.into_any_element();
        }
        let small: Vec<AnyElement> = rest.iter().map(|d| self.small_dial(id, d, scene, host, look, window, cx, animate)).collect();
        div().w_full().flex().flex_col().gap(px(GAP)).child(cards).child(div().w_full().grid().grid_cols(ACROSS as u16).gap(px(SMALL_GAP)).children(small)).into_any_element()
    }

    /// The rings of a dial in a box of this side, with its sign in the middle.
    #[allow(clippy::too_many_arguments)]
    fn dial_rings(&mut self, id: &str, dial: &Dial, side: f32, scene: &PanelScene, look: &Look, window: &Window, animate: &mut bool) -> Div {
        let t = &look.t;
        let line = side * 0.07;
        let parts: Vec<gauge::Part> = dial.rings.iter().enumerate().map(|(k, r)| gauge::Part { value: self.turned(ring_of(id, &dial.id, k), r.value, look.still, animate), ..gauge::Part::of(r, t) }).collect();
        let sign = side * if parts.len() > 1 { 0.3 } else { 0.36 };
        let found = dial.icon.and_then(|k| scene.pictures.iter().find(|(x, _)| *x == k)).map(|(_, p)| p.drawn_at((sign * window.scale_factor()).round() as u32));
        let nothing = parts.is_empty();
        let drawn = if nothing { vec![gauge::Part { value: 0.0, mark: None, colour: t.secondary.into() }] } else { parts };
        div()
            .relative()
            .flex_none()
            .size(px(side))
            .flex()
            .items_center()
            .justify_center()
            .child(gauge::rings(drawn, side, [line; MAX_RINGS], line * 0.5, t).when(dial.pale, |d| d.opacity(PALE)))
            .children(found.map(|p| img(ImageSource::Render(p.0)).size(px(sign)).when(nothing, |i| i.opacity(gauge::FAINT))))
    }

    /// A small card, all of which is a button.
    #[allow(clippy::too_many_arguments)]
    fn small_dial(&mut self, id: &str, dial: &Dial, scene: &PanelScene, host: &std::rc::Rc<dyn InputHost>, look: &Look, window: &mut Window, cx: &mut Context<InputWindow>, animate: &mut bool) -> AnyElement {
        let t = &look.t;
        let secondary = Hsla::from(t.secondary);
        let rings = self.dial_rings(id, dial, SMALL_SIDE, scene, look, window, animate);
        let key = tile_of(id, &dial.id);
        let handle = self.handles.get(&key).cloned();
        let focused = handle.as_ref().is_some_and(|h| h.is_focused(window));
        let number = (!dial.value.is_empty()).then(|| {
            div().flex_none().flex().items_baseline().font_weight(FontWeight::SEMIBOLD).text_color(number_colour(dial.level, t)).when(dial.pale, |d| d.opacity(PALE)).child(div().text_size(px(SMALL_NUMBER)).child(one_line(&dial.value))).child(div().text_size(px(TINY_FONT)).child(one_line(&dial.unit)))
        });
        let name = div().min_w_0().overflow_hidden().text_ellipsis().text_size(px(SMALL_FONT)).when(dial.pale, |d| d.text_color(secondary)).child(one_line(&dial.title));
        let note = dial.halo.map_or(secondary, |level| glow::halo_colour(level, t));
        let says = div().min_w_0().overflow_hidden().text_ellipsis().text_size(px(TINY_FONT)).text_color(note).when(dial.halo.is_some(), |d| d.font_weight(FontWeight::SEMIBOLD)).child(one_line(dial.note.split('\n').next().unwrap_or_default()));
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .whitespace_nowrap()
            .child(name.w_full().h(px(TINY_LINE)).line_height(px(TINY_LINE)))
            .child(div().w_full().h(px(NAME_LINE)).line_height(px(NAME_LINE)).flex().items_baseline().gap(px(5.0)).children(number).child(says));
        let mut card = div()
            .id(ElementId::Name(SharedString::from(format!("ft-plugin-dial-{key}"))))
            .relative()
            .min_w_0()
            .h(px(SMALL_CARD))
            .px(px(8.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(px(glass::ROW_RADIUS))
            .raised(t)
            .when(focused, |d| d.border_color(look.accent))
            .children(dial.halo.map(|level| glow::halo(level, glass::ROW_RADIUS, t, look.still)))
            .child(recorder(self.drawn.clone(), key.clone()))
            .child(rings)
            .child(words);
        if let Some(h) = &handle {
            card = card.track_focus(h);
        }
        let (host, hover, list, row) = (host.clone(), look.raised_hover, id.to_string(), dial.id.clone());
        card.cursor_pointer()
            .hover(move |s| glass::lit(s, t, hover))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.panel.focus(&key, window, cx);
                host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::RowClicked { list: list.clone(), row: row.clone() })));
                cx.notify();
            }))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn dial(&mut self, id: &str, dial: &Dial, (count, high): (usize, f32), way: Way, scene: &PanelScene, host: &std::rc::Rc<dyn InputHost>, look: &Look, window: &mut Window, cx: &mut Context<InputWindow>, animate: &mut bool) -> Div {
        let t = &look.t;
        let secondary = Hsla::from(t.secondary);
        let (lies, apart, (number_font, number_line, unit_font)) = (way == Way::Lies, way.apart(), way.number());
        // One alone in a high panel has larger rings.
        let side = if lies && count == 1 { (high - 2.0 * AROUND - ROOMY).clamp(way.side(count), LARGE) } else { way.side(count) };
        let rings = self.dial_rings(id, dial, side, scene, look, window, animate);

        let title = if title_line(dial, lies) > NAME_LINE { (TITLE_FONT, TITLE_LINE) } else { (BODY_FONT, NAME_LINE) };
        let number = (!dial.value.is_empty()).then(|| {
            div()
                .w_full()
                .h(px(number_line))
                .flex()
                .items_baseline()
                .when(!lies, |d| d.justify_center())
                .line_height(px(number_line))
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .overflow_hidden()
                .text_color(number_colour(dial.level, t))
                .when(dial.pale, |d| d.opacity(PALE))
                .child(div().text_size(px(number_font)).child(one_line(&dial.value)))
                .child(div().ml(px(1.0)).text_size(px(unit_font)).when(dial.level != Level::Error, |d| d.text_color(secondary)).child(one_line(&dial.unit)))
        });
        let more = (!dial.lines.is_empty()).then(|| {
            let each = dial.lines.iter().map(|l| {
                let right = div().flex_none().max_w_full().overflow_hidden().text_ellipsis().font_weight(FontWeight::SEMIBOLD).text_color(number_colour(l.level, t)).debug_selector(|| "ft-plugin-dial-right".into()).child(one_line(&l.right));
                div().w_full().h(px(SMALL_LINE)).line_height(px(SMALL_LINE)).text_size(px(SMALL_FONT)).flex().justify_between().whitespace_nowrap().text_color(secondary).child(div().min_w_0().overflow_hidden().text_ellipsis().child(one_line(&l.left))).child(right)
            });
            div().w_full().mt(px(APART)).pt(px(APART)).border_t_1().border_color(t.line).children(each)
        });
        // Two on each of two cards have little room: it goes to their words.
        let tight = count > 1 && dial.buttons.len() > 1;
        let buttons: Vec<AnyElement> = dial.buttons.iter().map(|b| self.dial_button(id, &dial.id, b, (way, tight, lies && count == 1), host, look, window, cx)).collect();
        let most = dial.buttons.iter().filter_map(|b| b.glow).map(|g| g.step).max().unwrap_or(0);
        // A colour of its own for what it says of the glow, and heavier with it.
        let (says, weight) = match most {
            0 => dial.halo.map_or((secondary, FontWeight::NORMAL), |level| (glow::halo_colour(level, t), FontWeight::SEMIBOLD)),
            _ if t.high_contrast => (t.text.into(), FontWeight::BOLD),
            1 => (glow::colour(1, t), FontWeight::NORMAL),
            2 => (glow::colour(2, t), FontWeight::SEMIBOLD),
            _ => (glow::colour(3, t), FontWeight::BOLD),
        };
        let words = div()
            .min_w_0()
            .w_full()
            .when(lies, |d| d.flex_1())
            .when(!lies, |d| d.mt(px(apart)).text_center())
            .flex()
            .flex_col()
            .children(text(&dial.title, title.0, title.1, t.text.into()).into_iter().map(|d| d.font_weight(FontWeight::SEMIBOLD)))
            .children(text(&dial.subtitle, TINY_FONT, TINY_LINE, secondary))
            .when(lies && dial.value.is_empty(), |d| d.child(div().h(px(APART))))
            .children(number)
            .children(text(&dial.label, BODY_FONT, NAME_LINE, t.text.into()).into_iter().map(|d| d.font_weight(FontWeight::MEDIUM)))
            .children(text(&dial.note, SMALL_FONT, SMALL_LINE, secondary))
            .children(more)
            .when(!buttons.is_empty(), |d| d.child(div().w_full().flex().when(!lies, |d| d.flex_col()).when(lies, |d| d.mt(px(APART)).gap(px(GAP))).children(buttons)))
            .children(text(&dial.foot, TINY_FONT, TINY_LINE, says).into_iter().take(1).map(|d| d.mt(px(FOOT_APART)).font_weight(weight)));

        let card = div().relative().min_w_0().flex().items_center().rounded(px(glass::CARD_RADIUS)).raised(t).children(dial.halo.map(|level| glow::halo(level, glass::CARD_RADIUS, t, look.still))).child(recorder(self.drawn.clone(), tile_of(id, &dial.id)));
        if lies {
            // One alone has room to spare: what it says stands in the middle.
            let words = if count == 1 { div().flex_none().w(px(ALONE)).max_w_full().child(words) } else { words };
            card.flex_row().when(count == 1, |d| d.justify_center()).gap(px(if count == 1 { 28.0 } else { AROUND })).p(px(AROUND)).child(rings).child(words)
        } else {
            let (above, below) = if way == Way::Tight { (TIGHT_ABOVE, TIGHT_BELOW) } else { (ABOVE, BELOW) };
            card.flex_col().px(px(SIDES)).pt(px(above)).pb(px(below)).child(rings).child(words)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn dial_button(&self, id: &str, dial: &str, b: &DialButton, (way, tight, alone): (Way, bool, bool), host: &std::rc::Rc<dyn InputHost>, look: &Look, window: &mut Window, cx: &mut Context<InputWindow>) -> AnyElement {
        let t = &look.t;
        let lies = way == Way::Lies;
        let key = button_of(id, dial, &b.id);
        let handle = self.handles.get(&key).cloned();
        let focused = handle.as_ref().is_some_and(|h| h.is_focused(window));
        let glow = b.glow.filter(|_| b.enabled);
        // It has a ground of its own then, but for high contrast.
        let warned = glow.filter(|_| !t.high_contrast);
        let ink = warned.and_then(glow::ink);
        let on_fill = ink.unwrap_or(t.selected_text.into());
        let solid = ink.is_some() || b.strong && warned.is_none();
        let loud = glow.is_some_and(|g| g.step >= 3);
        let words = div().min_w_0().overflow_hidden().text_ellipsis().child(one_line(&b.label));
        let radius = BUTTON / 2.0;
        let mut face = div()
            .id(ElementId::Name(SharedString::from(format!("ft-plugin-dial-{key}"))))
            .debug_selector({
                let key = key.clone();
                move || format!("ft-plugin-dial-{key}")
            })
            .relative()
            .w_full()
            .h(px(BUTTON))
            // What warns shows beside the words, as far as these leave it room: one of two cards has little.
            .px(px(match warned {
                _ if !lies || tight => 6.0,
                Some(_) if alone => 30.0,
                Some(_) => 18.0,
                None => 16.0,
            }))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(radius))
            .border_1()
            .text_size(px(SMALL_FONT))
            .font_weight(if solid || loud { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
            .whitespace_nowrap()
            .text_color(match (b.enabled, solid) {
                (_, true) => on_fill,
                (true, false) => t.text.into(),
                (false, false) => t.disabled.into(),
            })
            .when(b.enabled && !solid && warned.is_none(), |d| d.raised(t))
            .when(warned.is_some(), |d| d.border_color(gpui::transparent_black()))
            .when(!b.enabled && !solid, |d| d.border_color(t.line))
            .when(b.strong && warned.is_none(), |d| d.accented(t))
            .when(glow.is_some() && warned.is_none() && !b.strong, |d| d.border_color(glow::colour(0, t)))
            .when(focused, |d| d.border_color(if solid { on_fill } else { look.accent }).when(solid, |d| d.shadow(vec![BoxShadow::new(px(0.0), px(0.0), look.accent).spread_radius(px(2.0))])))
            .child(match warned {
                Some(g) => glow::plate(words, g),
                None => words,
            });
        if let Some(h) = &handle {
            face = face.track_focus(h);
        }
        if b.enabled {
            let (host, event, focus) = (host.clone(), pressed(&key), key.clone());
            let (hover, warned) = (look.raised_hover, warned.is_some());
            let on_hover = if solid { on_fill.opacity(0.6) } else { Hsla::from(t.text).opacity(0.5) };
            face = face.cursor_pointer().hover(move |s| if solid || warned { s.border_color(on_hover) } else { glass::lit(s, t, hover) }).on_click(cx.listener(move |this, _, window, cx| {
                this.panel.focus(&focus, window, cx);
                if let Some(event) = event.clone() {
                    host.event(InputEvent::Panel(PanelEvent::Component(event)));
                }
                cx.notify();
            }));
        }
        div().relative().when(!lies, |d| d.w_full().mt(px(way.apart()))).when(lies, |d| d.min_w_0()).children(warned.map(|g| glow::ground(g, t, look.still))).child(face).children(glow.map(|g| glow::over(g, t, look.still))).child(recorder(self.drawn.clone(), key)).into_any_element()
    }

    /// The rings that are remembered, and where each goes.
    #[cfg(test)]
    pub(crate) fn rings(&self) -> std::collections::HashMap<String, f32> {
        self.turns.iter().map(|(ring, turn)| (ring.clone(), turn.to)).collect()
    }

    /// How far the ring remembered under `key` is filled now, on its way to `value`.
    pub(super) fn turned(&mut self, key: String, value: u8, still: bool, animate: &mut bool) -> f32 {
        let (to, now) = (f32::from(value) / 100.0, Instant::now());
        let turn = self.turns.entry(key).or_insert(Turn { from: 0.0, to: 0.0, since: now });
        if turn.to != to {
            *turn = Turn { from: turn.at(turn.since.elapsed().as_secs_f32()), to, since: now };
        }
        if still {
            return to;
        }
        let gone = turn.since.elapsed().as_secs_f32();
        *animate |= gone < TURN;
        turn.at(gone)
    }
}

/// The width of what a card alone says.
const ALONE: f32 = 340.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_turns_from_where_it_is() {
        let turn = Turn { from: 0.2, to: 1.0, since: Instant::now() };
        assert_eq!((turn.at(0.0), turn.at(TURN), turn.at(9.0)), (0.2, 1.0, 1.0));
        assert!(turn.at(TURN / 2.0) > 0.6, "fast at first");
    }

    #[test]
    fn a_button_s_key_leads_back_to_it() {
        let key = button_of("d", "a.b", "use");
        assert_eq!(pressed(&key), Some(ui::Event::RowButton { list: "d".into(), row: "a.b".into(), button: "use".into() }));
        assert_eq!(pressed("d/a"), None);
    }

    #[test]
    fn the_highest_card_is_every_card_s_height() {
        let short = Dial { title: "x".into(), ..Dial::default() };
        let long = Dial { note: "a\nb".into(), foot: "c".into(), ..short.clone() };
        let three = |last: &Dial| height(&[short.clone(), short.clone(), last.clone()], &[]);
        assert_eq!(three(&long) - three(&short), 2.0 * SMALL_LINE + FOOT_APART + TINY_LINE);
        let untitled = Dial { title: String::new(), ..short.clone() };
        assert_eq!(height(&[short.clone(), short.clone(), short.clone()], &[]) - height(&[untitled.clone(), untitled.clone(), untitled], &[]), NAME_LINE, "what is empty takes no room");
        let small = |n: usize| height(&[short.clone(), short.clone(), short.clone()], &vec![short.clone(); n]);
        assert_eq!((small(4) - small(1), small(5) - small(4)), (0.0, SMALL_CARD + SMALL_GAP), "four side by side");
        assert!(small(1) - GAP - SMALL_CARD < small(0), "those above are less high");
        assert_eq!(height(&[short], &[]), side(1) + 2.0 * AROUND, "the rings are the higher part");
    }
}
