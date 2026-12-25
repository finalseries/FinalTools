//! It crumbles away from its end and the crumbs fly off: what is there is the time that is left.

use super::*;

/// From a gauge's rings to the middle of the line around them, and how thick this is.
const OFF: f32 = 3.0;
const THICK: f32 = 2.4;
/// A crumb's side.
const CRUMB: f32 = 2.6;
/// Rows of crumbs from a button's top to its foot.
const ROWS: usize = 10;

/// How much of it is still there: never quite nothing, never quite all.
fn there(left: f32) -> f32 {
    0.1 + 0.82 * left
}

/// Crumbs in the air, brighter ones together: `at` says where one is that has gone this part of its way.
fn crumbs(count: usize, side: f32, s: &Scene, window: &mut Window, at: impl Fn(i64, f32) -> (f32, f32)) {
    const SHADES: usize = 4;
    let mut shades: Vec<PathBuilder> = (0..SHADES).map(|_| PathBuilder::fill()).collect();
    for i in 0..count as i64 {
        let way = s.seconds() / f64::from(1.3 + 1.2 * chance(i)) + f64::from(chance(i + 40));
        let (part, crumb) = (way.fract() as f32, way.floor() as i64 * 23 + i);
        let (x, y) = at(crumb, part);
        let (half, turn) = (side * (1.0 - 0.65 * part) * 0.71, part * 2.5 * (chance(crumb + 9) - 0.5) + PI / 4.0);
        let corners: Vec<_> = (0..4).map(|k| (turn + k as f32 * PI / 2.0).sin_cos()).map(|(a, b)| spot(x + half * a, y + half * b)).collect();
        let shade = ((1.0 - part).powf(0.8) * SHADES as f32) as usize;
        shades[shade.min(SHADES - 1)].add_polygon(&corners, true);
    }
    for (k, path) in shades.into_iter().enumerate() {
        let hue = if k < SHADES / 2 { rgb(0xec5a32) } else { rgb(0xff6e34) };
        paint(path, hue.opacity((k as f32 + 0.6) / SHADES as f32), window);
    }
}

pub(super) fn gauge(all: &Outline, s: &Scene, window: &mut Window) {
    let end = there(s.left);
    let mut path = pen(THICK);
    all.along(0.0, end, OFF, &mut path);
    paint(path, rgb([0xf08a2c, 0xf0742c, 0xe8452e][s.k]), window);
    crumbs([6, 12, 24][s.k], 1.8, s, window, |crumb, part| {
        // On past the end and outwards, never in.
        all.at(end + part * part * 0.09 * chance(crumb), OFF + part * 9.0 * chance(crumb + 3) + 0.4)
    });
}

pub(super) fn ground(all: &Outline, s: &Scene, window: &mut Window) {
    paper(all, &s.t, window);
    let mut edge = PathBuilder::stroke(px(1.0)).dash_array(&[px(2.0), px(3.0)]);
    all.along(0.0, 1.0, -0.5, &mut edge);
    paint(edge, if s.t.dark { gpui::white().opacity(0.2) } else { rgb(0x3c2828).opacity(0.22) }, window);

    let ((x, _), wide) = (all.middle, 2.0 * (all.straight + all.radius));
    // On whole pixels, or a line would show where two of them meet.
    let scale = window.scale_factor();
    let whole_pixel = |v: f32| (v * scale).round() / scale;
    let whole = whole_pixel(x - wide / 2.0 + (there(s.left) - 0.16).max(0.0) * wide);
    let mut path = PathBuilder::fill();
    let left = |k: usize, rows: usize| {
        let (y, reach) = all.row(k, rows);
        (y, x - reach, x + reach)
    };
    let edge_of = |k: usize, at: f32| {
        let (y, from, to) = left(k, 2 * ROWS);
        spot(at.clamp(from, to), y)
    };
    let points: Vec<_> = (0..=2 * ROWS).map(|k| edge_of(k, x - wide)).chain((0..=2 * ROWS).rev().map(|k| edge_of(k, whole))).collect();
    path.add_polygon(&points, true);
    // The further on, the fewer are left.
    let columns = (0.32 * wide / CRUMB) as i64;
    for i in 0..columns {
        for j in 0..ROWS as i64 {
            let gone = i as f32 / columns as f32;
            if chance(i * 13 + j * 7 + 1) + 0.12 * s.wave(2.0, (i + 2 * j) as f32) <= gone * 1.05 {
                continue;
            }
            // As wide as the button is at the row's narrower side.
            let (above, below) = (left(j as usize, ROWS), left(j as usize + 1, ROWS));
            let (_, from, to) = if j as usize * 2 < ROWS { above } else { below };
            let (top, foot) = (whole_pixel(above.0), whole_pixel(below.0));
            let [a, b] = [i, i + 1].map(|i| whole_pixel(whole + i as f32 * CRUMB).clamp(from, to));
            if b - a > 0.1 {
                path.add_polygon(&[spot(a, top), spot(b, top), spot(b, foot), spot(a, foot)], true);
            }
        }
    }
    let shade = if s.t.dark { 0.75 } else { [0.36, 0.5, 0.72][s.k] };
    paint(path, linear_gradient(90.0, linear_color_stop(rgb(0xff7832).opacity(shade), 0.0), linear_color_stop(rgb(0xeb3c3c).opacity(shade), 1.0)), window);
}

pub(super) fn over(all: &Outline, s: &Scene, window: &mut Window) {
    let ((x, y), wide, high) = (all.middle, 2.0 * (all.straight + all.radius), 2.0 * all.radius);
    let end = x - wide / 2.0 + wide * there(s.left);
    // They fly as far as there is button, which is further the more of it is gone.
    let far = (wide * (1.0 - there(s.left))).clamp(16.0, 62.0);
    crumbs([12, 28, 50][s.k], CRUMB, s, window, |crumb, part| {
        let across = end + wide * (0.2 * chance(crumb) - 0.1) + part * part * far * (0.4 + 0.6 * chance(crumb + 5));
        (across, y + high * (chance(crumb + 3) - 0.5) - part * 13.0 * (chance(crumb + 6) - 0.12))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_less_time_the_less_is_there() {
        assert!(there(1.0) < 0.95 && there(0.5) < there(0.9) && there(0.0) < there(0.1) && there(0.0) > 0.05);
        const { assert!(OFF - THICK / 2.0 > 1.0, "outside a gauge's rings") };
    }
}
