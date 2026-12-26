//! What plug-ins show at the end of the input row while the box is empty (`docs/08-plugins/panel.md`, section 5): an icon
//! with up to two rings around it, each filled clockwise from the top as far as something is left. The rings of a panel's
//! cards ([`crate::plugin_panel`]) are drawn here too.

use std::f32::consts::TAU;

use ft_plugin_core::protocol::{GaugeCard, Glow, Level, Ring};
use gpui::{canvas, div, img, point, prelude::*, px, size, Bounds, BoxShadow, Div, FontWeight, Hsla, ImageSource, LineCap, PathBuilder, PathStyle, Pixels, Point, SharedString, StrokeOptions, TextRun, Window};

use crate::glass::{Glassy, ROW_RADIUS};
use crate::glow;
use crate::picture::Picture;
use crate::theme::{Theme, GLYPH_FONT, UI_FONT};

/// A gauge's side, and the gap between two.
pub(crate) const SIDE: f32 = 32.0;
pub(crate) const GAP: f32 = 12.0;
/// The icon's side inside one ring, and inside two.
const ICON: f32 = 15.0;
const ICON_IN_TWO: f32 = 12.0;
/// How thick a ring is, and from the middle of one to the middle of the next.
const LINE: f32 = 2.2;
const STEP: f32 = 3.7;
/// An icon nothing is known of.
pub(crate) const FAINT: f32 = 0.4;
/// The badge, and how far left of and above the middle its nearest corner is: outside the rings, of which nothing is covered.
const BADGE: f32 = 12.0;
const BADGE_OFF: f32 = 10.6;

/// One gauge, with the plug-in it is of.
#[derive(Clone, Debug, PartialEq)]
pub struct Gauge {
    pub plugin: String,
    /// `None` for bytes that are no picture: the rings stand alone.
    pub icon: Option<Picture>,
    pub rings: Vec<Ring>,
    pub text: String,
    pub badge: String,
    pub glow: Option<Glow>,
    /// What it says while the pointer is on it, one thing under another; `text` says it where there is none.
    pub card: Option<GaugeCard>,
}

/// The pictures the person has stuck on the screen, while there are any: a pin with their number, in a gauge's place.
#[derive(Clone, Debug, PartialEq)]
pub struct Stickers {
    pub count: u32,
    /// What it says while the pointer is on it.
    pub text: String,
}

/// The circle under that pin, and the pin's size.
const STICKER: f32 = 26.0;
const STICKER_GLYPH: f32 = 14.0;
/// As [`BADGE_OFF`]: the circle is smaller than a gauge, and the badge lies on its rim.
const STICKER_BADGE_OFF: f32 = 5.0;
const PIN: &str = "\u{E718}";

pub(crate) fn stickers(s: &Stickers, over: bool, t: &Theme) -> Div {
    let count = if s.count > 99 { "99+".to_string() } else { s.count.to_string() };
    let glyph = div().font_family(GLYPH_FONT).text_size(px(STICKER_GLYPH)).text_color(t.text).child(PIN);
    let circle = div().size(px(STICKER)).flex().items_center().justify_center().rounded_full().raised(t).when(over, |d| d.bg(t.raised_hover)).child(glyph);
    div().relative().flex_none().size(px(SIDE)).flex().items_center().justify_center().child(circle).child(badge(&count, STICKER_BADGE_OFF, t))
}

/// How wide `n` of them are together.
pub(crate) fn width(n: usize) -> f32 {
    n as f32 * SIDE + n.saturating_sub(1) as f32 * GAP
}

/// How far from the window's left edge the `k`th of `n` begins, at the end of a row whose margins are `margin`.
fn left(k: usize, n: usize, width: f32, margin: f32) -> f32 {
    width - margin - self::width(n) + k as f32 * (SIDE + GAP)
}

/// How far from the window's left edge the middle of the `k`th of `n` is.
pub(crate) fn middle(k: usize, n: usize, width: f32, margin: f32) -> f32 {
    left(k, n, width, margin) + SIDE / 2.0
}

/// Which of the `n` gauges at the end of a row `high` high is at `p`.
pub(crate) fn under(p: Point<Pixels>, n: usize, (width, margin, high): (f32, f32, f32)) -> Option<usize> {
    (0..n).find(|&k| Bounds::new(point(px(left(k, n, width, margin)), px((high - SIDE) / 2.0)), size(px(SIDE), px(SIDE))).contains(&p))
}

pub(crate) fn colour(level: Level, t: &Theme) -> Hsla {
    let of = |dark: u32, light: u32| gpui::rgb(if t.dark { dark } else { light }).into();
    match level {
        // The system's colours alone; how far the ring goes says the rest.
        _ if t.high_contrast => t.text.into(),
        Level::Info => of(0x34d27b, 0x15803d),
        Level::Warning => of(0xf0a03c, 0xb45309),
        Level::Error => of(0xf0605a, 0xc42b1c),
    }
}

/// How high the card is that says what a gauge is, and how far its words are from its sides.
const CARD: f32 = 30.0;
const CARD_PAD: f32 = 11.0;
const CARD_FONT: f32 = 13.0;

/// What the `k`th of `n` gauges at the end of a row says, in a card under the row's end, `top` down: under the gauge, as far
/// as the margins of a window `width` wide let it.
pub(crate) fn card(says: &str, (k, n): (usize, usize), (width, margin, top): (f32, f32, f32), t: &Theme, window: &Window) -> Div {
    let says = SharedString::from(says.to_string());
    let run = TextRun { len: says.len(), font: gpui::font(UI_FONT), color: t.text.into(), background_color: None, underline: None, strikethrough: None };
    let words = f32::from(window.text_system().shape_line(says.clone(), px(CARD_FONT), &[run], None).width()).ceil();
    // A unit more than it needs, or a rounded width would cut the last letter.
    let wide = (words + 2.0 * CARD_PAD + 3.0).min(width - 2.0 * margin).max(0.0);
    let middle = middle(k, n, width, margin);
    div()
        .debug_selector(|| "ft-gauge-says".into())
        .absolute()
        .top(px(top))
        .left(px((middle - wide / 2.0).min(width - margin - wide).max(margin)))
        .w(px(wide))
        .h(px(CARD))
        .px(px(CARD_PAD))
        .flex()
        .items_center()
        .rounded(px(ROW_RADIUS))
        // Opaque: it lies on a line's words or icons.
        .bg(t.background)
        .border_1()
        .border_color(t.edge)
        .when(!t.high_contrast, |d| d.shadow(vec![BoxShadow::new(px(0.0), px(2.0), t.shadow).blur_radius(px(8.0))]))
        .text_size(px(CARD_FONT))
        .text_color(t.text)
        .whitespace_nowrap()
        .child(div().min_w_0().overflow_hidden().text_ellipsis().child(says))
}

/// The badge at the top left of a gauge, `off` from its middle.
fn badge(says: &str, off: f32, t: &Theme) -> Div {
    div()
        .absolute()
        .right(px(SIDE / 2.0 + off))
        .bottom(px(SIDE / 2.0 + off))
        .min_w(px(BADGE))
        .h(px(BADGE))
        .px(px(2.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(t.text)
        .text_color(t.background)
        .text_size(px(8.5))
        .line_height(px(BADGE))
        .font_weight(FontWeight::BOLD)
        .child(SharedString::from(says.to_string()))
}

/// `still`: nothing moves.
pub(crate) fn draw(gauge: &Gauge, t: &Theme, scale: f32, still: bool) -> Div {
    let side = if gauge.rings.len() > 1 { ICON_IN_TWO } else { ICON };
    let icon = gauge.icon.as_ref().map(|p| p.drawn_at((side * scale).round() as u32));
    let parts: Vec<(f32, Hsla)> = gauge.rings.iter().map(|r| (f32::from(r.value.min(100)) / 100.0, colour(r.level, t))).collect();
    let around = gauge.glow.map_or(Vec::new(), |g| glow::around(g, t, still));
    let badge = (!gauge.badge.is_empty()).then(|| badge(&gauge.badge, BADGE_OFF, t));
    div()
        .relative()
        .flex_none()
        .size(px(SIDE))
        .flex()
        .items_center()
        .justify_center()
        .child(rings(parts, SIDE, LINE, STEP, t))
        .children(icon.map(|p| img(ImageSource::Render(p.0)).size(px(side)).when(gauge.rings.is_empty(), |i| i.opacity(FAINT))))
        .children(around)
        .children(badge)
}

/// Rings in a box of this side, over all of it: each a line this thick, `step` from the middle of one to the middle of the
/// next, filled that far.
pub(crate) fn rings(parts: Vec<(f32, Hsla)>, side: f32, line: f32, step: f32, t: &Theme) -> Div {
    // The system's grey may be as bright as its text: there the way left empty is a hairline.
    let (track, thin): (Hsla, f32) = if t.high_contrast { (t.disabled.into(), 0.8) } else { (t.blank, line) };
    let all = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            for (k, (value, colour)) in parts.iter().enumerate() {
                let radius = side / 2.0 - line / 2.0 - k as f32 * step;
                arc(bounds, radius, thin, 1.0, track, window);
                arc(bounds, radius, line, *value, *colour, window);
            }
        },
    );
    div().absolute().top_0().left_0().size_full().child(all.size_full())
}

/// `part` of a circle around the middle of `bounds`, from the top, clockwise.
fn arc(bounds: Bounds<Pixels>, radius: f32, line: f32, part: f32, colour: Hsla, window: &mut Window) {
    if part <= 0.0 {
        return;
    }
    let middle = bounds.center();
    let at = |part: f32| point(middle.x + px(radius * (part * TAU).sin()), middle.y - px(radius * (part * TAU).cos()));
    let round = StrokeOptions { line_width: line, line_cap: LineCap::Round, ..StrokeOptions::default() };
    let mut path = PathBuilder::default().with_style(PathStyle::Stroke(round));
    path.move_to(at(0.0));
    // An arc that ends where it starts is none: a longer one goes in two.
    if part > 0.5 {
        path.arc_to(point(px(radius), px(radius)), px(0.0), false, true, at(0.5));
    }
    if part >= 1.0 {
        path.arc_to(point(px(radius), px(radius)), px(0.0), false, true, at(0.0));
        path.close();
    } else {
        path.arc_to(point(px(radius), px(radius)), px(0.0), false, true, at(part));
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, colour);
    }
}
