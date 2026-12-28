//! Marks as layers: what a press takes hold of, and how a mark follows it.
use super::{constrain_line, constrain_rect, LocalPoint, LocalRect, Mark};

/// What a press on a layer takes hold of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    /// The mark as a whole.
    Move,
    /// The ends of a line or an arrow.
    Start,
    End,
    /// The edges of a box that follow the pointer: -1 left or top, 1 right or
    /// bottom, 0 neither.
    Side {
        x: i8,
        y: i8,
    },
}

const SIDES: [(i8, i8); 8] = [
    (-1, -1),
    (1, -1),
    (-1, 1),
    (1, 1),
    (0, -1),
    (0, 1),
    (-1, 0),
    (1, 0),
];

/// Size of a text in pixels, as it is painted.
pub type Measure = fn(&str, u32) -> (u32, u32);

/// One reversible step of the history.
pub(super) enum Edit {
    Insert(usize, Mark),
    Remove(usize, Mark),
    Replace(usize, Mark, Mark),
    /// Swaps this layer and the one above it.
    Swap(usize),
    /// All of them at once, and the way back.
    Clear(Vec<Mark>),
    Fill(Vec<Mark>),
}

impl Edit {
    fn undone(&self) -> Self {
        match self {
            Self::Insert(at, mark) => Self::Remove(*at, mark.clone()),
            Self::Remove(at, mark) => Self::Insert(*at, mark.clone()),
            Self::Replace(at, old, new) => Self::Replace(*at, new.clone(), old.clone()),
            Self::Swap(at) => Self::Swap(*at),
            Self::Clear(all) => Self::Fill(all.clone()),
            Self::Fill(all) => Self::Clear(all.clone()),
        }
    }

    /// The layer to select afterwards, if the step was about one that exists.
    pub(super) fn redo(&self, layers: &mut Vec<Mark>) -> Option<usize> {
        match self {
            Self::Insert(at, mark) => layers.insert(*at, mark.clone()),
            Self::Remove(at, _) => {
                layers.remove(*at);
            }
            Self::Replace(at, _, new) => {
                layers[*at] = new.clone();
                return Some(*at);
            }
            Self::Swap(at) => layers.swap(*at, at + 1),
            Self::Clear(_) => layers.clear(),
            Self::Fill(all) => layers.clone_from(all),
        }
        None
    }

    pub(super) fn undo(&self, layers: &mut Vec<Mark>) -> Option<usize> {
        let selected = self.undone().redo(layers);
        match self {
            Self::Remove(at, _) => Some(*at),
            _ => selected,
        }
    }
}

fn shift(p: LocalPoint, dx: i32, dy: i32) -> LocalPoint {
    LocalPoint {
        x: p.x.saturating_add(dx),
        y: p.y.saturating_add(dy),
    }
}

fn boxed(center: LocalPoint, w: u32, h: u32) -> LocalRect {
    let (left, top) = (
        center.x.saturating_sub_unsigned(w / 2),
        center.y.saturating_sub_unsigned(h / 2),
    );
    LocalRect {
        left,
        top,
        right: left.saturating_add_unsigned(w),
        bottom: top.saturating_add_unsigned(h),
    }
}

fn holds(r: LocalRect, p: LocalPoint, reach: i32) -> bool {
    let (x, y, reach) = (i64::from(p.x), i64::from(p.y), i64::from(reach));
    x >= i64::from(r.left) - reach
        && x < i64::from(r.right) + reach
        && y >= i64::from(r.top) - reach
        && y < i64::from(r.bottom) + reach
}

/// Distance from a point to a segment.
fn distance(a: LocalPoint, b: LocalPoint, p: LocalPoint) -> f64 {
    let of = |v: LocalPoint| (f64::from(v.x), f64::from(v.y));
    let ((ax, ay), (bx, by), (px, py)) = (of(a), of(b), of(p));
    let (dx, dy) = (bx - ax, by - ay);
    let length = dx * dx + dy * dy;
    let t = if length == 0. {
        0.
    } else {
        (((px - ax) * dx + (py - ay) * dy) / length).clamp(0., 1.)
    };
    (px - ax - t * dx).hypot(py - ay - t * dy)
}

impl Mark {
    /// Redactions cover what lies below them and have no colour.
    pub fn is_mask(&self) -> bool {
        matches!(self, Self::Mosaic { .. } | Self::Blur { .. })
    }

    /// Two ends and nothing else.
    pub fn is_line(&self) -> bool {
        matches!(self, Self::Arrow { .. } | Self::Line { .. })
    }

    /// The box around a mark, without the width of its stroke for lines.
    pub fn bounds(&self, measure: Measure) -> LocalRect {
        let around = |points: &[LocalPoint]| {
            let first = points[0];
            points[1..].iter().fold(
                LocalRect {
                    left: first.x,
                    top: first.y,
                    right: first.x.saturating_add(1),
                    bottom: first.y.saturating_add(1),
                },
                |r, p| LocalRect {
                    left: r.left.min(p.x),
                    top: r.top.min(p.y),
                    right: r.right.max(p.x.saturating_add(1)),
                    bottom: r.bottom.max(p.y.saturating_add(1)),
                },
            )
        };
        match self {
            Self::Rect { bounds, .. }
            | Self::Ellipse { bounds, .. }
            | Self::Mosaic { bounds, .. }
            | Self::Blur { bounds, .. } => *bounds,
            Self::Arrow { start, end, .. } | Self::Line { start, end, .. } => {
                around(&[*start, *end])
            }
            Self::Freehand { points, .. } => around(points),
            Self::Text {
                origin,
                text,
                font_px,
                ..
            } => {
                let (w, h) = measure(text, *font_px);
                LocalRect {
                    left: origin.x,
                    top: origin.y,
                    right: origin.x.saturating_add_unsigned(w.max(1)),
                    bottom: origin.y.saturating_add_unsigned(h.max(1)),
                }
            }
            Self::Number {
                center, thickness, ..
            } => {
                let side = thickness.badge_diameter_px();
                boxed(*center, side, side)
            }
        }
    }

    /// Where the handles are, in the order they are looked for.
    pub fn handles(&self) -> Vec<(Grip, LocalPoint)> {
        match self {
            Self::Rect { bounds, .. }
            | Self::Ellipse { bounds, .. }
            | Self::Mosaic { bounds, .. }
            | Self::Blur { bounds, .. } => {
                let at = |side, lo: i32, hi: i32| match side {
                    -1 => lo,
                    1 => hi,
                    _ => lo.midpoint(hi),
                };
                SIDES
                    .map(|(x, y)| {
                        let point = LocalPoint {
                            x: at(x, bounds.left, bounds.right),
                            y: at(y, bounds.top, bounds.bottom),
                        };
                        (Grip::Side { x, y }, point)
                    })
                    .to_vec()
            }
            Self::Arrow { start, end, .. } | Self::Line { start, end, .. } => {
                vec![(Grip::End, *end), (Grip::Start, *start)]
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn handle_at(&self, p: LocalPoint, reach: i32) -> Option<Grip> {
        let near = |a: i32, b: i32| i64::from(a.abs_diff(b)) <= i64::from(reach);
        self.handles()
            .into_iter()
            .find(|(_, at)| near(at.x, p.x) && near(at.y, p.y))
            .map(|(grip, _)| grip)
    }

    /// Whether a point is on what is painted, give or take `reach`. Inside
    /// an outline or a redaction there is nothing to get hold of.
    pub(super) fn on_line(&self, p: LocalPoint, reach: i32, measure: Measure) -> bool {
        let wide = |stroke: u32| f64::from(stroke) / 2. + f64::from(reach);
        let outer = |r| holds(r, p, reach);
        let inner = |r, stroke: u32| holds(r, p, -(reach.saturating_add_unsigned(stroke)));
        match self {
            Self::Rect { bounds, stroke, .. } => outer(*bounds) && !inner(*bounds, *stroke),
            Self::Mosaic { bounds, .. } | Self::Blur { bounds, .. } => {
                outer(*bounds) && !inner(*bounds, 0)
            }
            Self::Ellipse { bounds, stroke, .. } => {
                let (a, b) = (
                    f64::from(bounds.width()) / 2.,
                    f64::from(bounds.height()) / 2.,
                );
                let dx = f64::from(p.x) + 0.5 - f64::from(bounds.left) - a;
                let dy = f64::from(p.y) + 0.5 - f64::from(bounds.top) - b;
                let within =
                    |a: f64, b: f64| a > 0. && b > 0. && (dx / a).powi(2) + (dy / b).powi(2) <= 1.;
                let (out, back) = (f64::from(reach), f64::from(*stroke) + f64::from(reach));
                within(a + out, b + out) && !within(a - back, b - back)
            }
            Self::Arrow {
                start, end, stroke, ..
            }
            | Self::Line {
                start, end, stroke, ..
            } => distance(*start, *end, p) <= wide(*stroke),
            Self::Freehand { points, stroke, .. } => {
                let near = |a, b| distance(a, b, p) <= wide(*stroke);
                near(points[0], points[0]) || points.windows(2).any(|w| near(w[0], w[1]))
            }
            Self::Text { .. } | Self::Number { .. } => outer(self.bounds(measure)),
        }
    }

    /// Anywhere within an outline or a redaction.
    pub(super) fn inside(&self, p: LocalPoint) -> bool {
        match self {
            Self::Rect { bounds, .. }
            | Self::Ellipse { bounds, .. }
            | Self::Mosaic { bounds, .. }
            | Self::Blur { bounds, .. } => holds(*bounds, p, 0),
            _ => false,
        }
    }

    pub fn moved(&self, dx: i32, dy: i32) -> Self {
        let mut mark = self.clone();
        match &mut mark {
            Self::Rect { bounds, .. }
            | Self::Ellipse { bounds, .. }
            | Self::Mosaic { bounds, .. }
            | Self::Blur { bounds, .. } => {
                *bounds = LocalRect {
                    left: bounds.left.saturating_add(dx),
                    top: bounds.top.saturating_add(dy),
                    right: bounds.right.saturating_add(dx),
                    bottom: bounds.bottom.saturating_add(dy),
                };
            }
            Self::Arrow { start, end, .. } | Self::Line { start, end, .. } => {
                *start = shift(*start, dx, dy);
                *end = shift(*end, dx, dy);
            }
            Self::Freehand { points, .. } => {
                for p in points {
                    *p = shift(*p, dx, dy);
                }
            }
            Self::Text { origin, .. } => *origin = shift(*origin, dx, dy),
            Self::Number { center, .. } => *center = shift(*center, dx, dy),
        }
        mark
    }

    /// The mark once `grip` was dragged by this much. None while it would
    /// have no area or no length.
    pub(super) fn dragged(&self, grip: Grip, dx: i32, dy: i32, exact: bool) -> Option<Self> {
        let mut mark = self.clone();
        let mask = self.is_mask();
        match (&mut mark, grip) {
            (_, Grip::Move) => return Some(self.moved(dx, dy)),
            (Self::Arrow { start, end, .. } | Self::Line { start, end, .. }, Grip::Start) => {
                *start = constrain_line(*end, shift(*start, dx, dy), exact)?;
            }
            (Self::Arrow { start, end, .. } | Self::Line { start, end, .. }, Grip::End) => {
                *end = constrain_line(*start, shift(*end, dx, dy), exact)?;
            }
            (
                Self::Rect { bounds, .. }
                | Self::Ellipse { bounds, .. }
                | Self::Mosaic { bounds, .. }
                | Self::Blur { bounds, .. },
                Grip::Side { x, y },
            ) => {
                let axis = |side: i8, lo: i32, hi: i32, by: i32| match side {
                    -1 => (hi, lo.saturating_add(by)),
                    1 => (lo, hi.saturating_add(by)),
                    _ => (lo, hi),
                };
                let (ax, bx) = axis(x, bounds.left, bounds.right, dx);
                let (ay, by) = axis(y, bounds.top, bounds.bottom, dy);
                // A redaction covers what was drawn over, never less.
                let square = exact && !mask && x != 0 && y != 0;
                *bounds = constrain_rect(
                    LocalPoint { x: ax, y: ay },
                    LocalPoint { x: bx, y: by },
                    square,
                )?;
            }
            _ => return None,
        }
        Some(mark)
    }
}
