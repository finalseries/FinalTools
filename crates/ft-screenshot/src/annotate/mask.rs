use super::{Canvas, LocalRect, Notice, Pixel, Reserve};

impl Canvas<'_> {
    pub(super) fn mosaic(&mut self, bounds: LocalRect) {
        let Some(area) = bounds.clip(self.width, self.height) else {
            return;
        };
        for block in area.mosaic_blocks() {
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

    pub(super) fn blur(&mut self, bounds: LocalRect, allocate: Reserve) -> Result<(), Notice> {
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
        for _ in 0..3 {
            for y in 0..h {
                sweep(&dst[y * pitch..], 1, &mut rows[y * w..], 1, w);
            }
            for x in 0..w {
                sweep(&rows[x..], w, &mut dst[x..], pitch, h);
            }
        }
        Ok(())
    }
}

// One row or column. Replicate both edge samples, including for spans
// shorter than the 37-pixel window. Each sum fits in 37 * 255.
fn sweep(src: &[Pixel], step: usize, dst: &mut [Pixel], stride: usize, len: usize) {
    const R: usize = 18;
    const N: u16 = (2 * R + 1) as u16;
    let sample = |i: usize| src[i.min(len - 1) * step];
    let mut sum = [0u16; 3];
    for i in 0..=2 * R {
        let pixel = sample(i.saturating_sub(R));
        for c in 0..3 {
            sum[c] += u16::from(pixel[c]);
        }
    }
    for i in 0..len {
        let [b, g, r] = sum.map(|s| ((s + N / 2) / N) as u8);
        dst[i * stride] = [b, g, r, 255];
        let remove = sample(i.saturating_sub(R));
        let add = sample(i + R + 1);
        for c in 0..3 {
            sum[c] = sum[c] - u16::from(remove[c]) + u16::from(add[c]);
        }
    }
}
