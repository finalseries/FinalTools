//! The light around a pin that has just come. A pin lies exactly over what it is
//! a picture of, so without the light nothing on the screen would change.
use super::{geometry::DisplayLayout, PinView};
use crate::region::DesktopRect;

/// How long it stays around a pin that nobody touches.
pub const LASTS_MS: u64 = 10_000;
/// Between two pictures of a light that changes.
pub const FRAME_MS: u64 = 30;
const BREATH_MS: u64 = 900;
const BREATHS: u64 = 3;
const FADE_MS: u64 = 600;
const DIMMEST: f64 = 60.0;

/// How far the light reaches and how wide its solid line is, at 96 DPI.
const REACH: i32 = 16;
const LINE: i32 = 3;

/// How strong the light is and whether it is changing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Light {
    pub strength: u8,
    pub moves: bool,
}

/// The light `age` milliseconds after it came on, None once it is over. It
/// breathes, stands and fades. With `still` it only stands.
pub fn light(age: u64, still: bool) -> Option<Light> {
    let left = LASTS_MS.checked_sub(age).filter(|&left| left > 0)?;
    let of = |strength: f64, moves| Light {
        strength: strength.round() as u8,
        moves,
    };
    Some(if still {
        of(255.0, false)
    } else if age < BREATHS * BREATH_MS {
        let turn = std::f64::consts::TAU * age as f64 / BREATH_MS as f64;
        of(DIMMEST + (255.0 - DIMMEST) * (0.5 + 0.5 * turn.cos()), true)
    } else if left < FADE_MS {
        of(255.0 * left as f64 / FADE_MS as f64, true)
    } else {
        of(255.0, false)
    })
}

/// Where the light of one pin is. It starts at `edge` and goes away from the
/// pin. On a side without room for that, as with a picture of a whole screen,
/// it starts at the edge of the screen and goes over the pin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glow {
    edge: DesktopRect,
    reach: i32,
    line: i32,
    left_in: bool,
    top_in: bool,
    right_in: bool,
    bottom_in: bool,
}

impl Glow {
    /// None for a pin that is on no screen.
    pub fn around(view: &PinView, border_px: i32, layout: &DisplayLayout) -> Option<Self> {
        let content = view.content_rect();
        let shown = |r: DesktopRect| {
            r.intersection(content)
                .map_or(0, |r| i64::from(r.width()) * i64::from(r.height()))
        };
        let screen = layout.monitors().iter().max_by_key(|m| shown(m.monitor))?;
        let room = if screen.monitor.intersection(content) == Some(content) {
            screen.monitor
        } else {
            layout.bounds()
        };
        let outer = view.outer_rect(border_px);
        let px = |n: i32| ((screen.dpi as i32 * n + 48) / 96).max(1);
        let reach = px(REACH);
        Some(Self {
            edge: outer.intersection(room)?,
            reach,
            line: px(LINE),
            left_in: outer.left.saturating_sub(reach) < room.left,
            top_in: outer.top.saturating_sub(reach) < room.top,
            right_in: outer.right.saturating_add(reach) > room.right,
            bottom_in: outer.bottom.saturating_add(reach) > room.bottom,
        })
    }

    /// Top, bottom, left and right. They do not overlap. The middle of the pin
    /// is in none of them, and one that would be empty is left out.
    pub fn strips(&self) -> Vec<DesktopRect> {
        let e = self.edge;
        // The way out on a side with room, and the way in on the others.
        let side = |inside: bool, half: i32| {
            if inside {
                (0, self.reach.min(half))
            } else {
                (self.reach, 0)
            }
        };
        let (left_out, left) = side(self.left_in, e.width() / 2);
        let (right_out, right) = side(self.right_in, e.width() / 2);
        let (top_out, top) = side(self.top_in, e.height() / 2);
        let (bottom_out, bottom) = side(self.bottom_in, e.height() / 2);
        let all = DesktopRect {
            left: e.left - left_out,
            top: e.top - top_out,
            right: e.right + right_out,
            bottom: e.bottom + bottom_out,
        };
        let inner = DesktopRect {
            left: e.left + left,
            top: e.top + top,
            right: e.right - right,
            bottom: e.bottom - bottom,
        };
        let mut strips = vec![
            DesktopRect {
                bottom: inner.top,
                ..all
            },
            DesktopRect {
                top: inner.bottom,
                ..all
            },
            DesktopRect {
                right: inner.left,
                top: inner.top,
                bottom: inner.bottom,
                ..all
            },
            DesktopRect {
                left: inner.right,
                top: inner.top,
                bottom: inner.bottom,
                ..all
            },
        ];
        strips.retain(|r| r.left < r.right && r.top < r.bottom);
        strips
    }

    /// How opaque the light is at a pixel.
    pub fn alpha(&self, x: i32, y: i32) -> u8 {
        let e = self.edge;
        // From 1 on, for the first pixel beyond an edge.
        let beyond = |p: i32, start: i32, end: i32| (start - p).max(p - end + 1).max(0);
        let (dx, dy) = (beyond(x, e.left, e.right), beyond(y, e.top, e.bottom));
        let distance = if dx > 0 || dy > 0 {
            f64::from(dx).hypot(f64::from(dy))
        } else {
            let sides = [
                (self.left_in, x - e.left),
                (self.top_in, y - e.top),
                (self.right_in, e.right - 1 - x),
                (self.bottom_in, e.bottom - 1 - y),
            ];
            match sides.iter().filter(|s| s.0).map(|s| s.1).min() {
                Some(depth) => f64::from(depth + 1),
                None => return 0,
            }
        };
        let (line, reach) = (f64::from(self.line), f64::from(self.reach));
        if distance <= line {
            return 255;
        }
        let left = (1.0 - (distance - line) / (reach - line)).max(0.0);
        (170.0 * left * left).round() as u8
    }
}
