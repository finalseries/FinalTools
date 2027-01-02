//! Top-level windows as they were when the capture was triggered. Rectangles
//! only: no handle, title or program ever reaches this module. Nothing here
//! implements Debug, so a window list cannot end up in a log.
use super::{DesktopRect, Layout, Monitor, Point};
use std::{
    collections::{BTreeSet, TryReserveError},
    iter::once,
};

const CLICK: i64 = 3;
const SNAP: i32 = 5;
const SMALLEST: i32 = 3;
/// The smallest control, and how far apart two areas may be that count as one
/// level, in logical pixels.
const CONTROL: (i32, i32) = (28, 18);
const SAME: i32 = 3;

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
    // One for each of them.
    controls: Vec<Controls>,
    // What can be seen inside them, the smallest first.
    boxes: Vec<DesktopRect>,
    // Grid lines, sorted and unique.
    xs: Vec<i32>,
    ys: Vec<i32>,
}

/// Where the program of a window says that its controls are.
struct Controls {
    /// The place of the window in the list that `Windows::new` was given.
    window: usize,
    /// Inside the window and large enough, each level once, the smallest first.
    told: Vec<DesktopRect>,
    /// Those without a box that is the same level.
    shown: Vec<DesktopRect>,
}

impl Windows {
    pub(super) fn new(
        layout: &Layout,
        front_to_back: &[TopLevel],
    ) -> Result<Self, TryReserveError> {
        let mut list: Vec<(DesktopRect, Kind)> = Vec::new();
        list.try_reserve_exact(front_to_back.len())?;
        let mut controls = Vec::new();
        controls.try_reserve_exact(front_to_back.len())?;
        for (i, window) in front_to_back.iter().enumerate() {
            let Some(rect) = clip(layout, window) else {
                continue;
            };
            if !under_backdrops(layout, &list, rect) {
                list.push((rect, window.kind));
                controls.push(Controls {
                    window: i,
                    told: Vec::new(),
                    shown: Vec::new(),
                });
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
            controls,
            boxes: Vec::new(),
            xs,
            ys,
        })
    }

    /// Found later than the windows, which are there from the first frame on.
    pub(super) fn set_boxes(&mut self, layout: &Layout, smallest_first: Vec<DesktopRect>) {
        self.boxes = smallest_first;
        for i in 0..self.list.len() {
            self.compare(layout, i);
        }
    }

    /// What the program of one window told about its controls, in place of
    /// what it told before.
    pub(super) fn set_controls(&mut self, layout: &Layout, window: usize, told: &[DesktopRect]) {
        let Some(i) = self.controls.iter().position(|c| c.window == window) else {
            return;
        };
        let (range, Kind::Window { .. }) = self.list[i] else {
            return;
        };
        let large = |r: &DesktopRect| {
            let dpi = dpi(layout, *r);
            r.width() * 96 >= CONTROL.0 * dpi && r.height() * 96 >= CONTROL.1 * dpi
        };
        let mut told: Vec<_> = told
            .iter()
            .filter_map(|r| r.intersection(range))
            .filter(large)
            .collect();
        told.sort_unstable_by_key(|&r| size(r));
        let mut kept = Near::default();
        told.retain(|&r| !kept.has(layout, r) && kept.add(r));
        self.controls[i].told = told;
        self.compare(layout, i);
    }

    /// A box is exact to the pixel, so it takes the place of a control.
    fn compare(&mut self, layout: &Layout, i: usize) {
        let range = self.list[i].0;
        let Controls { told, shown, .. } = &mut self.controls[i];
        shown.clear();
        if told.is_empty() {
            return;
        }
        let mut boxes = Near::default();
        for &r in self
            .boxes
            .iter()
            .filter(|r| r.intersection(range) == Some(**r))
        {
            boxes.add(r);
        }
        shown.extend(told.iter().filter(|r| !boxes.has(layout, **r)));
    }

    /// The window a click here would meet.
    pub(super) fn front(&self, p: Point) -> Option<usize> {
        self.list.iter().position(|(r, _)| r.contains(p))
    }

    /// Everything a click here can mean, from the smallest box or control in
    /// the front window to the window itself and the whole monitor.
    pub(super) fn levels(&self, layout: &Layout, p: Point) -> Vec<DesktopRect> {
        let Some(monitor) = layout.at(p) else {
            return Vec::new();
        };
        let front = self.front(p).map(|i| (self.list[i], &self.controls[i]));
        let mut levels = Vec::new();
        // The wallpaper is a picture, not an interface.
        if let Some(((window, Kind::Window { .. }), controls)) = front {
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
            let controls = controls.shown.iter().copied();
            levels.extend(
                boxes
                    .filter(|r| r.intersection(window) == Some(*r))
                    .chain(controls)
                    .filter(|r| r.contains(p) && !same(*r)),
            );
            levels.sort_by_key(|&r| size(r));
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

pub(super) fn size(r: DesktopRect) -> (i64, DesktopRect) {
    (i64::from(r.width()) * i64::from(r.height()), r)
}

/// That of the monitor where the middle of the area is.
fn dpi(layout: &Layout, r: DesktopRect) -> i32 {
    let (x, y) = (r.left.midpoint(r.right), r.top.midpoint(r.bottom));
    nearest(layout, Point { x, y }).dpi as i32
}

/// Areas in the order of their left edges, where only close neighbours can be
/// the same level. A program can tell of thousands.
#[derive(Default)]
struct Near(BTreeSet<DesktopRect>);

impl Near {
    fn add(&mut self, r: DesktopRect) -> bool {
        self.0.insert(r)
    }

    fn has(&self, layout: &Layout, r: DesktopRect) -> bool {
        let by = SAME * dpi(layout, r) / 96;
        let from = |left| DesktopRect {
            left,
            top: i32::MIN,
            right: i32::MIN,
            bottom: i32::MIN,
        };
        let close = |a: i32, b: i32| a.abs_diff(b) <= by as u32;
        let mut near = self.0.range(from(r.left - by)..from(r.left + by + 1));
        near.any(|o| close(o.top, r.top) && close(o.right, r.right) && close(o.bottom, r.bottom))
    }
}

/// Which of the windows can be seen at least in part. Each counts as opaque.
pub fn exposed(layout: &Layout, front_to_back: &[TopLevel]) -> Vec<bool> {
    let mut above: Vec<DesktopRect> = Vec::new();
    let seen = front_to_back.iter().map(|window| {
        let Some(rect) = clip(layout, window) else {
            return false;
        };
        let covers: Vec<_> = above
            .iter()
            .copied()
            .filter(|r| r.intersection(rect).is_some())
            .collect();
        let mut parts = layout
            .monitors()
            .iter()
            .filter_map(|m| m.rect.intersection(rect));
        let visible = parts.any(|part| uncovered(part, &covers));
        // One that cannot be seen covers nothing that is not covered already.
        if visible {
            above.push(rect);
        }
        visible
    });
    seen.collect()
}

/// From any uncovered point, going left and up ends at one of these.
fn uncovered(part: DesktopRect, covers: &[DesktopRect]) -> bool {
    let mut xs = once(part.left).chain(covers.iter().map(|r| r.right));
    xs.any(|x| {
        let mut ys = once(part.top).chain(covers.iter().map(|r| r.bottom));
        ys.any(|y| {
            let p = Point { x, y };
            part.contains(p) && !covers.iter().any(|r| r.contains(p))
        })
    })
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
    let backdrops = above.iter().filter(|(_, kind)| *kind == Kind::Backdrop);
    let backdrops: Vec<_> = backdrops.map(|(r, _)| *r).collect();
    // Gaps between monitors show nothing, so only the parts on them matter.
    let mut parts = layout
        .monitors()
        .iter()
        .filter_map(|m| m.rect.intersection(rect));
    backdrops.iter().any(|r| r.intersection(rect).is_some())
        && !parts.any(|part| uncovered(part, &backdrops))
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
