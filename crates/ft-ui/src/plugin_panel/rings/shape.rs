//! Where the slices of [`ui::Rings`] are, what is at a place, and how they go from one tree to the next. Nothing here draws.
//!
//! A radius is a part of the whole circle's, and a turn a part of the way round, from the top clockwise.

use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::time::{Duration, Instant};

use ft_plugin_core::ui::{self, WHOLE};
use gpui::{point, px, Path, PathBuilder, Pixels, Point, Rgba};

/// How long the slices are on their way.
pub(super) const WAY: Duration = Duration::from_millis(450);
/// What is empty between two slices and between two rings, in logical units: as wide everywhere.
pub(super) const GAP: f32 = 1.5;
/// The corners of a slice that has room for them.
const CORNER: f32 = 3.5;
/// How much of the circle the middle is, by how many rings there are, and how much thinner each ring is than the one in it.
const MIDDLE: [f32; ui::MAX_RINGS_DEEP] = [0.60, 0.46, 0.37, 0.33, 0.30, 0.28];
const THINNER: f32 = 0.82;
/// The middle has at least this radius, in logical units, or its words have no room.
const LEAST_MIDDLE: f32 = 54.0;

/// A part of the rings that the pointer or the keyboard can be on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum At {
    Middle,
    Slice(String),
}

/// A piece of a ring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Arc {
    pub from: f32,
    pub to: f32,
    pub inner: f32,
    pub outer: f32,
}

impl Arc {
    /// Whether the place this far from the middle, in this direction, is in it.
    fn holds(self, far: f32, turn: f32) -> bool {
        self.inner <= far && far < self.outer && self.from <= turn && turn < self.to
    }

    fn mix(self, to: Arc, part: f32) -> Arc {
        let mix = |a: f32, b: f32| a + (b - a) * part;
        Arc { from: mix(self.from, to.from), to: mix(self.to, to.to), inner: mix(self.inner, to.inner), outer: mix(self.outer, to.outer) }
    }

    /// Where in this one a turn is that was in `was`, which it stands for.
    fn follow(self, was: Arc, turn: f32) -> f32 {
        let wide = was.to - was.from;
        if wide <= 0.0 { self.from } else { self.from + (self.to - self.from) * ((turn - was.from) / wide).clamp(0.0, 1.0) }
    }

    /// The place in its middle, from the middle of the circle.
    pub fn centre(self, radius: f32) -> Point<f32> {
        on((self.inner + self.outer) / 2.0 * radius, (self.from + self.to) / 2.0 * TAU)
    }

    /// Its inner and its outer radius as it is drawn, `more` larger on every side, or nothing where it is too small to be seen.
    fn drawn(self, radius: f32, more: f32) -> Option<(f32, f32)> {
        let (inner, outer) = (self.inner * radius + GAP / 2.0 - more, self.outer * radius - GAP / 2.0 + more);
        (outer - inner >= 0.1 && (self.to - self.from) * TAU * outer >= 0.05).then_some((inner, outer))
    }

    /// Its edge around `middle`, `more` larger on every side, or nothing where it is too small to be seen.
    pub fn path(self, middle: Point<Pixels>, radius: f32, more: f32, mut path: PathBuilder) -> Option<Path> {
        let at = |r: f32, angle: f32| {
            let p = on(r, angle);
            point(middle.x + px(p.x), middle.y + px(p.y))
        };
        let (inner, outer) = self.drawn(radius, more)?;
        let (from, to) = (self.from * TAU, self.to * TAU);
        let sweep = |path: &mut PathBuilder, r: f32, from: f32, to: f32| {
            let steps = ((to - from).abs() / (PI / 10.0)).ceil().max(1.0);
            let step = (to - from) / steps;
            for k in 0..steps as usize {
                let begins = from + step * k as f32;
                path.curve_to(at(r, begins + step), at(r / (step / 2.0).cos(), begins + step / 2.0));
            }
        };
        if to - from > TAU - 1e-4 {
            for (r, round) in [(outer, TAU), (inner.max(0.0), -TAU)] {
                path.move_to(at(r, 0.0));
                sweep(&mut path, r, 0.0, round);
                path.close();
            }
            return path.build().ok();
        }
        // A narrow one keeps most of its width.
        let long = (to - from) * outer;
        let side = (GAP / 2.0).min(long * 0.2) - more;
        // How far along the ring its edge is off at this radius: the edge is a line beside the radius, not one.
        let off = |r: f32| (side / r.max(0.5)).clamp(-1.0, 1.0).asin().min((to - from) / 2.0);
        let corner = CORNER.min((outer - inner) / 3.0).min((long - 2.0 * side) / 3.0).max(0.0);
        let inside = corner.min((((to - from) - 2.0 * off(inner)) * inner / 3.0).max(0.0));
        let turned = |r: f32| off(r) + corner / r;
        path.move_to(at(outer, from + turned(outer)));
        sweep(&mut path, outer, from + turned(outer), to - turned(outer));
        path.curve_to(at(outer - corner, to - off(outer - corner)), at(outer, to - off(outer)));
        path.line_to(at(inner + inside, to - off(inner + inside)));
        let round = off(inner) + if inner > 0.0 { inside / inner } else { 0.0 };
        path.curve_to(at(inner, to - round), at(inner, to - off(inner)));
        sweep(&mut path, inner, to - round, from + round);
        path.curve_to(at(inner + inside, from + off(inner + inside)), at(inner, from + off(inner)));
        path.line_to(at(outer - corner, from + off(outer - corner)));
        path.curve_to(at(outer, from + turned(outer)), at(outer, from + off(outer)));
        path.close();
        path.build().ok()
    }
}

/// The place `r` from the middle at this angle from the top.
fn on(r: f32, angle: f32) -> Point<f32> {
    point(r * angle.sin(), -r * angle.cos())
}

/// How far round this place is from the top, as a part of the whole way.
fn turn_of(off: Point<f32>) -> f64 {
    (f64::from(off.x).atan2(-f64::from(off.y)) / std::f64::consts::TAU).rem_euclid(1.0)
}

/// A slice where it is to be.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Placed {
    pub id: String,
    pub within: Option<usize>,
    /// The first ring is 1.
    pub ring: usize,
    pub rest: bool,
    /// Exact, of [`WHOLE`].
    start: u32,
    share: u32,
    pub arc: Arc,
}

/// All of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Plan {
    pub slices: Vec<Placed>,
    /// Where the middle ends and where each ring does.
    pub edges: Vec<f32>,
}

impl Plan {
    /// In a circle of this radius, in logical units.
    pub fn of(rings: &ui::Rings, radius: f32) -> Plan {
        let depths = rings.depths().unwrap_or_default();
        let edges = edges(depths.iter().copied().max().unwrap_or(1), radius);
        let mut slices: Vec<Placed> = Vec::with_capacity(depths.len());
        // What of each is taken by those in it, and of the whole way round.
        let mut taken: Vec<u32> = Vec::with_capacity(depths.len());
        let mut whole = 0;
        for (slice, &ring) in rings.slices.iter().zip(&depths) {
            let within = slice.within.map(|w| w as usize);
            let (start, taken_there) = match within {
                Some(w) => (slices[w].start, &mut taken[w]),
                None => (0, &mut whole),
            };
            let start = start + *taken_there;
            *taken_there += slice.share;
            let turn = |v: u32| (f64::from(v) / f64::from(WHOLE)) as f32;
            let arc = Arc { from: turn(start), to: turn(start + slice.share), inner: edges[ring - 1], outer: edges[ring] };
            slices.push(Placed { id: slice.id.clone(), within, ring, rest: slice.rest, start, share: slice.share, arc });
            taken.push(0);
        }
        Plan { slices, edges }
    }

    pub fn find(&self, id: &str) -> Option<usize> {
        self.slices.iter().position(|s| s.id == id)
    }

    /// What is this far from the middle of a circle of this radius. The gaps are of the slices beside them, so that nothing
    /// flickers under a pointer that goes across.
    pub fn at(&self, off: Point<f32>, radius: f32) -> Option<At> {
        let far = off.x.hypot(off.y) / radius;
        let ring = self.edges.iter().position(|edge| far < *edge)?;
        if ring == 0 {
            return Some(At::Middle);
        }
        let turn = turn_of(off) * f64::from(WHOLE);
        let holds = |s: &&Placed| s.ring == ring && f64::from(s.start) <= turn && turn < f64::from(s.start + s.share);
        self.slices.iter().find(holds).map(|s| At::Slice(s.id.clone()))
    }

    /// Slice `i` and those it is in.
    pub fn line(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(i), |i| self.slices[*i].within)
    }

    /// Where an arrow key goes from here. Left and Right go round in a ring, Up goes outwards to the largest slice in this one,
    /// Down inwards and to the middle at last, where that is a button. None where it goes no further.
    pub fn step(&self, from: Option<&At>, key: &str, back: bool) -> Option<At> {
        let id = |i: usize| At::Slice(self.slices[i].id.clone());
        let here = match from {
            Some(At::Slice(id)) => self.find(id),
            _ => None,
        };
        let largest = |within: Option<usize>| (0..self.slices.len()).filter(|i| self.slices[*i].within == within).max_by_key(|i| (self.slices[*i].share, std::cmp::Reverse(*i)));
        let Some(here) = here else {
            return if key == "down" { None } else { largest(None).map(id) };
        };
        match key {
            "up" => largest(Some(here)).map(id),
            "down" => self.slices[here].within.map(id).or_else(|| back.then_some(At::Middle)),
            _ => {
                let mut ring: Vec<usize> = (0..self.slices.len()).filter(|i| self.slices[*i].ring == self.slices[here].ring).collect();
                ring.sort_by_key(|i| (self.slices[*i].start, *i));
                let at = ring.iter().position(|i| *i == here)?;
                let to = if key == "left" { at + ring.len() - 1 } else { at + 1 };
                Some(ring[to % ring.len()]).filter(|to| *to != here).map(id)
            }
        }
    }
}

/// Where the middle ends and where each of so many rings does.
fn edges(rings: usize, radius: f32) -> Vec<f32> {
    let rings = rings.clamp(1, MIDDLE.len());
    let middle = MIDDLE[rings - 1].max((LEAST_MIDDLE / radius.max(1.0)).min(0.6));
    let all: f32 = (0..rings as i32).map(|k| THINNER.powi(k)).sum();
    let mut edges = vec![middle];
    for k in 0..rings as i32 {
        edges.push(edges[edges.len() - 1] + (1.0 - middle) * THINNER.powi(k) / all);
    }
    // Exact, whatever was lost on the way.
    edges[rings] = 1.0;
    edges
}

/// How a slice looks at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shape {
    pub arc: Arc,
    pub ink: Rgba,
}

impl Shape {
    fn clear(self) -> Shape {
        Shape { ink: Rgba { a: 0.0, ..self.ink }, ..self }
    }
}

/// A slice on its way.
#[derive(Clone, Debug)]
pub(super) struct Piece {
    pub id: String,
    from: Shape,
    pub to: Shape,
    since: Instant,
    /// How much of its colour it has: less while another is what the pointer or the keyboard is on.
    pub lit: f32,
}

/// How far something is after so long: fast at first.
fn eased(gone: Duration) -> f32 {
    1.0 - (1.0 - (gone.as_secs_f32() / WAY.as_secs_f32()).min(1.0)).powi(3)
}

impl Piece {
    pub fn at(&self, now: Instant) -> Shape {
        let part = eased(now.saturating_duration_since(self.since));
        if part >= 1.0 {
            return self.to;
        }
        let mix = |a: f32, b: f32| a + (b - a) * part;
        let (a, b) = (self.from.ink, self.to.ink);
        Shape { arc: self.from.arc.mix(self.to.arc, part), ink: Rgba { r: mix(a.r, b.r), g: mix(a.g, b.g), b: mix(a.b, b.b), a: mix(a.a, b.a) } }
    }

    pub fn moves(&self, now: Instant) -> bool {
        self.from != self.to && now.saturating_duration_since(self.since) < WAY
    }

    /// The same one on its way to another shape, from wherever it is.
    fn sent(&self, to: Shape, now: Instant) -> Piece {
        if self.to == to {
            return self.clone();
        }
        Piece { from: self.at(now), to, since: now, ..self.clone() }
    }
}

/// How the turns and the rings of the tree before are those of this one, by the slices that both have.
struct View {
    from: (f32, f32),
    to: (f32, f32),
    /// How many rings further out.
    out: i32,
}

impl View {
    fn between(before: &Plan, plan: &Plan) -> Option<View> {
        let was: HashMap<&str, &Placed> = before.slices.iter().map(|s| (s.id.as_str(), s)).collect();
        let both: Vec<(&Placed, &Placed)> = plan.slices.iter().filter_map(|s| Some((*was.get(s.id.as_str())?, s))).collect();
        // The innermost of them hold the others.
        let ring = both.iter().map(|(_, now)| now.ring).min()?;
        let first = both.iter().filter(|(_, now)| now.ring == ring);
        let (mut from, mut to) = ((f32::MAX, f32::MIN), (f32::MAX, f32::MIN));
        let mut out = 0;
        for (was, now) in first {
            from = (from.0.min(was.arc.from), from.1.max(was.arc.to));
            to = (to.0.min(now.arc.from), to.1.max(now.arc.to));
            out = now.ring as i32 - was.ring as i32;
        }
        Some(View { from, to, out })
    }

    fn turn(&self, turn: f32, back: bool) -> f32 {
        let (from, to) = if back { (self.to, self.from) } else { (self.from, self.to) };
        let wide = from.1 - from.0;
        if wide <= 0.0 { turn } else { (to.0 + (turn - from.0) * (to.1 - to.0) / wide).clamp(0.0, 1.0) }
    }

    /// Where a slice that is in only one of the two trees would be in the other, which has these edges: at an edge, and as thin
    /// as that. `back` is from this tree to the one before.
    fn thin(&self, slice: &Placed, edges: &[f32], back: bool) -> Arc {
        let ring = slice.ring as i32 + if back { -self.out } else { self.out };
        let edge = edges[(ring - 1).clamp(0, edges.len() as i32 - 1) as usize];
        Arc { from: self.turn(slice.arc.from, back), to: self.turn(slice.arc.to, back), inner: edge, outer: edge }
    }
}

/// The slices as they are drawn, each on its way to where `plan` has it.
#[derive(Default)]
pub(super) struct Moving {
    pub plan: Plan,
    /// One for each of the plan's, in its order.
    pub pieces: Vec<Piece>,
    /// Those the tree no longer has, until they are gone.
    pub gone: Vec<Piece>,
    /// The middle's radius: from which, and since when to the plan's.
    middle: Option<(f32, Instant)>,
}

impl Moving {
    /// Goes on to another tree. A slice that both have goes from wherever it is now to its new place. A new one comes out of the edge
    /// of the one it is in, and one that went goes into the edge of the one it was in. Where that is not there either it is where the
    /// slices that stay say the view of it is: so the one that is opened grows into the whole circle, and what was beside it
    /// is pushed away at its sides, and back again.
    pub fn go_to(&mut self, plan: Plan, inks: &[Rgba], now: Instant, still: bool) {
        let middle = self.middle(now);
        self.middle = match self.plan.edges.first() {
            None => None,
            _ if still => None,
            // On its way there already.
            Some(to) if *to == plan.edges[0] => self.middle,
            Some(_) => Some((middle, now)),
        };
        self.gone.retain(|p| p.moves(now));
        let shapes = plan.slices.iter().zip(inks).map(|(s, ink)| Shape { arc: s.arc, ink: *ink });
        if still {
            self.pieces = plan.slices.iter().zip(shapes).map(|(s, to)| Piece { id: s.id.clone(), from: to, to, since: now, lit: 1.0 }).collect();
            self.gone.clear();
            self.plan = plan;
            return;
        }
        let view = View::between(&self.plan, &plan);
        let before: HashMap<&str, usize> = self.plan.slices.iter().enumerate().map(|(i, s)| (s.id.as_str(), i)).collect();
        // One that comes back before it was gone.
        let going: HashMap<String, usize> = self.gone.iter().enumerate().map(|(i, p)| (p.id.clone(), i)).collect();
        let mut pieces: Vec<Piece> = Vec::with_capacity(plan.slices.len());
        for (slice, to) in plan.slices.iter().zip(shapes) {
            if let Some(i) = before.get(slice.id.as_str()) {
                pieces.push(self.pieces[*i].sent(to, now));
                continue;
            }
            if let Some(i) = going.get(&slice.id) {
                pieces.push(self.gone[*i].sent(to, now));
                continue;
            }
            let arc = match (slice.within, &view) {
                (Some(w), _) => {
                    let (was, is) = (pieces[w].at(now).arc, plan.slices[w].arc);
                    Arc { from: was.follow(is, slice.arc.from), to: was.follow(is, slice.arc.to), inner: was.outer, outer: was.outer }
                }
                (None, Some(view)) => view.thin(slice, &self.plan.edges, true),
                (None, None) => Arc { inner: plan.edges[0], outer: plan.edges[0], ..slice.arc },
            };
            pieces.push(Piece { id: slice.id.clone(), from: Shape { arc, ..to }.clear(), to, since: now, lit: 1.0 });
        }
        let after: HashMap<&str, usize> = plan.slices.iter().enumerate().map(|(i, s)| (s.id.as_str(), i)).collect();
        self.gone.retain(|p| !after.contains_key(p.id.as_str()));
        // Where each of the tree before is going, those that hold others first.
        let mut ends: Vec<Arc> = Vec::with_capacity(self.plan.slices.len());
        for (slice, piece) in self.plan.slices.iter().zip(&self.pieces) {
            if let Some(i) = after.get(slice.id.as_str()) {
                ends.push(plan.slices[*i].arc);
                continue;
            }
            let arc = match (slice.within, &view) {
                (Some(w), Some(_)) => {
                    let (was, is) = (self.plan.slices[w].arc, ends[w]);
                    Arc { from: is.follow(was, slice.arc.from), to: is.follow(was, slice.arc.to), inner: is.outer, outer: is.outer }
                }
                (None, Some(view)) => view.thin(slice, &plan.edges, false),
                (_, None) => slice.arc,
            };
            ends.push(arc);
            self.gone.push(piece.sent(Shape { arc, ..piece.to }.clear(), now));
        }
        (self.plan, self.pieces) = (plan, pieces);
    }

    /// The middle's radius now.
    pub fn middle(&self, now: Instant) -> f32 {
        let to = self.plan.edges.first().copied().unwrap_or(0.0);
        self.middle.map_or(to, |(from, since)| from + (to - from) * eased(now.saturating_duration_since(since)))
    }

    /// What is there ([`Plan::at`]): only what is large enough to be drawn, and on the way what is there now and stays there.
    pub fn at(&self, off: Point<f32>, radius: f32, now: Instant) -> Option<At> {
        let at = self.plan.at(off, radius)?;
        let far = off.x.hypot(off.y) / radius;
        let there = match &at {
            At::Middle => far < self.middle(now),
            At::Slice(id) => {
                let i = self.plan.find(id)?;
                let arc = self.pieces[i].at(now).arc;
                // One that is where it is to be is the plan's to say, to the last bit.
                arc.drawn(radius, 0.0).is_some() && (arc == self.plan.slices[i].arc || arc.holds(far, turn_of(off) as f32))
            }
        };
        there.then_some(at)
    }

    pub fn moves(&self, now: Instant) -> bool {
        self.middle.is_some_and(|(_, since)| now.saturating_duration_since(since) < WAY) || self.pieces.iter().chain(&self.gone).any(|p| p.moves(now))
    }

    /// Brings how much each has of its colour nearer to what it is to be, `gone` after the last time: all of them have it
    /// whole, or those of `on` alone, and the others `faint`. Whether it is not there yet.
    pub fn light(&mut self, on: Option<&[usize]>, faint: f32, gone: Duration, still: bool) -> bool {
        let near = if still { 1.0 } else { 1.0 - (-gone.as_secs_f32() / 0.07).exp() };
        let mut goes_on = false;
        for (i, piece) in self.pieces.iter_mut().enumerate() {
            let to = if on.is_none_or(|on| on.contains(&i)) { 1.0 } else { faint };
            piece.lit += (to - piece.lit) * near;
            if (to - piece.lit).abs() < 0.01 {
                piece.lit = to;
            } else {
                goes_on = true;
            }
        }
        goes_on
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slice(id: &str, within: Option<u32>, share: u32) -> ui::Slice {
        ui::Slice { id: id.into(), within, share, ..ui::Slice::default() }
    }

    fn plan(slices: Vec<ui::Slice>) -> Plan {
        Plan::of(&ui::Rings { slices, ..ui::Rings::default() }, 200.0)
    }

    /// `a` is a half and holds `b` and `c`, `d` is a quarter, and a quarter is empty.
    fn outer() -> Plan {
        plan(vec![slice("a", None, 500_000), slice("b", Some(0), 200_000), slice("c", Some(0), 300_000), slice("d", None, 250_000)])
    }

    /// `a` was opened: what was in it is all there is.
    fn opened() -> Plan {
        plan(vec![slice("b", None, 400_000), slice("e", Some(0), 400_000), slice("c", None, 600_000)])
    }

    fn inks(plan: &Plan) -> Vec<Rgba> {
        vec![gpui::rgb(0x3366cc); plan.slices.len()]
    }

    fn shown(moving: &Moving, id: &str, now: Instant) -> Shape {
        moving.pieces.iter().chain(&moving.gone).find(|p| p.id == id).unwrap_or_else(|| panic!("{id}")).at(now)
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn slices_stand_from_the_top_clockwise_in_the_one_they_are_in() {
        let plan = outer();
        let turns: Vec<_> = plan.slices.iter().map(|s| (s.arc.from, s.arc.to, s.ring)).collect();
        assert_eq!(turns, [(0.0, 0.5, 1), (0.0, 0.2, 2), (0.2, 0.5, 2), (0.5, 0.75, 1)]);
        assert_eq!((plan.slices[0].arc.inner, plan.slices[0].arc.outer), (plan.edges[0], plan.edges[1]));
        assert_eq!((plan.slices[1].arc.inner, plan.slices[1].arc.outer), (plan.edges[1], 1.0));
    }

    #[test]
    fn a_ring_is_thinner_than_the_one_in_it_and_the_words_have_room() {
        for rings in 1..=ui::MAX_RINGS_DEEP {
            for radius in [115.0, 127.0, 227.0] {
                let edges = edges(rings, radius);
                assert_eq!((edges.len(), edges[rings]), (rings + 1, 1.0));
                let thick: Vec<f32> = edges.windows(2).map(|e| (e[1] - e[0]) * radius).collect();
                assert!(thick.windows(2).all(|t| t[1] < t[0]) && thick.iter().all(|t| *t > 5.0), "{rings} in {radius}: {thick:?}");
                assert!(edges[0] * radius >= LEAST_MIDDLE - 0.01, "{rings} in {radius}: {edges:?}");
            }
        }
    }

    #[test]
    fn a_place_is_the_slice_s_whose_turn_and_ring_it_has() {
        let plan = outer();
        let first = (plan.edges[0] + plan.edges[1]) / 2.0;
        let second = (plan.edges[1] + 1.0) / 2.0;
        let hit = |far: f32, turn: f32| plan.at(on(far * 200.0, turn * TAU), 200.0);
        let is = |id: &str| Some(At::Slice(id.into()));
        assert_eq!([hit(0.0, 0.0), hit(plan.edges[0] - 0.01, 0.6)], [Some(At::Middle), Some(At::Middle)]);
        // On both sides of the top, where the way round begins and ends.
        assert_eq!([hit(first, 0.001), hit(first, 0.999), hit(first, 0.749), hit(first, 0.751)], [is("a"), None, is("d"), None]);
        assert_eq!([hit(second, 0.199), hit(second, 0.201), hit(second, 0.6)], [is("b"), is("c"), None]);
        // In the gap between two there is always one of them.
        assert!((0..200).all(|k| hit(first, 0.5 + (k as f32 - 100.0) * 2e-5).is_some()) && hit(plan.edges[1], 0.3).is_some());
        assert_eq!([hit(1.001, 0.1), hit(3.0, 0.1)], [None, None]);
        let whole = super::tests::plan(vec![slice("all", None, WHOLE)]);
        assert!((0..100).all(|k| whole.at(on(0.8 * 200.0, k as f32 / 100.0 * TAU), 200.0) == is("all")));
    }

    #[test]
    fn the_arrows_go_round_a_ring_and_from_one_to_the_next() {
        let plan = outer();
        let is = |id: &str| Some(At::Slice(id.into()));
        let to = |from: &str, key: &str| plan.step(is(from).as_ref(), key, true);
        assert_eq!([to("a", "right"), to("d", "right"), to("a", "left"), to("b", "right"), to("c", "right")], [is("d"), is("a"), is("d"), is("c"), is("b")]);
        assert_eq!([to("a", "up"), to("b", "up"), to("d", "up"), to("c", "down"), to("a", "down")], [is("c"), None, None, is("a"), Some(At::Middle)]);
        assert_eq!(plan.step(is("a").as_ref(), "down", false), None);
        assert_eq!([plan.step(None, "right", true), plan.step(Some(&At::Middle), "up", true), plan.step(Some(&At::Middle), "down", true)], [is("a"), is("a"), None]);
        assert_eq!(Plan::default().step(None, "up", true), None);
    }

    #[test]
    fn one_that_is_opened_grows_into_the_whole_and_its_neighbours_are_pushed_away() {
        let (began, mut moving) = (Instant::now(), Moving::default());
        moving.go_to(outer(), &inks(&outer()), began, true);
        assert!(!moving.moves(began));
        moving.go_to(opened(), &inks(&opened()), began, false);
        assert!(moving.moves(began) && moving.moves(began + WAY / 2) && !moving.moves(began + WAY));
        let first = shown(&moving, "b", began);
        assert_eq!((first.arc.from, first.arc.to, first.arc.inner), (0.0, 0.2, outer().edges[1]), "from where it was");
        for part in [0.0, 0.3, 0.7] {
            let now = began + WAY.mul_f32(part);
            let of = |id: &str| shown(&moving, id, now).arc;
            assert!(near(of("b").to, of("c").from) && near(of("a").to, of("d").from), "no hole at {part}");
            assert!(near(of("a").from, of("b").from) && near(of("a").to, of("c").to), "what is in it stays in it at {part}");
            // The new one is out of the edge of the one it is in, and as wide as that.
            assert!(near(of("e").inner, of("b").outer) && near(of("e").to, of("b").to), "{part}");
        }
        let end = began + WAY;
        assert_eq!(shown(&moving, "b", end).arc, opened().slices[0].arc);
        assert_eq!((shown(&moving, "d", end).arc.from, shown(&moving, "d", end).arc.to, shown(&moving, "d", end).ink.a), (1.0, 1.0, 0.0));
        let a = shown(&moving, "a", end);
        assert_eq!((a.arc.from, a.arc.to, a.arc.outer, a.ink.a), (0.0, 1.0, opened().edges[0], 0.0), "it is the middle now");

        // And back: it comes out of the middle's edge, all the way round, and its neighbour at its side.
        moving.go_to(outer(), &inks(&outer()), end, false);
        let (a, d) = (shown(&moving, "a", end), shown(&moving, "d", end));
        assert_eq!((a.arc.from, a.arc.to, a.arc.inner, a.arc.outer), (0.0, 1.0, opened().edges[0], opened().edges[0]));
        assert!(near(d.arc.from, 1.0) && near(d.arc.to, 1.0) && d.ink.a == 0.0);
        assert!(moving.gone.iter().map(|p| p.id.as_str()).eq(["e"]), "what went before is forgotten");
        assert_eq!(shown(&moving, "d", end + WAY).arc, outer().slices[3].arc);
    }

    #[test]
    fn on_the_way_only_what_is_there_and_stays_is_under_a_place() {
        let t = Instant::now();
        let mut moving = Moving::default();
        moving.go_to(outer(), &inks(&outer()), t, true);
        moving.go_to(opened(), &inks(&opened()), t + WAY, false);
        let place = |plan: &Plan, id: &str| plan.slices[plan.find(id).unwrap()].arc.centre(200.0);
        let on = |id: &str| Some(At::Slice(id.into()));
        let inside = opened().slices[0].id.clone();
        let to = place(&opened(), &inside);
        assert_eq!(moving.plan.at(to, 200.0), on(&inside));
        assert_ne!(outer().at(to, 200.0), on(&inside), "something else was there");
        assert_eq!((moving.at(to, 200.0, t + WAY), moving.at(to, 200.0, t + WAY * 2)), (None, on(&inside)));
        assert_eq!(moving.at(point(0.0, 0.0), 200.0, t + WAY), Some(At::Middle));
    }

    #[test]
    fn a_slice_too_thin_to_be_drawn_is_under_no_place() {
        let (t, mut moving) = (Instant::now(), Moving::default());
        let thin = || plan(vec![slice("a", None, 1), slice("b", None, WHOLE - 1)]);
        moving.go_to(thin(), &inks(&thin()), t, true);
        let a = thin().slices[0].arc;
        assert!(a.path(Point::default(), 200.0, 0.0, PathBuilder::fill()).is_none());
        let at = point(0.0, a.centre(200.0).y);
        assert_eq!((moving.plan.at(at, 200.0), moving.at(at, 200.0, t)), (Some(At::Slice("a".into())), None));
        moving.go_to(thin(), &[gpui::rgb(0xcc6633); 2], t, false);
        assert_eq!((moving.moves(t), moving.at(at, 200.0, t)), (true, None));
        assert_eq!(moving.at(point(at.y, 0.0), 200.0, t), Some(At::Slice("b".into())));
    }

    #[test]
    fn the_line_between_two_is_the_second_one_s_on_the_way_too() {
        let (t, mut moving) = (Instant::now(), Moving::default());
        for shares in [vec![500_000, 500_000], vec![250_000; 4], vec![125_000; 8]] {
            let of = plan(shares.iter().enumerate().map(|(i, s)| slice(&i.to_string(), None, *s)).collect());
            moving.go_to(of.clone(), &inks(&of), t, true);
            // Another colour alone moves nothing.
            moving.go_to(of.clone(), &vec![gpui::rgb(0xcc6633); shares.len()], t, false);
            let far = of.slices[0].arc.centre(200.0);
            let far = far.x.hypot(far.y);
            let down = At::Slice((shares.len() / 2).to_string());
            for now in [t, t + WAY / 2, t + WAY] {
                assert_eq!(moving.at(point(0.0, far), 200.0, now), Some(down.clone()), "{shares:?}");
                assert_eq!(moving.at(point(0.0, -far), 200.0, now), Some(At::Slice("0".into())), "{shares:?}");
            }
        }
        // Nor does it leave a place where nothing is, whatever the line.
        let of = plan((0..7).map(|i| slice(&i.to_string(), None, WHOLE / 7)).collect());
        moving.go_to(of.clone(), &inks(&of), t, true);
        moving.go_to(of.clone(), &[gpui::rgb(0xcc6633); 7], t, false);
        for k in 0..20_000 {
            let place = on(170.0, k as f32 / 20_000.0 * TAU);
            assert_eq!(moving.at(place, 200.0, t), moving.plan.at(place, 200.0), "{k}");
        }
    }

    #[test]
    fn the_middle_comes_to_rest_with_the_slices() {
        let (t, mut moving) = (Instant::now(), Moving::default());
        let deep = plan((0..6).map(|i: u32| slice(&i.to_string(), i.checked_sub(1), WHOLE)).collect());
        moving.go_to(deep.clone(), &inks(&deep), t, true);
        let flat = plan(vec![slice("0", None, WHOLE)]);
        moving.go_to(flat.clone(), &inks(&flat), t, false);
        let half = moving.middle(t + WAY / 2);
        moving.go_to(flat.clone(), &inks(&flat), t + WAY / 2, false);
        assert_eq!(moving.middle(t + WAY / 2), half, "from where it was");
        assert!(moving.moves(t + WAY - Duration::from_millis(1)));
        assert_eq!((moving.moves(t + WAY), moving.middle(t + WAY)), (false, flat.edges[0]));
        // The middle alone is on its way too.
        moving.go_to(plan(vec![]), &[], t + WAY, true);
        moving.go_to(Plan { edges: vec![0.3, 1.0], slices: vec![] }, &[], t + WAY, false);
        assert_eq!((moving.moves(t + WAY), moving.moves(t + WAY * 2)), (true, false));
    }

    #[test]
    fn a_tree_that_comes_meanwhile_goes_on_from_where_things_are() {
        let (began, mut moving) = (Instant::now(), Moving::default());
        let two = |a: u32, more: bool| plan([vec![slice("a", None, a), slice("b", None, WHOLE - a)], if more { vec![slice("c", Some(0), a)] } else { vec![] }].concat());
        moving.go_to(two(500_000, false), &inks(&two(1, true)), began, true);
        let mut now = began;
        let mut last = shown(&moving, "a", now).arc.to;
        for (k, a) in [600_000, 300_000, 800_000, 800_000, 200_000].into_iter().enumerate() {
            let next = two(a, k % 2 == 0);
            moving.go_to(next.clone(), &inks(&next), now, false);
            assert!(near(shown(&moving, "a", now).arc.to, last), "it jumped at {k}");
            assert!(near(shown(&moving, "a", now).arc.to, shown(&moving, "b", now).arc.from));
            now += WAY / 3;
            last = shown(&moving, "a", now).arc.to;
        }
        // One that did not change is not sent anew.
        let same = two(200_000, true);
        moving.go_to(same.clone(), &inks(&same), now, false);
        assert!(!moving.moves(now + WAY * 2 / 3) && moving.gone.is_empty());
        assert_eq!(moving.pieces.len(), 3);
        // A slice that went and is back is where it was seen last.
        let less = two(200_000, false);
        moving.go_to(less.clone(), &inks(&less), now + WAY, false);
        let then = now + WAY + WAY / 4;
        let seen = shown(&moving, "c", then);
        assert!(seen.ink.a > 0.0 && seen.ink.a < 1.0);
        moving.go_to(same.clone(), &inks(&same), then, false);
        assert_eq!((shown(&moving, "c", then), moving.gone.len()), (seen, 0));
    }

    #[test]
    fn another_whole_comes_out_of_the_middle_and_what_was_there_fades() {
        let (began, mut moving) = (Instant::now(), Moving::default());
        moving.go_to(outer(), &inks(&outer()), began, false);
        let a = shown(&moving, "a", began);
        assert_eq!((a.arc.outer, a.ink.a, moving.gone.len()), (outer().edges[0], 0.0, 0));
        let other = plan(vec![slice("x", None, WHOLE)]);
        moving.go_to(other.clone(), &inks(&other), began + WAY, false);
        assert_eq!(moving.gone.len(), 4);
        assert_eq!((shown(&moving, "d", began + WAY * 2).arc, shown(&moving, "d", began + WAY * 2).ink.a), (outer().slices[3].arc, 0.0));
        moving.go_to(plan(vec![]), &[], began + WAY * 3, true);
        assert!(moving.pieces.is_empty() && moving.gone.is_empty());
        // Nothing to go by.
        moving.go_to(outer(), &inks(&outer()), began + WAY * 4, false);
        assert_eq!(moving.pieces.len(), 4);
    }

    #[test]
    fn the_others_fade_and_come_back_and_then_nothing_goes_on() {
        let (now, mut moving) = (Instant::now(), Moving::default());
        moving.go_to(outer(), &inks(&outer()), now, true);
        let on: Vec<usize> = moving.plan.line(2).collect();
        assert_eq!(on, [2, 0]);
        let step = Duration::from_millis(16);
        assert!(moving.light(Some(&on), 0.4, step, false));
        assert!(moving.pieces[1].lit < 1.0 && moving.pieces[1].lit > 0.4 && moving.pieces[0].lit == 1.0);
        let steps = (0..100).take_while(|_| moving.light(Some(&on), 0.4, step, false)).count();
        assert!(steps < 40 && moving.pieces[3].lit == 0.4, "{steps}");
        assert!(!moving.light(None, 0.4, step, true) && moving.pieces.iter().all(|p| p.lit == 1.0));
    }

    #[test]
    fn every_slice_that_has_a_size_has_an_edge() {
        let ring = |from: f32, to: f32| Arc { from, to, inner: 0.4, outer: 0.6 };
        let drawn = |arc: Arc, more: f32| arc.path(point(px(230.0), px(230.0)), 230.0, more, PathBuilder::fill()).is_some();
        for (from, to) in [(0.0, 1.0), (0.0, 0.999), (0.2, 0.7), (0.9, 0.95), (0.5, 0.5005)] {
            assert!(drawn(ring(from, to), 0.0) && drawn(ring(from, to), 2.0) && drawn(ring(from, to), -1.0), "{from} {to}");
        }
        assert!(!drawn(ring(0.5, 0.5), 0.0) && !drawn(Arc { inner: 0.6, ..ring(0.1, 0.4) }, 0.0));
        assert!(drawn(Arc { from: 0.1, to: 0.2, inner: 0.0, outer: 0.3 }, 0.0));
    }
}
