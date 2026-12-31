//! Pictures made smaller, row by row, so that a large one is never needed as a
//! whole. Each new pixel is the exact average of the area it stands for.

/// Fits in `within`, keeps the aspect ratio and is never larger than the
/// picture. None without any room.
pub fn fit((width, height): (u32, u32), within: (u32, u32)) -> Option<(u32, u32)> {
    if [width, height, within.0, within.1].contains(&0) {
        return None;
    }
    if width <= within.0 && height <= within.1 {
        return Some((width, height));
    }
    let part = |side: u32, of: u32, whole: u32| {
        let rounded = u64::from(side) * u64::from(of) + u64::from(whole) / 2;
        ((rounded / u64::from(whole)) as u32).max(1)
    };
    // Whichever side is further beyond its limit decides.
    let by_width =
        u64::from(width) * u64::from(within.1) >= u64::from(height) * u64::from(within.0);
    Some(if by_width {
        (within.0, part(height, within.0, width).min(within.1))
    } else {
        (part(width, within.1, height).min(within.0), within.1)
    })
}

/// Feed it whole rows of BGRA with straight alpha, from the top.
pub struct Shrink {
    from: (usize, usize),
    to: (usize, usize),
    /// Rows taken so far.
    row: usize,
    /// One row, with its width reduced.
    narrow: Vec<[u64; 4]>,
    sums: Vec<[u64; 4]>,
    out: Vec<u8>,
}

impl Shrink {
    /// `to` is no larger than `from` in either direction.
    pub fn new(from: (u32, u32), to: (u32, u32)) -> Self {
        let usize2 = |(w, h): (u32, u32)| (w as usize, h as usize);
        let (from, to) = (usize2(from), usize2(to));
        Self {
            from,
            to,
            row: 0,
            narrow: vec![[0; 4]; to.0],
            sums: vec![[0; 4]; to.0],
            out: Vec::with_capacity(to.0 * to.1 * 4),
        }
    }

    pub fn rows(&mut self, bgra: &[u8]) {
        for row in bgra.chunks_exact(self.from.0 * 4) {
            if self.from == self.to {
                self.out.extend_from_slice(row);
            } else {
                self.add(row);
            }
        }
    }

    /// None if rows are missing.
    pub fn finish(self) -> Option<Vec<u8>> {
        (self.out.len() == self.to.0 * self.to.1 * 4).then_some(self.out)
    }

    fn add(&mut self, row: &[u8]) {
        if self.row >= self.from.1 {
            return;
        }
        // Measured in parts of a pixel: an old one is `to` wide and a new one
        // `from`, so a new one takes whole old ones and a piece at each end.
        let (step, room) = (self.to.0 as u64, self.from.0 as u64);
        let pixels = row.as_chunks::<4>().0;
        let (mut at, mut used) = (0, 0);
        for new in &mut self.narrow {
            *new = [0; 4];
            let mut left = room;
            if used > 0 {
                add(new, shown(&pixels[at]), step - used);
                left -= step - used;
                at += 1;
            }
            let whole = (left / step) as usize;
            let mut sum = [0; 4];
            for pixel in &pixels[at..at + whole] {
                add(&mut sum, shown(pixel), 1);
            }
            add(new, sum, step);
            at += whole;
            used = left % step;
            if used > 0 {
                add(new, shown(&pixels[at]), used);
            }
        }
        // The same from top to bottom.
        let (step, room) = (self.to.1 as u64, self.from.1 as u64);
        let left = room - self.row as u64 * step % room;
        let first = step.min(left);
        for (sum, value) in self.sums.iter_mut().zip(&self.narrow) {
            add(sum, *value, first);
        }
        if first == left {
            self.end_row();
            for (sum, value) in self.sums.iter_mut().zip(&self.narrow) {
                add(sum, *value, step - first);
            }
        }
        self.row += 1;
    }

    fn end_row(&mut self) {
        let area = self.from.0 as u64 * self.from.1 as u64;
        for [blue, green, red, alpha] in &mut self.sums {
            let colour = |sum: u64| ((sum + *alpha / 2) / (*alpha).max(1)) as u8;
            let pixel = [colour(*blue), colour(*green), colour(*red)];
            self.out.extend_from_slice(&pixel);
            self.out.push(((*alpha + area / 2) / area) as u8);
        }
        self.sums.fill([0; 4]);
    }
}

/// Colours count as much as they can be seen.
fn shown(&[blue, green, red, alpha]: &[u8; 4]) -> [u64; 4] {
    let part = |colour| u64::from(u16::from(colour) * u16::from(alpha));
    [part(blue), part(green), part(red), alpha.into()]
}

fn add(sum: &mut [u64; 4], value: [u64; 4], weight: u64) {
    for (s, v) in sum.iter_mut().zip(value) {
        *s += v * weight;
    }
}
