//! Warning stripes along the edge and a sign at the corner; at the last step the stripes are over all of a button.

use super::*;

/// Seconds from one beat of the sign to the next, at the last step.
const BEAT: f32 = 1.5;
/// From the outer edge of a gauge's rings to the middle of its stripes, and how thick these are at each step.
const OFF: f32 = 2.9;
const THICK: [f32; 3] = [1.7, 2.6, 3.2];
/// A gauge's sign: its height, and how far right of and below the middle.
const SIGN: [f32; 3] = [9.0, 9.4, 9.9];
const SIGN_OFF: [f32; 3] = [14.7, 15.0, 15.3];
/// The line around a sign that sets it off from what is under it.
const SET_OFF: f32 = 2.6;
const HUES: [u32; 3] = [0xffcc1a, 0xff8614, 0xe9262a];
const DARK: [u32; 3] = [0x1e1b18, 0x2c180c, 0x58040c];

pub(super) fn fill() -> Background {
    linear_gradient(180.0, linear_color_stop(gpui::rgb(0xf5463f), 0.0), linear_color_stop(gpui::rgb(0xc40e1a), 1.0))
}

/// How far the sign stands out in its beat: twice in a row, the second time less.
fn beat(part: f32) -> f32 {
    let one = |at: f32, wide: f32| (-((part - at) / wide).powi(2)).exp();
    one(0.12, 0.06) + 0.55 * one(0.3, 0.07)
}

/// The part of a beat, at the last step only.
fn part(s: &Scene) -> Option<f32> {
    (s.k == 2 && s.now.is_some()).then(|| s.round(f64::from(1.0 / BEAT)))
}

/// The three corners of a sign this high, each with where its edge leaves the straight line before and after. In a square of
/// 14, from its middle.
const CORNERS: [[(f32, f32); 3]; 3] = [[(-1.5, -5.9), (0.0, -8.4), (1.5, -5.9)], [(7.6, 4.4), (9.1, 6.9), (6.1, 6.9)], [(-6.1, 6.9), (-9.1, 6.9), (-7.6, 4.4)]];

/// The edge of a sign this high.
fn triangle(mut path: PathBuilder, (x, y): (f32, f32), high: f32) -> PathBuilder {
    let at = |(a, b): (f32, f32)| spot(x + a * high / 14.0, y + b * high / 14.0);
    for (k, [from, tip, to]) in CORNERS.into_iter().enumerate() {
        if k == 0 {
            path.move_to(at(from));
        } else {
            path.line_to(at(from));
        }
        path.curve_to(at(to), at(tip));
    }
    path.close();
    path
}

/// The warning sign: a triangle with an edge and an exclamation mark, set off from what is under it.
fn sign(middle: (f32, f32), high: f32, s: &Scene, window: &mut Window) {
    let (t, dark, unit) = (&s.t, rgb(DARK[s.k]), high / 14.0);
    let (face, edge, thick) = match s.k {
        _ if t.high_contrast => (t.background.into(), t.text.into(), 1.7),
        0 => (rgb(0xffd634), dark, 1.7),
        1 => (rgb(0xff9424), dark, 1.7),
        _ => (gpui::white(), rgb(0xd5141f), 2.1),
    };
    paint(triangle(pen((thick + SET_OFF) * unit), middle, high), Hsla::from(t.background), window);
    paint(triangle(PathBuilder::fill(), middle, high), face, window);
    paint(triangle(pen(thick * unit), middle, high), edge, window);
    let (x, y) = middle;
    for (from, to, wide) in [(-2.3, 1.3, 2.0), (4.05, 4.15, 2.2)] {
        let half = wide * unit / 2.0;
        let bounds = Bounds::from_corners(spot(x - half, y + from * unit - half), spot(x + half, y + to * unit + half));
        let mut path = PathBuilder::fill();
        let (top, foot, round) = (bounds.top() + px(half), bounds.bottom() - px(half), point(px(half), px(half)));
        path.move_to(point(bounds.left(), top));
        path.arc_to(round, px(0.0), false, true, point(bounds.right(), top));
        path.line_to(point(bounds.right(), foot));
        path.arc_to(round, px(0.0), false, true, point(bounds.left(), foot));
        path.close();
        paint(path, edge, window);
    }
}

pub(super) fn gauge(all: &Outline, s: &Scene, window: &mut Window) {
    let (k, thick, hue) = (s.k, THICK[s.k], rgb(HUES[s.k]));
    if k > 0 {
        all.light(OFF + thick / 2.0, [0.0, 5.5, 8.0][k], hue.opacity([0.0, 0.5, 0.95][k]), window);
    }
    all.line(OFF, thick + 0.6, rgb(DARK[k]), window);
    all.stripes(OFF - thick / 2.0, OFF + thick / 2.0, 14, s.round([0.25, 0.45, 0.85][k]), hue, window);
    gauge_sign(all, s, window);
}

/// The sign at a gauge's lower right.
pub(super) fn gauge_sign(all: &Outline, s: &Scene, window: &mut Window) {
    let (off, out) = (SIGN_OFF[s.k], part(s).map_or(0.0, beat));
    sign((all.middle.0 + off, all.middle.1 + off), SIGN[s.k] * (1.0 + 0.08 * out), s, window);
}

pub(super) fn ground(all: &Outline, s: &Scene, window: &mut Window) {
    let (k, hue, dark) = (s.k, rgb(HUES[s.k]), rgb(DARK[s.k]));
    if k > 0 {
        all.light(0.0, [0.0, 6.0, 10.0][k], hue.opacity([0.0, 0.5, 0.95][k]), window);
    }
    if k == 2 {
        all.fill(fill(), window);
        all.hatched(6.5, s.round(0.85), dark, window);
        all.line(0.0, 0.9, dark, window);
        return;
    }
    paper(all, &s.t, window);
    all.fill(hue.opacity([0.13, 0.21][k]), window);
    let (thick, a_stripe) = ([1.7, 3.0][k], [8.0, 10.0][k]);
    let count = (all.length() / a_stripe).round().max(1.0) as usize;
    all.line(-thick / 2.0, thick + 0.6, dark, window);
    all.stripes(-thick, 0.0, count, s.round([0.3, 0.55][k]), hue, window);
}

/// The sign at a button's upper right.
pub(super) fn over(all: &Outline, s: &Scene, window: &mut Window) {
    let middle = (all.middle.0 + all.straight + all.radius - 7.0, all.middle.1 - all.radius + 1.5);
    let (high, part) = ([13.0, 14.2, 15.4][s.k], part(s));
    if let Some(part) = part.filter(|_| !s.t.high_contrast) {
        // A sign of its own size goes out from it and fades.
        paint(triangle(pen(0.3 + 1.4 * (1.0 - part)), middle, high * (1.1 + 0.8 * part)), rgb(HUES[2]).opacity((1.0 - part).powf(1.3)), window);
    }
    sign(middle, high * (1.0 + 0.1 * part.map_or(0.0, beat)), s, window);
}

#[cfg(test)]
mod tests {
    use super::super::tests::far;
    use super::*;

    /// What is left is read from the rings alone, so nothing may lie on them: not the stripes, and not the sign, whose corners and
    /// edges stay outside even at the height of its beat.
    #[test]
    fn nothing_covers_a_gauge_s_rings() {
        let rings = crate::gauge::SIDE / 2.0;
        for k in 0..3 {
            assert!(OFF - THICK[k] / 2.0 - 0.3 > 0.9, "a gap between the rings and the stripes");
            let most = if k == 2 { 1.0 + 0.08 * (0..100).map(|i| beat(i as f32 / 100.0)).fold(0.0, f32::max) } else { 1.0 };
            let unit = SIGN[k] * most / 14.0;
            let edge = if k == 2 { 1.05 } else { 0.85 } * unit;
            let at = |(x, y): (f32, f32)| (SIGN_OFF[k] + x * unit, SIGN_OFF[k] + y * unit);
            let points: Vec<_> = CORNERS.into_iter().flat_map(|[a, _, b]| [at(a), at(b)]).collect();
            for (i, a) in points.iter().enumerate() {
                let b = points[(i + 1) % points.len()];
                for part in 0..=20 {
                    let part = part as f32 / 20.0;
                    let p = (a.0 + (b.0 - a.0) * part, a.1 + (b.1 - a.1) * part);
                    assert!(far(p) - edge > rings, "step {k}: {p:?} is {} from the middle", far(p));
                }
            }
        }
    }
}
