use super::{Notice, PinImage};
use ft_shot_core::{pin::Viewport, region::DesktopRect};

pub const BORDER_PX: i32 = 2;
type Pixel = [u8; 4];

pub struct RenderedSurface {
    width: i32,
    height: i32,
    pixels: Vec<u8>,
}

impl RenderedSurface {
    pub fn width(&self) -> i32 {
        self.width
    }
    pub fn height(&self) -> i32 {
        self.height
    }
    pub fn bgra(&self) -> &[u8] {
        &self.pixels
    }
}

fn premultiply([b, g, r, a]: Pixel) -> Pixel {
    if a == 255 {
        return [b, g, r, a];
    }
    let channel = |c: u8| ((u16::from(c) * u16::from(a) + 127) / 255) as u8;
    [channel(b), channel(g), channel(r), a]
}

// Filter associated colors so hidden RGB cannot bleed into visible pixels.
struct Sampler<'a> {
    pixels: &'a [Pixel],
    width: usize,
    height: usize,
    dx: f64,
    dy: f64,
}

impl Sampler<'_> {
    fn pixel(&self, x: usize, y: usize) -> Pixel {
        premultiply(self.pixels[y * self.width + x])
    }

    fn bilinear(&self, x: i32, y: i32) -> Pixel {
        let axis = |p: i32, step: f64, n: usize| {
            let t = ((f64::from(p) + 0.5) * step - 0.5).clamp(0.0, (n - 1) as f64);
            (t as usize, (t as usize + 1).min(n - 1), t.fract())
        };
        let (x0, x1, u) = axis(x, self.dx, self.width);
        let (y0, y1, v) = axis(y, self.dy, self.height);
        let [a, b, c, d] = [
            self.pixel(x0, y0),
            self.pixel(x1, y0),
            self.pixel(x0, y1),
            self.pixel(x1, y1),
        ];
        std::array::from_fn(|i| {
            let row = |l: u8, r: u8| f64::from(l) * (1. - u) + f64::from(r) * u;
            (row(a[i], b[i]) * (1. - v) + row(c[i], d[i]) * v).round() as u8
        })
    }

    fn area(&self, x: i32, y: i32) -> Pixel {
        // Weight edge texels by their fractional overlap with the footprint.
        let span = |p: i32, step: f64, n: usize| {
            let start = f64::from(p) * step;
            let end = f64::from(p + 1) * step;
            (start as usize..(end.ceil() as usize).min(n))
                .map(move |i| (i, end.min((i + 1) as f64) - start.max(i as f64)))
        };
        let mut sum = [0.; 4];
        for (sy, h) in span(y, self.dy, self.height) {
            for (sx, w) in span(x, self.dx, self.width) {
                for (s, c) in sum.iter_mut().zip(self.pixel(sx, sy)) {
                    *s += f64::from(c) * w * h;
                }
            }
        }
        sum.map(|s| (s / (self.dx * self.dy)).round() as u8)
    }
}

fn dimensions(r: DesktopRect) -> Result<(i32, i32), Notice> {
    match (r.right.checked_sub(r.left), r.bottom.checked_sub(r.top)) {
        (Some(w), Some(h)) if w > 0 && h > 0 => Ok((w, h)),
        _ => Err(Notice::OutOfMemory),
    }
}

pub fn render_viewport(image: &PinImage, viewport: &Viewport) -> Result<RenderedSurface, Notice> {
    render(image, viewport, |v, n| {
        v.try_reserve_exact(n).map_err(|_| Notice::OutOfMemory)
    })
}

fn render(
    image: &PinImage,
    v: &Viewport,
    reserve: impl FnOnce(&mut Vec<u8>, usize) -> Result<(), Notice>,
) -> Result<RenderedSurface, Notice> {
    let w = v.window;
    let c = v.content;
    let (width, height) = dimensions(w)?;
    let (cw, ch) = dimensions(c)?;
    if v.outer.intersection(w) != Some(w) || v.destination != c.intersection(w) {
        return Err(Notice::OutOfMemory);
    }
    let len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or(Notice::OutOfMemory)?;
    let mut pixels = Vec::new();
    reserve(&mut pixels, len)?;
    pixels.resize(len, 0);
    let sampler = Sampler {
        pixels: image.bgra.as_chunks().0,
        width: image.width as usize,
        height: image.height as usize,
        dx: f64::from(image.width) / f64::from(cw),
        dy: f64::from(image.height) / f64::from(ch),
    };
    let exact = (cw, ch) == (image.width as i32, image.height as i32);
    let downsample = sampler.dx > 2. || sampler.dy > 2.;
    for (y, row) in (w.top..w.bottom).zip(
        pixels
            .as_chunks_mut::<4>()
            .0
            .chunks_exact_mut(width as usize),
    ) {
        let dest = v.destination.filter(|d| (d.top..d.bottom).contains(&y));
        let frame = |x: i32| {
            let b = v.borders;
            let outside = (b.left && x < c.left)
                || (b.right && x >= c.right)
                || (b.top && y < c.top)
                || (b.bottom && y >= c.bottom);
            if !outside {
                return [0; 4];
            }
            if x < c.left.saturating_sub(1)
                || x > c.right
                || y < c.top.saturating_sub(1)
                || y > c.bottom
            {
                [0, 0, 0, 180]
            } else {
                [210; 4]
            }
        };
        let (left, right) = dest.map_or((w.right, w.right), |d| (d.left, d.right));
        for x in (w.left..left).chain(right..w.right) {
            row[(x - w.left) as usize] = frame(x);
        }
        if left == right {
            continue;
        }
        let sy = y - c.top;
        let sx = left - c.left;
        let out = &mut row[(left - w.left) as usize..(right - w.left) as usize];
        if exact {
            let offset = sy as usize * sampler.width + sx as usize;
            for (dst, &src) in out.iter_mut().zip(&sampler.pixels[offset..]) {
                *dst = premultiply(src);
            }
        } else {
            for (x, dst) in (sx..right - c.left).zip(out.iter_mut()) {
                *dst = if downsample {
                    sampler.area(x, sy)
                } else {
                    sampler.bilinear(x, sy)
                };
            }
        }
        // A zero alpha would let clicks pass through a layered window.
        // https://learn.microsoft.com/windows/win32/winmsg/window-features#layered-windows
        for pixel in out {
            pixel[3] = pixel[3].max(1)
        }
    }
    Ok(RenderedSurface {
        width,
        height,
        pixels,
    })
}

#[cfg(test)]
#[test]
fn failed_reservation_preserves_original() {
    use ft_shot_core::pin::{PinId, PinPlacement, PinView};
    let image = PinImage::from_vec(1, 1, vec![42; 4]).unwrap();
    let view = PinView::new(
        PinId(1),
        1,
        1,
        PinPlacement::AtDesktop { left: 0, top: 0 },
        false,
    )
    .unwrap();
    let v = view.viewport(view.content_rect(), BORDER_PX).unwrap();
    assert!(matches!(
        render(&image, &v, |_, _| Err(Notice::OutOfMemory)),
        Err(Notice::OutOfMemory)
    ));
    assert_eq!(image.as_output_image().bgra, [42; 4]);
}
