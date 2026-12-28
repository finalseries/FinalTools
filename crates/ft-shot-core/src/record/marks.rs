//! 滑鼠標示 (SC-REQ-1132, 1133): a ring where a button goes down, a trail behind
//! the pointer and the way the wheel turns, and how they look. Places are
//! physical pixels of the desktop.
use super::SECOND;
use crate::region::{DesktopRect, Point};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Left,
    Right,
    Middle,
}

impl Press {
    pub const ALL: [Self; 3] = [Self::Left, Self::Right, Self::Middle];

    /// Blue, green, red.
    pub const fn color(self) -> [u8; 3] {
        match self {
            Self::Left => [255, 122, 30],
            Self::Right => [42, 92, 242],
            Self::Middle => [92, 176, 34],
        }
    }
}

/// Which way the wheel turns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Up,
    Down,
    Left,
    Right,
}

/// How long a point of the trail is there.
const TRAIL: u64 = SECOND / 2;
/// Of a ring: how long it grows, and how long it takes to go after that.
const GROWS: u64 = SECOND * 35 / 100;
const GOES: u64 = SECOND / 4;
/// How long the way of the wheel is there, and how long it takes to go.
const TURNS: u64 = SECOND / 2;

// Logical pixels.
const RING: (f32, f32) = (7., 24.);
const LINE: f32 = 3.2;
/// The edge around everything, so that it can be seen on its own colour.
const RIM: f32 = 1.4;
const PLAIN: f32 = 4.;
const DRAGGED: f32 = 8.;
/// From the pointer to the middle of the wheel's sign, and its radius.
const ASIDE: f32 = 32.;
const SIGN: f32 = 13.;

/// Of the trail while no button is down.
const TRACE: [u8; 3] = [150, 116, 100];
const DARK: [u8; 3] = [56, 40, 32];
const WHITE: [u8; 3] = [255; 3];

#[derive(Clone, Copy, Debug)]
struct Dot {
    at: Point,
    time: u64,
    held: Option<Press>,
    /// Nothing leads here from the one before.
    first: bool,
}

#[derive(Clone, Copy, Debug)]
struct Ring {
    at: Point,
    press: Press,
    time: u64,
    released: Option<u64>,
}

/// All that is to be seen of the pointer.
#[derive(Debug)]
pub struct Marks {
    region: DesktopRect,
    scale: f32,
    trail: VecDeque<Dot>,
    away: bool,
    rings: Vec<Ring>,
    turn: Option<(Point, Way, u64)>,
    /// With whether it went down on the recorder's own windows (SC-REQ-1135).
    held: Vec<(Press, bool)>,
}

impl Marks {
    pub fn new(region: DesktopRect, dpi: u32) -> Self {
        Self {
            region,
            scale: dpi as f32 / 96.,
            trail: VecDeque::new(),
            away: true,
            rings: Vec::new(),
            turn: None,
            held: Vec::new(),
        }
    }

    pub fn moved(&mut self, at: Point, now: u64) {
        let own = self.held.iter().any(|(_, own)| *own);
        if own || !self.region.contains(at) {
            self.away = true;
            return;
        }
        if !self.away && self.trail.back().is_some_and(|last| last.at == at) {
            return;
        }
        let held = self.held.last().map(|(press, _)| *press);
        self.trail.push_back(Dot { at, time: now, held, first: self.away });
        self.away = false;
    }

    /// `own` is whether it is on a window of the recorder.
    pub fn press(&mut self, press: Press, at: Point, own: bool, now: u64) {
        self.moved(at, now);
        self.release(press, now);
        self.held.push((press, own));
        if !own && self.region.contains(at) {
            self.rings.push(Ring { at, press, time: now, released: None });
        }
    }

    pub fn release(&mut self, press: Press, now: u64) {
        self.held.retain(|(held, _)| *held != press);
        for ring in self.rings.iter_mut().filter(|ring| ring.press == press) {
            ring.released.get_or_insert(now);
        }
    }

    pub fn turned(&mut self, way: Way, at: Point, own: bool, now: u64) {
        if !own && self.region.contains(at) {
            self.turn = Some((at, way, now));
        }
    }

    /// A button can go up unseen, as over a program with more rights.
    pub fn sync(&mut self, now: u64, is_down: impl Fn(Press) -> bool) {
        for press in Press::ALL {
            if !is_down(press) {
                self.release(press, now);
            }
        }
    }

    /// Lets go of what is over. `None` if nothing is left, or else where on the
    /// desktop the rest is, all of it in the region.
    pub fn bounds(&mut self, now: u64) -> Option<DesktopRect> {
        // One that is over still leads to the next.
        while self.trail.get(1).is_some_and(|next| now >= next.time + TRAIL) || self.trail.len() == 1 && now >= self.trail[0].time + TRAIL {
            self.trail.pop_front();
        }
        self.rings.retain(|ring| ring.strength(now) > 0.);
        self.turn = self.turn.filter(|(.., time)| now < time + TURNS);
        let trail = self.trail.iter().zip(self.trail.iter().skip(1)).filter(|(_, to)| !to.first);
        let trail = trail.flat_map(|(from, to)| [from.at, to.at]).map(|at| (at, DRAGGED));
        let rings = self.rings.iter().map(|ring| (ring.at, RING.1 + LINE));
        let turn = self.turn.map(|(at, ..)| (self.beside(at), SIGN));
        let mut all: Option<DesktopRect> = None;
        for (at, radius) in trail.chain(rings).chain(turn) {
            let by = ((radius + RIM) * self.scale).ceil() as i32 + 1;
            let r = all.unwrap_or(DesktopRect { left: at.x, top: at.y, right: at.x, bottom: at.y });
            all = Some(DesktopRect {
                left: r.left.min(at.x - by),
                top: r.top.min(at.y - by),
                right: r.right.max(at.x + by),
                bottom: r.bottom.max(at.y + by),
            });
        }
        all?.intersection(self.region)
    }

    /// Where the sign of the wheel is: on the right of the pointer, if there is room.
    fn beside(&self, at: Point) -> Point {
        let aside = (ASIDE * self.scale) as i32;
        let fits = at.x + aside + (SIGN * self.scale) as i32 <= self.region.right;
        Point { x: if fits { at.x + aside } else { at.x - aside }, y: at.y }
    }

    /// This part of the desktop as premultiplied BGRA.
    pub fn paint(&self, area: DesktopRect, now: u64) -> Vec<u8> {
        let mut sheet = Sheet::new(area);
        let s = self.scale;
        let left = |time: u64| 1. - now.saturating_sub(time) as f32 / TRAIL as f32;
        let mut trail = vec![[0u8; 4]; sheet.pixels().len()];
        for (from, to) in self.trail.iter().zip(self.trail.iter().skip(1)).filter(|(_, to)| !to.first) {
            let half = if to.held.is_some() { DRAGGED } else { PLAIN } * s / 2.;
            let (a, b) = (sheet.place(from.at), sheet.place(to.at));
            let color = to.held.map_or(0, |press| press as u8 + 1);
            for (index, at) in sheet.near(a, b, half + RIM * s) {
                let (d, along) = segment(at, a, b);
                let there = left(from.time).max(0.) * (1. - along) + left(to.time).max(0.) * along;
                let (line, rim) = (byte(cover(d - half) * there), byte(cover(d - half - RIM * s) * there));
                let old = &mut trail[index];
                old[1] = old[1].max(rim);
                if line > old[0] {
                    (old[0], old[2]) = (line, color);
                }
            }
        }
        for (pixel, [line, rim, color, _]) in sheet.pixels().iter_mut().zip(trail) {
            if rim == 0 {
                continue; // Nearly all of them.
            }
            over(pixel, WHITE, f32::from(rim) / 255. * 0.7);
            let color = if color == 0 { TRACE } else { Press::ALL[usize::from(color) - 1].color() };
            over(pixel, color, f32::from(line) / 255. * 0.9);
        }
        for ring in &self.rings {
            ring.paint(&mut sheet, s, now);
        }
        if let Some((at, way, time)) = self.turn {
            let there = ((time + TURNS).saturating_sub(now) as f32 / (TURNS / 2) as f32).min(1.);
            sheet.sign(self.beside(at), way, s, there);
        }
        sheet.bytes
    }
}

impl Ring {
    fn strength(&self, now: u64) -> f32 {
        let Some(released) = self.released else { return 1. };
        1. - now.saturating_sub(released.max(self.time + GROWS)) as f32 / GOES as f32
    }

    fn paint(&self, sheet: &mut Sheet, s: f32, now: u64) {
        let there = self.strength(now).max(0.);
        let grown = (now.saturating_sub(self.time) as f32 / GROWS as f32).min(1.);
        // Fast at first.
        let grown = 1. - (1. - grown) * (1. - grown);
        let radius = (RING.0 + (RING.1 - RING.0) * grown) * s;
        let (half, rim, color) = (LINE * s / 2., RIM * s, self.press.color());
        let middle = sheet.place(self.at);
        for (index, at) in sheet.near(middle, middle, radius + half + rim) {
            let from = (at.0 - middle.0).hypot(at.1 - middle.1);
            // Not by its colour alone: one ring, two, or one with a dot.
            let shape = match self.press {
                Press::Left => (from - radius).abs() - half,
                Press::Right => ((from - radius).abs() - half).min((from - radius * 0.55).abs() - half),
                Press::Middle => ((from - radius).abs() - half).min(from - radius * 0.3),
            };
            let pixel = &mut sheet.pixels()[index];
            over(pixel, WHITE, cover(shape - rim) * there * 0.8);
            over(pixel, color, cover(shape) * there);
        }
    }
}

/// How much of a pixel lies on the inner side of an edge at this distance.
fn cover(distance: f32) -> f32 {
    (0.5 - distance).clamp(0., 1.)
}

fn byte(part: f32) -> u8 {
    (part * 255. + 0.5) as u8
}

/// How far a place is from a line between two, and how far along that is.
fn segment(at: (f32, f32), a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let long = dx * dx + dy * dy;
    let along = if long > 0. { (((at.0 - a.0) * dx + (at.1 - a.1) * dy) / long).clamp(0., 1.) } else { 0. };
    ((at.0 - a.0 - dx * along).hypot(at.1 - a.1 - dy * along), along)
}

/// Lays a colour over a premultiplied pixel.
fn over(pixel: &mut [u8; 4], [b, g, r]: [u8; 3], strength: f32) {
    if strength > 0. {
        for (under, top) in pixel.iter_mut().zip([b, g, r, 255]) {
            *under = (f32::from(*under) * (1. - strength) + f32::from(top) * strength + 0.5) as u8;
        }
    }
}

/// A part of the desktop that is drawn on.
struct Sheet {
    area: DesktopRect,
    bytes: Vec<u8>,
}

impl Sheet {
    fn new(area: DesktopRect) -> Self {
        let count = area.width() as usize * area.height() as usize;
        Self { area, bytes: vec![0; count * 4] }
    }

    fn pixels(&mut self) -> &mut [[u8; 4]] {
        self.bytes.as_chunks_mut().0
    }

    /// The middle of a pixel of the desktop.
    fn place(&self, at: Point) -> (f32, f32) {
        ((at.x - self.area.left) as f32 + 0.5, (at.y - self.area.top) as f32 + 0.5)
    }

    /// The index and the middle of each pixel that is no further than this from
    /// the line between two places, and of some more.
    fn near(&self, a: (f32, f32), b: (f32, f32), by: f32) -> impl Iterator<Item = (usize, (f32, f32))> {
        let (width, height) = (self.area.width(), self.area.height());
        let clip = |v: f32, end: i32| (v as i32).clamp(0, end) as usize;
        let across = clip(a.0.min(b.0) - by - 1., width)..clip(a.0.max(b.0) + by + 2., width);
        let down = clip(a.1.min(b.1) - by - 1., height)..clip(a.1.max(b.1) + by + 2., height);
        let place = move |x, y| (y * width as usize + x, (x as f32 + 0.5, y as f32 + 0.5));
        down.flat_map(move |y| across.clone().map(move |x| place(x, y)))
    }

    /// Two arrow heads on a dark disc.
    fn sign(&mut self, at: Point, way: Way, s: f32, there: f32) {
        let middle = self.place(at);
        for (index, at) in self.near(middle, middle, (SIGN + RIM) * s) {
            let (x, y) = ((at.0 - middle.0) / s, (at.1 - middle.1) / s);
            // As if it were up.
            let (across, ahead) = match way {
                Way::Up => (x, -y),
                Way::Down => (x, y),
                Way::Left => (y, -x),
                Way::Right => (y, x),
            };
            let disc = (x.hypot(y) - SIGN) * s;
            let head = |tip: f32| segment((across.abs(), ahead), (0., tip), (5., tip - 5.)).0;
            let heads = (head(6.5).min(head(0.5)) - 1.1) * s;
            let pixel = &mut self.pixels()[index];
            over(pixel, WHITE, cover(disc - RIM * s) * there * 0.7);
            over(pixel, DARK, cover(disc) * there);
            over(pixel, WHITE, cover(heads) * there);
        }
    }
}
