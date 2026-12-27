//! Dust goes round it, more each step, and falls in at the last.

use super::*;

/// From a gauge's rings to the innermost grain.
const OFF: f32 = 2.6;
const VIOLET: u32 = 0x8264ff;
const AMBER: u32 = 0xf0a03c;

fn grains(all: &Outline, count: usize, off: f32, s: &Scene, window: &mut Window) {
    const SHADES: usize = 3;
    let gauge = off > 0.0;
    let near = if gauge { 0.45 } else { 1.0 };
    let hues = if s.t.dark { [0xffd682, 0xc8beff, 0xffffff] } else { [0xe88214, 0x7050f0, 0xe13c82] };
    // The trails, then the grains: a path is left empty where it lies on itself.
    let kinds = hues.len() * SHADES;
    let mut paths: Vec<PathBuilder> = (0..2 * kinds).map(|_| PathBuilder::fill()).collect();
    for i in 0..count as i64 {
        let speed = [0.05, 0.075, 0.11][s.k] * (0.6 + 0.8 * chance(i)) * if gauge { 1.6 } else { 1.0 };
        let part = (s.seconds() / f64::from(2.2 + 2.0 * chance(i + 5)) + f64::from(chance(i + 2))).fract() as f32;
        let at = (s.seconds() * f64::from(speed) + f64::from(chance(i + 11))).fract() as f32;
        let far = [2.5 + 4.0 * chance(i + 3), 1.0 + 6.0 * chance(i + 3), if gauge { 18.0 } else { 11.0 } * (1.0 - part).powf(1.3)][s.k] * near + off;
        let bright = (part * PI).sin().max(0.0).powf(0.7) * (0.55 + 0.45 * s.wave(5.0, i as f32));
        let shade = (bright * SHADES as f32) as usize;
        let hue = match chance(i + 17) {
            c if c < 0.4 => 0,
            c if c < 0.75 => 1,
            _ => 2,
        };
        let kind = hue * SHADES + shade.min(SHADES - 1);
        let size = (0.7 + 0.9 * chance(i + 23)) * if gauge { 0.85 } else { 1.0 };
        if s.k > 0 {
            // What it leaves behind, thinner the older it is.
            const BITS: usize = 5;
            let long = [0.0, 0.02, 0.035][s.k] * if gauge { 2.0 } else { 1.0 };
            let edge = |side: f32| move |k: usize| (at - long * (1.0 - k as f32 / BITS as f32), far + side * size * 0.45 * k as f32 / BITS as f32);
            let points: Vec<_> = (0..=BITS).map(edge(1.0)).chain((1..=BITS).rev().map(edge(-1.0))).map(|(at, far)| all.at(at, far)).map(|(x, y)| spot(x, y)).collect();
            paths[kind].add_polygon(&points, true);
        }
        let (x, y) = all.at(at, far);
        let star = i % 9 == 0;
        let points: Vec<_> = (0..8)
            .map(|k| {
                let r = if !star { size } else if k % 2 == 0 { if gauge { 2.4 } else { 4.2 } } else { 0.8 };
                let (a, b) = (k as f32 * TAU / 8.0).sin_cos();
                spot(x + r * a, y - r * b)
            })
            .collect();
        paths[kinds + kind].add_polygon(&points, true);
    }
    for (k, path) in paths.into_iter().enumerate() {
        paint(path, rgb(hues[k % kinds / SHADES]).opacity(((k % SHADES) as f32 + 0.7) / SHADES as f32), window);
    }
}

/// From one colour to the other, slowly on.
fn between(s: &Scene, from: f32, dark: u32, light: u32) -> Hsla {
    let k = 0.5 + 0.5 * s.wave(0.6, from);
    let (a, b) = (gpui::Rgba::from(rgb(dark)), gpui::Rgba::from(rgb(light)));
    let mix = |a: f32, b: f32| a + (b - a) * k;
    gpui::Rgba { r: mix(a.r, b.r), g: mix(a.g, b.g), b: mix(a.b, b.b), a: 1.0 }.into()
}

fn edge(all: &Outline, off: f32, thick: f32, s: &Scene, window: &mut Window) {
    let mut path = PathBuilder::stroke(px(thick));
    all.along(0.0, 1.0, off, &mut path);
    let shade = [0.35, 0.6, 0.95][s.k];
    let angle = 360.0 * s.round(0.12);
    paint(path, linear_gradient(angle, linear_color_stop(rgb(AMBER).opacity(shade), 0.0), linear_color_stop(rgb(VIOLET).opacity(shade), 1.0)), window);
}

pub(super) fn gauge(all: &Outline, s: &Scene, window: &mut Window) {
    if s.k == 2 {
        all.light(OFF, 7.0, between(s, 0.0, VIOLET, AMBER).opacity(0.75), window);
    }
    edge(all, OFF, 1.1, s, window);
    grains(all, [6, 14, 30][s.k], OFF, s, window);
}

pub(super) fn ground(all: &Outline, s: &Scene, window: &mut Window) {
    if s.k < 2 {
        paper(all, &s.t, window);
        all.fill(rgb(VIOLET).opacity([0.03, 0.12][s.k]), window);
        return;
    }
    all.light(0.0, 9.0, between(s, 0.0, VIOLET, AMBER).opacity(0.8), window);
    // Dark enough all the way for the white words on it.
    all.fill(linear_gradient(90.0, linear_color_stop(between(s, 0.0, 0x4a34be, 0xc2417c), 0.0), linear_color_stop(between(s, 2.4, 0x5a34c8, 0xc8541e), 1.0)), window);
}

pub(super) fn over(all: &Outline, s: &Scene, window: &mut Window) {
    edge(all, 0.0, 1.1, s, window);
    grains(all, [10, 30, 64][s.k], 0.0, s, window);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_grain_is_on_a_gauge_s_rings() {
        const { assert!(OFF - 2.4 > 0.0, "the largest star at its innermost") };
    }
}
