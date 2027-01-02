//! The bar at the bottom of the input window. At its left end what the window is showing, which opens a menu: the
//! launcher's mark, or the open plug-in's icon and name. At its right end what Enter does, and what opens the menu of all
//! that can be done, each with its keys. The same bar is under the results and under every plug-in's panel.

use std::time::Duration;

use ft_common::placement::LAUNCHER_SURFACE;
use gpui::{
    canvas, div, img, prelude::*, px, AnyElement, App, ClickEvent, Div,
    ElementId, FontWeight, Hsla, ImageSource, SharedString, Stateful, Window, WindowControlArea,
};

use crate::pace::{Move, Moves};
use crate::bar::MARGIN;
use crate::centre::sign::{self, Lines, Told};
use crate::glass;
use crate::picture::Picture;
use crate::theme::Theme;

/// The bar's height, in logical units.
pub const HEIGHT: f32 = LAUNCHER_SURFACE.footer_height_dip as f32;
/// What takes the pointer in it: its height, the space inside it left and right, and how much nearer to the window's side
/// than everything else it is, so that what is in it stands where the rest does.
const PART: f32 = 28.0;
const PAD: f32 = 8.0;
const GAP: f32 = 6.0;
const FONT: f32 = 13.0;
/// A key's cap: an outline, since the bar is the one raised layer a text may lie on (`docs/09-glass`).
const CAP: f32 = 20.0;
const CAP_FONT: f32 = 11.0;
const CAP_RADIUS: f32 = 5.0;
/// What is between two parts.
pub(crate) const BETWEEN: f32 = 2.0;
/// The plug-in's icon.
const ICON: f32 = 18.0;
/// The two lines of the launcher's mark, their thickness and how far apart they are.
const MARK: (f32, f32) = (15.0, 9.0);
const MARK_LINE: f32 = 2.0;
const MARK_GAP: f32 = 4.0;
/// What there is of an update, after the mark: an outline like a key's, which stays while what is in it changes.
const RENEWAL: f32 = 24.0;
const RENEWAL_WIDEST: f32 = 300.0;
const RENEWAL_FONT: f32 = 12.0;
/// How far it is from the mark.
const RENEWAL_OFF: f32 = 2.0;
/// The sign in it, and the weight of its ring on the signs' grid.
const SIGN: f32 = 14.0;
const RING: f32 = 6.4;
const RING_WEIGHT: f32 = 2.2;
/// How much of the ring goes round while nobody knows how long it takes, in degrees.
const TURNS: f32 = 90.0;
/// How long the words that it is in stay, in seconds, and how long they take to go.
pub const TELLS: f32 = 7.0;
pub(crate) const FADES: f32 = 0.24;
/// When the check is drawn, from its beginning to its end; how long the ring around it goes out, and how far.
const CHECKS: (f32, f32) = (0.14, 0.38);
pub(crate) const GOES_OUT: f32 = 0.65;
const OUT: f32 = 6.0;

/// What the bar says of an update of the program or of its plug-ins, or of something else that happened to the program.
#[derive(Clone, Debug, PartialEq)]
pub enum Renewal {
    /// There is one, and a press brings it in: `verb` is what the press does, `what` is what there is.
    Offer { verb: String, what: String, restarts: bool },
    /// It is being brought in. `part` is how much is done, from 0 to 1; `None` while nobody knows.
    Under { says: String, part: Option<f32> },
    /// It is in, and the window says so for this many seconds already.
    Done { says: String, at: f32 },
    /// The one the person asked for did not come in; a press tries it again, while there is a `verb` for that. `why` comes up under a
    /// resting pointer.
    Failed { says: String, verb: Option<String>, why: String },
    /// Something the person has not seen: a press shows it. `verb` is what the press does.
    Tells { says: String, verb: String },
}

/// How soon the bar looks again: how much is here, for a ring that fills without steps, and whether a failure was said for
/// long enough. The rest is told when it changes ([`Renewal::Done`] has the pace of `input_window/fresh.rs`).
pub(crate) fn pace(r: &Renewal) -> Option<Duration> {
    match r {
        Renewal::Under { part: Some(_), .. } => Some(Duration::from_millis(40)),
        Renewal::Under { part: None, .. } | Renewal::Failed { .. } => Some(Duration::from_millis(400)),
        Renewal::Offer { .. } | Renewal::Done { .. } | Renewal::Tells { .. } => None,
    }
}

/// What the bar shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Footer {
    /// The open plug-in's name and icon; `None` for the launcher's own mark.
    pub plugin: Option<(String, Option<Picture>)>,
    /// What Enter does with what is selected. Not used while a panel with actions shows: its own are there then.
    pub enter: Option<String>,
    /// What is selected has a menu.
    pub more: bool,
    /// Esc closes the panel that shows; said where the panel has no actions.
    pub back: bool,
    /// Keys and what they do, after what the window is showing.
    pub says: Option<(String, String)>,
    /// Where what is selected is, while the lines have no room to say it.
    pub place: Option<String>,
    /// What there is of an update.
    pub renewal: Option<Renewal>,
    /// What a press on it asks for, in the host's own terms: the press brings it back, so that the host does what was drawn.
    pub asks: u64,
}

/// `keys` as caps, `Ctrl+Enter` as two.
fn caps(keys: &str, t: &Theme) -> impl Iterator<Item = Div> {
    let t = *t;
    let keys: Vec<String> = keys
        .split('+')
        // What only the pointer does has none.
        .filter(|_| !keys.is_empty())
        .map(|k| {
            if k == "Enter" {
                "\u{21B5}".into()
            } else {
                k.to_string()
            }
        })
        .collect();
    keys.into_iter().map(move |key| {
        div()
            .flex_none()
            .h(px(CAP))
            .min_w(px(CAP))
            .px(px(5.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(CAP_RADIUS))
            .border_1()
            .border_color(t.line)
            .text_size(px(CAP_FONT))
            .text_color(t.secondary)
            .child(SharedString::from(key))
    })
}

/// A part of the bar: what it does and its keys. Without `clicked` it is off.
pub(crate) fn part(
    name: impl Into<ElementId>,
    label: &str,
    keys: &str,
    colour: Hsla,
    t: &Theme,
    clicked: Option<impl Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
) -> Stateful<Div> {
    let theme = *t;
    let label: String = label
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    div()
        .id(name)
        .relative()
        .min_w_0()
        .h(px(PART))
        .px(px(PAD))
        .flex()
        .items_center()
        .gap(px(GAP))
        .rounded(px(glass::ROW_RADIUS))
        .text_size(px(FONT))
        .text_color(colour)
        .whitespace_nowrap()
        .when_some(clicked, |d, clicked| {
            d.cursor_pointer()
                .hover(move |s| glass::lit(s, &theme, theme.hover))
                .on_click(clicked)
        })
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .child(SharedString::from(label)),
        )
        .children(caps(keys, t))
}

/// The line between two parts.
pub(crate) fn between(t: &Theme) -> Div {
    div()
        .flex_none()
        .w(px(1.0))
        .h(px(16.0))
        .mx(px(2.0))
        .bg(t.line)
}

/// The left end, which opens the menu of the window or of the plug-in.
fn mark(footer: &Footer, t: &Theme, scale: f32, clicked: impl Fn() + 'static) -> Stateful<Div> {
    let theme = *t;
    let shape = div()
        .id("ft-footer-menu")
        .debug_selector(|| "ft-footer-menu".into())
        .flex_none()
        .max_w(px(260.0))
        .h(px(PART))
        .px(px(PAD))
        .flex()
        .items_center()
        .gap(px(GAP))
        .rounded(px(glass::ROW_RADIUS))
        .cursor_pointer()
        .hover(move |s| glass::lit(s, &theme, theme.hover))
        .on_click(move |_, _, _| clicked());
    let Some((name, icon)) = &footer.plugin else {
        let line = |wide: f32| {
            div()
                .w(px(wide))
                .h(px(MARK_LINE))
                .rounded_full()
                .bg(t.secondary)
        };
        return shape.child(
            div()
                .flex()
                .flex_col()
                .gap(px(MARK_GAP))
                .child(line(MARK.0))
                .child(line(MARK.1)),
        );
    };
    shape
        .children(icon.as_ref().map(|p| {
            img(ImageSource::Render(
                p.drawn_at((ICON * scale).round() as u32).0,
            ))
            .size(px(ICON))
            .flex_none()
            .rounded(px(4.0))
        }))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(px(FONT))
                .text_color(t.text)
                .child(SharedString::from(name.clone())),
        )
}

/// Lines of the signs' grid, on a square of [`SIGN`] units.
fn lines(all: Vec<(Lines, f32, Hsla)>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            for (lines, weight, colour) in all {
                sign::stroke(lines, weight, bounds.origin, SIGN, colour, window);
            }
        },
    )
    .flex_none()
    .size(px(SIGN))
}

/// The ring, of which `part` is filled from its top.
fn ring(part: f32, t: &Theme) -> impl IntoElement {
    let track = (vec![sign::arc(RING, 0.0, 360.0)], RING_WEIGHT, t.blank);
    let here = 360.0 * part.clamp(0.0, 1.0);
    let filled = (here > 0.0).then(|| (vec![sign::arc(RING, -90.0, here)], RING_WEIGHT, t.selected_background.into()));
    lines(std::iter::once(track).chain(filled).collect())
}

/// A part of the ring that goes round, or all of it where the system animates nothing.
fn turning(t: &Theme, still: bool) -> AnyElement {
    if still {
        return div().flex_none().opacity(0.55).child(ring(1.0, t)).into_any_element();
    }
    let t = *t;
    div()
        .flex_none()
        .moves("ft-renewal-turns", Move::again(sign::TURN), move |d, gone| {
            let part = (vec![sign::arc(RING, gone * 360.0 - 90.0, TURNS)], RING_WEIGHT, t.selected_background.into());
            d.child(lines(vec![(vec![sign::arc(RING, 0.0, 360.0)], RING_WEIGHT, t.blank), part]))
        })
        .into_any_element()
}

pub(crate) fn percent(part: f32) -> String {
    format!("{}%", (part.clamp(0.0, 1.0) * 100.0) as u8)
}

/// How far something that is brought in is: the ring filled so far, or one that goes round while nobody knows.
pub(crate) fn on_its_way(part: Option<f32>, t: &Theme, still: bool) -> AnyElement {
    part.map_or_else(|| turning(t, still || t.high_contrast), |part| ring(part, t).into_any_element())
}

/// The first `part` of a check mark's length.
fn check(part: f32) -> Lines {
    let [a, b, c] = [(4.7f32, 8.3f32), (7.1, 10.7), (11.5, 5.7)];
    let (short, long) = ((b.0 - a.0).hypot(b.1 - a.1), (c.0 - b.0).hypot(c.1 - b.1));
    let gone = part.clamp(0.0, 1.0) * (short + long);
    let on = |from: (f32, f32), to: (f32, f32), k: f32| (from.0 + (to.0 - from.0) * k, from.1 + (to.1 - from.1) * k);
    if gone <= 0.0 {
        vec![]
    } else if gone < short {
        vec![vec![a, on(a, b, gone / short)]]
    } else {
        vec![vec![a, b, on(b, c, (gone - short) / long)]]
    }
}

/// An exclamation mark in a ring.
fn exclaims() -> Vec<Vec<(f32, f32)>> {
    vec![sign::arc(RING, 0.0, 360.0), vec![(8.0, 4.7), (8.0, 8.7)], vec![(8.0, 11.2), (8.0, 11.3)]]
}

/// What there is of an update, or to tell. Under way or done it takes no press.
fn renewal(r: &Renewal, t: &Theme, still: bool, clicked: impl Fn() + 'static) -> Stateful<Div> {
    // Nothing moves under high contrast either.
    let still = still || t.high_contrast;
    let accent = Hsla::from(t.selected_background);
    let mark = Hsla::from(t.mark);
    let words = |s: &str| {
        div()
            .min_w_0()
            .overflow_hidden()
            .text_ellipsis()
            .child(SharedString::from(s.to_string()))
    };
    let strong = |s: &str| {
        div()
            .flex_none()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(mark)
            .child(SharedString::from(s.to_string()))
    };
    let edge = |much: f32| if t.high_contrast { t.edge } else { accent.opacity(much) };
    let theme = *t;
    let shape = div()
        .id("ft-footer-renewal")
        .debug_selector(|| "ft-footer-renewal".into())
        .relative()
        .min_w_0()
        .max_w(px(RENEWAL_WIDEST))
        .h(px(RENEWAL))
        .pl(px(6.0))
        .pr(px(10.0))
        .flex()
        .items_center()
        .gap(px(5.0))
        .rounded_full()
        .border_1()
        .border_color(t.line)
        .text_size(px(RENEWAL_FONT))
        .text_color(t.text)
        .whitespace_nowrap();
    let pressed = move |d: Stateful<Div>| {
        d.cursor_pointer()
            .hover(move |s| {
                let s = glass::lit(s, &theme, theme.hover);
                if theme.high_contrast { s } else { s.border_color(accent.opacity(0.75)) }
            })
            .active(|s| s.opacity(0.78))
            .on_click(move |_, _, _| clicked())
    };
    match r {
        Renewal::Offer { verb, what, restarts } => {
            let sign = if *restarts {
                [0.0, 180.0].into_iter().flat_map(sign::arrow_round).collect()
            } else {
                vec![sign::arc(RING, 0.0, 360.0), vec![(8.0, 4.9), (8.0, 10.9)], vec![(5.6, 8.7), (8.0, 11.1), (10.4, 8.7)]]
            };
            pressed(shape)
                .border_color(edge(0.45))
                .child(lines(vec![(sign, sign::WEIGHT, mark)]))
                .child(strong(verb))
                .child(words(what).text_color(t.secondary))
        }
        Renewal::Under { says, part } => shape
            .child(on_its_way(*part, t, still))
            .child(words(says))
            .children(part.map(|part| div().flex_none().text_color(t.secondary).child(percent(part)))),
        Renewal::Done { says, at } => {
            let drawn = if still { 1.0 } else { (at - CHECKS.0) / (CHECKS.1 - CHECKS.0) };
            let out = (at / GOES_OUT).clamp(0.0, 1.0);
            let far = OUT * (1.0 - (1.0 - out).powi(3)) + 1.0;
            let around = (out < 1.0 && !still).then(|| {
                div().absolute().left(px(-far)).right(px(-far)).top(px(-far)).bottom(px(-far)).rounded_full().border(px(1.5)).border_color(accent.opacity(0.55 * (1.0 - out)))
            });
            shape
                .border_color(edge(0.55))
                .opacity(if still { 1.0 } else { ((TELLS - at) / FADES).clamp(0.0, 1.0) })
                .child(div().flex_none().size(px(SIGN)).rounded_full().bg(accent).child(lines(vec![(check(drawn), 1.9, t.selected_text.into())])))
                .child(words(says).font_weight(FontWeight::MEDIUM))
                .children(around)
        }
        Renewal::Tells { says, verb } => pressed(shape)
            .child(lines(vec![(exclaims(), sign::WEIGHT, t.secondary.into())]))
            .child(words(says))
            .child(strong(verb)),
        Renewal::Failed { says, verb, why } => {
            let sign = exclaims();
            (if verb.is_some() { pressed(shape) } else { shape })
                .border_color(t.warning)
                .child(Told(SharedString::from(why.clone())))
                .child(lines(vec![(sign, sign::WEIGHT, t.warning.into())]))
                .child(words(says))
                .children(verb.as_deref().map(strong))
        }
    }
}

/// The bar, `right` at its right end. `radius`: of the window's corners.
pub(crate) fn draw(
    footer: &Footer,
    right: Vec<AnyElement>,
    t: &Theme,
    scale: f32,
    radius: f32,
    still: bool,
    (menu, renew): (impl Fn() + 'static, impl Fn() + 'static),
) -> Div {
    div()
        .debug_selector(|| "ft-footer".into())
        .relative()
        .w_full()
        .h(px(HEIGHT))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(PAD))
        .px(px(MARGIN - PAD))
        .rounded_b(px(radius))
        .when(!t.high_contrast, |d| d.bg(t.raised))
        .child(glass::hairline(t, 0.0).top_0())
        .child(
            div()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(RENEWAL_OFF))
                .child(mark(footer, t, scale, menu))
                // An offer leaves the room to what the window has to say.
                .children(footer.renewal.as_ref().filter(|r| footer.says.is_none() || !matches!(r, Renewal::Offer { .. })).map(|r| renewal(r, t, still, renew))),
        )
        .children(footer.says.as_ref().map(|(keys, does)| part("ft-footer-says", does, keys, t.secondary.into(), t, None::<fn(&ClickEvent, &mut Window, &mut App)>)))
        // What no part takes moves the window (01's REQ-11).
        .child(
            div().debug_selector(|| "ft-footer-grip".into()).flex_1().min_w_0().h_full().flex().items_center().window_control_area(WindowControlArea::Drag).children(footer.place.as_ref().map(|at| {
                let at: String = at.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
                // The end of a folder tells which one it is.
                div().debug_selector(|| "ft-footer-place".into()).min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis_middle().text_size(px(RENEWAL_FONT)).text_color(t.secondary).child(SharedString::from(at))
            })),
        )
        .child(
            div()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(BETWEEN))
                .children(right),
        )
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_has_no_keys_has_no_cap() {
        let t = crate::theme::tests_theme();
        let count = |keys| super::caps(keys, &t).count();
        assert_eq!((count(""), count("Enter"), count("Ctrl+Enter")), (0, 1, 2));
    }
}
