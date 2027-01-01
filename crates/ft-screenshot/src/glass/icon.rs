//! Icons as strokes on a grid of 24 units, drawn at any size without a font.
use super::{blend, cover, Canvas, Rect, Rgb};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Camera,
    /// Four arrow heads on a cross: take hold and move.
    Move,
    Rectangle,
    Ellipse,
    Arrow,
    Line,
    Pen,
    Text,
    Number,
    Mosaic,
    Blur,
    Undo,
    Redo,
    /// A page with an arrow down it.
    Scroll,
    /// A camera for films.
    Record,
    Recognize,
    Pin,
    Save,
    SaveAs,
    Trash,
    Up,
    Down,
    Chevron,
    /// A frame with a pen in it: opens the tools that draw.
    Annotate,
    Speaker,
    Microphone,
    Keyboard,
    Mouse,
    Cross,
    /// Two sheets, one over the other.
    Copy,
    /// Around and back to where it began.
    Again,
    Pause,
    Play,
    /// This one is chosen.
    Check,
    /// There is more beside it.
    More,
    /// Over another icon: it is off.
    Slash,
}

#[derive(Clone, Copy)]
enum Part {
    /// Straight strokes from point to point.
    Path(&'static [(f32, f32)]),
    /// A rounded rectangle: left, top, width, height, corner.
    Frame(f32, f32, f32, f32, f32),
    /// The same, filled.
    Block(f32, f32, f32, f32, f32),
    /// Part of a circle: centre, radius, start and length in turns, clockwise
    /// from the right.
    Arc(f32, f32, f32, f32, f32),
}
use Part::{Arc, Block, Frame, Path};

const STROKE: f32 = 1.7;

fn parts(icon: Icon) -> &'static [Part] {
    match icon {
        Icon::Camera => &[
            Frame(2.5, 6.5, 19., 13., 3.2),
            Path(&[(8., 6.5), (9.4, 4.2), (14.6, 4.2), (16., 6.5)]),
            Arc(12., 13., 3.4, 0., 1.),
        ],
        Icon::Move => &[
            Path(&[(12., 2.8), (12., 21.2)]),
            Path(&[(2.8, 12.), (21.2, 12.)]),
            Path(&[(9., 5.8), (12., 2.8), (15., 5.8)]),
            Path(&[(9., 18.2), (12., 21.2), (15., 18.2)]),
            Path(&[(5.8, 9.), (2.8, 12.), (5.8, 15.)]),
            Path(&[(18.2, 9.), (21.2, 12.), (18.2, 15.)]),
        ],
        Icon::Rectangle => &[Frame(3.5, 5.5, 17., 13., 1.8)],
        Icon::Ellipse => &[Arc(12., 12., 8.4, 0., 1.)],
        Icon::Arrow => &[
            Path(&[(5., 19.), (19., 5.)]),
            Path(&[(10.2, 5.), (19., 5.), (19., 13.8)]),
        ],
        Icon::Line => &[Path(&[(5., 19.), (19., 5.)])],
        Icon::Pen => &[
            Path(&[
                (4.2, 19.8),
                (5.4, 14.8),
                (16., 4.2),
                (19.8, 8.),
                (9.2, 18.6),
                (4.2, 19.8),
            ]),
            Path(&[(13.4, 6.8), (17.2, 10.6)]),
        ],
        Icon::Text => &[
            Path(&[(5., 7.4), (5., 5.), (19., 5.), (19., 7.4)]),
            Path(&[(12., 5.), (12., 19.2)]),
            Path(&[(9.2, 19.2), (14.8, 19.2)]),
        ],
        Icon::Number => &[
            Arc(12., 12., 8.8, 0., 1.),
            Path(&[(10., 9.6), (12.4, 8.), (12.4, 16.2)]),
        ],
        Icon::Mosaic => &[
            Frame(3.6, 3.6, 16.8, 16.8, 2.4),
            Block(5.8, 5.8, 4.2, 4.2, 0.6),
            Block(14., 5.8, 4.2, 4.2, 0.6),
            Block(9.9, 9.9, 4.2, 4.2, 0.6),
            Block(5.8, 14., 4.2, 4.2, 0.6),
            Block(14., 14., 4.2, 4.2, 0.6),
        ],
        Icon::Blur => &[
            Path(&[(12., 3.4), (7.1, 10.2)]),
            Path(&[(12., 3.4), (16.9, 10.2)]),
            Arc(12., 14.2, 6.35, -0.106, 0.712),
            Arc(12., 14.2, 3.1, 0.24, 0.24),
        ],
        Icon::Undo => &[
            Path(&[(8.4, 4.6), (4.2, 8.8), (8.4, 13.)]),
            Path(&[(4.2, 8.8), (14.4, 8.8)]),
            Arc(14.4, 13.8, 5., -0.25, 0.5),
            Path(&[(14.4, 18.8), (9., 18.8)]),
        ],
        Icon::Redo => &[
            Path(&[(15.6, 4.6), (19.8, 8.8), (15.6, 13.)]),
            Path(&[(19.8, 8.8), (9.6, 8.8)]),
            Arc(9.6, 13.8, 5., 0.25, 0.5),
            Path(&[(9.6, 18.8), (15., 18.8)]),
        ],
        Icon::Scroll => &[
            Frame(5., 2.8, 14., 18.4, 2.4),
            Path(&[(12., 7.), (12., 16.6)]),
            Path(&[(8.4, 13.2), (12., 16.8), (15.6, 13.2)]),
        ],
        Icon::Record => &[
            Frame(2.6, 6., 13., 12., 2.6),
            Path(&[(15.6, 10.8), (21.2, 7.4), (21.2, 16.6), (15.6, 13.2)]),
        ],
        Icon::Recognize => &[
            Path(&[(3.6, 8.), (3.6, 3.6), (8., 3.6)]),
            Path(&[(16., 3.6), (20.4, 3.6), (20.4, 8.)]),
            Path(&[(20.4, 16.), (20.4, 20.4), (16., 20.4)]),
            Path(&[(8., 20.4), (3.6, 20.4), (3.6, 16.)]),
            Path(&[(8.2, 16.4), (12., 7.4), (15.8, 16.4)]),
            Path(&[(9.6, 13.4), (14.4, 13.4)]),
        ],
        Icon::Pin => &[
            Path(&[
                (8.6, 3.8),
                (15.4, 3.8),
                (14.6, 10.2),
                (18., 14.),
                (6., 14.),
                (9.4, 10.2),
                (8.6, 3.8),
            ]),
            Path(&[(12., 14.), (12., 20.6)]),
        ],
        Icon::Save => &[
            Path(&[(12., 3.8), (12., 14.8)]),
            Path(&[(7.4, 10.4), (12., 15.), (16.6, 10.4)]),
            Path(&[(4., 15.6), (4., 20.), (20., 20.), (20., 15.6)]),
        ],
        Icon::SaveAs => &[
            Path(&[(9., 3.8), (9., 13.)]),
            Path(&[(5., 9.2), (9., 13.2), (13., 9.2)]),
            Path(&[(3.6, 15.6), (3.6, 20.), (12., 20.)]),
            Path(&[
                (15., 20.),
                (15.6, 17.4),
                (20., 13.),
                (22., 15.),
                (17.6, 19.4),
                (15., 20.),
            ]),
        ],
        Icon::Trash => &[
            Path(&[(4., 6.6), (20., 6.6)]),
            Path(&[(9., 6.4), (9.6, 3.8), (14.4, 3.8), (15., 6.4)]),
            Path(&[(5.8, 6.8), (6.8, 20.2), (17.2, 20.2), (18.2, 6.8)]),
            Path(&[(10., 10.6), (10.3, 16.4)]),
            Path(&[(14., 10.6), (13.7, 16.4)]),
        ],
        Icon::Up => &[
            Path(&[(12., 3.6), (20.6, 8.4), (12., 13.2), (3.4, 8.4), (12., 3.6)]),
            Path(&[(8.4, 18.6), (12., 15.), (15.6, 18.6)]),
            Path(&[(12., 15.), (12., 21.4)]),
        ],
        Icon::Down => &[
            Path(&[
                (12., 10.8),
                (20.6, 15.6),
                (12., 20.4),
                (3.4, 15.6),
                (12., 10.8),
            ]),
            Path(&[(8.4, 5.4), (12., 9.), (15.6, 5.4)]),
            Path(&[(12., 9.), (12., 2.6)]),
        ],
        Icon::Chevron => &[Path(&[(6., 9.4), (12., 15.4), (18., 9.4)])],
        Icon::Annotate => &[
            Path(&[
                (12.4, 4.5),
                (5.5, 4.5),
                (3.5, 6.5),
                (3.5, 18.5),
                (5.5, 20.5),
                (17.5, 20.5),
                (19.5, 18.5),
                (19.5, 12.),
            ]),
            Path(&[
                (9.4, 14.6),
                (10.3, 11.2),
                (18.5, 3.),
                (21., 5.5),
                (12.8, 13.7),
                (9.4, 14.6),
            ]),
        ],
        Icon::Speaker => &[
            Path(&[
                (3.6, 9.4),
                (7.2, 9.4),
                (11.8, 5.4),
                (11.8, 18.6),
                (7.2, 14.6),
                (3.6, 14.6),
                (3.6, 9.4),
            ]),
            Arc(12., 12., 4.4, -0.125, 0.25),
            Arc(12., 12., 8.4, -0.125, 0.25),
        ],
        Icon::Microphone => &[
            Frame(9., 2.8, 6., 11.2, 3.),
            Arc(12., 11.4, 6.4, 0., 0.5),
            Path(&[(12., 17.8), (12., 21.2)]),
        ],
        Icon::Keyboard => &[
            Frame(2.4, 5.8, 19.2, 12.4, 2.4),
            Block(5.6, 8.9, 1.9, 1.9, 0.9),
            Block(9.2, 8.9, 1.9, 1.9, 0.9),
            Block(12.9, 8.9, 1.9, 1.9, 0.9),
            Block(16.5, 8.9, 1.9, 1.9, 0.9),
            Path(&[(8., 14.4), (16., 14.4)]),
        ],
        Icon::Mouse => &[
            Frame(6.4, 2.8, 11.2, 18.4, 5.6),
            Path(&[(12., 6.6), (12., 10.4)]),
        ],
        Icon::Cross => &[Path(&[(6., 6.), (18., 18.)]), Path(&[(18., 6.), (6., 18.)])],
        Icon::Copy => &[
            Frame(8.4, 8.4, 12., 12., 2.4),
            Path(&[
                (5.2, 15.6),
                (3.6, 14.),
                (3.6, 5.2),
                (5.2, 3.6),
                (14., 3.6),
                (15.6, 5.2),
            ]),
        ],
        Icon::Again => &[
            // The line runs on into the head, and the gap is after it.
            Arc(11.8, 12.2, 7.8, 0.035, 0.826),
            Path(&[(16.8, 6.2), (19.8, 8.7)]),
            Path(&[(19.8, 3.9), (19.8, 8.7), (15., 8.7)]),
        ],
        Icon::Pause => &[
            Path(&[(8.8, 5.8), (8.8, 18.2)]),
            Path(&[(15.2, 5.8), (15.2, 18.2)]),
        ],
        Icon::Play => &[Path(&[(8., 5.2), (18.6, 12.), (8., 18.8), (8., 5.2)])],
        Icon::Check => &[Path(&[(5., 12.6), (10., 17.4), (19., 7.)])],
        Icon::More => &[Path(&[(9.4, 6.), (15.4, 12.), (9.4, 18.)])],
        Icon::Slash => &[Path(&[(3.6, 3.6), (20.4, 20.4)])],
    }
}

fn segment((ax, ay): (f32, f32), (bx, by): (f32, f32), x: f32, y: f32) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0., 1.);
    (x - ax - t * dx).hypot(y - ay - t * dy)
}

/// Distance to the painted area, in units.
fn distance(part: &Part, x: f32, y: f32) -> f32 {
    let half = STROKE / 2.;
    match *part {
        Path(points) => {
            let near = points.windows(2).map(|w| segment(w[0], w[1], x, y));
            near.fold(f32::MAX, f32::min) - half
        }
        Frame(l, t, w, h, r) => Rect::new(l, t, w, h).edge(r, x, y).0.abs() - half,
        Block(l, t, w, h, r) => Rect::new(l, t, w, h).edge(r, x, y).0,
        Arc(cx, cy, r, start, length) => {
            let (dx, dy) = (x - cx, y - cy);
            let turn = (dy.atan2(dx) / std::f32::consts::TAU - start).rem_euclid(1.);
            if turn <= length {
                return (dx.hypot(dy) - r).abs() - half;
            }
            let end = |t: f32| {
                let (s, c) = (t * std::f32::consts::TAU).sin_cos();
                (x - cx - r * c).hypot(y - cy - r * s)
            };
            end(start).min(end(start + length)) - half
        }
    }
}

/// Fills a square with an icon. Strokes that cross count once, so that a pale
/// icon has no darker joints.
pub fn icon(canvas: &mut Canvas, which: Icon, at: Rect, color: Rgb, alpha: f32) {
    let unit = at.w / 24.;
    let parts = parts(which);
    canvas.each(at, 1., |x, y, pixel| {
        let (u, v) = ((x - at.x) / unit, (y - at.y) / unit);
        let near = parts.iter().map(|p| distance(p, u, v));
        let a = cover(near.fold(f32::MAX, f32::min) * unit);
        if a > 0. {
            blend(pixel, color, a * alpha);
        }
    });
}
