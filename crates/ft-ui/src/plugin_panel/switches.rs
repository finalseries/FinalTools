//! Things that are on or off ([`ui::Switch`]): a card for each, which is a button as a whole, with its sign in a circle that has
//! a colour while it is on. One that has ways to be on is large, with the next two one over the other beside it.

use std::time::Duration;

use ft_plugin_core::protocol::MAX_RINGS;
use ft_plugin_core::ui::{self, Kind, Node, Switch, SwitchChoice, SwitchLook};
use gpui::{div, img, prelude::*, px, relative, AnyElement, Div, ElementId, FocusHandle, FontWeight, Hsla, ImageSource, MouseButton, SharedString, Stateful, Window};

use super::{one_line, recorder, tile_of, Look, Panel, PanelEvent, PanelScene};
use crate::gauge;
use crate::glass::{self, Glassy};
use crate::input_window::{InputEvent, InputHost};
use crate::pace::{Move, Moves};
use crate::theme::Theme;

/// Between two cards, and around what is on one.
const APART: f32 = 10.0;
const AROUND: f32 = 16.0;
/// How high a card is, and what of the width the large one takes beside others.
const CARD: f32 = 84.0;
const SHARE: f32 = 0.565;
/// How many are beside the large one.
const BESIDE: usize = 2;
/// The circles, how much of one its sign takes, how thick the ring is, and how far the words are from it.
const DISC: f32 = 46.0;
const LARGE_DISC: f32 = 84.0;
const SIGN: f32 = 0.54;
const LARGE_SIGN: f32 = 0.46;
const RING: f32 = 5.0;
const OFF: f32 = 14.0;
const NAME: (f32, f32) = (15.0, 21.0);
const NOTE: (f32, f32) = (13.0, 19.0);
const NUMBER: (f32, f32) = (32.0, 39.0);
const UNIT: f32 = 15.0;
const CHOICE: f32 = 34.0;
/// How long a circle takes to its new colour.
const TURNS: Duration = Duration::from_millis(220);

/// Where a card is on a grid of two columns: its first column and row, and how many it takes of each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    col: usize,
    row: usize,
    wide: usize,
    high: usize,
}

fn is_large(s: &Switch) -> bool {
    !s.choices.is_empty()
}

fn places(switches: &[Switch]) -> Vec<Place> {
    let one = |col, row| Place { col, row, wide: 1, high: 1 };
    let large = switches.first().is_some_and(is_large);
    let beside = if large { BESIDE.min(switches.len() - 1) } else { 0 };
    let first = Place { col: 0, row: 0, wide: if beside == 0 { 2 } else { 1 }, high: BESIDE };
    let of = |k: usize| match k {
        _ if !large => one(k % 2, k / 2),
        0 => first,
        1 if beside == 1 => Place { high: BESIDE, ..one(1, 0) },
        _ if k <= beside => one(1, k - 1),
        _ => one((k - 1 - beside) % 2, BESIDE + (k - 1 - beside) / 2),
    };
    (0..switches.len()).map(of).collect()
}

/// The one an arrow key goes to from `at` (none marked: the first), over those that cannot be pressed; none where there is none that way.
pub(super) fn beside<'a>(key: &str, at: &str, switches: &'a [Switch]) -> Option<&'a str> {
    let all = places(switches);
    let Some(from) = switches.iter().position(|s| s.id == at) else { return switches.iter().find(|s| s.enabled).map(|s| s.id.as_str()) };
    let from = all[from];
    // Side by side: some of the other way round is the same. The nearest row, and in it the nearest to this one's beginning.
    let meets = |a: usize, long: usize, b: usize, other: usize| a < b + other && b < a + long;
    let rank = |to: &Place| match key {
        "left" => (to.col + to.wide <= from.col && meets(from.row, from.high, to.row, to.high)).then(|| (from.col - to.col, to.row)),
        "right" => (to.col >= from.col + from.wide && meets(from.row, from.high, to.row, to.high)).then(|| (to.col - from.col, to.row)),
        "up" => (to.row + to.high <= from.row && meets(from.col, from.wide, to.col, to.wide)).then(|| (from.row - to.row - (to.high - 1), to.col)),
        "down" => (to.row >= from.row + from.high && meets(from.col, from.wide, to.col, to.wide)).then(|| (to.row - from.row, to.col)),
        _ => None,
    };
    let ranked = switches.iter().zip(&all).filter(|(s, _)| s.enabled).filter_map(|(s, to)| rank(to).map(|r| (r, s)));
    ranked.min_by_key(|(r, _)| *r).map(|(_, s)| s.id.as_str())
}

/// The first switches of a tree, in its order: their id, which are there, and the one that is marked.
pub(super) fn first(node: &Node) -> Option<(&str, &[Switch], &str)> {
    match &node.kind {
        Kind::Column { children } | Kind::Row { children } => children.iter().find_map(first),
        Kind::Switches { switches, at, .. } => Some((&node.id, switches, at)),
        _ => None,
    }
}

pub(super) fn height(switches: &[Switch]) -> f32 {
    let rows = places(switches).iter().map(|p| p.row + p.high).max().unwrap_or(0) as f32;
    rows * (CARD + APART) - APART
}

/// What the ring of a switch is remembered under.
pub(super) fn ring_of(id: &str, switch: &str) -> String {
    tile_of(&tile_of(id, switch), "left")
}

/// The keys of what can be pressed, in order: each card, then what it can be set to.
pub(super) fn stops<'a>(id: &'a str, switches: &'a [Switch]) -> impl Iterator<Item = String> + 'a {
    switches.iter().filter(|s| s.enabled).flat_map(move |s| {
        let card = tile_of(id, &s.id);
        let choices: Vec<String> = s.choices.iter().map(|c| tile_of(&card, &c.id)).collect();
        std::iter::once(card).chain(choices)
    })
}

/// The colours of a switch: its circle and the sign on it, the words that say how it is, and the choice it is on with and what is
/// written there.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Paint {
    disc: Hsla,
    sign: Hsla,
    says: Hsla,
    chosen: (Hsla, Hsla),
    /// The ring, where it has one.
    ring: Option<Hsla>,
}

/// The grey of a circle that is off and of a choice.
fn well(t: &Theme) -> Hsla {
    if t.high_contrast { t.blank } else { Hsla::from(t.text).opacity(if t.dark { 0.11 } else { 0.065 }) }
}

impl Paint {
    fn of(s: &Switch, t: &Theme) -> Paint {
        let of = |dark: u32, light: u32| Hsla::from(gpui::rgb(if t.dark { dark } else { light }));
        let (text, secondary) = (Hsla::from(t.text), Hsla::from(t.secondary));
        let accent = (Hsla::from(t.selected_background), Hsla::from(t.selected_text));
        if !s.enabled {
            let off = Hsla::from(t.disabled);
            return Paint { disc: well(t), sign: off, says: off, chosen: accent, ring: None };
        }
        if t.high_contrast {
            // The system's colours alone: on is its highlight.
            let ring = (s.on && is_large(s)).then_some(accent.0);
            let (disc, sign) = if s.on && ring.is_none() { accent } else { (well(t), text) };
            return Paint { disc, sign, says: text, chosen: accent, ring };
        }
        if !s.on {
            return Paint { disc: well(t), sign: text, says: secondary, chosen: accent, ring: None };
        }
        let of = match s.look {
            SwitchLook::Works => {
                let orange = of(0xff9f0a, 0xff9500);
                Paint { disc: orange.opacity(if t.dark { 0.2 } else { 0.16 }), sign: of(0xff9f0a, 0xf08300), says: of(0xffb340, 0xa85200), chosen: (orange, gpui::rgb(0x2b1600).into()), ring: Some(orange) }
            }
            SwitchLook::Stops => {
                let red = of(0xff453a, 0xff3b30);
                Paint { disc: red, sign: gpui::white(), says: of(0xff7a72, 0xc9211a), chosen: (red, gpui::white()), ring: None }
            }
            SwitchLook::Plain => Paint { disc: text, sign: Hsla::from(t.background), says: secondary, chosen: (text, Hsla::from(t.background)), ring: None },
        };
        // A ring is seen on a pale circle alone.
        match is_large(s) && of.ring.is_none() {
            true => Paint { disc: of.disc.opacity(if t.dark { 0.2 } else { 0.16 }), sign: of.disc, ring: Some(of.disc), ..of },
            false => of,
        }
    }
}

/// A line of text that is cut off where there is no more room.
fn line(of: &str, (font, high): (f32, f32), colour: Hsla) -> Div {
    div().w_full().h(px(high)).line_height(px(high)).text_size(px(font)).text_color(colour).whitespace_nowrap().overflow_hidden().text_ellipsis().child(one_line(of))
}

/// A line of the accent around a shape with these corners: the keyboard is here.
fn marked(radius: f32, look: &Look) -> Div {
    // Over the shape's own edge. No shadow: that would lie under the words as well.
    div().absolute().top(px(-1.0)).left(px(-1.0)).right(px(-1.0)).bottom(px(-1.0)).rounded(px(radius + 1.0)).border_2().border_color(look.accent)
}

/// A press on `face` leaves the focus with the box, or gives it back: what is typed next is for that.
fn stays(face: Stateful<Div>, the_box: &FocusHandle) -> Stateful<Div> {
    let the_box = the_box.clone();
    face.on_mouse_down(MouseButton::Left, move |_, window, cx| {
        window.focus(&the_box, cx);
        window.prevent_default();
    })
}

impl Panel {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn switches(&mut self, id: &str, (switches, at): (&[Switch], &str), scene: &PanelScene, host: &std::rc::Rc<dyn InputHost>, look: &Look, window: &Window, animate: &mut bool) -> AnyElement {
        // While the focus is elsewhere Enter is not for the one that is marked.
        let at = if self.box_focus.is_focused(window) { at } else { "" };
        let places = places(switches);
        let mut cards: Vec<Option<AnyElement>> = switches.iter().zip(&places).map(|(s, p)| Some(self.switch(id, s, p.high, s.id == at, scene, host, look, window, animate))).collect();
        let mut take = |k: usize| cards[k].take().expect("each is drawn once");
        let mut rows: Vec<Div> = Vec::new();
        let row = || div().w_full().flex().flex_row().gap(px(APART));
        let mut next = 0;
        if switches.first().is_some_and(is_large) {
            let aside = places.iter().skip(1).filter(|p| p.row < BESIDE).count();
            let first = take(0);
            let high = BESIDE as f32 * (CARD + APART) - APART;
            let (large, more) = if aside == 0 { (div().w_full(), None) } else { (div().flex_none().w(relative(SHARE)), Some(div().flex_1().min_w_0().h_full().flex().flex_col().gap(px(APART)).children((1..=aside).map(&mut take)))) };
            rows.push(row().h(px(high)).child(large.h_full().child(first)).children(more));
            next = 1 + aside;
        }
        while next < switches.len() {
            let two = next..(next + 2).min(switches.len());
            // One alone is as wide as the others.
            let blank = (two.len() == 1).then(|| div().flex_1().min_w_0());
            next = two.end;
            rows.push(row().h(px(CARD)).children(two.map(&mut take)).children(blank));
        }
        div().w_full().flex().flex_col().gap(px(APART)).children(rows).into_any_element()
    }

    /// The circle, and the ring in it where there is one.
    #[allow(clippy::too_many_arguments)]
    fn switch_disc(&mut self, id: &str, s: &Switch, paint: Paint, side: f32, scene: &PanelScene, look: &Look, window: &Window, animate: &mut bool) -> Div {
        let t = &look.t;
        let sign = side * if is_large(s) { LARGE_SIGN } else { SIGN };
        let picture = s.icon.and_then(|k| scene.pictures.iter().find(|(x, _)| *x == k)).map(|(_, p)| p.in_colour((sign * window.scale_factor()).round() as u32, paint.sign));
        // One that is off forgets where its ring was: on again it goes from nothing.
        let left = self.turned(ring_of(id, &s.id), if s.on { s.left.unwrap_or(100) } else { 0 }, look.still, animate);
        // What of it is over is the circle's own colour once more.
        let ring = paint.ring.filter(|_| is_large(s)).map(|colour| gauge::rings(vec![gauge::Part { value: left, mark: None, colour }], side, [RING; MAX_RINGS], 0.0, &Theme { blank: paint.disc, ..*t }));
        let key = SharedString::from(format!("ft-plugin-switch-disc-{id}-{}-{}", s.id, s.on));
        let disc = div().absolute().top_0().left_0().size_full().rounded_full().bg(paint.disc).when(t.high_contrast, |d| d.border_1().border_color(t.edge));
        let disc = if look.still { disc.into_any_element() } else { disc.moves(ElementId::Name(key), Move::once(TURNS), |d, gone| d.opacity(0.35 + 0.65 * gone)).into_any_element() };
        div().relative().flex_none().size(px(side)).flex().items_center().justify_center().child(disc).children(ring).children(picture.map(|p| img(ImageSource::Render(p.0)).size(px(sign))))
    }

    /// `high`: how many rows it takes.
    #[allow(clippy::too_many_arguments)]
    fn switch(&mut self, id: &str, s: &Switch, high: usize, at: bool, scene: &PanelScene, host: &std::rc::Rc<dyn InputHost>, look: &Look, window: &Window, animate: &mut bool) -> AnyElement {
        let t = &look.t;
        let (key, large, paint) = (tile_of(id, &s.id), is_large(s), Paint::of(s, t));
        let handle = self.handles.get(&key).cloned();
        let focused = handle.as_ref().is_some_and(|h| h.is_focused(window));
        let disc = self.switch_disc(id, s, paint, if large { LARGE_DISC } else { DISC }, scene, look, window, animate);
        let name = if s.enabled { Hsla::from(t.text) } else { t.disabled.into() };
        // What Enter would do is said in the colour it would have then.
        let number = if at && !s.on { Paint::of(&Switch { on: true, ..s.clone() }, t).says } else if s.on { paint.says } else { name };
        let value = (!s.value.is_empty()).then(|| {
            div()
                .w_full()
                .h(px(NUMBER.1))
                .line_height(px(NUMBER.1))
                .flex()
                .items_baseline()
                .gap(px(4.0))
                .whitespace_nowrap()
                .overflow_hidden()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(number)
                .child(div().text_size(px(NUMBER.0)).child(one_line(&s.value)))
                .child(div().text_size(px(UNIT)).child(one_line(&s.unit)))
        });
        // Under a number the colour is the number's.
        let says = if value.is_some() { t.secondary.into() } else { paint.says };
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(line(&s.title, NAME, name).font_weight(FontWeight::SEMIBOLD))
            .children(value)
            .children((!s.note.is_empty()).then(|| line(&s.note, NOTE, says)));
        let choices = large.then(|| {
            let each: Vec<AnyElement> = s.choices.iter().map(|c| self.switch_choice(&key, id, s, c, paint, host, look, window)).collect();
            div().w_full().flex_none().px(px(AROUND)).pb(px(AROUND)).flex().flex_row().gap(px(8.0)).children(each)
        });
        let mut card = div()
            .id(ElementId::Name(SharedString::from(format!("ft-plugin-switch-{key}"))))
            .relative()
            .min_w_0()
            .w_full()
            .flex_1()
            .when(high > 1, |d| d.h_full())
            .flex()
            .flex_col()
            .rounded(px(glass::CARD_RADIUS))
            .raised(t)
            .child(recorder(self.drawn.clone(), key.clone()))
            .children((at || focused).then(|| marked(glass::CARD_RADIUS, look)))
            .child(div().w_full().flex_1().min_h_0().px(px(AROUND)).flex().items_center().gap(px(OFF)).child(disc).child(words))
            .children(choices);
        if let Some(h) = &handle {
            card = card.track_focus(h);
        }
        if s.enabled {
            let (host, list, row) = (host.clone(), id.to_string(), s.id.clone());
            let hover = t.hover;
            card = stays(card, &self.box_focus).cursor_pointer().hover(move |d| glass::lit(d, t, hover)).on_click(move |_, _, _| host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::RowClicked { list: list.clone(), row: row.clone() }))));
        }
        card.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn switch_choice(&self, card: &str, id: &str, s: &Switch, c: &SwitchChoice, paint: Paint, host: &std::rc::Rc<dyn InputHost>, look: &Look, window: &Window) -> AnyElement {
        let t = &look.t;
        let key = tile_of(card, &c.id);
        let handle = self.handles.get(&key).cloned();
        let focused = handle.as_ref().is_some_and(|h| h.is_focused(window));
        let on = c.on && s.on;
        let radius = CHOICE / 2.0;
        let mut face = div()
            .id(ElementId::Name(SharedString::from(format!("ft-plugin-switch-{key}"))))
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(CHOICE))
            .px(px(4.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(radius))
            .text_size(px(NOTE.0))
            .whitespace_nowrap()
            .font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
            .text_color(match (s.enabled, on) {
                (false, _) => t.disabled.into(),
                (true, true) => paint.chosen.1,
                (true, false) => t.text.into(),
            })
            .bg(if on { paint.chosen.0 } else { well(t) })
            .when(t.high_contrast, |d| d.border_1().border_color(t.edge))
            .child(recorder(self.drawn.clone(), key.clone()))
            .children(focused.then(|| marked(radius, look)))
            .child(div().min_w_0().overflow_hidden().text_ellipsis().child(one_line(&c.label)));
        if let Some(h) = &handle {
            face = face.track_focus(h);
        }
        if s.enabled {
            let event = ui::Event::RowButton { list: id.into(), row: s.id.clone(), button: c.id.clone() };
            let (host, hover) = (host.clone(), t.raised_hover);
            // What is under it is not pressed with it, and not lit.
            face = stays(face, &self.box_focus).block_mouse_except_scroll().cursor_pointer().when(!on, |d| d.hover(move |d| glass::lit(d, t, hover))).on_click(move |_, _, _| host.event(InputEvent::Panel(PanelEvent::Component(event.clone()))));
        }
        face.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some(large: bool, n: usize) -> Vec<Switch> {
        let of = |k: usize| Switch { id: k.to_string(), title: "x".into(), choices: if large && k == 0 { vec![SwitchChoice { id: "a".into(), label: "x".into(), on: false }] } else { vec![] }, ..Switch::default() };
        (0..n).map(of).collect()
    }

    #[test]
    fn the_arrows_go_to_what_is_seen_there() {
        // 0 is large; 1 and 2 are beside it, 3 and 4 under them, 5 alone.
        let all = some(true, 6);
        let go = |from: &str, key: &str| beside(key, from, &all).map(str::to_string);
        for (from, key, to) in [
            ("", "right", Some("0")), ("0", "right", Some("1")), ("0", "down", Some("3")), ("0", "left", None), ("0", "up", None),
            ("1", "left", Some("0")), ("1", "down", Some("2")), ("2", "left", Some("0")), ("2", "up", Some("1")), ("2", "down", Some("4")),
            ("3", "up", Some("0")), ("3", "right", Some("4")), ("4", "up", Some("2")), ("4", "down", None), ("5", "up", Some("3")), ("3", "down", Some("5")),
        ] {
            assert_eq!(go(from, key).as_deref(), to, "{key} from {from:?}");
        }
        let mut all = all;
        all[1].enabled = false;
        assert_eq!(beside("right", "0", &all), Some("2"), "over one that cannot be pressed");
        let two = some(true, 2);
        assert_eq!((beside("right", "0", &two), beside("down", "0", &two)), (Some("1"), None));
        assert_eq!(beside("down", "0", &some(false, 4)), Some("2"));
    }

    /// However much is left is seen on a large one, whatever its colour is.
    #[test]
    fn a_large_one_that_is_on_has_a_ring_of_every_look() {
        let light = crate::theme::tests_theme();
        for t in [Theme { dark: true, ..light }, Theme { high_contrast: true, ..light }, light] {
            for look in [SwitchLook::Works, SwitchLook::Stops, SwitchLook::Plain] {
                let large = Switch { on: true, look, left: Some(50), ..some(true, 1).remove(0) };
                let paint = Paint::of(&large, &t);
                assert!(paint.ring.is_some_and(|r| r != paint.disc) && paint.sign != paint.disc, "{look:?} {paint:?}");
                assert_eq!(Paint::of(&Switch { on: false, ..large }, &t).ring, None);
            }
        }
    }

    #[test]
    fn the_height_is_that_of_its_rows() {
        let rows = |n: f32| n * (CARD + APART) - APART;
        for (large, n, high) in [(true, 1, 2.0), (true, 2, 2.0), (true, 3, 2.0), (true, 4, 3.0), (true, 6, 4.0), (false, 1, 1.0), (false, 3, 2.0)] {
            assert_eq!(height(&some(large, n)), rows(high), "{large} {n}");
        }
        assert!(rows(2.0) >= LARGE_DISC + 2.0 * AROUND + CHOICE, "the large one holds its circle and its choices");
    }
}
