//! What plug-ins show at the end of the input row while the box is empty (`docs/08-plugins/panel.md`, section 5): an icon
//! with up to three rings around it, each filled clockwise from the top as far as something is left. The rings of a panel's
//! cards ([`crate::plugin_panel`]) are drawn here too. A mark across a ring says what it is to be compared with.

use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use ft_plugin_core::protocol::{GaugeCard, GaugeOther, Glow, Level, Ring, MAX_RINGS};
use gpui::{canvas, div, fill, img, point, prelude::*, px, size, Bounds, BoxShadow, Div, FontWeight, Hsla, ImageSource, LineCap, PathBuilder, PathStyle, Pixels, Point, SharedString, StrokeOptions, TextRun, Window};

use crate::glass::{Glassy, ROW_RADIUS};
use crate::glow;
use crate::moving::Moving;
use crate::picture::Picture;
use crate::theme::{Theme, GLYPH_FONT, UI_FONT};

/// A gauge's side, and the gap between two.
pub(crate) const SIDE: f32 = 36.0;
pub(crate) const GAP: f32 = 12.0;
/// The icon's side inside one ring, inside two and inside three.
const ICONS: [f32; MAX_RINGS] = [17.0, 13.5, 10.5];
/// How thick each ring is, the outermost first: that one is what is read at a glance. And what is empty between two.
const LINES: [f32; MAX_RINGS] = [4.2, 2.2, 1.8];
const BETWEEN: f32 = 1.0;
/// An icon nothing is known of.
pub(crate) const FAINT: f32 = 0.4;
/// The badge, and how far left of and above the middle its nearest corner is: outside the rings, of which nothing is covered,
/// and no nearer to the row's upper edge than it has to be.
const BADGE: f32 = 12.0;
/// How wide what moves around a gauge is: as far as the middle of the gap on each side.
const AROUND: f32 = SIDE + GAP;
const BADGE_OFF: (f32, f32) = (12.0, 10.0);

/// One gauge, with the plug-in it is of.
#[derive(Clone, Debug, Default, PartialEq)]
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
    /// Light around it in this colour, where there is no glow.
    pub halo: Option<Level>,
    /// Those that stand over it while the pointer is on it, the nearest first.
    pub others: Vec<GaugeOther>,
    /// A picture of the plug-in's own around it, in place of the glow and the halo.
    pub moving: Option<Moving>,
}

impl Gauge {
    /// What moves around it. The system's own colours are the glow's to have.
    fn around(&self, t: &Theme) -> Option<&Moving> {
        self.moving.as_ref().filter(|_| !t.high_contrast || self.glow.is_none())
    }
}

/// Between two pictures of a gauge, or none if nothing of it moves.
pub(crate) fn pace(gauge: &Gauge, t: &Theme, still: bool) -> Option<Duration> {
    match gauge.around(t) {
        Some(moving) => moving.pace(still, t),
        None => glow::pace(gauge.glow, still).or(glow::halo_pace(gauge.halo, still)),
    }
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
const STICKER_BADGE_OFF: (f32, f32) = (5.0, 5.0);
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

/// The badge at the top left of a gauge, this far from its middle.
fn badge(says: &str, (left, up): (f32, f32), t: &Theme) -> Div {
    div()
        .absolute()
        .right(px(SIDE / 2.0 + left))
        .bottom(px(SIDE / 2.0 + up))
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

/// `still`: nothing moves. `badge_seen`: how much of the badge is there as it comes.
pub(crate) fn draw(gauge: &Gauge, t: &Theme, scale: f32, still: bool, badge_seen: f32) -> Div {
    face(gauge.icon.as_ref(), &gauge.rings, (&gauge.badge, badge_seen), (gauge.glow, gauge.halo, gauge.around(t)), t, scale, still)
}

/// One that stands over `gauge`: around the same icon.
pub(crate) fn draw_other(gauge: &Gauge, other: &GaugeOther, t: &Theme, scale: f32, still: bool) -> Div {
    face(gauge.icon.as_ref(), &other.rings, (&other.badge, 1.0), (other.glow, other.halo, None), t, scale, still)
}

fn face(icon: Option<&Picture>, of: &[Ring], (says, seen): (&str, f32), (glow, halo, moving): (Option<Glow>, Option<Level>, Option<&Moving>), t: &Theme, scale: f32, still: bool) -> Div {
    let side = ICONS[of.len().clamp(1, MAX_RINGS) - 1];
    let icon = icon.map(|p| p.drawn_at((side * scale).round() as u32));
    let parts = of.iter().map(|r| Part::of(r, t)).collect();
    let around = glow.filter(|_| moving.is_none()).map_or(Vec::new(), |g| glow::around(g, t, still));
    let moving = moving.map(|m| m.draw(still, t).absolute().size(px(AROUND)).top(px((SIDE - AROUND) / 2.0)).left(px((SIDE - AROUND) / 2.0)));
    let halo = halo.filter(|_| glow.is_none() && moving.is_none()).map(|level| glow::halo(level, SIDE / 2.0, t, still));
    let badge = (!says.is_empty()).then(|| badge(says, BADGE_OFF, t).opacity(seen));
    div()
        .relative()
        .flex_none()
        .size(px(SIDE))
        .flex()
        .items_center()
        .justify_center()
        .child(rings(parts, SIDE, LINES, BETWEEN, t))
        .children(icon.map(|p| img(ImageSource::Render(p.0)).size(px(side)).when(of.is_empty(), |i| i.opacity(FAINT))))
        .children(around)
        .children(moving)
        .children(halo)
        .children(badge)
}

/// The gauges as they were drawn last: another one in a place comes from above, and a badge that comes to one fades in. Nothing
/// moves for what was so when the window came up.
#[derive(Default)]
pub(crate) struct Fronts(Vec<Front>);

struct Front {
    plugin: String,
    /// Whose it is, as its card says.
    whose: String,
    badge: bool,
    came: Option<(Came, Instant)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Came {
    All,
    Badge,
}

/// How long either takes, and how far from one comes.
const COMES: f32 = 0.38;
const COMES_FROM: f32 = 14.0;

impl Fronts {
    /// Takes the gauges that are to be drawn at `now`.
    pub fn see(&mut self, gauges: &[Gauge], now: Instant) {
        self.0.truncate(gauges.len());
        for (k, g) in gauges.iter().enumerate() {
            let whose = g.card.as_ref().map_or("", |c| c.subtitle.as_str());
            let badge = !g.badge.is_empty();
            let same = self.0.get(k).filter(|f| f.plugin == g.plugin);
            let came = same.and_then(|f| match () {
                _ if f.whose != whose && !f.whose.is_empty() && !whose.is_empty() => Some((Came::All, now)),
                _ if badge && !f.badge => Some((Came::Badge, now)),
                _ => f.came,
            });
            let front = Front { plugin: g.plugin.clone(), whose: whose.to_string(), badge, came };
            match self.0.get_mut(k) {
                Some(f) => *f = front,
                None => self.0.push(front),
            }
        }
    }

    /// What came of the `k`th, and how far it is there at `now`, from 0 to 1; none once it is.
    pub fn comes(&self, k: usize, now: Instant) -> Option<(Came, f32)> {
        let (what, since) = self.0.get(k)?.came?;
        let gone = now.saturating_duration_since(since).as_secs_f32() / COMES;
        (gone < 1.0).then(|| (what, 1.0 - (1.0 - gone).powi(3)))
    }
}

/// `gauge` on its way to its place.
pub(crate) fn coming(gauge: Div, there: f32) -> Div {
    gauge.top(px(-COMES_FROM * (1.0 - there))).opacity(there)
}

/// How far a ring or a bar is filled, and where its mark is, each a part of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Part {
    pub value: f32,
    pub mark: Option<f32>,
    pub colour: Hsla,
}

impl Part {
    pub fn of(ring: &Ring, t: &Theme) -> Part {
        let part = |v: u8| f32::from(v.min(100)) / 100.0;
        Part { value: part(ring.value), mark: ring.mark.map(part), colour: colour(ring.level, t) }
    }
}

/// How wide a mark is on a line this thick, and how much is left empty on each side of it, or it would be lost in what is
/// filled.
fn mark_size(line: f32) -> (f32, f32) {
    ((line * 0.4).max(1.4), (line * 0.35).max(0.9))
}

/// What is filled of a ring, from the top as far as `to`, but for `gap` on both sides of the mark. All rings begin at the very
/// top, one with a mark just there too: that lies on it then. Each end is round and reaches `cap` further than its line, which
/// is left off here, so that what is seen begins at the top and ends at `to`.
fn filled(to: f32, mark: Option<f32>, gap: f32, cap: f32) -> Vec<(f32, f32)> {
    if to <= 0.0 {
        return Vec::new();
    }
    if to >= 1.0 && mark.is_none() {
        return vec![(0.0, 1.0)];
    }
    let mark = mark.filter(|m| *m - gap >= 2.0 * cap);
    let pieces = match mark {
        Some(mark) => vec![(0.0, to.min(mark - gap)), (mark + gap, to)],
        None => vec![(0.0, to)],
    };
    // A piece as short as its two ends is a dot. After the mark there is one only where it has the room.
    let dot = |(from, to): (f32, f32)| (from + cap, (to - cap).max(from + cap));
    pieces.into_iter().filter(|(from, to)| *from == 0.0 || to - from >= 2.0 * cap).map(dot).collect()
}

/// What is drawn from the beginning as far as `to`: all of it, but for `gap` on both sides of the mark. `round`: the end meets
/// the beginning, and what is on both sides of it is one piece: the round ends of two would lie on each other there, darker
/// than the rest where the colour lets something through.
fn beside(to: f32, mark: Option<f32>, gap: f32, round: bool) -> Vec<(f32, f32)> {
    if to <= 0.0 {
        return Vec::new();
    }
    let mut pieces = vec![(0.0, to)];
    for turn in [-1.0, 0.0, 1.0].into_iter().filter(|turn| round || *turn == 0.0) {
        let Some(mark) = mark.map(|m| m + turn) else { break };
        pieces = pieces.into_iter().flat_map(|(from, to): (f32, f32)| [(from, to.min(mark - gap)), (from.max(mark + gap), to)]).filter(|(from, to)| to > from).collect();
    }
    match pieces[..] {
        [(first, to), (from, last)] if round && first <= 0.0 && last >= 1.0 => vec![(from, last + to)],
        _ => pieces,
    }
}

/// The way left empty: its colour, and how thick it is on a line this thick. The system's grey may be as bright as its text:
/// there it is a hairline.
fn track(line: f32, t: &Theme) -> (Hsla, f32) {
    if t.high_contrast { (t.disabled.into(), 0.8) } else { (t.blank, line) }
}

/// How far from the middle of a box of this side the middle of each ring's line is.
fn radii(side: f32, lines: [f32; MAX_RINGS], between: f32) -> [f32; MAX_RINGS] {
    let mut edge = side / 2.0;
    lines.map(|line| {
        let radius = edge - line / 2.0;
        edge -= line + between;
        radius
    })
}

/// Rings in a box of this side, over all of it: each a line as thick as `lines` says, the outermost first, with `between`
/// empty from one to the next.
pub(crate) fn rings(parts: Vec<Part>, side: f32, lines: [f32; MAX_RINGS], between: f32, t: &Theme) -> Div {
    let (tracks, ink) = (lines.map(|line| track(line, t)), Hsla::from(t.text));
    let all = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            for (((part, line), radius), (track, thin)) in parts.iter().zip(lines).zip(radii(side, lines, between)).zip(tracks) {
                let (wide, off) = mark_size(line);
                // The ends are round, and reach half a line further.
                let way = TAU * radius;
                for piece in beside(1.0, part.mark, (wide / 2.0 + off + thin / 2.0) / way, true) {
                    arc(bounds, radius, thin, piece, track, window);
                }
                for piece in filled(part.value, part.mark, (wide / 2.0 + off) / way, line / 2.0 / way) {
                    arc(bounds, radius, line, piece, part.colour, window);
                }
                if let Some(mark) = part.mark {
                    // Over the ring on both sides, but not as far as the next one.
                    let far = (line + between) / 2.0;
                    let mut path = PathBuilder::stroke(px(wide));
                    path.move_to(on_circle(bounds, radius - far, mark));
                    path.line_to(on_circle(bounds, radius + far, mark));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, ink);
                    }
                }
            }
        },
    );
    div().absolute().top_0().left_0().size_full().child(all.size_full())
}

/// The same as a bar as large as what it is in, with its mark higher than it.
pub(crate) fn bar(part: Part, t: &Theme) -> Div {
    let (blank, ink) = (if t.high_contrast { t.disabled.into() } else { t.blank }, Hsla::from(t.text));
    let all = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let (long, high) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let (wide, off) = mark_size(high);
            let gap = (wide / 2.0 + off) / long.max(1.0);
            for (to, colour) in [(1.0, blank), (part.value, part.colour)] {
                for (from, to) in beside(to, part.mark, gap, false) {
                    let piece = Bounds::new(point(bounds.left() + px(from * long), bounds.top()), size(px((to - from) * long), bounds.size.height));
                    window.paint_quad(fill(piece, colour).corner_radii(px(high / 2.0)));
                }
            }
            if let Some(mark) = part.mark {
                let at = (mark * long - wide / 2.0).min(long - wide).max(0.0);
                let mark = Bounds::new(point(bounds.left() + px(at), bounds.top() - px(MARK_OVER)), size(px(wide), px(high + 2.0 * MARK_OVER)));
                window.paint_quad(fill(mark, ink).corner_radii(px(wide / 2.0)));
            }
        },
    );
    div().size_full().child(all.size_full())
}

/// How far a bar's mark reaches over it, and under it.
const MARK_OVER: f32 = 2.5;

/// So much of the way around the middle of `bounds`, from the top, clockwise.
fn on_circle(bounds: Bounds<Pixels>, radius: f32, part: f32) -> Point<Pixels> {
    let middle = bounds.center();
    point(middle.x + px(radius * (part * TAU).sin()), middle.y - px(radius * (part * TAU).cos()))
}

/// A circle around the middle of `bounds`, from one part of it to another.
fn arc(bounds: Bounds<Pixels>, radius: f32, line: f32, (from, to): (f32, f32), colour: Hsla, window: &mut Window) {
    if to < from {
        return;
    }
    // One that ends where it begins is a dot, which needs some length to be drawn.
    let to = to.max(from + 1e-3);
    let round = StrokeOptions { line_width: line, line_cap: LineCap::Round, ..StrokeOptions::default() };
    let mut path = PathBuilder::default().with_style(PathStyle::Stroke(round));
    path.move_to(on_circle(bounds, radius, from));
    // An arc that ends where it starts is none: a longer one goes in two.
    if to - from > 0.5 {
        path.arc_to(point(px(radius), px(radius)), px(0.0), false, true, on_circle(bounds, radius, from + 0.5));
    }
    path.arc_to(point(px(radius), px(radius)), px(0.0), false, true, on_circle(bounds, radius, to));
    if to - from >= 1.0 {
        path.close();
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, colour);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// It takes the glow's place, but for the system's own colours, which are the glow's.
    #[test]
    fn what_moves_stands_in_for_the_glow() {
        use ft_plugin_core::protocol::GlowLook;
        let theme = |high_contrast| Theme { high_contrast, ..crate::theme::tests_theme() };
        let own = Moving { light: Picture::from_premultiplied_bgra(1, 1, &[255; 4]).unwrap(), dark: None, fps: 5 };
        let glow = Glow { step: 3, left: 1, of: 1, look: GlowLook::Fuse };
        let of = |glow, moving| Gauge { glow, moving, halo: Some(Level::Info), ..Gauge::default() };
        let both = of(Some(glow), Some(own.clone()));
        assert_eq!((both.around(&theme(false)), both.around(&theme(true))), (Some(&own), None));
        assert_eq!(pace(&both, &theme(false), false), Some(Duration::from_millis(200)));
        assert_eq!(pace(&both, &theme(true), false), glow::pace(Some(glow), false));
        let alone = of(None, Some(own.clone()));
        assert_eq!((alone.around(&theme(true)), pace(&alone, &theme(true), false)), (Some(&own), None), "its first frame");
        assert_eq!(pace(&of(None, None), &theme(false), false), glow::halo_pace(Some(Level::Info), false));
        assert_eq!(pace(&both, &theme(false), true), None);
    }

    /// Wherever the mark is, and however little there is.
    #[test]
    fn what_is_filled_begins_at_the_top() {
        let (gap, cap) = (0.03, 0.01);
        for mark in [None, Some(0.0), Some(0.02), Some(0.05), Some(0.5), Some(0.98), Some(1.0)] {
            for value in [0.01, 0.03, 0.3, 0.52, 0.99, 1.0] {
                let pieces = filled(value, mark, gap, cap);
                let whole = value == 1.0 && mark.is_none();
                assert_eq!(pieces[0].0, if whole { 0.0 } else { cap }, "{value} {mark:?}");
                let last = pieces.last().expect("a piece").1;
                assert!(whole || last + cap <= value.max(2.0 * cap) + 1e-6, "{value} {mark:?}: {pieces:?}");
            }
        }
        assert_eq!(filled(0.0, Some(0.5), gap, cap), []);
        assert_eq!(filled(0.9, Some(0.5), gap, cap).len(), 2);
        assert_eq!(filled(0.5, Some(0.5), gap, cap).len(), 1);
    }

    /// The round end of a badge is what is nearest to the rings; the row is as high as the input window's.
    #[test]
    fn the_badge_covers_no_ring_and_is_inside_the_row() {
        let (left, up) = BADGE_OFF;
        let end = BADGE / 2.0;
        assert!((left + end).hypot(up + end) - end >= SIDE / 2.0);
        assert!(up + BADGE <= crate::bar::HEIGHT / 2.0 - 1.0);
    }

    #[test]
    fn the_rings_leave_room_for_the_icon() {
        let radii = radii(SIDE, LINES, BETWEEN);
        for (rings, icon) in (1..).zip(ICONS) {
            let inside = radii[rings - 1] - LINES[rings - 1] / 2.0;
            assert!(inside >= icon * std::f32::consts::FRAC_1_SQRT_2, "{rings}: {inside}");
        }
        assert!(radii[0] + LINES[0] / 2.0 <= SIDE / 2.0 + 1e-4, "nothing outside the box, where the glow is");
    }

    #[test]
    fn another_gauge_in_a_place_comes_and_so_does_a_badge() {
        let of = |whose: &str, badge: &str| Gauge { plugin: "p".into(), badge: badge.into(), card: Some(GaugeCard { subtitle: whose.into(), ..GaugeCard::default() }), ..Gauge::default() };
        let (mut fronts, t) = (Fronts::default(), Instant::now());
        let mut see = |g: Gauge| {
            fronts.see(&[g], t);
            fronts.comes(0, t).map(|(what, _)| what)
        };
        assert_eq!(see(of("", "")), None, "it was so when the window came up");
        assert_eq!(see(of("a@x", "")), None, "whose it is was not known yet");
        assert_eq!(see(of("a@x", "Ax")), Some(Came::Badge));
        assert_eq!(see(of("b@x", "Bx")), Some(Came::All));
        assert_eq!(see(of("b@x", "Bx")), Some(Came::All), "still on its way");
        assert_eq!(fronts.comes(0, t + std::time::Duration::from_secs(1)), None);
        fronts.see(&[], t);
        assert_eq!(fronts.comes(0, t), None);
    }

    #[test]
    fn a_mark_has_room_on_both_sides_also_where_a_ring_begins() {
        let near = |pieces: Vec<(f32, f32)>, to: &[(f32, f32)]| {
            assert_eq!(pieces.len(), to.len(), "{pieces:?}");
            assert!(pieces.iter().zip(to).all(|(a, b)| (a.0 - b.0).abs() < 1e-5 && (a.1 - b.1).abs() < 1e-5), "{pieces:?}");
        };
        near(beside(0.5, None, 0.1, true), &[(0.0, 0.5)]);
        near(beside(0.0, Some(0.5), 0.1, true), &[]);
        near(beside(0.3, Some(0.5), 0.1, true), &[(0.0, 0.3)]);
        near(beside(0.45, Some(0.5), 0.1, true), &[(0.0, 0.4)]);
        near(beside(1.0, Some(0.5), 0.1, true), &[(0.6, 1.4)]);
        near(beside(1.0, Some(0.5), 0.1, false), &[(0.0, 0.4), (0.6, 1.0)]);
        for mark in [0.0, 1.0] {
            near(beside(1.0, Some(mark), 0.1, true), &[(0.1, 0.9)]);
        }
        near(beside(1.0, Some(0.05), 0.1, true), &[(0.15, 0.95)]);
        near(beside(1.0, Some(1.0), 0.1, false), &[(0.0, 0.9)]);
        near(beside(1.0, Some(0.0), 0.1, false), &[(0.1, 1.0)]);
    }
}
