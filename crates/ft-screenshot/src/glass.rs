//! Glass over a picture this program already has, so it can do what glass
//! does: blur what lies behind, bend it at the rim and catch the light there.
//! Pixels only. Windows, text and input stay with the caller.
//!
//! Text on a pane is white. `TINT` covers enough of what is behind for a
//! contrast of 4.5:1 even over pure white (see the tests).
use crate::annotate::GlyphMask;

mod icon;
pub use icon::{icon, Icon};

pub type Pixel = [u8; 4];

/// Red, green, blue.
pub type Rgb = [u8; 3];
pub const WHITE: Rgb = [255; 3];
pub const ACCENT: Rgb = [0, 108, 230];
/// The edge of a selection and of a selected layer.
pub const EDGE: Rgb = [40, 200, 240];
const TINT: Rgb = [22, 27, 38];
const TINTED: f32 = 0.64;

/// In physical pixels of the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn inset(self, by: f32) -> Self {
        Self {
            x: self.x + by,
            y: self.y + by,
            w: self.w - 2. * by,
            h: self.h - 2. * by,
        }
    }

    pub fn center(self) -> (f32, f32) {
        (self.x + self.w / 2., self.y + self.h / 2.)
    }

    /// Signed distance to the rounded edge, negative inside, and the outward
    /// normal there.
    fn edge(self, radius: f32, x: f32, y: f32) -> (f32, f32, f32) {
        let (cx, cy) = self.center();
        let r = radius.min(self.w / 2.).min(self.h / 2.).max(0.);
        let (dx, dy) = (x - cx, y - cy);
        let (qx, qy) = (dx.abs() - self.w / 2. + r, dy.abs() - self.h / 2. + r);
        let (sx, sy) = (dx.signum(), dy.signum());
        if qx > 0. && qy > 0. {
            let length = qx.hypot(qy);
            (length - r, sx * qx / length, sy * qy / length)
        } else if qx > qy {
            (qx - r, sx, 0.)
        } else {
            (qy - r, 0., sy)
        }
    }
}

/// A tightly packed, top-down BGRA picture that is drawn on.
pub struct Canvas<'a> {
    width: usize,
    height: usize,
    pixels: &'a mut [Pixel],
}

fn mix(under: u8, over: u8, alpha: f32) -> u8 {
    (f32::from(under) + (f32::from(over) - f32::from(under)) * alpha + 0.5) as u8
}

fn blend(pixel: &mut Pixel, [r, g, b]: Rgb, alpha: f32) {
    let alpha = alpha.clamp(0., 1.);
    for (under, over) in pixel.iter_mut().zip([b, g, r]) {
        *under = mix(*under, over, alpha);
    }
}

/// How much of a pixel lies on the inner side of an edge at this distance.
fn cover(distance: f32) -> f32 {
    (0.5 - distance).clamp(0., 1.)
}

impl<'a> Canvas<'a> {
    /// None unless the buffer has exactly this size.
    pub fn new(width: usize, height: usize, bgra: &'a mut [u8]) -> Option<Self> {
        let (pixels, rest) = bgra.as_chunks_mut::<4>();
        (rest.is_empty() && width.checked_mul(height) == Some(pixels.len())).then_some(Self {
            width,
            height,
            pixels,
        })
    }

    /// Calls `paint` with every pixel within `pad` of a rectangle, and with
    /// the place of its centre.
    fn each(&mut self, r: Rect, pad: f32, mut paint: impl FnMut(f32, f32, &mut Pixel)) {
        let clip = |v: f32, end: usize| v.clamp(0., end as f32) as usize;
        let (x0, x1) = (
            clip((r.x - pad).floor(), self.width),
            clip((r.x + r.w + pad).ceil(), self.width),
        );
        let (y0, y1) = (
            clip((r.y - pad).floor(), self.height),
            clip((r.y + r.h + pad).ceil(), self.height),
        );
        if x0 >= x1 {
            return;
        }
        for y in y0..y1 {
            let row = &mut self.pixels[y * self.width..][x0..x1];
            for (x, pixel) in (x0..).zip(row) {
                paint(x as f32 + 0.5, y as f32 + 0.5, pixel);
            }
        }
    }

    pub fn fill(&mut self, r: Rect, radius: f32, color: Rgb, alpha: f32) {
        self.each(r, 1., |x, y, pixel| {
            let a = cover(r.edge(radius, x, y).0);
            if a > 0. {
                blend(pixel, color, a * alpha);
            }
        });
    }

    /// A line of this width along the inside of the edge.
    pub fn outline(&mut self, r: Rect, radius: f32, width: f32, color: Rgb, alpha: f32) {
        self.each(r, 1., |x, y, pixel| {
            let (d, ..) = r.edge(radius, x, y);
            let a = cover(d) * cover(-d - width);
            if a > 0. {
                blend(pixel, color, a * alpha);
            }
        });
    }

    /// A shape with its own light: a pill of colour that lies on the glass.
    pub fn button(&mut self, r: Rect, radius: f32, color: Rgb, scale: f32) {
        self.each(r, 1., |x, y, pixel| {
            let (d, _, ny) = r.edge(radius, x, y);
            let a = cover(d);
            if a <= 0. {
                return;
            }
            // Only darker below. Lighter above would take contrast from white.
            let down = ((y - r.y) / r.h).clamp(0., 1.);
            blend(pixel, color, a);
            blend(pixel, [0; 3], a * 0.14 * down);
            let rim = a * cover(-d - scale);
            blend(pixel, WHITE, rim * (0.18 + 0.4 * (-ny).max(0.)));
        });
    }

    /// Colours over the whole of a rounded field, by their place from 0 to 1.
    pub fn field(&mut self, r: Rect, radius: f32, color: impl Fn(f32, f32) -> Rgb) {
        self.each(r, 1., |x, y, pixel| {
            let a = cover(r.edge(radius, x, y).0);
            if a > 0. {
                let at = |v: f32| v.clamp(0., 1.);
                blend(pixel, color(at((x - r.x) / r.w), at((y - r.y) / r.h)), a);
            }
        });
    }

    /// A round knob that can be told from any colour behind it.
    pub fn knob(&mut self, (x, y): (f32, f32), radius: f32, inside: Option<Rgb>, scale: f32) {
        let of = |r: f32| Rect::new(x - r, y - r, 2. * r, 2. * r);
        self.fill(of(radius + scale), radius + scale, [0; 3], 0.35);
        self.fill(of(radius), radius, WHITE, 1.);
        if let Some(color) = inside {
            let r = (radius - 2. * scale).max(0.5);
            self.fill(of(r), r, color, 1.);
        }
    }

    pub fn text(&mut self, x: i32, y: i32, mask: &GlyphMask, color: Rgb, alpha: f32) {
        let width = mask.width as usize;
        for (i, &a) in mask.alpha.iter().enumerate() {
            let (x, y) = (x + (i % width) as i32, y + (i / width) as i32);
            let inside =
                (0..self.width as i32).contains(&x) && (0..self.height as i32).contains(&y);
            if a > 0 && inside {
                let pixel = &mut self.pixels[y as usize * self.width + x as usize];
                blend(pixel, color, alpha * f32::from(a) / 255.);
            }
        }
    }

    /// A picture of premultiplied BGRA pixels in rows of this width.
    pub fn picture(&mut self, x: i32, y: i32, width: usize, bgra: &[u8], alpha: f32) {
        for (i, over) in bgra.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (x + (i % width) as i32, y + (i / width) as i32);
            if (0..self.width as i32).contains(&x) && (0..self.height as i32).contains(&y) {
                let pixel = &mut self.pixels[y as usize * self.width + x as usize];
                let left = 1. - alpha * f32::from(over[3]) / 255.;
                for (under, &over) in pixel.iter_mut().zip(over).take(3) {
                    *under = (f32::from(*under) * left + f32::from(over) * alpha + 0.5) as u8;
                }
            }
        }
    }

    /// A pane of glass over what has been painted so far.
    pub fn pane(&mut self, r: Rect, radius: f32, scale: f32) {
        // What the rim bends in lies outside of the pane.
        let reach = 16. * scale;
        let behind = Behind::new(self, r, reach, 7. * scale, scale);
        let shadow = 14. * scale;
        self.each(r, shadow + 4. * scale, |x, y, pixel| {
            let outside = 1. - cover(r.edge(radius, x, y).0);
            if outside <= 0. {
                return;
            }
            let (d, ..) = r.edge(radius, x, y - 4. * scale);
            let fall = (1. - d.max(0.) / shadow).clamp(0., 1.);
            blend(pixel, [0; 3], 0.34 * fall * fall * outside);
        });
        let band = (11. * scale).min(r.h / 2.);
        self.each(r, 1., |x, y, pixel| {
            let (d, nx, ny) = r.edge(radius, x, y);
            let a = cover(d);
            if a <= 0. {
                return;
            }
            let near = (1. + d / band).clamp(0., 1.);
            // A thick rim: the closer to the edge, the further out it looks.
            let bend = reach * near * near;
            let mut glass = behind.at(x + nx * bend, y + ny * bend);
            for (c, tint) in glass.iter_mut().zip([TINT[2], TINT[1], TINT[0]]) {
                *c += (f32::from(tint) - *c) * TINTED;
            }
            let [b, g, red] = glass.map(|c| (c + 0.5) as u8);
            blend(pixel, [red, g, b], a);
            // Light from the upper left, and what leaves on the other side.
            let light = -(0.45 * nx + 0.89 * ny);
            let light = if light > 0. { light } else { -0.55 * light };
            let line = a * cover(-d - 1.2 * scale);
            blend(pixel, WHITE, line * (0.12 + 0.55 * light));
            let glow = a * near.powi(3) * light;
            blend(pixel, WHITE, 0.1 * glow);
        });
    }
}

/// The surroundings of a pane at half the size or less, blurred and a little more
/// colourful, as thick glass shows them.
struct Behind {
    x: f32,
    y: f32,
    /// Pixels of the picture for each of these.
    step: f32,
    width: usize,
    height: usize,
    pixels: Vec<[f32; 3]>,
}

impl Behind {
    fn new(canvas: &Canvas, r: Rect, pad: f32, radius: f32, scale: f32) -> Self {
        // The blur hides what a coarser grid leaves out.
        let step = (2. * scale).round().max(2.);
        let (x, y) = ((r.x - pad).floor(), (r.y - pad).floor());
        let width = ((r.w + 2. * pad) / step).ceil() as usize + 1;
        let height = ((r.h + 2. * pad) / step).ceil() as usize + 1;
        let mut pixels = Vec::with_capacity(width * height);
        let at = |v: i64, end: usize| v.clamp(0, end as i64 - 1) as usize;
        for row in 0..height {
            for column in 0..width {
                let mut sum = [0.; 3];
                let (step, half) = (step as i64, step as i64 / 2);
                for (dx, dy) in [(0, 0), (half, 0), (0, half), (half, half)] {
                    let px = at(x as i64 + step * column as i64 + dx, canvas.width);
                    let py = at(y as i64 + step * row as i64 + dy, canvas.height);
                    let pixel = canvas.pixels[py * canvas.width + px];
                    for c in 0..3 {
                        sum[c] += f32::from(pixel[c]) / 4.;
                    }
                }
                pixels.push(sum);
            }
        }
        let radius = (radius / step).round().max(1.) as usize;
        let mut other = vec![[0.; 3]; pixels.len()];
        for _ in 0..3 {
            for y in 0..height {
                sweep(
                    &pixels[y * width..],
                    1,
                    &mut other[y * width..],
                    width,
                    radius,
                );
            }
            for x in 0..width {
                sweep(&other[x..], width, &mut pixels[x..], height, radius);
            }
        }
        for p in &mut pixels {
            let gray = 0.114 * p[0] + 0.587 * p[1] + 0.299 * p[2];
            *p = p.map(|c| (gray + (c - gray) * 1.5).clamp(0., 255.));
        }
        Self {
            x,
            y,
            step,
            width,
            height,
            pixels,
        }
    }

    fn at(&self, x: f32, y: f32) -> [f32; 3] {
        let x = ((x - self.x) / self.step - 0.5).clamp(0., self.width as f32 - 1.001);
        let y = ((y - self.y) / self.step - 0.5).clamp(0., self.height as f32 - 1.001);
        let (column, row) = (x as usize, y as usize);
        let (fx, fy) = (x.fract(), y.fract());
        let i = row * self.width + column;
        let p = |i: usize, c: usize| self.pixels[i][c];
        std::array::from_fn(|c| {
            let top = p(i, c) + (p(i + 1, c) - p(i, c)) * fx;
            let below = i + self.width;
            let bottom = p(below, c) + (p(below + 1, c) - p(below, c)) * fx;
            top + (bottom - top) * fy
        })
    }
}

/// One row or column of a box blur. The ends repeat.
fn sweep(src: &[[f32; 3]], step: usize, dst: &mut [[f32; 3]], len: usize, r: usize) {
    let sample = |i: usize| src[i.min(len - 1) * step];
    let n = (2 * r + 1) as f32;
    let mut sum = [0.; 3];
    for i in 0..=2 * r {
        let p = sample(i.saturating_sub(r));
        for c in 0..3 {
            sum[c] += p[c];
        }
    }
    for i in 0..len {
        dst[i * step] = sum.map(|s| s / n);
        let (gone, new) = (sample(i.saturating_sub(r)), sample(i + r + 1));
        for c in 0..3 {
            sum[c] += new[c] - gone[c];
        }
    }
}

/// Hue, saturation and value, each from 0 to 1.
pub type Hsv = [f32; 3];

pub fn to_rgb([h, s, v]: Hsv) -> Rgb {
    let sector = h.rem_euclid(1.) * 6.;
    [5., 3., 1.].map(|n: f32| {
        let k = (n + sector) % 6.;
        let c = v - v * s * k.min(4. - k).clamp(0., 1.);
        (c * 255. + 0.5) as u8
    })
}

pub fn to_hsv(rgb: Rgb) -> Hsv {
    let [r, g, b] = rgb.map(|c| f32::from(c) / 255.);
    let v = r.max(g).max(b);
    let d = v - r.min(g).min(b);
    let h = if d == 0. {
        0.
    } else if v == r {
        ((g - b) / d).rem_euclid(6.)
    } else if v == g {
        (b - r) / d + 2.
    } else {
        (r - g) / d + 4.
    };
    [h / 6., if v == 0. { 0. } else { d / v }, v]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance([r, g, b]: Rgb) -> f64 {
        let of = |c: u8| {
            let c = f64::from(c) / 255.;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * of(r) + 0.7152 * of(g) + 0.0722 * of(b)
    }

    fn contrast(a: Rgb, b: Rgb) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// https://www.w3.org/TR/WCAG22/#contrast-minimum
    #[test]
    fn white_text_is_readable_on_glass_over_any_colour_and_on_the_accent() {
        for r in (0..=255).step_by(51) {
            for g in (0..=255).step_by(51) {
                for b in (0..=255).step_by(51) {
                    let mut bytes = [b, g, r, 255].repeat(120 * 60);
                    let mut canvas = Canvas::new(120, 60, &mut bytes).unwrap();
                    canvas.pane(Rect::new(10., 10., 100., 40.), 20., 1.);
                    // Where text goes: further in than the light of the rim.
                    for (x, y) in [(60, 30), (30, 24), (90, 36)] {
                        let [b, g, r, a] = canvas.pixels[y * 120 + x];
                        assert_eq!(a, 255);
                        assert!(contrast(WHITE, [r, g, b]) >= 4.5, "{r} {g} {b}");
                    }
                }
            }
        }
        assert!(contrast(WHITE, ACCENT) >= 4.5);
    }

    #[test]
    fn a_pane_leaves_everything_beyond_its_shadow_alone() {
        let before: Vec<u8> = (0..200 * 100)
            .flat_map(|i| [i as u8, (i / 7) as u8, (i / 200) as u8, 255])
            .collect();
        for scale in [1., 1.5, 2.] {
            let mut bytes = before.clone();
            let r = Rect::new(70., 40., 60., 20.);
            Canvas::new(200, 100, &mut bytes)
                .unwrap()
                .pane(r, 10., scale);
            let far = 18. * scale + 1.;
            let mut changed = 0;
            for (i, (a, b)) in (before.as_chunks::<4>().0.iter())
                .zip(bytes.as_chunks::<4>().0)
                .enumerate()
            {
                let (x, y) = ((i % 200) as f32 + 0.5, (i / 200) as f32 + 0.5);
                if r.edge(10., x, y).0 > far {
                    assert_eq!(a, b, "{x}, {y}");
                }
                changed += usize::from(a != b);
            }
            assert!(changed > 1000);
        }
    }

    #[test]
    fn everything_can_reach_past_the_canvas() {
        let mut bytes = vec![255; 40 * 30 * 4];
        let mut c = Canvas::new(40, 30, &mut bytes).unwrap();
        for r in [
            Rect::new(-20., -20., 30., 30.),
            Rect::new(35., 25., 80., 80.),
            Rect::new(-500., -500., 20., 20.),
        ] {
            c.pane(r, 8., 2.);
            c.fill(r, 8., WHITE, 1.);
            c.button(r, 8., ACCENT, 1.);
            c.knob(r.center(), 6., Some(ACCENT), 1.);
        }
        assert!(Canvas::new(40, 31, &mut bytes).is_none());
    }

    #[test]
    fn colours_survive_hue_saturation_and_value() {
        for r in (0..=255).step_by(15) {
            for g in (0..=255).step_by(15) {
                for b in (0..=255).step_by(15) {
                    assert_eq!(to_rgb(to_hsv([r, g, b])), [r, g, b]);
                }
            }
        }
        assert_eq!(to_rgb([0., 1., 1.]), [255, 0, 0]);
        assert_eq!(to_rgb([1. / 3., 1., 1.]), [0, 255, 0]);
    }
}
