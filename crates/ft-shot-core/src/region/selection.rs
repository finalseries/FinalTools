use super::{
    detect::{beyond_click, size, Edge, Edges, TopLevel, Windows},
    DesktopRect, Layout, Point,
};
use crate::settings::Selection;
use std::collections::TryReserveError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Capture(Selection),
    Ocr,
    /// 錄屏: nothing is taken from the frozen picture but the region.
    Record,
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
    Record,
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
    /// The button is down, but this can still become a click. Holds what was
    /// marked at the press, whatever lies under the cursor by now.
    Pressed {
        start: Point,
        candidate: DesktopRect,
    },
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
    windows: Option<Windows>,
    /// Chosen with the wheel instead of the smallest level under the cursor,
    /// and the window it was chosen in.
    level: Option<(Option<usize>, DesktopRect)>,
    phase: Phase,
    rect: Option<DesktopRect>,
    locked: bool,
}

impl Region {
    pub fn new(layout: Layout, purpose: Purpose) -> Self {
        Self {
            layout,
            purpose,
            windows: None,
            level: None,
            phase: Phase::Empty,
            rect: None,
            locked: false,
        }
    }

    /// Window detection is on for this capture: clicks pick a window and
    /// dragged edges snap. `front_to_back` holds detectable windows and
    /// backdrops only.
    pub fn with_windows(
        layout: Layout,
        purpose: Purpose,
        front_to_back: &[TopLevel],
    ) -> Result<Self, TryReserveError> {
        let windows = Windows::new(&layout, front_to_back)?;
        Ok(Self {
            windows: Some(windows),
            ..Self::new(layout, purpose)
        })
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }
    pub fn rect(&self) -> Option<DesktopRect> {
        self.rect
    }
    pub fn dragging(&self) -> bool {
        matches!(
            self.phase,
            Phase::Pressed { .. } | Phase::Drawing(_) | Phase::Adjusting { .. }
        )
    }

    /// The area to mark, which a click would select. Never a selection yet.
    pub fn candidate(&self, cursor: Point) -> Option<DesktopRect> {
        match self.phase {
            Phase::Empty => self.under(cursor),
            Phase::Pressed { candidate, .. } => Some(candidate),
            _ => None,
        }
    }

    fn under(&self, p: Point) -> Option<DesktopRect> {
        let windows = self.windows.as_ref()?;
        let levels = windows.levels(&self.layout, p);
        // It stays when something better was found in its place since.
        let chosen = self.level.filter(|(window, r)| {
            levels.contains(r) || r.contains(p) && *window == windows.front(p)
        });
        chosen.map(|(_, r)| r).or(levels.first().copied())
    }

    /// Whether windows, and what is in them, can be picked.
    pub fn detects(&self) -> bool {
        self.windows.is_some()
    }

    /// The boxes that were found in the picture, the smallest first.
    pub fn set_boxes(&mut self, smallest_first: Vec<DesktopRect>) {
        if let Some(windows) = &mut self.windows {
            windows.set_boxes(&self.layout, smallest_first);
        }
    }

    /// Where the controls of a window are, as its program tells. `window` is
    /// its place in the list that `with_windows` was given.
    pub fn set_controls(&mut self, window: usize, told: &[DesktopRect]) {
        if let Some(windows) = &mut self.windows {
            windows.set_controls(&self.layout, window, told);
        }
    }

    /// One level out or in, for as long as the cursor stays inside of it.
    pub fn change_level(&mut self, cursor: Point, out: bool) {
        if !matches!(self.phase, Phase::Empty) {
            return;
        }
        let (Some(windows), Some(now)) = (&self.windows, self.under(cursor)) else {
            return;
        };
        let levels = windows.levels(&self.layout, cursor);
        let next = match levels.iter().position(|r| *r == now) {
            Some(at) if out => levels.get(at + 1),
            Some(at) => levels.get(at.saturating_sub(1)),
            // Chosen before something took its place.
            None if out => levels.iter().find(|r| size(**r) > size(now)),
            None => levels.iter().rev().find(|r| size(**r) < size(now)),
        };
        let next = next.copied().unwrap_or(now);
        self.level = Some((windows.front(cursor), next));
    }

    /// The cursor is here now. A chosen level ends where its box does.
    pub fn hover(&mut self, cursor: Point) {
        if self.level.is_some_and(|(_, r)| !r.contains(cursor)) {
            self.level = None;
        }
    }

    pub fn reset(&mut self) {
        self.level = None;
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
                        self.hover(p);
                        self.under(p)
                            .map_or(Phase::Drawing(p), |candidate| Phase::Pressed {
                                start: p,
                                candidate,
                            })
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
                        if let Phase::Pressed { candidate, .. } = self.phase {
                            self.rect = Some(candidate);
                            return self.complete();
                        }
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
            Purpose::Record => {
                self.lock();
                Effect::Record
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
        if let Phase::Pressed { start, .. } = self.phase {
            if !beyond_click(&self.layout, start, p) {
                return;
            }
            self.phase = Phase::Drawing(start);
        }
        let bounds = self.layout.bounds();
        let rect = match self.phase {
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
        self.rect = rect.map(|r| self.snap(r, p));
    }

    /// Starts from the unsnapped rectangle every time, so nothing sticks. An
    /// axis without any travel since the press has no moving edge.
    fn snap(&self, r: DesktopRect, p: Point) -> DesktopRect {
        let Some(windows) = &self.windows else {
            return r;
        };
        let (start, fixed) = match self.phase {
            Phase::Drawing(start) => {
                let a = self.layout.grid(start);
                (start, (Some(a.x), Some(a.y)))
            }
            Phase::Adjusting {
                start,
                hit: Hit::Interior,
                ..
            } => {
                let axes = (p.x != start.x, p.y != start.y);
                let (dx, dy) = windows.snap_move(&self.layout, p, r, axes);
                return translate(r, self.layout.bounds(), dx, dy);
            }
            Phase::Adjusting {
                start,
                original,
                hit,
            } => (start, fixed_edges(original, hit)),
            _ => return r,
        };
        let moving = |travel, fixed: Option<i32>, low| match fixed {
            Some(fixed) if travel && low == fixed => Edge::High,
            Some(_) if travel => Edge::Low,
            _ => Edge::None,
        };
        let edges = Edges {
            x: moving(p.x != start.x, fixed.0, r.left),
            y: moving(p.y != start.y, fixed.1, r.top),
        };
        windows.snap_edges(&self.layout, p, r, edges)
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

/// The edges opposite the grabbed ones. They stay put through a flip.
fn fixed_edges(r: DesktopRect, hit: Hit) -> (Option<i32>, Option<i32>) {
    use Hit::*;
    let x = match hit {
        TopLeft | Left | BottomLeft => Some(r.right),
        TopRight | Right | BottomRight => Some(r.left),
        _ => None,
    };
    let y = match hit {
        TopLeft | Top | TopRight => Some(r.bottom),
        BottomLeft | Bottom | BottomRight => Some(r.top),
        _ => None,
    };
    (x, y)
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
