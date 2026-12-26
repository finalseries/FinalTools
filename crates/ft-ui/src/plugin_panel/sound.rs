//! What a slider shows while what it is for can be heard ([`ft_plugin_core::ui::Kind::Slider`]'s `sounds`): waves around the part that is
//! filled, as high as it is loud.

use std::collections::{HashMap, HashSet};
use std::f32::consts::{PI, TAU};
use std::time::{Duration, Instant};

use gpui::{canvas, fill, point, prelude::*, px, size, Bounds, Hsla, IntoElement};

use super::{PROGRESS_HEIGHT, SLIDER_HEIGHT};

/// A wave's width, and from one to the next.
const WAVE: f32 = 2.0;
const STEP: f32 = 5.0;
/// The highest, over and under the track together.
const HIGHEST: f32 = SLIDER_HEIGHT - 4.0;
/// It rises to what is told this fast, and falls slower, in seconds.
const RISES: f32 = 0.06;
const FALLS: f32 = 0.22;
/// Under this nothing is left to see.
const GONE: f32 = 0.01;
/// They are drawn again this often.
const PACE: Duration = Duration::from_millis(16);
/// How loud it is drawn where nothing moves.
const STILL: f32 = 0.5;

/// How loud each slider's thing is drawn, on the way to what the plug-in told last.
#[derive(Default)]
pub(super) struct Sounds {
    began: Option<Instant>,
    levels: HashMap<String, (f32, Instant)>,
}

impl Sounds {
    pub(super) fn clear(&mut self) {
        *self = Sounds::default();
    }

    pub(super) fn keep(&mut self, there: &HashSet<&String>) {
        self.levels.retain(|id, _| there.contains(id));
    }

    /// How loud slider `id` is drawn at `now`, from 0 to 1.
    fn level(&mut self, id: &str, told: Option<u8>, now: Instant) -> f32 {
        // Silence is told as well, for as long as the plug-in likes: that costs nothing either.
        let told = told.filter(|v| *v > 0);
        let to = f32::from(told.unwrap_or(0).min(100)) / 100.0;
        if told.is_none() && !self.levels.contains_key(id) {
            return 0.0;
        }
        let (level, at) = self.levels.entry(id.to_string()).or_insert((0.0, now));
        let gone = now.saturating_duration_since(*at).as_secs_f32();
        *level = toward(*level, to, gone);
        *at = now;
        let level = *level;
        if told.is_none() && level < GONE {
            self.levels.remove(id);
        }
        level
    }

    /// When they are to be drawn again: `None` while nothing is heard any more.
    pub(super) fn pace(&self, still: bool) -> Option<Duration> {
        (!still && !self.levels.is_empty()).then_some(PACE)
    }

    /// The waves of slider `id`, over all of its box and under its track; `part` of that is filled.
    pub(super) fn waves(&mut self, id: &str, told: Option<u8>, part: f32, colour: Hsla, still: bool) -> Option<impl IntoElement> {
        let now = Instant::now();
        let began = *self.began.get_or_insert(now);
        let (level, seconds) = match still {
            true => (told.map_or(0.0, |_| STILL), 0.0),
            false => (self.level(id, told, now), now.saturating_duration_since(began).as_secs_f32() % 600.0),
        };
        if level < GONE {
            return None;
        }
        let all = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let wide = f32::from(bounds.size.width) * part;
                let n = (wide / STEP) as usize;
                let middle = f32::from(bounds.origin.y) + f32::from(bounds.size.height) / 2.0;
                for k in 0..n {
                    let high = height(k, n, level, seconds);
                    let at = point(bounds.origin.x + px(k as f32 * STEP + (STEP - WAVE) / 2.0), px(middle - high / 2.0));
                    window.paint_quad(fill(Bounds::new(at, size(px(WAVE), px(high))), colour).corner_radii(px(WAVE / 2.0)));
                }
            },
        );
        Some(all.absolute().top_0().left_0().size_full())
    }
}

/// From `level` toward `to` in so many seconds: the same however often it is asked in between.
fn toward(level: f32, to: f32, seconds: f32) -> f32 {
    let slow = if to > level { RISES } else { FALLS };
    to + (level - to) * (-seconds / slow).exp()
}

/// How high the `k`th of `n` waves is: each goes up and down in its own time, and they are lower toward both ends.
fn height(k: usize, n: usize, level: f32, seconds: f32) -> f32 {
    let k = k as f32;
    // Numbers that repeat late: no two beside each other move alike.
    let (fast, begins) = (0.9 + (k * 0.618).fract() * 1.3, (k * 0.381).fract() * TAU);
    let moves = 0.5 + 0.5 * (seconds * fast * TAU + begins).sin();
    let among = 0.72 + 0.28 * (seconds * 2.1 + k * 0.45).sin();
    let ends = ((k + 0.5) / n.max(1) as f32 * PI).sin().sqrt();
    PROGRESS_HEIGHT + (HIGHEST - PROGRESS_HEIGHT) * level * (0.25 + 0.75 * moves) * among * ends
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_rises_fast_falls_slower_and_is_forgotten_at_last() {
        let (mut s, began) = (Sounds::default(), Instant::now());
        let at = |ms| began + Duration::from_millis(ms);
        assert_eq!((s.level("a", None, began), s.pace(false)), (0.0, None), "what is not heard costs nothing");
        assert_eq!(s.level("a", Some(80), began), 0.0);
        assert!(s.pace(false).is_some() && s.pace(true).is_none());
        let up = s.level("a", Some(80), at(100));
        assert!(up > 0.6 && up < 0.8, "{up}");
        let down = s.level("a", None, at(200));
        assert!(down > 0.3 && down < up, "{down}");
        assert!(s.level("a", Some(0), at(3_000)) < GONE);
        assert_eq!(s.pace(false), None);
        assert_eq!((s.level("a", Some(0), at(3_100)), s.pace(false)), (0.0, None), "silence that is told");
    }

    #[test]
    fn how_often_it_is_drawn_changes_nothing() {
        let once = toward(0.0, 1.0, 0.1);
        let many = (0..10).fold(0.0, |level, _| toward(level, 1.0, 0.01));
        assert!((once - many).abs() < 1e-4);
    }

    #[test]
    fn waves_stay_in_the_slider() {
        for k in 0..60 {
            for ms in [0, 130, 700, 5_000] {
                let loud = height(k, 60, 1.0, ms as f32 / 1000.0);
                assert!((PROGRESS_HEIGHT..=HIGHEST).contains(&loud), "{loud}");
                assert!(height(k, 60, 0.2, ms as f32 / 1000.0) <= loud);
            }
        }
    }
}
