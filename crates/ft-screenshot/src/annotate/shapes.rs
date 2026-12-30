use super::{blend, coverage, opaque, Canvas, Color, LocalPoint, LocalRect};

/// Opaque spans in paint order. Clip after computing the inset so that a
/// frame crossing the edge of the picture doesn't acquire a new border.
pub(super) fn rectangle_spans(
    bounds: LocalRect,
    width: u32,
    height: u32,
    stroke: u32,
) -> impl Iterator<Item = (i32, i32, i32)> {
    let rows = bounds.clip(width, height).map_or(0..0, |a| a.top..a.bottom);
    let (l, r) = (i64::from(bounds.left), i64::from(bounds.right));
    let s = i64::from(stroke);
    let clip = move |x: i64| x.clamp(0, i64::from(width)) as i32;
    rows.flat_map(move |y| {
        let row = i64::from(y);
        let (first, second) = if r - l <= 2 * s
            || row < i64::from(bounds.top) + s
            || row >= i64::from(bounds.bottom) - s
        {
            (l..r, None)
        } else {
            (l..l + s, Some(r - s..r))
        };
        std::iter::once(first)
            .chain(second)
            .filter_map(move |span| {
                let (left, right) = (clip(span.start), clip(span.end));
                (left < right).then_some((y, left, right))
            })
    })
}

impl Canvas<'_> {
    pub(super) fn rectangle(&mut self, bounds: LocalRect, color: Color, stroke: u32) {
        for (y, left, right) in rectangle_spans(bounds, self.width, self.height, stroke) {
            self.span(y.into(), left.into(), right.into())
                .fill(opaque(color));
        }
    }

    pub(super) fn ellipse(&mut self, bounds: LocalRect, color: Color, stroke: u32) {
        let Some(area) = bounds.clip(self.width, self.height) else {
            return;
        };
        let (a, b) = (
            f64::from(bounds.width()) / 2.,
            f64::from(bounds.height()) / 2.,
        );
        let (cx, cy) = (f64::from(bounds.left) + a, f64::from(bounds.top) + b);
        let s = f64::from(stroke);
        let clip = |x: f64| (x as i32).clamp(area.left, area.right);
        for y in area.top..area.bottom {
            let dy = f64::from(y) + 0.5 - cy;
            // For q = (dx/rx)^2 + (dy/ry)^2 and r = min(rx, ry),
            // |distance| >= r*|q-1| / (2*sqrt(q)). In the outer box q <= 2,
            // and inside the hole q <= 1. Padding q by 2/r thus keeps more
            // than the half-pixel fringe, even before rounding outwards.
            let half_width = |rx: f64, ry: f64, pad: f64| {
                rx * (1. + pad / rx.min(ry) - (dy / ry).powi(2)).max(0.).sqrt()
            };
            let outer = half_width(a, b, 2.);
            let inner = if a > s && b > s {
                half_width(a - s, b - s, -2.)
            } else {
                0.
            };
            let left = clip((cx - outer).floor());
            let right = clip((cx + outer).ceil());
            let hole_start = clip((cx - inner).ceil());
            let hole_end = clip((cx + inner).floor()).max(hole_start);
            let row = self.span(y.into(), area.left.into(), area.right.into());
            // Even blend with zero coverage sets the destination alpha.
            for pixel in &mut *row {
                pixel[3] = 255;
            }
            for x in (left..hole_start).chain(hole_end..right) {
                let pixel = &mut row[(x - area.left) as usize];
                let dx = f64::from(x) + 0.5 - cx;
                // Signed distance approximation f / |grad f| at the pixel center.
                let distance = |rx: f64, ry: f64| {
                    let u = dx / (rx * rx);
                    let v = dy / (ry * ry);
                    (dx * u + dy * v - 1.) / (2. * (u * u + v * v).sqrt())
                };
                let mut d = distance(a, b);
                if a > s && b > s {
                    d = d.max(-distance(a - s, b - s));
                }
                blend(pixel, color, coverage(d));
            }
        }
    }

    pub(super) fn line(&mut self, start: LocalPoint, end: LocalPoint, color: Color, stroke: u32) {
        let s = i64::from(stroke);
        let (x, y) = (i64::from(start.x), i64::from(start.y));
        let (ex, ey) = (i64::from(end.x), i64::from(end.y));
        // Integer bands avoid any fringe on axis-aligned lines, even at even widths.
        let (left, top, right, bottom) = if y == ey {
            (x.min(ex), y - s / 2, x.max(ex) + 1, y - s / 2 + s)
        } else if x == ex {
            (x - s / 2, y.min(ey), x - s / 2 + s, y.max(ey) + 1)
        } else {
            self.segment(start, end, color, stroke, false);
            return;
        };
        for row in top.max(0)..bottom.min(self.height.into()) {
            self.span(row, left, right).fill(opaque(color));
        }
    }

    pub(super) fn arrow(&mut self, start: LocalPoint, end: LocalPoint, color: Color, stroke: u32) {
        self.segment(start, end, color, stroke, true);
    }

    pub(super) fn freehand(&mut self, points: &[LocalPoint], color: Color, stroke: u32) {
        if let [point] = points {
            self.segment(*point, *point, color, stroke, false);
        }
        for pair in points.windows(2) {
            self.segment(pair[0], pair[1], color, stroke, false);
        }
    }

    fn segment(
        &mut self,
        start: LocalPoint,
        end: LocalPoint,
        color: Color,
        stroke: u32,
        arrow: bool,
    ) {
        let width = self.width as usize;
        segment_pixels((self.width, self.height), start, end, stroke, arrow).for_each(
            |(x, y, a)| {
                let pixel = &mut self.pixels[y * width + x];
                if a == 255 {
                    *pixel = opaque(color);
                } else {
                    blend(pixel, color, a);
                }
            },
        );
    }
}

/// Clipped pixels in row order, each visited at most once. A capsule gives
/// adjacent freehand segments round joins. For arrows, intersect the shaft
/// with the base plane and union it with the head.
pub(super) fn segment_pixels(
    (width, height): (u32, u32),
    start: LocalPoint,
    end: LocalPoint,
    stroke: u32,
    arrow: bool,
) -> impl Iterator<Item = (usize, usize, u8)> {
    let (x0, y0) = (f64::from(start.x), f64::from(start.y));
    let (dx, dy) = (f64::from(end.x) - x0, f64::from(end.y) - y0);
    // Center even diameters on the grid line between the two middle pixels.
    let offset = if !arrow && stroke.is_multiple_of(2) {
        0.5
    } else {
        0.
    };
    let (x0, y0) = (x0 - offset, y0 - offset);
    let length = dx.hypot(dy);
    let (ux, uy) = if length == 0. {
        (1., 0.)
    } else {
        (dx / length, dy / length)
    };
    let s = f64::from(stroke);
    let radius = s / 2.;
    let head = (3.5 * s).max(16.);
    let scale = (length / head).min(1.);
    let half = (2. * s).max(9.) * scale;
    let base = length - head.min(length);
    let slope = (2. * s).max(9.) / head;
    let normal = (1. + slope * slope).sqrt();
    let pad = if arrow { half.max(radius) } else { radius } + 1.;
    let top = (y0.min(y0 + dy) - pad).floor() as i64;
    let bottom = (y0.max(y0 + dy) + pad).ceil() as i64;
    (top.max(0)..bottom.min(height.into())).flat_map(move |y| {
        // Only visit the slice of the segment within one padded radius
        // of this row, even for a diagonal across the entire desktop.
        let ry = y as f64 - y0;
        let (a, b) = if dy == 0. {
            (x0, x0 + dx)
        } else {
            let at = |v: f64| x0 + dx * (v / dy).clamp(0., 1.);
            (at(ry - pad), at(ry + pad))
        };
        let left = ((a.min(b) - pad).floor() as i64).max(0);
        let right = (a.max(b) + pad).ceil() as i64;
        (left..right.min(width.into())).filter_map(move |x| {
            let rx = x as f64 - x0;
            let along = rx * ux + ry * uy;
            let across = (ry * ux - rx * uy).abs();
            let distance = if arrow {
                if x == i64::from(end.x) && y == i64::from(end.y) {
                    return Some((x as usize, y as usize, 255));
                }
                if along > length {
                    return None;
                }
                let wing = (across - (length - along) * slope) / normal;
                if base == 0. {
                    wing.max(-along)
                } else {
                    let shaft = (across - radius).max(-along);
                    // No seam where the shaft meets the wider triangle.
                    if along < base {
                        shaft.min(base - along).max(across - half)
                    } else {
                        wing
                    }
                }
            } else {
                let extra = along - along.clamp(0., length);
                (across * across + extra * extra).sqrt() - radius
            };
            (distance < 0.5).then(|| (x as usize, y as usize, coverage(distance)))
        })
    })
}
