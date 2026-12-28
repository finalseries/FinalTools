//! What the input window does once an update the person asked for is in, so that it is seen at a glance: light goes over the
//! window, its edge shines in the accent and fades, and sparks fly up from the bar, where the words are
//! ([`crate::footer::Renewal::Done`]). It goes by once. Where the system animates nothing the edge alone shines, for as long.

use std::f32::consts::TAU;
use std::time::Duration;

use gpui::{canvas, div, fill, linear_color_stop, linear_gradient, point, prelude::*, px, size, AnyElement, Bounds, BoxShadow, Div, Hsla, Pixels, Window};

use crate::footer;
use crate::theme::Theme;

/// How long all of it takes, in seconds since the window showed it first.
const LASTS: f32 = 2.4;
/// When the light goes over the window, and how much of the window's width it is wide.
const SWEEP: (f32, f32) = (0.10, 1.05);
const BAND: f32 = 0.45;
/// When the edge is at its brightest, and how far in it shines.
const PEAK: f32 = 0.30;
const DEEP: f32 = 34.0;
const SPARKS: usize = 34;
/// Where they come from in the bar: its middle from the window's left edge.
const FROM: f32 = 96.0;
/// What a spark is slowed by, in units a second for each second.
const FALL: f32 = 420.0;
const LOOK_AGAIN: Duration = Duration::from_millis(400);

/// Until the next picture: at once while something moves, else now and then, so that the words go when their time is over.
pub(super) fn pace(at: f32, still: bool) -> Duration {
    if at < LASTS && !still { Duration::ZERO } else { LOOK_AGAIN }
}

/// How bright the edge is.
fn shine(at: f32, still: bool) -> f32 {
    match at {
        _ if !(0.0..LASTS).contains(&at) => 0.0,
        _ if still => 1.0,
        _ if at < PEAK => at / PEAK,
        _ => (1.0 - (at - PEAK) / (LASTS - PEAK)).powi(2),
    }
}

/// Where the middle of the light is, from 0 at the left edge to 1 at the right one, while it goes over the window.
fn sweep(at: f32) -> Option<f32> {
    let k = (at - SWEEP.0) / (SWEEP.1 - SWEEP.0);
    // It comes from outside and goes out again, slower at its end.
    (0.0..1.0).contains(&k).then(|| (1.0 - (1.0 - k) * (1.0 - k)) * (1.0 + BAND) - BAND / 2.0)
}

fn whole() -> Div {
    div().absolute().top_0().left_0().size_full()
}

/// The light, which lies on the window's ground and under everything that is read.
pub(super) fn under(at: f32, still: bool, t: &Theme, radius: f32) -> Option<AnyElement> {
    let bright = shine(at, still);
    if t.high_contrast || bright <= 0.0 {
        return None;
    }
    let accent = Hsla::from(t.selected_background);
    let edge = whole().rounded(px(radius)).shadow(vec![BoxShadow::new(px(0.0), px(0.0), accent.opacity(0.75 * bright)).blur_radius(px(DEEP)).inset()]);
    let light = sweep(at).filter(|_| !still).map(|middle| {
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let wide = bounds.size.width * (BAND / 2.0);
                let middle = bounds.left() + bounds.size.width * middle;
                let (none, full) = (accent.opacity(0.0), accent.opacity(0.42));
                for (left, from, to) in [(middle - wide, none, full), (middle, full, none)] {
                    let half = Bounds::new(point(left, bounds.top()), size(wide, bounds.size.height));
                    // Its colours are those of the whole half, also where that is outside the window.
                    window.paint_quad(fill(half, linear_gradient(90.0, linear_color_stop(from, 0.0), linear_color_stop(to, 1.0))));
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    });
    Some(whole().child(edge).children(light).into_any_element())
}

/// One spark: where it is from where it began, how large, and how bright. `None` before it begins and after it is gone.
fn spark(n: usize, at: f32) -> Option<(f32, f32, f32, f32)> {
    let chance = |k: usize| (((n * 7 + k) as f32 * 127.1 + 3.7).sin() * 43_758.547).rem_euclid(1.0);
    let (began, lives) = (0.05 + 0.35 * chance(0), 0.8 + 0.8 * chance(1));
    let age = at - began;
    if !(0.0..lives).contains(&age) {
        return None;
    }
    // Up, and to the right more than to the left, where the window ends.
    let (across, up) = (-90.0 + 420.0 * chance(2), 190.0 + 260.0 * chance(3));
    let sway = 5.0 * (age * 5.0 + TAU * chance(4)).sin();
    let faded = 1.0 - (age / lives).powi(2);
    Some((across * age + sway, -up * age + FALL * age * age / 2.0, 2.0 + 3.5 * chance(5), faded))
}

/// The window's edge and the sparks, over everything else. Nothing in it takes the pointer.
pub(super) fn over(at: f32, still: bool, t: &Theme, radius: f32) -> Option<AnyElement> {
    let bright = shine(at, still);
    if bright <= 0.0 {
        return None;
    }
    let accent = Hsla::from(t.selected_background);
    let edge = whole().rounded(px(radius)).border(px(1.5)).border_color(accent.opacity(if t.high_contrast { 1.0 } else { bright }));
    let colours: [Hsla; 4] = [accent, gpui::rgb(0xffc53d).into(), gpui::rgb(0x3ddc97).into(), gpui::rgb(0xff6b9d).into()];
    let sparks = (!still && !t.high_contrast).then(|| {
        let paint = move |bounds: Bounds<Pixels>, window: &mut Window| {
            let from = point(bounds.left() + px(FROM), bounds.bottom() - px(footer::HEIGHT / 2.0));
            for n in 0..SPARKS {
                let Some((x, y, side, seen)) = spark(n, at) else { continue };
                let place = Bounds::centered_at(point(from.x + px(x), from.y + px(y)), size(px(side), px(side)));
                window.paint_quad(fill(place, colours[n % colours.len()].opacity(seen)).corner_radii(px(side / 2.0)));
            }
        };
        canvas(|_, _, _| (), move |bounds, _, window, _| paint(bounds, window)).absolute().top_0().left_0().size_full()
    });
    Some(whole().child(edge).children(sparks).into_any_element())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_by_once_and_leaves_nothing() {
        let times = || (0..400).map(|k| k as f32 / 100.0);
        assert!(times().any(|at| shine(at, false) > 0.99) && times().any(|at| sweep(at).is_some()));
        for at in times().filter(|at| *at >= LASTS) {
            assert_eq!((shine(at, false), shine(at, true), sweep(at)), (0.0, 0.0, None), "{at}");
            assert!((0..SPARKS).all(|n| spark(n, at).is_none()), "{at}");
            assert!(!pace(at, false).is_zero(), "no picture after another once nothing moves");
        }
        assert!(pace(0.5, false).is_zero());
    }

    #[test]
    fn where_nothing_is_animated_nothing_moves() {
        assert!((0..24).all(|k| shine(k as f32 / 10.0, true) == 1.0));
        assert!(!pace(0.5, true).is_zero());
    }

    #[test]
    fn the_light_goes_all_the_way_over() {
        let way: Vec<f32> = (0..200).filter_map(|k| sweep(k as f32 / 100.0)).collect();
        assert!(way.is_sorted());
        assert!(way[0] < -0.1 && way[way.len() - 1] > 1.1, "from outside to outside: {way:?}");
    }

    #[test]
    fn the_sparks_go_up_first() {
        for n in 0..SPARKS {
            let first = (0..100).find_map(|k| spark(n, k as f32 / 50.0).filter(|s| s.1 < -1.0));
            assert!(first.is_some_and(|(_, _, side, seen)| (2.0..=5.5).contains(&side) && (0.0..=1.0).contains(&seen)), "{n}");
        }
    }
}
