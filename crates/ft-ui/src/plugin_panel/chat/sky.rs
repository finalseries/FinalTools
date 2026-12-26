//! The ground of a talk: the colours of the one that is asked, over the whole window, with lights that drift in it. When
//! another is asked its colours come over the window, from left to right for one farther right and the other way for one farther
//! left, with a bright edge before them, sparks along the way, and a push to the lights. A question that is sent opens a ring of light from the middle, and while the answer comes
//! light runs around the window's edge. All of it is flat shapes, gradients of two colours and soft discs, under the texts.
//!
//! Where the system does not animate, the colours only change.

use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use ft_plugin_core::ui::ChatColours;
use gpui::{linear_color_stop, linear_gradient, point, px, quad, size, transparent_black, white, Background, BorderStyle, Bounds, BoxShadow, Corners, Hsla, Pixels, Rgba, Window};

type Rgb = [f32; 3];

/// How light a colour under a text is at least, as its channels are written and weighted as in luminance. What any of such
/// colours make together is as light, being between them; and its luminance is at least 0.42, for a channel's light grows
/// ever faster than its number: [`crate::theme::Theme::talk`]'s texts are read on that.
const LEAST: f32 = 0.681;
/// How long new colours take to come over the window, and to come up where they are not from a side.
const WASH: f32 = 0.76;
const FADE: f32 = 0.3;
/// How soft the edge of what comes is.
const EDGE: f32 = 240.0;
/// How long a ring of light goes, and how far after it the second is.
const RING: f32 = 1.1;
const SECOND: f32 = 0.13;
/// More than this many changes on their way at once and the oldest is done.
const FRONTS: usize = 4;
/// The lights: where in the window, and how far they reach.
const HOME: [(f32, f32, f32); 4] = [(0.22, 0.12, 470.0), (0.84, 0.2, 430.0), (0.68, 0.92, 500.0), (0.3, 0.86, 400.0)];
/// How much of a light's colour is there in its middle.
const STRONG: f32 = 0.78;
/// Between two pictures: while only the lights drift, and while the light runs.
const DRIFTS: Duration = Duration::from_millis(66);
const RUNS: Duration = Duration::from_millis(33);
/// The lights come to rest when nobody has done anything for so long, and take this long for it.
const RESTS: f32 = 45.0;
const SETTLES: f32 = 4.0;

/// The colours as they are drawn: those that a text lies on are light enough for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Mood {
    pub ground: Rgb,
    pub lights: [Rgb; 4],
    pub edge: [Rgb; 4],
}

fn lightness(c: Rgb) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

impl Mood {
    pub(super) fn of(c: &ChatColours) -> Mood {
        let raw = |c: [u8; 3]| c.map(|v| f32::from(v) / 255.0);
        let light = |c: [u8; 3]| {
            let c = raw(c);
            let is = lightness(c);
            if is >= LEAST { c } else { mix(c, [1.0; 3], (LEAST - is) / (1.0 - is)) }
        };
        Mood { ground: light(c.ground), lights: c.lights.map(light), edge: c.edge.map(raw) }
    }
}

fn hsla(c: Rgb, alpha: f32) -> Hsla {
    Rgba { r: c[0], g: c[1], b: c[2], a: alpha.clamp(0.0, 1.0) }.into()
}

/// Something to paint, in units from the window's corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Shape {
    Fill { x: f32, y: f32, wide: f32, high: f32, colour: Background },
    /// A disc of light that has no edge, reaching this far.
    Soft { x: f32, y: f32, reach: f32, colour: Hsla },
    Dot { x: f32, y: f32, radius: f32, colour: Hsla },
    Ring { x: f32, y: f32, radius: f32, thick: f32, colour: Hsla },
}

impl Shape {
    pub(super) fn paint(self, from: gpui::Point<Pixels>, window: &mut Window) {
        let round = |x: f32, y: f32, r: f32| Bounds::new(from + point(px(x - r), px(y - r)), size(px(2.0 * r), px(2.0 * r)));
        match self {
            Shape::Fill { x, y, wide, high, colour } => window.paint_quad(gpui::fill(Bounds::new(from + point(px(x), px(y)), size(px(wide), px(high))), colour)),
            Shape::Soft { x, y, reach, colour } => {
                let r = reach * 0.4;
                window.paint_drop_shadows(round(x, y, r), Corners::all(px(r)), &[BoxShadow::new(px(0.0), px(0.0), colour).blur_radius(px(reach * 0.26))]);
            }
            Shape::Dot { x, y, radius, colour } => window.paint_quad(gpui::fill(round(x, y, radius), colour).corner_radii(px(radius))),
            Shape::Ring { x, y, radius, thick, colour } => window.paint_quad(quad(round(x, y, radius), px(radius), transparent_black(), px(thick), colour, BorderStyle::Solid)),
        }
    }
}

/// New colours on their way over the window.
struct Front {
    to: Mood,
    /// Which change it is, counted.
    turn: u32,
    /// 1 from the left, -1 from the right, 0 where they come up all over.
    way: f32,
    began: Instant,
    /// The lights that it has reached.
    reached: [bool; 4],
}

/// A light: how far it was pushed from its place and how fast it goes, and its colour, on its way to another.
#[derive(Clone, Copy)]
struct Light {
    off: f32,
    speed: f32,
    is: Rgb,
    to: Rgb,
    /// The change `to` is of: an older one does not take it back.
    turn: u32,
}

impl Light {
    fn at_home(c: Rgb) -> Light {
        Light { off: 0.0, speed: 0.0, is: c, to: c, turn: 0 }
    }

    fn becomes(&mut self, to: Rgb, turn: u32) {
        if turn >= self.turn {
            (self.to, self.turn) = (to, turn);
        }
    }
}

struct Spark {
    at: (f32, f32),
    speed: (f32, f32),
    began: Instant,
    lasts: f32,
    radius: f32,
}

/// Where in the window things are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    pub wide: f32,
    pub high: f32,
    /// Where a ring of light opens.
    pub middle: (f32, f32),
}

pub(super) struct Sky {
    base: Mood,
    /// What it is or is becoming.
    mood: Mood,
    fronts: Vec<Front>,
    turns: u32,
    lights: [Light; 4],
    rings: Vec<Instant>,
    sparks: Vec<Spark>,
    /// How much of the light around the edge is there.
    running: f32,
    busy: bool,
    last: Option<Instant>,
    /// Time as the lights drift: it goes slower as they come to rest.
    drifted: f32,
    ran: f32,
    /// Somebody did something then.
    touched: Instant,
    seed: u32,
}

/// How far something is that began then, from 0 to 1.
fn part(now: Instant, began: Instant, lasts: f32) -> f32 {
    (now.saturating_duration_since(began).as_secs_f32() / lasts).min(1.0)
}

/// Fast at first, slow at the end.
pub(super) fn eased(t: f32) -> f32 {
    1.0 - (1.0 - t).powf(2.6)
}

impl Sky {
    pub(super) fn new(mood: Mood, now: Instant) -> Sky {
        Sky { base: mood, mood, fronts: Vec::new(), turns: 0, lights: mood.lights.map(Light::at_home), rings: Vec::new(), sparks: Vec::new(), running: 0.0, busy: false, last: None, drifted: 0.0, ran: 0.0, touched: now, seed: 1 }
    }

    fn chance(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.seed >> 8) as f32 / (1 << 24) as f32
    }

    /// The person did something.
    pub(super) fn touch(&mut self, now: Instant) {
        self.touched = now;
    }

    /// Another's colours: from the left, from the right, or up from nowhere.
    pub(super) fn turn(&mut self, to: Mood, way: f32, now: Instant, still: bool) {
        if to == self.mood {
            return;
        }
        self.mood = to;
        self.touch(now);
        if still {
            return self.settle();
        }
        if self.fronts.len() == FRONTS {
            self.base = self.fronts.remove(0).to;
        }
        self.turns += 1;
        let turn = self.turns;
        if way == 0.0 {
            self.lights.iter_mut().zip(to.lights).for_each(|(light, to)| light.becomes(to, turn));
        }
        self.fronts.push(Front { to, turn, way, began: now, reached: [false; 4] });
    }

    fn settle(&mut self) {
        self.base = self.mood;
        self.fronts.clear();
        self.rings.clear();
        self.sparks.clear();
        self.turns = 0;
        self.lights = self.mood.lights.map(Light::at_home);
    }

    /// Nothing moves, and nothing that would is left.
    pub(super) fn rest(&mut self) {
        self.settle();
        self.running = 0.0;
    }

    /// A question went out.
    pub(super) fn open(&mut self, place: Place, now: Instant, still: bool) {
        self.touch(now);
        if still {
            return;
        }
        self.rings.extend([now, now + Duration::from_secs_f32(SECOND)]);
        for _ in 0..46 {
            let (turn, fast) = (self.chance() * TAU, 120.0 + self.chance() * 420.0);
            let (lasts, radius) = (0.7 + self.chance() * 0.7, 1.0 + self.chance() * 2.4);
            self.sparks.push(Spark { at: place.middle, speed: (turn.cos() * fast, turn.sin() * fast), began: now, lasts, radius });
        }
    }

    pub(super) fn set_busy(&mut self, busy: bool, now: Instant) {
        if busy != self.busy {
            self.touch(now);
        }
        self.busy = busy;
    }

    fn lively(&self) -> bool {
        !self.fronts.is_empty() || !self.rings.is_empty() || !self.sparks.is_empty() || self.lights.iter().any(|l| l.off.abs() > 1.0 || l.speed.abs() > 4.0)
    }

    /// How much the lights drift: all, or less while they come to rest.
    fn drift(&self, now: Instant) -> f32 {
        let idle = now.saturating_duration_since(self.touched).as_secs_f32();
        if self.busy { 1.0 } else { 1.0 - ((idle - RESTS) / SETTLES).clamp(0.0, 1.0) }
    }

    /// When the next picture is due: at once is nothing at all. None once all is at rest.
    pub(super) fn pace(&self, now: Instant, still: bool) -> Option<Duration> {
        if still {
            None
        } else if self.lively() {
            Some(Duration::ZERO)
        } else if self.busy || self.running > 0.0 {
            Some(RUNS)
        } else {
            (self.drift(now) > 0.0).then_some(DRIFTS)
        }
    }

    /// The picture for now, from the ground up. `glow`: a light stands behind the sign in the middle there.
    pub(super) fn picture(&mut self, place: Place, glow: Option<(f32, f32)>, now: Instant, still: bool) -> Vec<Shape> {
        let dt = self.last.map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f32()).min(0.1);
        self.last = Some(now);
        if still {
            self.rest();
        }
        let (wide, high) = (place.wide, place.high);
        let whole = |colour: Background| Shape::Fill { x: 0.0, y: 0.0, wide, high, colour };
        let mut out = vec![whole(hsla(self.base.ground, 1.0).into())];
        let mut edges = Vec::new();
        let mut done = 0;
        let mut flying = Vec::new();
        for (n, front) in self.fronts.iter_mut().enumerate() {
            let to = front.to.ground;
            let t = part(now, front.began, if front.way == 0.0 { FADE } else { WASH });
            if front.way == 0.0 {
                out.push(whole(hsla(to, t).into()));
            } else {
                // Where the first of it is, from the side it comes from, and as a place in the window.
                let on = -EDGE + eased(t) * (wide + 2.0 * EDGE);
                let at = |on: f32| if front.way > 0.0 { on } else { wide - on };
                let back = on - EDGE;
                let (full, none) = (hsla(to, 1.0), hsla(to, 0.0));
                if back > 0.0 {
                    out.push(Shape::Fill { x: at(back).min(at(0.0)), y: 0.0, wide: back, high, colour: full.into() });
                }
                let (left, right) = if front.way > 0.0 { (full, none) } else { (none, full) };
                let colour = linear_gradient(90.0, linear_color_stop(left, 0.0), linear_color_stop(right, 1.0));
                out.push(Shape::Fill { x: at(back).min(at(on)), y: 0.0, wide: EDGE, high, colour });
                for (k, reached) in front.reached.iter_mut().enumerate() {
                    let home = if front.way > 0.0 { HOME[k].0 * wide } else { wide - HOME[k].0 * wide };
                    if !*reached && on - EDGE * 0.6 > home - 150.0 {
                        *reached = true;
                        self.lights[k].becomes(front.to.lights[k], front.turn);
                        self.lights[k].speed += front.way * (900.0 + 260.0 * k as f32);
                    }
                }
                edges.push((at(on - EDGE * 0.55), ((1.0 - t) * 1.5).min(1.0)));
                if t < 0.8 {
                    flying.push((at(on - EDGE * 0.5), front.way));
                }
            }
            if t >= 1.0 {
                done = n + 1;
            }
        }
        if let Some(last) = self.fronts.drain(..done).next_back() {
            self.base = last.to;
        }
        if self.fronts.is_empty() {
            // One that was passed over never got to them.
            self.lights.iter_mut().zip(self.mood.lights).for_each(|(light, to)| light.to = to);
        }
        for (x, way) in flying {
            // As many whatever the pace is.
            let count = (dt * 180.0 + self.chance()) as usize;
            for _ in 0..count.min(12) {
                let at = (x + self.chance() * 30.0, self.chance() * high);
                let speed = (way * (60.0 + self.chance() * 340.0), (self.chance() - 0.5) * 70.0);
                let (lasts, radius) = (0.5 + self.chance() * 0.9, 0.8 + self.chance() * 2.4);
                self.sparks.push(Spark { at, speed, began: now, lasts, radius });
            }
        }
        self.drifted += dt * self.drift(now);
        self.ran += dt;
        let time = self.drifted;
        for (k, light) in self.lights.iter_mut().enumerate() {
            // In small steps, for a spring this strong runs away in large ones.
            for _ in 0..4 {
                let step = dt / 4.0;
                light.speed += (-9.0 * light.off - 3.6 * light.speed) * step;
                light.off += light.speed * step;
            }
            light.is = mix(light.is, light.to, 1.0 - (-dt * 7.0).exp());
            let n = k as f32;
            let (x, y, reach) = HOME[k];
            let x = x * wide + light.off + (time * (0.21 + n * 0.05) + n * 2.0).sin() * 70.0;
            let y = y * high + (time * (0.17 + n * 0.06) + n).cos() * 46.0;
            let breath = 0.06 * (time * 0.5 + n).sin() + self.running * 0.05 * (self.ran * 2.2 + n * 1.7).sin();
            out.push(Shape::Soft { x, y, reach: reach * (1.0 + breath), colour: hsla(light.is, STRONG) });
        }
        for (x, strong) in edges {
            for (reach, light) in [(150.0, 0.5), (26.0, 0.75)] {
                let (is, none) = (white().opacity(light * strong), white().opacity(0.0));
                out.push(Shape::Fill { x: x - reach, y: 0.0, wide: reach, high, colour: linear_gradient(90.0, linear_color_stop(none, 0.0), linear_color_stop(is, 1.0)) });
                out.push(Shape::Fill { x, y: 0.0, wide: reach, high, colour: linear_gradient(90.0, linear_color_stop(is, 0.0), linear_color_stop(none, 1.0)) });
            }
        }
        if let Some((x, y)) = glow {
            out.push(Shape::Soft { x, y, reach: 130.0 + 10.0 * (time * 1.6).sin(), colour: white().opacity(0.8) });
        }
        self.rings.retain(|began| part(now, *began, RING) < 1.0);
        for began in self.rings.iter().filter(|b| **b <= now) {
            let t = part(now, *began, RING);
            let radius = 40.0 + eased(t) * 860.0;
            for (thick, light) in [(90.0, 0.1), (64.0, 0.12), (40.0, 0.16), (20.0, 0.22), (5.0, 0.5)] {
                let thick = thick * (1.1 - t * 0.5);
                out.push(Shape::Ring { x: place.middle.0, y: place.middle.1, radius: radius + thick / 2.0, thick, colour: white().opacity(light * (1.0 - t)) });
            }
        }
        self.sparks.retain(|s| part(now, s.began, s.lasts) < 1.0);
        for s in &mut self.sparks {
            let t = part(now, s.began, s.lasts);
            s.at = (s.at.0 + s.speed.0 * dt, s.at.1 + s.speed.1 * dt);
            let slows = (1.0 - 1.6 * dt).max(0.0);
            s.speed = (s.speed.0 * slows, s.speed.1 * slows);
            let light = (TAU / 2.0 * (t * 1.1 + 0.08).min(1.0)).sin().max(0.0);
            let (x, y) = s.at;
            out.push(Shape::Soft { x, y, reach: s.radius * 5.0, colour: white().opacity(0.55 * light) });
            out.push(Shape::Dot { x, y, radius: s.radius * (1.0 - t * 0.5), colour: white().opacity(light) });
        }
        let runs = if self.busy && !still { 1.0 } else { 0.0 };
        self.running += (runs - self.running) * (1.0 - (-dt * if self.busy { 5.0 } else { 2.5 }).exp());
        if self.running < 0.01 && !self.busy {
            self.running = 0.0;
        }
        out
    }

    /// The light around the window's edge, over what lies on the ground.
    pub(super) fn around(&self, place: Place) -> Vec<Shape> {
        const BIT: f32 = 24.0;
        if self.running <= 0.0 {
            return Vec::new();
        }
        let (wide, high, time) = (place.wide, place.high, self.ran);
        let long = 2.0 * (wide + high);
        // The colour at this part of the way round, and how much of it.
        let at = |way: f32| {
            let turn = (way / long * 4.0 - time * 0.42).rem_euclid(4.0);
            let k = (turn as usize).min(3);
            let strong = 0.35 + 0.65 * (0.5 + 0.5 * (way / long * 2.0 * TAU - time * 2.6).sin()).powi(2);
            (mix(self.mood.edge[k], self.mood.edge[(k + 1) % 4], turn - k as f32), strong * self.running)
        };
        let mut out = Vec::new();
        // Top, right, bottom, left: how long, and the angle at which a gradient goes inwards.
        let mut before = 0.0;
        for (side, along, angle) in [(0, wide, 180.0), (1, high, 270.0), (2, wide, 0.0), (3, high, 90.0)] {
            let bits = (along / BIT).ceil() as usize;
            let bit = along / bits as f32;
            for k in 0..bits {
                let from = k as f32 * bit;
                let (colour, strong) = at(before + from + bit / 2.0);
                for (deep, much) in [(14.0, 0.5), (46.0, 0.3)] {
                    let (x, y, wide, high) = match side {
                        0 => (from, 0.0, bit, deep),
                        1 => (wide - deep, from, deep, bit),
                        2 => (wide - from - bit, high - deep, bit, deep),
                        _ => (0.0, high - from - bit, deep, bit),
                    };
                    let colour = linear_gradient(angle, linear_color_stop(hsla(colour, much * strong), 0.0), linear_color_stop(hsla(colour, 0.0), 1.0));
                    out.push(Shape::Fill { x, y, wide, high, colour });
                }
            }
            before += along;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLACE: Place = Place { wide: 980.0, high: 640.0, middle: (610.0, 220.0) };

    fn mood(c: [u8; 3]) -> Mood {
        Mood::of(&ChatColours { ground: c, lights: [c; 4], edge: [c; 4] })
    }

    fn luminance(c: Rgb) -> f32 {
        let f = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])
    }

    fn after(from: Instant, ms: u64) -> Instant {
        from + Duration::from_millis(ms)
    }

    /// The ground's colour at this height of the window, where only fills lie, left to right.
    fn covers(shapes: &[Shape], x: f32) -> bool {
        shapes.iter().skip(1).any(|s| matches!(s, Shape::Fill { x: from, wide, .. } if (*from..*from + *wide).contains(&x)))
    }

    #[test]
    fn a_colour_too_dark_for_text_is_made_lighter() {
        let dark = Mood::of(&ChatColours { ground: [0, 0, 0], lights: [[0, 0, 160]; 4], edge: [[0, 0, 0]; 4] });
        assert!(luminance(dark.ground) >= 0.42 && dark.lights.iter().all(|c| luminance(*c) >= 0.42));
        assert_eq!(dark.edge, [[0.0; 3]; 4], "no text lies on it");
        assert_eq!(mood([255; 3]).ground, [1.0; 3]);
    }

    /// REQ-413: the texts of a talk on whatever two of its colours make together, also where a veil of white is over it.
    #[test]
    fn the_texts_of_a_talk_are_read_on_its_colours() {
        use ft_prefs_core::palette::{Palette, System};
        use ft_prefs_core::prefs::{Accent, ThemeMode};
        let system = System { dark: true, high_contrast: None, transparency: true };
        let t = crate::theme::Theme::from(Palette::resolve(ThemeMode::Dark, Accent::Custom(ft_actions_core::tools::Rgb(90, 200, 90)), system)).talk();
        let steps = [0u8, 70, 140, 203, 255];
        let mut all: Vec<Rgb> = steps.into_iter().flat_map(|r| steps.into_iter().flat_map(move |g| steps.into_iter().map(move |b| mood([r, g, b]).ground))).collect();
        // Each is light enough by itself, and half of both together was not.
        all.extend([[0, 203, 0], [255, 122, 255]].map(|c| mood(c).ground));
        for text in [t.text, t.secondary, t.mark, t.warning, t.disabled] {
            let text = Rgba::from(Hsla::from(text));
            let dark = luminance([text.r, text.g, text.b]);
            for (a, b) in all.iter().flat_map(|a| all.iter().map(move |b| (*a, *b))) {
                for ground in [mix(a, b, 0.25), mix(a, b, 0.5), mix(mix(a, b, 0.5), [1.0; 3], 0.42)] {
                    let c = (luminance(ground) + 0.05) / (dark + 0.05);
                    assert!(c >= 4.5, "{text:?} on {ground:?}: {c}");
                }
            }
        }
    }

    /// To the right the colours come from the left, and the other way round; then they are the ground.
    #[test]
    fn colours_come_from_the_side() {
        let t = Instant::now();
        for (way, first, last) in [(1.0, 20.0, 960.0), (-1.0, 960.0, 20.0)] {
            let mut sky = Sky::new(mood([200, 220, 255]), t);
            sky.turn(mood([255, 220, 200]), way, t, false);
            let early = sky.picture(PLACE, None, after(t, 130), false);
            assert!(covers(&early, first) && !covers(&early, last), "{way}");
            sky.picture(PLACE, None, after(t, 800), false);
            assert!(sky.fronts.is_empty() && sky.base == mood([255, 220, 200]));
            assert_eq!(sky.pace(after(t, 800), false), Some(Duration::ZERO), "the lights swing still");
        }
    }

    #[test]
    fn many_changes_at_once_end_at_the_last() {
        let t = Instant::now();
        let mut sky = Sky::new(mood([250; 3]), t);
        for k in 0..9 {
            sky.turn(mood([240 - k, 230, 250]), if k % 2 == 0 { 1.0 } else { -1.0 }, after(t, 20 * u64::from(k)), false);
            sky.picture(PLACE, None, after(t, 20 * u64::from(k)), false);
        }
        assert!(sky.fronts.len() <= FRONTS);
        for ms in (200..12_000).step_by(16) {
            sky.picture(PLACE, None, after(t, ms), false);
        }
        assert_eq!(sky.base, mood([232, 230, 250]));
        let near = |a: Rgb, b: Rgb| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01);
        assert!(sky.lights.iter().all(|l| near(l.is, sky.mood.lights[0]) && l.off.abs() < 1.0));
        assert!(!sky.lively() && sky.sparks.is_empty());
    }

    /// A sweep that is still on its way when the colours of another talk come up does not take the lights back.
    #[test]
    fn an_older_sweep_does_not_undo_a_newer_change() {
        let t = Instant::now();
        let mut sky = Sky::new(mood([250; 3]), t);
        sky.turn(mood([255, 220, 200]), 1.0, t, false);
        sky.picture(PLACE, None, after(t, 16), false);
        sky.turn(mood([200, 255, 220]), 0.0, after(t, 20), false);
        for ms in (32..6_000).step_by(16) {
            sky.picture(PLACE, None, after(t, ms), false);
            assert!(sky.lights.iter().all(|l| l.to == sky.mood.lights[0]), "{ms}");
        }
        assert_eq!(sky.base, sky.mood);
    }

    /// What was on its way is gone at once where nothing may move any more.
    #[test]
    fn at_rest_nothing_is_left_on_its_way() {
        let t = Instant::now();
        let mut sky = Sky::new(mood([250; 3]), t);
        sky.set_busy(true, t);
        sky.turn(mood([200, 255, 220]), 1.0, t, false);
        sky.open(PLACE, t, false);
        sky.picture(PLACE, None, after(t, 50), false);
        sky.rest();
        assert!(!sky.lively() && sky.around(PLACE).is_empty() && sky.base == mood([200, 255, 220]));
        assert_eq!(sky.pace(after(t, 60), true), None);
    }

    #[test]
    fn it_comes_to_rest_and_does_nothing_where_nothing_moves() {
        let t = Instant::now();
        let mut sky = Sky::new(mood([250; 3]), t);
        assert_eq!(sky.pace(t, false), Some(DRIFTS));
        assert_eq!(sky.pace(after(t, 60_000), false), None);
        sky.set_busy(true, after(t, 60_000));
        assert_eq!(sky.pace(after(t, 200_000), false), Some(RUNS), "an answer is waited for");
        sky.picture(PLACE, None, after(t, 60_050), false);
        sky.picture(PLACE, None, after(t, 60_150), false);
        assert!(!sky.around(PLACE).is_empty());
        // Still: the new colours at once, and nothing else.
        sky.turn(mood([200, 255, 220]), 1.0, after(t, 60_200), true);
        sky.open(PLACE, after(t, 60_200), true);
        let shapes = sky.picture(PLACE, None, after(t, 60_210), true);
        assert_eq!((shapes.len(), sky.base, sky.pace(after(t, 60_210), true)), (5, mood([200, 255, 220]), None));
        assert!(sky.around(PLACE).is_empty());
    }

    #[test]
    fn a_question_opens_two_rings_that_go() {
        let t = Instant::now();
        let mut sky = Sky::new(mood([250; 3]), t);
        sky.open(PLACE, t, false);
        let rings = |shapes: &[Shape]| shapes.iter().filter(|s| matches!(s, Shape::Ring { .. })).count();
        assert_eq!(rings(&sky.picture(PLACE, None, after(t, 50), false)), 5);
        assert_eq!(rings(&sky.picture(PLACE, None, after(t, 200), false)), 10);
        assert_eq!(rings(&sky.picture(PLACE, None, after(t, 1_400), false)), 0);
    }
}
