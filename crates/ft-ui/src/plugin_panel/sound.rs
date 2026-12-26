//! What the slider of a volume shows ([`ft_plugin_core::ui::Kind::Slider`]'s `sounds` and `muted`): its filled part is pale, and in it
//! a light from the left goes as far as it is loud, so never past the thumb.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use gpui::{black, canvas, fill, linear_color_stop, linear_gradient, point, prelude::*, px, size, white, Background, Bounds, Hsla, IntoElement, Window};

use super::{PROGRESS_HEIGHT, THUMB};
use crate::theme::Theme;

/// It rises to what is told this fast, and falls slower, in seconds.
const RISES: f32 = 0.06;
const FALLS: f32 = 0.26;
/// Under this nothing is left to see, and from here on up it is as bright as it gets.
const GONE: f32 = 0.01;
const BRIGHT: f32 = 0.08;
/// Its end is soft: it says how loud something is, and is not to be taken for a second value.
const SOFT: f32 = 18.0;
const SOFT_PART: f32 = 0.4;
/// It is drawn again this often.
const PACE: Duration = Duration::from_millis(16);
/// Where nothing moves, what was heard so long ago still counts: a pause between two words is not a change.
const HOLD: Duration = Duration::from_millis(600);

/// How a volume's track is drawn.
pub(super) struct Track {
    /// The part up to the thumb.
    pub filled: Hsla,
    /// It is only a line around that part.
    pub outlined: bool,
    light: Hsla,
}

impl Track {
    /// `None` for a slider that is no volume of something, or whose is not known: it is drawn as any other.
    pub(super) fn of(sounds: Option<u8>, muted: bool, accent: Hsla, t: &Theme) -> Option<Track> {
        let light = match t.dark && !t.high_contrast {
            true => accent.blend(white().opacity(0.22)),
            false => accent,
        };
        let (filled, outlined) = match (muted, t.high_contrast) {
            (true, true) => (t.disabled.into(), false),
            (true, false) => (if t.dark { white().opacity(0.30) } else { black().opacity(0.28) }, false),
            (false, _) if sounds.is_none() => return None,
            // The system's colours are few and have no pale ones.
            (false, true) => (accent, true),
            (false, false) => (accent.opacity(if t.dark { 0.50 } else { 0.46 }), false),
        };
        Some(Track { filled, outlined, light })
    }

    /// The light's colour for something so loud, and how long its end is. Under high contrast it is the system's colour to its end
    /// however faint the sound: there is nothing between two of those.
    fn shine(&self, level: f32) -> (Hsla, f32) {
        match self.outlined {
            true => (self.light, 0.0),
            false => (self.light.opacity((level / BRIGHT).min(1.0)), SOFT),
        }
    }
}

/// How loud a slider's thing is drawn, when that was, and when it was last heard.
struct Heard {
    level: f32,
    at: Instant,
    last: Option<Instant>,
}

/// How loud each slider's thing is drawn, on the way to what the plug-in told last.
#[derive(Default)]
pub(super) struct Sounds(HashMap<String, Heard>);

impl Sounds {
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    pub(super) fn keep(&mut self, there: &HashSet<&String>) {
        self.0.retain(|id, _| there.contains(id));
    }

    /// Slider `id` is muted, off or no volume any more: its light is gone at once and does not fall.
    pub(super) fn forget(&mut self, id: &str) {
        self.0.remove(id);
    }

    /// How loud slider `id` is drawn at `now`, from 0 to 1. `still`: it is there or not, and nothing between.
    fn level(&mut self, id: &str, told: u8, now: Instant, still: bool) -> f32 {
        // Silence is told as well, for as long as the plug-in likes: that costs nothing.
        if told == 0 && !self.0.contains_key(id) {
            return 0.0;
        }
        let to = f32::from(told.min(100)) / 100.0;
        let heard = self.0.entry(id.to_string()).or_insert(Heard { level: 0.0, at: now, last: None });
        if told > 0 {
            heard.last = Some(now);
        }
        let gone = now.saturating_duration_since(heard.at).as_secs_f32();
        let held = heard.last.is_some_and(|last| now.saturating_duration_since(last) < HOLD);
        heard.level = match (still, held) {
            (true, held) => f32::from(u8::from(held)),
            (false, _) => toward(heard.level, to, gone),
        };
        heard.at = now;
        let level = heard.level;
        if told == 0 && level < GONE {
            self.0.remove(id);
        }
        level
    }

    /// When they are to be drawn again: `None` while nothing is heard any more.
    pub(super) fn pace(&self, still: bool) -> Option<Duration> {
        (!self.0.is_empty()).then_some(if still { HOLD } else { PACE })
    }

    /// The light in slider `id`'s track, over all of that; `part` of it is filled.
    pub(super) fn light(&mut self, id: &str, told: u8, part: f32, track: &Track, still: bool) -> Option<impl IntoElement> {
        let level = self.level(id, told, Instant::now(), still);
        if level < GONE {
            return None;
        }
        let (colour, soft) = track.shine(level);
        let paint = move |bounds: Bounds<gpui::Pixels>, _: (), window: &mut Window, _: &mut gpui::App| {
            let long = reach(f32::from(bounds.size.width), part, level);
            let ground: Background = match soft.min(long * SOFT_PART) {
                soft if soft > 0.0 => linear_gradient(90.0, linear_color_stop(colour, 1.0 - soft / long), linear_color_stop(colour.opacity(0.0), 1.0)),
                _ => colour.into(),
            };
            let lit = Bounds::new(point(bounds.origin.x, bounds.origin.y), size(px(long), bounds.size.height));
            window.paint_quad(fill(lit, ground).corner_radii(px((PROGRESS_HEIGHT / 2.0).min(long / 2.0))));
        };
        Some(canvas(|_, _, _| (), paint).absolute().top_0().left_0().size_full())
    }
}

/// How far the light goes on a track so `wide`: to the middle of the thumb when it is as loud as can be.
fn reach(wide: f32, part: f32, level: f32) -> f32 {
    (THUMB / 2.0 + (wide - THUMB).max(0.0) * part) * level
}

/// From `level` toward `to` in so many seconds: the same however often it is asked in between.
fn toward(level: f32, to: f32, seconds: f32) -> f32 {
    let slow = if to > level { RISES } else { FALLS };
    to + (level - to) * (-seconds / slow).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_rises_fast_falls_slower_and_is_forgotten_at_last() {
        let (mut s, began) = (Sounds::default(), Instant::now());
        let at = |ms| began + Duration::from_millis(ms);
        assert_eq!((s.level("a", 0, began, false), s.pace(false)), (0.0, None), "silence costs nothing");
        assert_eq!(s.level("a", 80, began, false), 0.0);
        assert_eq!(s.pace(false), Some(PACE));
        let up = s.level("a", 80, at(100), false);
        assert!(up > 0.6 && up < 0.8, "{up}");
        let down = s.level("a", 0, at(200), false);
        assert!(down > 0.3 && down < up, "{down}");
        assert!(s.level("a", 0, at(3_000), false) < GONE);
        assert_eq!(s.pace(false), None);
    }

    #[test]
    fn how_often_it_is_drawn_changes_nothing() {
        let once = toward(0.0, 1.0, 0.1);
        let many = (0..10).fold(0.0, |level, _| toward(level, 1.0, 0.01));
        assert!((once - many).abs() < 1e-4);
    }

    #[test]
    fn where_nothing_moves_a_short_pause_changes_nothing() {
        let (mut s, began) = (Sounds::default(), Instant::now());
        let mut level = |told, ms| (s.level("a", told, began + Duration::from_millis(ms), true), s.pace(true));
        assert_eq!(level(20, 0), (1.0, Some(HOLD)), "however loud");
        assert_eq!(level(0, 300), (1.0, Some(HOLD)), "and it is looked at again when the pause is over");
        assert_eq!(level(90, 500).0, 1.0);
        assert_eq!(level(0, 1_099).0, 1.0);
        assert_eq!(level(0, 1_100), (0.0, None));
    }

    #[test]
    fn what_is_forgotten_is_dark_at_once_and_drawn_no_more() {
        let (mut s, began) = (Sounds::default(), Instant::now());
        for still in [false, true] {
            s.level("a", 80, began, still);
            assert!(s.level("a", 80, began + Duration::from_millis(100), still) > 0.6);
            s.forget("a");
            assert_eq!(s.pace(still), None);
            assert_eq!(s.level("a", 0, began + Duration::from_millis(110), still), 0.0);
        }
    }

    #[test]
    fn the_light_never_goes_past_the_thumb() {
        for part in [0.0, 0.02, 0.5, 1.0] {
            let thumb = part * (196.0 - THUMB);
            assert_eq!(reach(196.0, part, 1.0), thumb + THUMB / 2.0);
            assert!(reach(196.0, part, 0.5) < reach(196.0, part, 0.9));
        }
        assert!(reach(4.0, 1.0, 1.0) >= 0.0, "a track with no room");
    }

    #[test]
    fn a_volume_is_pale_a_muted_one_grey_and_any_other_slider_as_it_was() {
        use ft_prefs_core::palette::{Palette, System, SystemColours};
        use ft_prefs_core::prefs::{Accent, Preset, ThemeMode};
        use ft_actions_core::tools::Rgb;
        let theme = |mode, high_contrast| Theme::from(Palette::resolve(mode, Accent::Preset(Preset::Blue), System { dark: false, high_contrast, transparency: true }));
        for t in [theme(ThemeMode::Light, None), theme(ThemeMode::Dark, None)] {
            let accent = Hsla::from(t.selected_background);
            assert!(Track::of(None, false, accent, &t).is_none());
            let heard = Track::of(Some(0), false, accent, &t).unwrap();
            assert!(!heard.outlined && heard.filled.a < 0.6 && heard.light.a == 1.0 && heard.filled.h == accent.h);
            assert!(heard.shine(0.04).0.a < 1.0 && heard.shine(0.5) == (heard.light, SOFT));
            let muted = Track::of(None, true, accent, &t).unwrap();
            assert!(!muted.outlined && muted.filled.s == 0.0);
        }
        let colours = SystemColours { window: Rgb(0, 0, 0), window_text: Rgb(255, 255, 255), gray_text: Rgb(0x3F, 0xF2, 0x3F), highlight: Rgb(0x1A, 0xEB, 0xFF), highlight_text: Rgb(0, 0, 0) };
        let t = theme(ThemeMode::Light, Some(colours));
        let accent = Hsla::from(t.selected_background);
        let heard = Track::of(Some(50), false, accent, &t).unwrap();
        assert!(heard.outlined && heard.light == accent, "the system's own colours alone");
        assert_eq!(heard.shine(0.04), (accent, 0.0), "and whole, however faint the sound");
        assert_eq!(Track::of(None, true, accent, &t).unwrap().filled, t.disabled.into());
    }
}
