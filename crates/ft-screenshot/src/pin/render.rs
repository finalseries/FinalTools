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
    pub fn into_bgra(self) -> Vec<u8> {
        self.pixels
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
    fn axis(p: i32, step: f64, n: usize) -> (usize, usize, f64) {
        let t = ((f64::from(p) + 0.5) * step - 0.5).clamp(0.0, (n - 1) as f64);
        let first = t as i32;
        let fraction = t - f64::from(first);
        (first as usize, (first as usize + 1).min(n - 1), fraction)
    }

    fn bilinear_row(&self, x: i32, y: i32, out: &mut [Pixel], columns: &[(usize, usize, f64)]) {
        let (y0, y1, v) = Self::axis(y, self.dy, self.height);
        let row = |y| &self.pixels[y * self.width..][..self.width];
        let (top, bottom) = (row(y0), row(y1));
        for (i, dst) in out.iter_mut().enumerate() {
            let (x0, x1, u) = columns
                .get(i)
                .copied()
                .unwrap_or_else(|| Self::axis(x + i as i32, self.dx, self.width));
            let samples = [top[x0], top[x1], bottom[x0], bottom[x1]];
            let channel = |[a, b, c, d]: [Pixel; 4], i: usize| {
                let mix = |l: u8, r: u8| f64::from(l) * (1. - u) + f64::from(r) * u;
                let value = mix(a[i], b[i]) * (1. - v) + mix(c[i], d[i]) * v;
                // Doubling is exact. Keep the half bit to round nonnegative
                // channels up at ties without nudging values just below 0.5.
                ((value * 2.) as u16).div_ceil(2) as u8
            };
            *dst = if samples.iter().all(|p| p[3] == 255) {
                [
                    channel(samples, 0),
                    channel(samples, 1),
                    channel(samples, 2),
                    255,
                ]
            } else {
                let colors = samples.map(premultiply);
                std::array::from_fn(|i| channel(colors, i))
            };
        }
    }

    fn area(&self, x: i32, y: i32) -> Pixel {
        // Only the first and last columns can have fractional coverage.
        // A narrow footprint can start and end in the same column.
        let left = f64::from(x) * self.dx;
        let right = f64::from(x + 1) * self.dx;
        let first = left as usize;
        let end = (right.ceil() as usize).min(self.width);
        let first_weight = right.min((first + 1) as f64) - left;
        let last_weight = right.min(end as f64) - (end - 1) as f64;
        let top = f64::from(y) * self.dy;
        let bottom = f64::from(y + 1) * self.dy;
        let mut sum = [0.; 4];
        for sy in top as usize..(bottom.ceil() as usize).min(self.height) {
            let h = bottom.min((sy + 1) as f64) - top.max(sy as f64);
            // Keep row-major accumulation and the order of both multiplies.
            // Reassociating them can change rounding at half-channel values.
            let mut add = |pixel, w: f64| {
                for (s, c) in sum.iter_mut().zip(premultiply(pixel)) {
                    *s += f64::from(c) * w * h;
                }
            };
            let row = &self.pixels[sy * self.width..][first..end];
            add(row[0], first_weight);
            if let Some((&last, middle)) = row[1..].split_last() {
                for &pixel in middle {
                    add(pixel, 1.);
                }
                add(last, last_weight);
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
    // Cache only visible columns. For very wide or single-row views and
    // under memory pressure, compute the same coordinates on demand.
    let mut columns = Vec::new();
    if let Some(d) = v.destination.filter(|_| !exact && !downsample) {
        let count = d.width() as usize;
        if d.height() > 1 && count <= 16_384 && columns.try_reserve_exact(count).is_ok() {
            columns.extend(
                (d.left - c.left..d.right - c.left)
                    .map(|x| Sampler::axis(x, sampler.dx, sampler.width)),
            );
        }
    }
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
        } else if downsample {
            for (x, dst) in (sx..right - c.left).zip(out.iter_mut()) {
                *dst = sampler.area(x, sy);
            }
        } else {
            sampler.bilinear_row(sx, sy, out, &columns);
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
fn area_preserves_fractional_edges_and_accumulation_order() {
    let mut pixels = [[0, 0, 0, 255]; 32 * 3];
    for row in pixels.as_chunks_mut::<32>().0 {
        row[7] = [80, 0, 0, 128];
        row[10] = [80, 0, 0, 128];
    }
    let mut sampler = Sampler {
        pixels: &pixels,
        width: 32,
        height: 3,
        dx: 32. / 9.,
        dy: 3.,
    };
    // The two fractional edges give blue just below 17.5 in scan order.
    assert_eq!(sampler.area(2, 0), [17, 0, 0, 199]);

    // Vertical downsampling alone can select area filtering.
    sampler.dx = 0.5;
    assert_eq!(sampler.area(14, 0), [40, 0, 0, 128]);
}

#[cfg(test)]
#[test]
fn bilinear_rounds_at_half_and_preserves_the_value_just_below() {
    let mut pixels = [[0, 0, 0, 255]; 16];
    pixels[1] = [10, 1, 255, 255];
    let sampler = Sampler {
        pixels: &pixels,
        width: 4,
        height: 4,
        dx: 4. / 15.,
        dy: 4. / 15.,
    };
    let mut out = [[0; 4]];
    // The blue channel here evaluates to the f64 immediately below 0.5.
    sampler.bilinear_row(2, 4, &mut out, &[]);
    assert_eq!(out[0], [0, 0, 13, 255]);
    sampler.bilinear_row(7, 0, &mut out, &[]);
    assert_eq!(out[0], [5, 1, 128, 255]);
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
