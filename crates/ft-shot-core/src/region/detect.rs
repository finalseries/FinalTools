//! Top-level windows as they were when the capture was triggered. Rectangles
//! only: no handle, title or program ever reaches this module. Nothing here
//! implements Debug, so a window list cannot end up in a log.
use super::{DesktopRect, Layout, Monitor, Point};
use std::{collections::TryReserveError, iter::once};

const CLICK: i64 = 3;
const SNAP: i32 = 5;
const SMALLEST: i32 = 3;

/// What the platform reports about one window. Read once, never stored.
#[derive(Clone, Copy)]
pub struct Traits {
    pub visible: bool,
    pub minimized: bool,
    pub cloaked: bool,
    pub layered: bool,
    pub transparent: bool,
    /// Opacity of the whole layered window, if the system knows it.
    pub alpha: Option<u8>,
}

impl Traits {
    // Mouse events pass through a layered window that is also transparent,
    // and through areas whose alpha is zero.
    // https://learn.microsoft.com/windows/win32/winmsg/window-features#layered-windows
    fn click_through(self) -> bool {
        self.layered && (self.transparent || self.alpha == Some(0))
    }

    /// Whether the window is on screen and takes clicks.
    pub fn present(self) -> bool {
        self.visible && !self.minimized && !self.cloaked && !self.click_through()
    }
}

/// `frame` is the visible frame before any clipping.
pub fn detectable(traits: Traits, frame: DesktopRect) -> bool {
    traits.present() && frame.width() >= SMALLEST && frame.height() >= SMALLEST
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Window {
        maximized: bool,
    },
    /// The wallpaper and the desktop icons.
    Backdrop,
}

#[derive(Clone, Copy)]
pub struct TopLevel {
    pub frame: DesktopRect,
    pub kind: Kind,
}

/// Immutable for the whole capture, so later window changes have no effect.
/// Every method takes the layout that built it. `Region` keeps the two together.
pub(super) struct Windows {
    // Front to back.
    list: Vec<(DesktopRect, Kind)>,
    // What can be seen inside them, the smallest first.
    boxes: Vec<DesktopRect>,
    // Grid lines, sorted and unique.
    xs: Vec<i32>,
    ys: Vec<i32>,
}

impl Windows {
    pub(super) fn new(
        layout: &Layout,
        front_to_back: &[TopLevel],
    ) -> Result<Self, TryReserveError> {
        let mut list: Vec<(DesktopRect, Kind)> = Vec::new();
        list.try_reserve_exact(front_to_back.len())?;
        for window in front_to_back {
            let Some(rect) = clip(layout, window) else {
                continue;
            };
            if !under_backdrops(layout, &list, rect) {
                list.push((rect, window.kind));
            }
        }
        let edges = || {
            list.iter()
                .filter(|(_, kind)| *kind != Kind::Backdrop)
                .map(|(r, _)| *r)
                .chain(layout.monitors().iter().map(|m| m.rect))
        };
        let lines = |of: fn(DesktopRect) -> [i32; 2]| -> Result<Vec<i32>, TryReserveError> {
            let mut lines = Vec::new();
            lines.try_reserve_exact(2 * (list.len() + layout.monitors().len()))?;
            lines.extend(edges().flat_map(of));
            lines.sort_unstable();
            lines.dedup();
            Ok(lines)
        };
        let xs = lines(|r| [r.left, r.right])?;
        let ys = lines(|r| [r.top, r.bottom])?;
        Ok(Self {
            list,
            boxes: Vec::new(),
            xs,
            ys,
        })
    }

    /// Found later than the windows, which are there from the first frame on.
    pub(super) fn set_boxes(&mut self, smallest_first: Vec<DesktopRect>) {
        self.boxes = smallest_first;
    }

    /// Everything a click here can mean, from the smallest box in the front
    /// window to the window itself and the whole monitor.
    pub(super) fn levels(&self, layout: &Layout, p: Point) -> Vec<DesktopRect> {
        let Some(monitor) = layout.at(p) else {
            return Vec::new();
        };
        let front = self.list.iter().find(|(r, _)| r.contains(p));
        let mut levels = Vec::new();
        // The wallpaper is a picture, not an interface.
        if let Some(&(window, Kind::Window { .. })) = front {
            // The frame of a window is not one more level.
            let edge = reach(layout, p);
            let same = |r: DesktopRect| {
                [
                    (r.left, window.left),
                    (r.top, window.top),
                    (r.right, window.right),
                    (r.bottom, window.bottom),
                ]
                .into_iter()
                .all(|(a, b)| (a - b).abs() <= edge)
            };
            let boxes = self.boxes.iter().copied();
            levels.extend(
                boxes.filter(|r| r.contains(p) && r.intersection(window) == Some(*r) && !same(*r)),
            );
            levels.push(window);
        }
        if levels.last() != Some(&monitor.rect) {
            levels.push(monitor.rect);
        }
        levels
    }

    /// Align the edges that `moving` marks. Every other edge stays put.
    pub(super) fn snap_edges(
        &self,
        layout: &Layout,
        cursor: Point,
        r: DesktopRect,
        moving: Edges,
    ) -> DesktopRect {
        let reach = reach(layout, cursor);
        let (left, right) = snap_edge(&self.xs, reach, (r.left, r.right), moving.x);
        let (top, bottom) = snap_edge(&self.ys, reach, (r.top, r.bottom), moving.y);
        DesktopRect {
            left,
            top,
            right,
            bottom,
        }
    }

    /// How far to shift a selection that moves as a whole along `x` and `y`.
    pub(super) fn snap_move(
        &self,
        layout: &Layout,
        cursor: Point,
        r: DesktopRect,
        (x, y): (bool, bool),
    ) -> (i32, i32) {
        let reach = reach(layout, cursor);
        let shift = |moves, lines, lo, hi| {
            if moves {
                snap_pair(lines, reach, lo, hi)
            } else {
                0
            }
        };
        (
            shift(x, &self.xs, r.left, r.right),
            shift(y, &self.ys, r.top, r.bottom),
        )
    }
}

/// The edge that follows the cursor on each axis.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Edge {
    None,
    Low,
    High,
}

#[derive(Clone, Copy)]
pub(super) struct Edges {
    pub x: Edge,
    pub y: Edge,
}

// A maximized window extends past its monitor. That is the monitor it
// overlaps most, by the same definition as MonitorFromWindow.
// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-monitorfromwindow
fn clip(layout: &Layout, window: &TopLevel) -> Option<DesktopRect> {
    let frame = window.frame;
    if window.kind == (Kind::Window { maximized: true }) {
        let area = |r: DesktopRect| i64::from(r.width()) * i64::from(r.height());
        return layout
            .monitors()
            .iter()
            .filter_map(|m| m.rect.intersection(frame))
            .max_by_key(|&r| area(r));
    }
    frame.intersection(layout.bounds())
}

/// "Show desktop" raises the backdrop, which can be one window per monitor.
/// What they cover together is not on screen. A window behind other windows
/// is not on screen either, but still counts.
fn under_backdrops(layout: &Layout, above: &[(DesktopRect, Kind)], rect: DesktopRect) -> bool {
    let backdrops = || {
        let all = above.iter().filter(|(_, kind)| *kind == Kind::Backdrop);
        all.map(|(r, _)| *r)
    };
    // From any uncovered point, going left and up ends at one of these.
    let uncovered = |part: DesktopRect| {
        let mut xs = once(part.left).chain(backdrops().map(|r| r.right));
        xs.any(|x| {
            let mut ys = once(part.top).chain(backdrops().map(|r| r.bottom));
            ys.any(|y| {
                let p = Point { x, y };
                part.contains(p) && !backdrops().any(|r| r.contains(p))
            })
        })
    };
    // Gaps between monitors show nothing, so only the parts on them matter.
    let mut parts = layout
        .monitors()
        .iter()
        .filter_map(|m| m.rect.intersection(rect));
    backdrops().any(|r| r.intersection(rect).is_some()) && !parts.any(uncovered)
}

/// Whether the pointer has left the click tolerance of a press, in logical
/// pixels of the monitor where the button went down.
pub(super) fn beyond_click(layout: &Layout, start: Point, p: Point) -> bool {
    let limit = CLICK * i64::from(nearest(layout, start).dpi);
    [(start.x, p.x), (start.y, p.y)]
        .into_iter()
        .any(|(a, b)| i64::from(a.abs_diff(b)) * 96 > limit)
}

fn reach(layout: &Layout, cursor: Point) -> i32 {
    SNAP * nearest(layout, cursor).dpi as i32 / 96
}

// During mouse capture the cursor can report a point outside every monitor.
fn nearest(layout: &Layout, p: Point) -> Monitor {
    let distance = |m: &Monitor| {
        let r = m.rect;
        let x = i64::from(p.x.clamp(r.left, r.right - 1).abs_diff(p.x));
        let y = i64::from(p.y.clamp(r.top, r.bottom - 1).abs_diff(p.y));
        x * x + y * y
    };
    *layout
        .monitors()
        .iter()
        .min_by_key(|m| distance(m))
        .expect("nonempty layout")
}

/// The closest line on each side. Both are the same line at distance zero.
fn around(lines: &[i32], at: i32) -> [Option<i32>; 2] {
    let i = lines.partition_point(|&line| line < at);
    let after = lines.get(i).copied();
    let before = match after {
        Some(line) if line == at => after,
        _ => i.checked_sub(1).map(|i| lines[i]),
    };
    [before, after]
}

fn snap_edge(lines: &[i32], reach: i32, (lo, hi): (i32, i32), moving: Edge) -> (i32, i32) {
    let at = match moving {
        Edge::None => return (lo, hi),
        Edge::Low => lo,
        Edge::High => hi,
    };
    // At equal distance, prefer the line that leaves the larger selection.
    let line = around(lines, at)
        .into_iter()
        .flatten()
        .min_by_key(|&line| (line.abs_diff(at), (line < at) != (moving == Edge::Low)))
        .filter(|line| line.abs_diff(at) <= reach as u32);
    // Never closer than one pixel to the fixed edge, and never past it.
    match (line, moving) {
        (Some(line), Edge::Low) if line < hi => (line, hi),
        (Some(line), Edge::High) if line > lo => (lo, line),
        _ => (lo, hi),
    }
}

fn snap_pair(lines: &[i32], reach: i32, lo: i32, hi: i32) -> i32 {
    // The first minimum wins, so ties go to the low edge and the low line.
    [lo, hi]
        .into_iter()
        .flat_map(|at| around(lines, at).into_iter().flatten().map(move |l| l - at))
        .min_by_key(|shift| shift.abs())
        .filter(|shift| shift.abs() <= reach)
        .unwrap_or(0)
}
