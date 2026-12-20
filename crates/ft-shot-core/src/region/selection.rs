use super::{DesktopRect, Layout, Point};
use crate::settings::Selection;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Capture(Selection),
    Ocr,
}

/// Inputs owned by the annotation and text tools.
#[derive(Clone, Copy, Debug, Default)]
pub struct Marks {
    pub locked: bool,
    pub text_editing: bool,
    pub composing: bool,
    pub tool_selected: bool,
    pub unexported: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Up,
    Right,
    Down,
}

#[derive(Clone, Copy, Debug)]
pub enum Input {
    Down(Point),
    Move(Point),
    Up(Point),
    CaptureLost,
    Arrow { direction: Direction, shift: bool },
    SelectAll(Point),
    Enter,
    DoubleClick(Point),
    Escape,
    Cancel,
}

/// Only a request. The overlay stays open until the caller succeeds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    Selected(Selection),
    Recognize,
    ConfirmDiscard,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Outside,
    Interior,
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

fn hit_axis(p: i32, lo: i32, hi: i32, radius: i32) -> Option<i32> {
    let near = (p - lo).abs();
    let far = (p - (hi - 1)).abs();
    if near.min(far) <= radius {
        Some(if near < far || (near == far && p < hi) {
            -1
        } else {
            1
        })
    } else if (lo..hi).contains(&p) {
        Some(0)
    } else {
        None
    }
}

fn hit_test(r: DesktopRect, p: Point, dpi: u32) -> Hit {
    // Keep a move target even when opposing handles cover the whole selection.
    if p.x == r.left + r.width() / 2 && p.y == r.top + r.height() / 2 {
        return Hit::Interior;
    }
    let radius = ((u64::from(dpi) * 4 + 48) / 96) as i32;
    match (
        hit_axis(p.x, r.left, r.right, radius),
        hit_axis(p.y, r.top, r.bottom, radius),
    ) {
        (Some(-1), Some(-1)) => Hit::TopLeft,
        (Some(1), Some(-1)) => Hit::TopRight,
        (Some(-1), Some(1)) => Hit::BottomLeft,
        (Some(1), Some(1)) => Hit::BottomRight,
        (Some(-1), Some(0)) => Hit::Left,
        (Some(1), Some(0)) => Hit::Right,
        (Some(0), Some(-1)) => Hit::Top,
        (Some(0), Some(1)) => Hit::Bottom,
        (Some(0), Some(0)) => Hit::Interior,
        _ => Hit::Outside,
    }
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    Empty,
    Drawing(Point),
    Ready,
    Adjusting {
        start: Point,
        original: DesktopRect,
        hit: Hit,
    },
}

pub struct Region {
    layout: Layout,
    purpose: Purpose,
    phase: Phase,
    rect: Option<DesktopRect>,
    locked: bool,
}

impl Region {
    pub fn new(layout: Layout, purpose: Purpose) -> Self {
        Self {
            layout,
            purpose,
            phase: Phase::Empty,
            rect: None,
            locked: false,
        }
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }
    pub fn rect(&self) -> Option<DesktopRect> {
        self.rect
    }
    pub fn dragging(&self) -> bool {
        matches!(self.phase, Phase::Drawing(_) | Phase::Adjusting { .. })
    }

    pub fn reset(&mut self) {
        self.phase = Phase::Empty;
        self.rect = None;
        self.locked = false;
    }

    pub fn lock(&mut self) {
        if self.rect.is_some() {
            self.phase = Phase::Ready;
            self.locked = true;
        }
    }

    pub fn aiming(&self, marks: Marks) -> bool {
        !self.locked
            && !marks.locked
            && !marks.tool_selected
            && !marks.text_editing
            && !marks.composing
            && !matches!(
                self.phase,
                Phase::Ready
                    | Phase::Adjusting {
                        hit: Hit::Interior,
                        ..
                    }
            )
    }

    pub fn hit(&self, p: Point) -> Hit {
        match (self.rect, self.layout.at(p)) {
            (Some(r), Some(m)) => hit_test(r, p, m.dpi),
            _ => Hit::Outside,
        }
    }

    pub fn input(&mut self, input: Input, marks: Marks) -> Effect {
        let editing = marks.text_editing || marks.composing;
        let movable = !self.locked && !marks.locked && !editing;
        match input {
            Input::Escape if editing => (),
            Input::Escape | Input::Cancel => {
                return if marks.unexported {
                    Effect::ConfirmDiscard
                } else {
                    Effect::Close
                };
            }
            Input::Enter if !editing => return self.copy(),
            Input::DoubleClick(p)
                if !editing && !marks.tool_selected && self.rect.is_some_and(|r| r.contains(p)) =>
            {
                return self.copy();
            }
            Input::SelectAll(p) if movable => {
                if let Some(m) = self.layout.at(p) {
                    self.rect = Some(m.rect);
                    return self.complete();
                }
            }
            Input::Arrow { direction, shift } if movable && matches!(self.phase, Phase::Ready) => {
                let bounds = self.layout.bounds();
                self.rect = self.rect.map(|r| nudge(r, bounds, direction, shift));
            }
            Input::Down(p) if movable && !self.dragging() => {
                self.phase = match (self.rect, self.hit(p)) {
                    (None, _) | (_, Hit::Outside) => {
                        self.rect = None;
                        Phase::Drawing(p)
                    }
                    (Some(original), hit) => Phase::Adjusting {
                        start: p,
                        original,
                        hit,
                    },
                };
            }
            Input::Move(p) if movable => self.drag(p),
            Input::Up(_) | Input::CaptureLost if self.dragging() => {
                if let Input::Up(p) = input {
                    if movable {
                        self.drag(p);
                    }
                }
                if self.rect.is_none() {
                    self.reset();
                } else if matches!(self.phase, Phase::Drawing(_)) {
                    return self.complete();
                } else {
                    self.phase = Phase::Ready;
                }
            }
            _ => (),
        }
        Effect::None
    }

    fn complete(&mut self) -> Effect {
        self.phase = Phase::Ready;
        match self.purpose {
            Purpose::Capture(action) => Effect::Selected(action),
            Purpose::Ocr => {
                self.lock();
                Effect::Recognize
            }
        }
    }

    fn copy(&self) -> Effect {
        if self.rect.is_some() && matches!(self.purpose, Purpose::Capture(_)) {
            Effect::Selected(Selection::Copy)
        } else {
            Effect::None
        }
    }

    fn drag(&mut self, p: Point) {
        let bounds = self.layout.bounds();
        self.rect = match self.phase {
            // Crossing the end of a shared seam can change grid snapping
            // on the stationary axis. A straight line still has zero area.
            Phase::Drawing(start) if start.x == p.x || start.y == p.y => None,
            Phase::Drawing(start) => {
                let a = self.layout.grid(start);
                let b = self.layout.grid(p);
                DesktopRect {
                    left: a.x.min(b.x),
                    top: a.y.min(b.y),
                    right: a.x.max(b.x),
                    bottom: a.y.max(b.y),
                }
                .nonempty()
            }
            Phase::Adjusting {
                start,
                original,
                hit: Hit::Interior,
            } => {
                let delta = bounds.clamp(p);
                Some(translate(
                    original,
                    bounds,
                    delta.x - start.x,
                    delta.y - start.y,
                ))
            }
            Phase::Adjusting {
                start,
                original,
                hit,
            } => Some(resize(original, &self.layout, hit, start, p)),
            _ => return,
        };
    }
}

fn translate(r: DesktopRect, bounds: DesktopRect, dx: i32, dy: i32) -> DesktopRect {
    let dx = dx.clamp(bounds.left - r.left, bounds.right - r.right);
    let dy = dy.clamp(bounds.top - r.top, bounds.bottom - r.bottom);
    DesktopRect {
        left: r.left + dx,
        top: r.top + dy,
        right: r.right + dx,
        bottom: r.bottom + dy,
    }
}

fn nudge(
    mut r: DesktopRect,
    bounds: DesktopRect,
    direction: Direction,
    shift: bool,
) -> DesktopRect {
    let (dx, dy) = match direction {
        Direction::Left => (-1, 0),
        Direction::Up => (0, -1),
        Direction::Right => (1, 0),
        Direction::Down => (0, 1),
    };
    if !shift {
        return translate(r, bounds, dx, dy);
    }
    r.right = (r.right + dx).clamp(r.left + 1, bounds.right);
    r.bottom = (r.bottom + dy).clamp(r.top + 1, bounds.bottom);
    r
}

// Track the original moving edge so grabbing anywhere on a handle doesn't
// jump. Keep the opposite edge fixed through a flip, even at coincidence.
fn span(fixed: i32, moving: i32, target: i32, min: i32, max: i32) -> (i32, i32) {
    let mut end = target.clamp(min, max);
    if end == fixed {
        end += (moving - fixed).signum();
    }
    (fixed.min(end), fixed.max(end))
}

fn resize(mut r: DesktopRect, layout: &Layout, hit: Hit, start: Point, p: Point) -> DesktopRect {
    use Hit::*;
    let b = layout.bounds();
    let a = layout.grid(start);
    let end = layout.grid(p);
    // At an exposed screen edge the pointer cannot travel any further.
    // Drop the grab offset there, even on a monitor short of the desktop edge.
    fn target(edge: i32, stationary: bool, origin: i32, grid: i32, snap: bool) -> i32 {
        if stationary {
            edge
        } else if snap {
            grid
        } else {
            edge + grid - origin
        }
    }
    let monitor = layout.at(p);
    let snap_x = end.x != p.x
        || end.x == b.left
        || monitor
            .is_some_and(|m| p.x == m.rect.left && layout.at(Point { x: p.x - 1, ..p }).is_none());
    let snap_y = end.y != p.y
        || end.y == b.top
        || monitor
            .is_some_and(|m| p.y == m.rect.top && layout.at(Point { y: p.y - 1, ..p }).is_none());
    let x = |edge| target(edge, start.x == p.x, a.x, end.x, snap_x);
    let y = |edge| target(edge, start.y == p.y, a.y, end.y, snap_y);
    (r.left, r.right) = match hit {
        TopLeft | Left | BottomLeft => span(r.right, r.left, x(r.left), b.left, b.right),
        TopRight | Right | BottomRight => span(r.left, r.right, x(r.right), b.left, b.right),
        _ => (r.left, r.right),
    };
    (r.top, r.bottom) = match hit {
        TopLeft | Top | TopRight => span(r.bottom, r.top, y(r.top), b.top, b.bottom),
        BottomLeft | Bottom | BottomRight => span(r.top, r.bottom, y(r.bottom), b.top, b.bottom),
        _ => (r.top, r.bottom),
    };
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_keeps_one_pixel_and_can_flip_at_both_extremes() {
        for fixed in -5..=5 {
            for moving in -5..=5 {
                if moving == fixed {
                    continue;
                }
                for target in -10..=10 {
                    let (lo, hi) = span(fixed, moving, target, -5, 5);
                    assert!(-5 <= lo && lo < hi && hi <= 5);
                    assert!(lo == fixed || hi == fixed);
                    if target == fixed {
                        assert_eq!(hi - lo, 1);
                    }
                }
            }
        }
    }
}
