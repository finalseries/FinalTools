//! What a plug-in's gauge or button does to be seen because something is over soon (`docs/08-plugins/panel.md`, section 5), in
//! one of several looks: yellow, orange or red at its three steps. Of a gauge's rings nothing is covered: all of it stands
//! outside them. It moves only while the system animates what is inside windows; without that it stands still.

mod count;
mod crumble;
mod dust;
mod fuse;
mod stripes;

use std::f32::consts::{PI, TAU};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use ft_plugin_core::protocol::{Glow, GlowLook, Level};
use gpui::{canvas, div, linear_color_stop, linear_gradient, point, prelude::*, px, quad, transparent_black, AnyElement, Background, BorderStyle, Bounds, Canvas, Div, Hsla, LineCap, LineJoin, PathBuilder, PathStyle, Pixels, Point, StrokeOptions, Window};

use crate::theme::Theme;

/// The time all of them go by.
static BEGAN: LazyLock<Instant> = LazyLock::new(Instant::now);
/// The moment they show where nothing moves.
const STILL: f64 = 20.0;

/// What one of them is drawn with.
struct Scene {
    glow: Glow,
    /// The step, from 0.
    k: usize,
    /// How much of the time is left, 0 to 1.
    left: f32,
    /// Seconds, or none if nothing moves.
    now: Option<f64>,
    t: Theme,
}

impl Scene {
    fn new(glow: Glow, t: &Theme, still: bool) -> Scene {
        let now = (!still).then(|| STILL + BEGAN.elapsed().as_secs_f64());
        Scene { glow, k: usize::from(glow.step.clamp(1, 3)) - 1, left: (f32::from(glow.left) / f32::from(glow.of.max(1))).min(1.0), now, t: *t }
    }

    fn seconds(&self) -> f64 {
        self.now.unwrap_or(STILL)
    }

    /// How far something is that goes round this often a second, less the whole rounds.
    fn round(&self, a_second: f64) -> f32 {
        (self.seconds() * a_second).fract() as f32
    }

    /// A wave between -1 and 1, this many radians a second.
    fn wave(&self, a_second: f64, from: f32) -> f32 {
        ((self.seconds() * a_second) as f32 + from).sin()
    }
}

/// Between two pictures of it, or none if it does not move. It goes on as long as the window is up, so it is not drawn at the
/// screen's own pace, which costs a fast screen's a fifth of a processor core.
pub(crate) fn pace(glow: Option<Glow>, still: bool) -> Option<Duration> {
    let step = glow.filter(|_| !still)?.step;
    Some(Duration::from_millis(if step <= 1 { 33 } else { 16 }))
}

/// The colour of words about it, or the system's under high contrast.
pub(crate) fn colour(step: u8, t: &Theme) -> Hsla {
    let of = |dark: u32, light: u32| gpui::rgb(if t.dark { dark } else { light }).into();
    match step {
        _ if t.high_contrast => t.selected_background.into(),
        0 | 1 => of(0xffcf3a, 0x7a5200),
        2 => of(0xff9d3c, 0xb45309),
        _ => of(0xff7a6e, 0xc2140f),
    }
}

/// The colour of a button's words where the theme's own would not be read on what is under them.
pub(crate) fn ink(glow: Glow) -> Option<Hsla> {
    match glow.look {
        GlowLook::Stripes | GlowLook::Dust | GlowLook::Fuse if glow.step >= 3 => Some(gpui::white()),
        _ => None,
    }
}

/// A plate under a button's words, where what is drawn over all of it would run through them.
pub(crate) fn plate(words: Div, glow: Glow) -> Div {
    if glow.step >= 3 && glow.look == GlowLook::Stripes {
        words.h(px(20.0)).line_height(px(17.4)).px(px(11.0)).rounded_full().border(px(1.3)).border_color(gpui::white()).bg(stripes::fill())
    } else {
        words
    }
}

/// A halo's breath, in seconds; how wide it is in the middle of one, and how much wider and narrower.
const BREATH: f64 = 2.4;
const HALO: f32 = 2.5;
const HALO_MORE: f32 = 1.0;

/// As [`pace`], for a halo.
pub(crate) fn halo_pace(halo: Option<Level>, still: bool) -> Option<Duration> {
    halo.filter(|_| !still).map(|_| Duration::from_millis(33))
}

/// The colour of words that go with a halo.
pub(crate) fn halo_colour(level: Level, t: &Theme) -> Hsla {
    let of = |dark: u32, light: u32| gpui::rgb(if t.dark { dark } else { light }).into();
    match level {
        _ if t.high_contrast => t.text.into(),
        Level::Info => of(0x7ab8ff, 0x0b57a4),
        Level::Warning => of(0xff9d3c, 0x9a4a06),
        Level::Error => of(0xff7a6e, 0xb3261e),
    }
}

/// Light that breathes around something whose corners have this radius: it asks to be seen, and nothing is over soon. None of
/// it falls inside.
pub(crate) fn halo(level: Level, radius: f32, t: &Theme, still: bool) -> Canvas<()> {
    let of = |c: u32| Hsla::from(gpui::rgb(c)).opacity(if t.dark { 0.62 } else { 0.5 });
    let colour = match level {
        _ if t.high_contrast => t.selected_background.into(),
        Level::Info => of(0x3b8be0),
        Level::Warning => of(0xd97706),
        Level::Error => of(0xd13b2e),
    };
    let still = still || t.high_contrast;
    let wide = HALO + if still { 0.0 } else { HALO_MORE * (BEGAN.elapsed().as_secs_f64() * f64::from(TAU) / BREATH).sin() as f32 };
    over_all(move |bounds, window| {
        window.paint_quad(quad(bounds.dilate(px(wide)), px(radius + wide), transparent_black(), px(wide), colour, BorderStyle::Solid));
    })
}

fn over_all(paint: impl 'static + FnOnce(Bounds<Pixels>, &mut Window)) -> Canvas<()> {
    canvas(|_, _, _| (), move |bounds, _, window, _| paint(bounds, window)).absolute().top_0().left_0().size_full()
}

/// What is around a gauge's rings, to be over all of the gauge's box.
pub(crate) fn around(glow: Glow, t: &Theme, still: bool) -> Vec<AnyElement> {
    let scene = Scene::new(glow, t, still);
    let number = (!t.high_contrast && glow.look == GlowLook::Count).then(|| count::number(&scene));
    let drawn = over_all(move |bounds, window| {
        let all = Outline::of(bounds);
        if scene.t.high_contrast {
            return stripes::gauge_sign(&all, &scene, window);
        }
        match glow.look {
            GlowLook::Stripes => stripes::gauge(&all, &scene, window),
            GlowLook::Crumble => crumble::gauge(&all, &scene, window),
            GlowLook::Dust => dust::gauge(&all, &scene, window),
            GlowLook::Count => count::gauge(&all, &scene, window),
            GlowLook::Fuse => fuse::gauge(&all, &scene, window),
        }
    });
    std::iter::once(drawn.into_any_element()).chain(number.map(|n| n.into_any_element())).collect()
}

/// What stands under the words of a button. Nothing under high contrast, where the button keeps its own.
pub(crate) fn ground(glow: Glow, t: &Theme, still: bool) -> Canvas<()> {
    let scene = Scene::new(glow, t, still);
    over_all(move |bounds, window| {
        let all = Outline::of(bounds);
        match glow.look {
            _ if scene.t.high_contrast => {}
            GlowLook::Stripes => stripes::ground(&all, &scene, window),
            GlowLook::Crumble => crumble::ground(&all, &scene, window),
            GlowLook::Dust => dust::ground(&all, &scene, window),
            GlowLook::Count => count::ground(&all, &scene, window),
            GlowLook::Fuse => fuse::ground(&all, &scene, window),
        }
    })
}

/// What stands over a button, past its edge too.
pub(crate) fn over(glow: Glow, t: &Theme, still: bool) -> Canvas<()> {
    let scene = Scene::new(glow, t, still);
    over_all(move |bounds, window| {
        let all = Outline::of(bounds);
        match glow.look {
            GlowLook::Crumble if !scene.t.high_contrast => crumble::over(&all, &scene, window),
            GlowLook::Dust if !scene.t.high_contrast => dust::over(&all, &scene, window),
            GlowLook::Count if !scene.t.high_contrast => count::over(&all, &scene, window),
            GlowLook::Fuse if !scene.t.high_contrast => fuse::over(&all, &scene, window),
            _ => stripes::over(&all, &scene, window),
        }
    })
}

/// The outline of a pill or a circle, gone round clockwise from the middle of its top.
#[derive(Clone, Copy)]
struct Outline {
    middle: (f32, f32),
    /// Half of its straight part, and the radius of its ends.
    straight: f32,
    radius: f32,
}

impl Outline {
    fn of(bounds: Bounds<Pixels>) -> Outline {
        let (middle, radius) = (bounds.center(), f32::from(bounds.size.height) / 2.0);
        Outline { middle: (middle.x.into(), middle.y.into()), straight: (f32::from(bounds.size.width) / 2.0 - radius).max(0.0), radius }
    }

    fn length(&self) -> f32 {
        4.0 * self.straight + TAU * self.radius
    }

    /// The point this part of the way round and this far outside.
    fn at(&self, part: f32, out: f32) -> (f32, f32) {
        let (half, arc, r) = (self.straight, PI * self.radius, self.radius + out);
        let (x, y) = self.middle;
        let mut way = part.rem_euclid(1.0) * self.length();
        if way < half {
            return (x + way, y - r);
        }
        way -= half;
        if way < arc {
            let a = way / self.radius;
            return (x + half + r * a.sin(), y - r * a.cos());
        }
        way -= arc;
        if way < 2.0 * half {
            return (x + half - way, y + r);
        }
        way -= 2.0 * half;
        if way < arc {
            let a = way / self.radius;
            return (x - half - r * a.sin(), y + r * a.cos());
        }
        (x - half + (way - arc), y - r)
    }

    /// A line this thick, this far outside.
    fn line(&self, out: f32, thick: f32, colour: Hsla, window: &mut Window) {
        let ((x, y), half, r) = (self.middle, self.straight, self.radius + out);
        let round = point(px(r), px(r));
        let mut path = PathBuilder::stroke(px(thick));
        path.move_to(spot(x - half, y - r));
        path.line_to(spot(x + half, y - r));
        for (across, down) in [(r, y), (0.0, y + r)] {
            path.arc_to(round, px(0.0), false, true, spot(x + half + across, down));
        }
        path.line_to(spot(x - half, y + r));
        for (across, down) in [(r, y), (0.0, y - r)] {
            path.arc_to(round, px(0.0), false, true, spot(x - half - across, down));
        }
        path.close();
        paint(path, colour, window);
    }

    /// `count` slanted stripes between two distances from it, on by this part of one.
    fn stripes(&self, from: f32, to: f32, count: usize, on: f32, colour: Hsla, window: &mut Window) {
        let slant = (to - from) * 0.45 / self.length();
        let wide = 0.5 / count as f32;
        let bits = ((self.length() * wide / 1.8).ceil() as usize).max(2);
        let mut path = PathBuilder::fill();
        for k in 0..count {
            let start = (k as f32 + on) / count as f32;
            let along = |i: usize| start + wide * i as f32 / bits as f32;
            let outer = (0..=bits).map(|i| self.at(along(i) + slant, to));
            let inner = (0..=bits).rev().map(|i| self.at(along(i) - slant, from));
            path.add_polygon(&outer.chain(inner).map(|(x, y)| spot(x, y)).collect::<Vec<_>>(), true);
        }
        paint(path, colour, window);
    }

    /// A part of the line this far outside, from one part of the way to another.
    fn along(&self, from: f32, to: f32, out: f32, path: &mut PathBuilder) {
        let bits = (((to - from).abs() * self.length() / 1.8).ceil() as usize).max(1);
        for k in 0..=bits {
            let (x, y) = self.at(from + (to - from) * k as f32 / bits as f32, out);
            if k == 0 {
                path.move_to(spot(x, y));
            } else {
                path.line_to(spot(x, y));
            }
        }
    }

    /// How far it reaches to both sides at this height, for one of `rows` rows from its top to its foot.
    fn row(&self, k: usize, rows: usize) -> (f32, f32) {
        let down = self.radius * (2.0 * k as f32 / rows as f32 - 1.0);
        (self.middle.1 + down, self.reach(down))
    }

    fn reach(&self, down: f32) -> f32 {
        self.straight + (self.radius * self.radius - down * down).max(0.0).sqrt()
    }

    /// All of it in one colour.
    fn fill(&self, colour: impl Into<Background>, window: &mut Window) {
        let ((x, y), r) = (self.middle, self.radius);
        let bounds = Bounds::from_corners(spot(x - self.straight - r, y - r), spot(x + self.straight + r, y + r));
        window.paint_quad(gpui::fill(bounds, colour).corner_radii(px(r)));
    }

    /// Slanted stripes over all of it, each `wide` and as far from the next, on by this part of a pair.
    fn hatched(&self, wide: f32, on: f32, colour: Hsla, window: &mut Window) {
        const ROWS: usize = 10;
        let ((x, y), r) = (self.middle, self.radius);
        let mut path = PathBuilder::fill();
        let mut left = x - self.straight - 3.0 * r - 2.0 * wide * (1.0 - on);
        while left < x + self.straight + r {
            // Leaning to the right: the higher, the further.
            let edge = |k: usize, from: f32| {
                let (down, reach) = self.row(k, ROWS);
                spot((from + y + r - down).clamp(x - reach, x + reach), down)
            };
            let points: Vec<_> = (0..=ROWS).map(|k| edge(k, left)).chain((0..=ROWS).rev().map(|k| edge(k, left + wide))).collect();
            if points[..=ROWS].iter().zip(points[ROWS + 1..].iter().rev()).any(|(a, b)| b.x - a.x > px(0.05)) {
                path.add_polygon(&points, true);
            }
            left += 2.0 * wide;
        }
        paint(path, colour, window);
    }

    /// Light around it, from this far outside on. None of it falls inside.
    fn light(&self, from: f32, far: f32, colour: Hsla, window: &mut Window) {
        const RINGS: usize = 9;
        for k in 1..=RINGS {
            let wide = far * (k as f32 / RINGS as f32).powf(1.25);
            let (r, (x, y)) = (self.radius + from + wide, self.middle);
            let bounds = Bounds::from_corners(spot(x - self.straight - r, y - r), spot(x + self.straight + r, y + r));
            window.paint_quad(quad(bounds, px(r), transparent_black(), px(wide), colour.opacity(colour.a / RINGS as f32), BorderStyle::Solid));
        }
    }
}

fn spot(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

fn paint(path: PathBuilder, colour: impl Into<Background>, window: &mut Window) {
    if let Ok(path) = path.build() {
        window.paint_path(path, colour);
    }
}

/// A number between 0 and 1 for each `n`, the same each time, that looks like chance.
fn chance(n: i64) -> f32 {
    ((n as f64 * 127.1 + 3.7).sin() * 43_758.545_3).rem_euclid(1.0) as f32
}

fn rgb(c: u32) -> Hsla {
    gpui::rgb(c).into()
}

/// The ground of a button before anything is on it, as a card's.
fn paper(all: &Outline, t: &Theme, window: &mut Window) {
    all.fill(gpui::white().opacity(if t.dark { 0.06 } else { 0.6 }), window);
}

/// A line with round ends and corners.
fn pen(thick: f32) -> PathBuilder {
    PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions { line_width: thick, line_cap: LineCap::Round, line_join: LineJoin::Round, ..StrokeOptions::default() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn far((x, y): (f32, f32)) -> f32 {
        x.hypot(y)
    }

    #[test]
    fn an_outline_is_gone_round_at_one_distance() {
        let pill = Outline { middle: (0.0, 0.0), straight: 50.0, radius: 13.0 };
        for k in 0..200 {
            let (x, y) = pill.at(k as f32 / 200.0, 2.0);
            let from_the_line = far((x - x.clamp(-50.0, 50.0), y));
            assert!((from_the_line - 15.0).abs() < 0.001, "{k}: {x} {y}");
        }
        let near = |a: (f32, f32), b: (f32, f32)| far((a.0 - b.0, a.1 - b.1)) < 0.01;
        assert!(near(pill.at(0.0, 0.0), (0.0, -13.0)) && near(pill.at(0.25, 0.0), (63.0, 0.0)) && near(pill.at(0.5, 0.0), (0.0, 13.0)) && near(pill.at(-0.25, 0.0), (-63.0, 0.0)));
    }

    #[test]
    fn nothing_moves_that_need_not() {
        let of = |step| Some(Glow { step, left: 1, of: 1, look: GlowLook::Dust });
        assert!([1, 2, 3].iter().all(|s| pace(of(*s), false).is_some() && pace(of(*s), true).is_none()) && pace(None, false).is_none());
        assert!(pace(of(1), false) > pace(of(3), false), "the quiet one is drawn less often");
        assert!((0..1_000).map(chance).all(|c| (0.0..1.0).contains(&c)));
    }
}
