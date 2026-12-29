//! What the input window does once an update the person asked for is in, so that it is seen at a glance: a light runs along
//! the edge of the bar, from the words for it ([`crate::footer::Renewal::Done`]) to the other end, and the window's own edge
//! shines in the accent and fades. It goes by once and lies over no text. Where the system animates nothing the edge alone
//! shines, for as long.

use std::time::Duration;

use gpui::{canvas, div, fill, linear_color_stop, linear_gradient, point, prelude::*, px, size, AnyElement, Bounds, BoxShadow, Div, Hsla};

use crate::footer;
use crate::theme::Theme;

/// How long all of it takes, in seconds since the window showed it first.
const LASTS: f32 = 1.5;
/// When the edge is at its brightest, how bright that is, and how bright it is where nothing moves.
const PEAK: f32 = 0.24;
const BRIGHT: f32 = 0.85;
const STILL: f32 = 0.65;
/// How far in it shines, and how much, on a light window and on a dark one.
const DEEP: f32 = 8.0;
const INSIDE: (f32, f32) = (0.18, 0.26);
/// When the light runs, how long and how high it is.
const RUNS: (f32, f32) = (0.12, 0.95);
const LONG: f32 = 120.0;
const HIGH: f32 = 1.5;
const LOOK_AGAIN: Duration = Duration::from_millis(400);

/// Until the next picture: at once while something moves, else now and then. Without the window's `effect` only the sign beside
/// the words does.
pub(super) fn pace(at: f32, still: bool, effect: bool) -> Duration {
    let moves = if effect { LASTS } else { footer::GOES_OUT };
    let goes = if still { footer::TELLS } else { footer::TELLS - footer::FADES };
    if (at < moves && !still) || at >= goes {
        return Duration::ZERO;
    }
    // In time for the words to go.
    Duration::from_secs_f32(goes - at).min(LOOK_AGAIN).max(Duration::from_millis(1))
}

/// How bright the edge is.
fn shine(at: f32, still: bool) -> f32 {
    match at {
        _ if !(0.0..LASTS).contains(&at) => 0.0,
        _ if still => STILL,
        _ if at < PEAK => BRIGHT * at / PEAK,
        _ => BRIGHT * (1.0 - (at - PEAK) / (LASTS - PEAK)).powi(2),
    }
}

/// Where the middle of the light is, from 0 at the left end of its way to 1 at the right one, while it runs.
fn runs(at: f32) -> Option<f32> {
    let k = (at - RUNS.0) / (RUNS.1 - RUNS.0);
    (0.0..1.0).contains(&k).then_some(1.0 - (1.0 - k) * (1.0 - k))
}

fn whole() -> Div {
    div().absolute().top_0().left_0().size_full()
}

/// What the edge throws on the window's ground, under everything that is read.
pub(super) fn under(at: f32, still: bool, t: &Theme, radius: f32) -> Option<AnyElement> {
    let bright = shine(at, still);
    if t.high_contrast || bright <= 0.0 {
        return None;
    }
    let much = if t.dark { INSIDE.1 } else { INSIDE.0 };
    let glow = BoxShadow::new(px(0.0), px(0.0), Hsla::from(t.selected_background).opacity(much * bright / BRIGHT)).blur_radius(px(DEEP)).inset();
    Some(whole().rounded(px(radius)).shadow(vec![glow]).into_any_element())
}

/// The window's edge and the light, over everything else. Nothing in it takes the pointer.
pub(super) fn over(at: f32, still: bool, t: &Theme, radius: f32) -> Option<AnyElement> {
    let still = still || t.high_contrast;
    let bright = shine(at, still);
    if bright <= 0.0 {
        return None;
    }
    let accent = Hsla::from(t.selected_background);
    let edge = whole().rounded(px(radius)).border(px(HIGH)).border_color(accent.opacity(if t.high_contrast { 1.0 } else { bright }));
    let light = runs(at).filter(|_| !still).map(|along| {
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let half = px(LONG / 2.0);
                let middle = bounds.left() + half + (bounds.size.width - half * 2.0) * along;
                let top = bounds.bottom() - px(footer::HEIGHT);
                for (left, from, to) in [(middle - half, 0.0, 1.0), (middle, 1.0, 0.0)] {
                    let piece = Bounds::new(point(left, top), size(half, px(HIGH)));
                    window.paint_quad(fill(piece, linear_gradient(90.0, linear_color_stop(accent.opacity(from), 0.0), linear_color_stop(accent.opacity(to), 1.0))));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_by_once_and_then_the_words_are_looked_after() {
        assert_eq!((pace(0.0, false, true), pace(0.0, false, false)), (Duration::ZERO, Duration::ZERO));
        assert_eq!(pace(LASTS, false, true), LOOK_AGAIN);
        assert_eq!((pace(footer::GOES_OUT, false, true), pace(footer::GOES_OUT, false, false)), (Duration::ZERO, LOOK_AGAIN), "the words alone are still sooner");
        assert_eq!(pace(0.0, true, true), LOOK_AGAIN, "nothing moves");
        let goes = footer::TELLS - footer::FADES;
        assert!(pace(goes - 0.1, false, false) <= Duration::from_millis(101), "in time for the words to go");
        assert_eq!(pace(goes, false, false), Duration::ZERO);
        assert!(pace(goes, true, true) > Duration::from_millis(200), "they go at once where nothing moves");
        assert_eq!((shine(LASTS, false), shine(LASTS, true), shine(-1.0, false)), (0.0, 0.0, 0.0));
    }

    #[test]
    fn the_edge_comes_fast_and_goes_slowly() {
        assert_eq!(shine(PEAK, false), BRIGHT);
        assert!(shine(PEAK / 2.0, false) < BRIGHT);
        let after: Vec<f32> = (0..10).map(|k| shine(PEAK + k as f32 * 0.12, false)).collect();
        assert!(after.windows(2).all(|w| w[1] < w[0]), "{after:?}");
        assert_eq!(shine(1.0, true), STILL);
    }

    #[test]
    fn the_light_runs_one_way_and_within_the_time() {
        let way: Vec<f32> = (0..=100).filter_map(|k| runs(k as f32 * 0.01)).collect();
        assert!(way.len() > 70 && way.windows(2).all(|w| w[1] > w[0]));
        assert!(way.iter().all(|k| (0.0..=1.0).contains(k)));
        assert_eq!((runs(0.0), runs(LASTS)), (None, None));
    }
}
