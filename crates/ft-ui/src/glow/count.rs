//! A mark around it for each day, those lit that are left; on the last day one for each hour, and the seconds go round.

use gpui::{FontWeight, SharedString};

use super::*;

const OFF: f32 = 2.9;
const HUES: [u32; 3] = [0xe88c1e, 0xec6e14, 0xe63222];
/// Where the number of a gauge begins, right of and below the middle, its height, and the edge around it.
const NUMBER: (f32, f32) = (11.2, 12.5);
const EDGE: f32 = 1.0;
const HIGH: f32 = 11.0;

/// How many marks there are, and how many are lit.
fn marks(glow: Glow) -> (usize, usize) {
    let days = |hours: u16| usize::from(hours.div_ceil(24));
    if glow.step >= 3 && glow.left <= 24 {
        (24, usize::from(glow.left).max(1))
    } else {
        let of = days(glow.of).clamp(1, 24);
        (of, days(glow.left).clamp(1, of))
    }
}

/// What is left in words: `19H` on the last day, `2D` before it.
fn words(glow: Glow) -> (String, &'static str) {
    match glow.left {
        left if glow.step >= 3 && left <= 24 => (left.to_string(), "H"),
        left if left > 99 * 24 => ("99+".into(), "D"),
        left => (left.div_ceil(24).to_string(), "D"),
    }
}

fn draw(all: &Outline, off: f32, gap: f32, s: &Scene, window: &mut Window) {
    let ((count, lit), hue) = (marks(s.glow), rgb(HUES[s.k]));
    let gap = if count == 1 { 0.0 } else { gap / all.length() };
    // A second begins with a start.
    let start = if s.k == 2 && s.now.is_some() { (-4.0 * s.round(1.0)).exp() } else { 0.0 };
    let (mut on, mut out) = (PathBuilder::stroke(px(2.5)), PathBuilder::stroke(px(1.4)));
    for k in 0..count {
        let (from, to) = ((k as f32 + gap * count as f32 / 2.0) / count as f32, (k as f32 + 1.0 - gap * count as f32 / 2.0) / count as f32);
        if k + 1 == lit {
            let mut last = PathBuilder::stroke(px(2.5 + 1.3 * start));
            all.along(from, to, off, &mut last);
            let shade = if s.now.is_some() { 0.35 + 0.65 * (0.5 + 0.5 * (s.round(1.0) * TAU).cos()) } else { 1.0 };
            paint(last, hue.opacity(shade), window);
        } else {
            all.along(from, to, off, if k < lit { &mut on } else { &mut out });
        }
    }
    paint(out, if s.t.dark { gpui::white().opacity(0.24) } else { rgb(0x28283c).opacity(0.2) }, window);
    paint(on, hue, window);
    if s.k == 2 && s.now.is_some() {
        // The hand goes on at the beginning of each second.
        let (second, part) = (s.seconds().floor() % 60.0, s.round(1.0));
        let at = (second as f32 + 1.0 - (1.0 - (5.0 * part).min(1.0)).powi(2)) / 60.0;
        let (x, y) = all.at(at, off);
        for (r, colour) in [(2.6, hue.opacity(0.45)), (1.5, if s.t.dark { gpui::white() } else { rgb(0xa01c10) })] {
            window.paint_quad(gpui::fill(Bounds::from_corners(spot(x - r, y - r), spot(x + r, y + r)), colour).corner_radii(px(r)));
        }
    }
}

pub(super) fn gauge(all: &Outline, s: &Scene, window: &mut Window) {
    if s.k == 2 {
        all.light(OFF + 1.3, 6.0, rgb(HUES[2]).opacity(0.25 + 0.45 * (-3.2 * s.round(1.0)).exp()), window);
    }
    draw(all, OFF, if s.k == 2 { 2.1 } else { 6.0 }, s, window);
}

/// The days left (`2D`), or the hours on the last one (`19H`), at a gauge's lower right.
pub(super) fn number(s: &Scene) -> Div {
    let (left, unit) = words(s.glow);
    let middle = crate::gauge::SIDE / 2.0;
    let back: Hsla = s.t.background.into();
    div()
        .absolute()
        .left(px(middle + NUMBER.0))
        .top(px(middle + NUMBER.1))
        .h(px(HIGH))
        .min_w(px(HIGH))
        .px(px(2.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(rgb([0xb45f00, 0xc25200, 0xd8281a][s.k]))
        .shadow(vec![gpui::BoxShadow::new(px(0.0), px(0.0), back).spread_radius(px(EDGE))])
        .text_color(gpui::white())
        .text_size(px(8.0))
        .line_height(px(HIGH))
        .font_weight(FontWeight::BOLD)
        .child(SharedString::from(left))
        .child(div().text_size(px(6.5)).child(unit))
}

pub(super) fn ground(all: &Outline, s: &Scene, window: &mut Window) {
    if s.k == 2 {
        all.light(0.0, 8.0, rgb(HUES[2]).opacity(0.2 + 0.5 * (-3.2 * s.round(1.0)).exp()), window);
    }
    paper(all, &s.t, window);
    let tint = [0.05, 0.14, 0.15 + 0.14 * (-3.5 * s.round(1.0)).exp()][s.k];
    all.fill(rgb(HUES[s.k]).opacity(tint), window);
}

pub(super) fn over(all: &Outline, s: &Scene, window: &mut Window) {
    draw(all, 0.0, if s.k == 2 { 3.4 } else { 7.0 }, s, window);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_is_a_day_and_an_hour_on_the_last() {
        let of = |step, left, of| marks(Glow { step, left, of, look: GlowLook::Count });
        assert_eq!([of(1, 72, 72), of(1, 49, 72), of(2, 48, 72), of(2, 25, 72)], [(3, 3), (3, 3), (3, 2), (3, 2)]);
        assert_eq!([of(3, 24, 72), of(3, 19, 72), of(3, 1, 24), of(3, 0, 24)], [(24, 24), (24, 19), (24, 1), (24, 1)]);
        assert_eq!(of(1, 168, 168), (7, 7));
        assert_eq!(of(1, 65_535, 65_535), (24, 24));
    }

    #[test]
    fn the_number_is_what_is_left_and_not_the_marks() {
        let of = |step, left| words(Glow { step, left, of: 65_535, look: GlowLook::Count });
        let is = |left: &str, unit| (left.to_string(), unit);
        assert_eq!([of(1, 720), of(1, 49), of(2, 48), of(3, 25)], [is("30", "D"), is("3", "D"), is("2", "D"), is("2", "D")]);
        assert_eq!([of(3, 24), of(3, 19), of(3, 0)], [is("24", "H"), is("19", "H"), is("0", "H")]);
        assert_eq!([of(1, 2_376), of(1, 65_535)], [is("99", "D"), is("99+", "D")]);
    }

    #[test]
    fn the_number_is_outside_a_gauge_s_rings() {
        // The nearest of it is on its round end.
        let end = HIGH / 2.0;
        assert!((NUMBER.0 + end).hypot(NUMBER.1 + end) - end - EDGE > crate::gauge::SIDE / 2.0);
        const { assert!(OFF - (2.5 + 1.3) / 2.0 > 0.9) };
    }
}
