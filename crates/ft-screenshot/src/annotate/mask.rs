use super::{Canvas, LocalRect, Notice, Pixel, Reserve, Thickness};

impl Canvas<'_> {
    pub(super) fn mosaic(&mut self, bounds: LocalRect, block: u32) {
        let Some(area) = bounds.clip(self.width, self.height) else {
            return;
        };
        for block in area.mosaic_blocks(block) {
            let n = u64::from(block.width()) * u64::from(block.height());
            let mut sums = [0u64; 3];
            let rows = block.top..block.bottom;
            let left = i64::from(block.left);
            let right = i64::from(block.right);
            for y in rows.clone() {
                for pixel in self.span(y.into(), left, right) {
                    for c in 0..3 {
                        sums[c] += u64::from(pixel[c]);
                    }
                }
            }
            let [b, g, r] = sums.map(|sum| ((sum + n / 2) / n) as u8);
            for y in rows {
                self.span(y.into(), left, right).fill([b, g, r, 255]);
            }
        }
    }

    pub(super) fn blur(
        &mut self,
        bounds: LocalRect,
        size: Thickness,
        allocate: Reserve,
    ) -> Result<(), Notice> {
        let Some(area) = bounds.clip(self.width, self.height) else {
            return Ok(());
        };
        let w = area.width() as usize;
        let h = area.height() as usize;
        // The clipped area fits the already validated canvas.
        let mut tmp = Vec::new();
        allocate(&mut tmp, w * h * 4)?;
        tmp.resize(w * h * 4, 0);
        let rows = tmp.as_chunks_mut::<4>().0;
        let pitch = self.width as usize;
        let offset = area.top as usize * pitch + area.left as usize;
        let dst = &mut self.pixels[offset..];
        let window = Window::new(size);
        for _ in 0..3 {
            for y in 0..h {
                window.horizontal(&dst[y * pitch..][..w], &mut rows[y * w..][..w]);
            }
            window.vertical(rows, w, h, dst, pitch);
        }
        Ok(())
    }
}

struct Window {
    radius: usize,
    reciprocal: u32,
}

impl Window {
    fn new(size: Thickness) -> Self {
        // At most 145 samples. Even with the rounding bias a channel is
        // at most 145 * 255 + 72 = 37047.
        const { assert!(Thickness::MAX.blur_px() <= 72) };
        let radius = size.blur_px();
        Self {
            radius: radius as usize,
            reciprocal: (1u32 << 24).div_ceil(2 * radius + 1),
        }
    }

    fn average(&self, sum: u16) -> u8 {
        // For biased sum s and window length n, rounding the reciprocal
        // up adds less than 37047 / 2^24 < 1/n to s/n. Its floor cannot
        // change, and the product fits u32 since s/n < 255.5.
        ((u32::from(sum) * self.reciprocal) >> 24) as u8
    }

    // Count the first sample r + 1 times and include the rounding bias
    // once. Sliding the window then leaves the bias in place.
    fn initial(&self, first: u8) -> u16 {
        let r = self.radius as u16;
        u16::from(first) * (r + 1) + r
    }

    fn horizontal(&self, src: &[Pixel], dst: &mut [Pixel]) {
        let r = self.radius;
        let last = src.len() - 1;
        let [b, g, red, _] = src[0];
        let mut sum = [b, g, red].map(|v| self.initial(v));
        for i in 1..=r {
            let pixel = src[i.min(last)];
            for c in 0..3 {
                sum[c] += u16::from(pixel[c]);
            }
        }
        for (x, out) in dst.iter_mut().enumerate() {
            let [b, g, red] = sum.map(|s| self.average(s));
            *out = [b, g, red, 255];
            let remove = src[x.saturating_sub(r)];
            let add = src[(x + r + 1).min(last)];
            for c in 0..3 {
                sum[c] = sum[c] - u16::from(remove[c]) + u16::from(add[c]);
            }
        }
    }

    // Keep a bounded strip of column sums on the stack, so each update
    // reads and writes adjacent pixels even on a wide canvas. Horizontal
    // output is opaque, so processing all four bytes together keeps A=255.
    fn vertical(&self, src: &[Pixel], w: usize, h: usize, dst: &mut [Pixel], pitch: usize) {
        const STRIP: usize = 512;
        let r = self.radius;
        let mut sums = [0u16; STRIP * 4];
        for x in (0..w).step_by(STRIP) {
            let len = (w - x).min(STRIP);
            let row = |y: usize| src[y.min(h - 1) * w + x..][..len].as_flattened();
            let sums = &mut sums[..len * 4];
            for (sum, &v) in sums.iter_mut().zip(row(0)) {
                *sum = self.initial(v);
            }
            for i in 1..=r {
                for (sum, &v) in sums.iter_mut().zip(row(i)) {
                    *sum += u16::from(v);
                }
            }
            for y in 0..h {
                let out = dst[y * pitch + x..][..len].as_flattened_mut();
                let remove = row(y.saturating_sub(r));
                let add = row(y + r + 1);
                for i in 0..len * 4 {
                    out[i] = self.average(sums[i]);
                    sums[i] = sums[i] - u16::from(remove[i]) + u16::from(add[i]);
                }
            }
        }
    }
}

#[test]
fn average_matches_rounded_division_for_every_channel_sum() {
    for value in u8::from(Thickness::MIN)..=u8::from(Thickness::MAX) {
        let size = Thickness::try_from(value).unwrap();
        let window = Window::new(size);
        let radius = size.blur_px();
        let n = 2 * radius + 1;
        for sum in 0..=255 * n {
            let biased = sum + radius;
            assert_eq!(window.average(biased as u16), (biased / n) as u8);
        }
    }
}
