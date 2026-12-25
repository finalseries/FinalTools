//! A fuse burns along it, as far as time is gone, with sparks at its end.

use super::*;

/// From a gauge's rings to the middle of the fuse, and how thick this is where it burned.
const OFF: f32 = 3.4;
const THICK: [f32; 3] = [1.7, 2.4, 3.0];
const HUES: [u32; 3] = [0xf1990c, 0xff6c10, 0xff421a];

/// From where to where round the outline it goes: all round a gauge from its lower left, under a button from left to right.
fn way(gauge: bool, part: f32) -> f32 {
    if gauge { part - 0.375 } else { 0.75 - 0.5 * part }
}

fn draw(all: &Outline, gauge: bool, off: f32, s: &Scene, window: &mut Window) {
    let (hue, thick) = (rgb(HUES[s.k]), THICK[s.k] + if gauge { 0.0 } else { 0.4 });
    let end = 0.12 + 0.8 * (1.0 - s.left) + 0.02 * s.wave([1.5, 2.4, 3.4][s.k], 0.0);
    let steps = if gauge { 16 } else { 19 };
    let mut ahead = pen(1.6);
    for k in 0..steps {
        let from = (k as f32 + 0.1) / steps as f32;
        if from > end + 0.02 {
            all.along(way(gauge, from), way(gauge, from + 0.46 / steps as f32), off, &mut ahead);
        }
    }
    paint(ahead, if s.t.dark { rgb(0xffe2a7) } else { rgb(0x5d3e25) }.opacity(0.36), window);
    let burned = |from: f32, thick: f32, colour: Hsla, window: &mut Window| {
        let mut path = pen(thick);
        all.along(way(gauge, from.max(0.0)), way(gauge, end), off, &mut path);
        paint(path, colour, window);
    };
    if s.k > 0 {
        burned(0.0, thick + 2.0, hue.opacity(0.16), window);
    }
    burned(0.0, thick, hue, window);
    if s.k == 2 {
        burned(0.0, 1.0, rgb(0xffe07a).opacity(0.75), window);
    }
    burned(end - 0.07, thick * 0.8, rgb(0xffca25), window);

    let (tip, out) = (all.at(way(gauge, end), off), all.at(way(gauge, end), off + 1.0));
    // Away from it: the sparks fly outwards only.
    let away = (out.1 - tip.1).atan2(out.0 - tip.0);
    let round = |r: f32, colour: Hsla, window: &mut Window| window.paint_quad(gpui::fill(Bounds::from_corners(spot(tip.0 - r, tip.1 - r), spot(tip.0 + r, tip.1 + r)), colour).corner_radii(px(r)));
    let blaze = s.wave([4.5, 7.0, 10.0][s.k], 1.0);
    round((if gauge { 2.7 } else { 4.2 }) + 0.4 * blaze, hue.opacity(0.35), window);
    round(1.6 + 0.2 * s.k as f32, rgb(0xfff5ab), window);
    let mut sparks = pen(1.0);
    for i in 0..[3, 6, 10][s.k] {
        let part = (s.seconds() * [0.9, 1.1, 1.3][s.k] + f64::from(chance(i + 7))).fract() as f32;
        let flown = (s.seconds() * [0.9, 1.1, 1.3][s.k] + f64::from(chance(i + 7))).floor() as i64;
        let (a, b) = (away + (chance(i + 15 + flown * 11) - 0.5) * 2.7).sin_cos();
        let from = 2.1 + part * if gauge { 2.4 } else { 6.0 };
        let long = 1.6 * (1.0 - part) + 0.3;
        sparks.move_to(spot(tip.0 + b * from, tip.1 + a * from));
        sparks.line_to(spot(tip.0 + b * (from + long), tip.1 + a * (from + long)));
    }
    paint(sparks, if s.t.dark { rgb(0xffcc1a) } else { hue }, window);
}

pub(super) fn gauge(all: &Outline, s: &Scene, window: &mut Window) {
    if s.k == 2 {
        all.light(OFF + THICK[2] / 2.0, 6.0, rgb(HUES[2]).opacity(0.5), window);
    }
    draw(all, true, OFF, s, window);
}

pub(super) fn ground(all: &Outline, s: &Scene, window: &mut Window) {
    if s.k == 2 {
        all.light(0.0, 8.0, rgb(HUES[2]).opacity(0.5 + 0.15 * s.wave(3.4, 0.0)), window);
        all.fill(rgb(0x44201e), window);
    } else {
        paper(all, &s.t, window);
        all.fill(rgb(0xff8f26).opacity([0.05, 0.16][s.k]), window);
    }
    all.line(-0.5, 1.0, rgb(0xf17a21).opacity([0.32, 0.6, 0.7][s.k]), window);
}

pub(super) fn over(all: &Outline, s: &Scene, window: &mut Window) {
    draw(all, false, 0.4, s, window);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fuse_is_outside_a_gauge_s_rings() {
        assert!(THICK.iter().all(|thick| OFF - (thick + 2.0) / 2.0 > 0.8), "its light too");
    }

    #[test]
    fn it_goes_all_round_a_gauge_and_under_a_button() {
        assert_eq!(way(true, 1.0) - way(true, 0.0), 1.0);
        assert_eq!((way(false, 0.0), way(false, 0.5), way(false, 1.0)), (0.75, 0.5, 0.25));
    }
}
