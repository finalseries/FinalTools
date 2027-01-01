//! From the pictures of a film to those of a GIF. Each one has only the part
//! that changed, with up to 255 colours that are chosen for it alone, and one
//! more where the picture before is still right.

/// Red, green, blue, and nothing.
pub type Pixel = [u8; 4];

/// A picture as a decoder gives it: the brightness of every pixel, then one
/// colour for each square of four. There can be more of it on the right and
/// below than is to be seen.
#[derive(Clone, Copy)]
pub struct Nv12<'a> {
    pub data: &'a [u8],
    /// Bytes in a row, and rows of brightness.
    pub pitch: usize,
    pub rows: usize,
}

/// Parts of 65536, for BT.709 in the limited range: the reverse of what
/// `nv12` does.
const LIGHT: i32 = 76309;
const RED_V: i32 = 117489;
const GREEN_U: i32 = -13975;
const GREEN_V: i32 = -34925;
const BLUE_U: i32 = 138438;

impl Nv12<'_> {
    /// The upper left part of this size. None if there is not as much.
    pub fn pixels(self, (width, height): (usize, usize), out: &mut Vec<Pixel>) -> Option<()> {
        let Self { data, pitch, rows } = self;
        if width == 0 || height == 0 || width.checked_next_multiple_of(2)? > pitch || height > rows {
            return None;
        }
        let (light, colors) = data.split_at_checked(pitch.checked_mul(rows)?)?;
        if colors.len() < height.div_ceil(2).checked_mul(pitch)? {
            return None;
        }
        out.resize(width * height, [0; 4]);
        for (y, line) in out.chunks_exact_mut(width).enumerate() {
            let light = &light[y * pitch..][..width];
            let colors = colors[y / 2 * pitch..][..width.next_multiple_of(2)].as_chunks::<2>().0;
            for ((two, light), [u, v]) in line.chunks_mut(2).zip(light.chunks(2)).zip(colors) {
                let (u, v) = (i32::from(*u) - 128, i32::from(*v) - 128);
                let color = [v * RED_V, u * GREEN_U + v * GREEN_V, u * BLUE_U];
                for (pixel, light) in two.iter_mut().zip(light) {
                    let light = (i32::from(*light) - 16) * LIGHT + (1 << 15);
                    let [r, g, b] = color.map(|color| ((light + color) >> 16).clamp(0, 255) as u8);
                    *pixel = [r, g, b, 0];
                }
            }
        }
        Some(())
    }
}

/// How much of which pixels of a side of `from` is in each of one of `to`. The
/// parts of one add up to `from`.
fn shares(from: usize, to: usize) -> Vec<(usize, Vec<u32>)> {
    let share = |n: usize| {
        let (begin, end) = (n * from, (n + 1) * from);
        let first = begin / to;
        let parts = (first..end.div_ceil(to)).map(|i| (end.min((i + 1) * to) - begin.max(i * to)) as u32);
        (first, parts.collect())
    };
    (0..to).map(share).collect()
}

/// Makes pictures of one size smaller: each pixel is the mean of what it covers.
pub struct Scale {
    from: (usize, usize),
    to: (usize, usize),
    columns: Vec<(usize, Vec<u32>)>,
    rows: Vec<(usize, Vec<u32>)>,
    /// One row of the picture that is as narrow already, and which it is.
    narrow: Vec<[u32; 3]>,
    sums: Vec<[u32; 3]>,
}

/// What a sum of a row keeps of its fractions.
const FINE: u32 = 16;

impl Scale {
    pub fn new(from: (usize, usize), to: (usize, usize)) -> Self {
        Self {
            from,
            to,
            columns: shares(from.0, to.0),
            rows: shares(from.1, to.1),
            narrow: vec![[0; 3]; to.0],
            sums: vec![[0; 3]; to.0],
        }
    }

    /// Whether there is anything to do.
    pub fn changes(&self) -> bool {
        self.from != self.to
    }

    pub fn apply(&mut self, picture: &[Pixel], out: &mut Vec<Pixel>) {
        assert_eq!(picture.len(), self.from.0 * self.from.1);
        out.clear();
        let (width, height) = (self.from.0 as u32, self.from.1 as u32);
        let mut there = usize::MAX;
        for (first, parts) in &self.rows {
            self.sums.fill([0; 3]);
            for (y, part) in (*first..).zip(parts) {
                // Two rows that are next to each other can need the same one.
                if std::mem::replace(&mut there, y) != y {
                    let row = &picture[y * self.from.0..][..self.from.0];
                    for (to, (first, parts)) in self.narrow.iter_mut().zip(&self.columns) {
                        let mut sum = [0; 3];
                        for (pixel, part) in row[*first..].iter().zip(parts) {
                            for (sum, color) in sum.iter_mut().zip(pixel) {
                                *sum += u32::from(*color) * part;
                            }
                        }
                        *to = sum.map(|sum| (sum * FINE + width / 2) / width);
                    }
                }
                for (sum, color) in self.sums.iter_mut().flatten().zip(self.narrow.iter().flatten()) {
                    *sum += color * part;
                }
            }
            let whole = height * FINE;
            out.extend(self.sums.iter().map(|sum| {
                let [r, g, b] = sum.map(|sum| ((sum + whole / 2) / whole) as u8);
                [r, g, b, 0]
            }));
        }
    }
}

/// Six bits of each colour.
const CELLS: usize = 1 << 18;

fn cell(pixel: &Pixel) -> usize {
    let [r, g, b, _] = pixel.map(|color| usize::from(color >> 2));
    r << 12 | g << 6 | b
}

fn side(cell: u32, axis: usize) -> u32 {
    cell >> (12 - 6 * axis) & 63
}

/// Colours that will be one.
struct Group {
    cells: Vec<u32>,
    pixels: u64,
    /// The side it is cut across, and how much there is to gain by that.
    axis: usize,
    gain: f64,
    middle: f64,
}

/// Chooses colours. It is large, so there is one for all pictures.
struct Colors {
    count: Vec<u32>,
    sum: Vec<[u64; 3]>,
    /// Which colour a cell became.
    index: Vec<u8>,
}

impl Colors {
    fn new() -> Self {
        Self { count: vec![0; CELLS], sum: vec![[0; 3]; CELLS], index: vec![0; CELLS] }
    }

    fn group(&self, cells: Vec<u32>) -> Group {
        let (mut pixels, mut sums, mut squares) = (0, [0.; 3], [0.; 3]);
        for cell in &cells {
            let count = self.count[*cell as usize];
            pixels += u64::from(count);
            for axis in 0..3 {
                let at = f64::from(side(*cell, axis));
                sums[axis] += at * f64::from(count);
                squares[axis] += at * at * f64::from(count);
            }
        }
        let all = pixels as f64;
        let spread = |axis: usize| squares[axis] - sums[axis] * sums[axis] / all;
        let axis = (0..3).max_by(|a, b| spread(*a).total_cmp(&spread(*b))).unwrap_or(0);
        // A few pixels of their own colour have to count beside a large even
        // ground, or small things lose theirs.
        let gain = if cells.len() > 1 { spread(axis) / all.sqrt() } else { 0. };
        Group { cells, pixels, axis, gain, middle: sums[axis] / all }
    }

    /// At most `most` colours for these pixels, of which there is at least one.
    /// `index` has where each of them is after this.
    fn choose<'a>(&mut self, pixels: impl Iterator<Item = &'a Pixel>, most: usize) -> Vec<u8> {
        let mut used = Vec::new();
        for pixel in pixels {
            let cell = cell(pixel);
            if self.count[cell] == 0 {
                used.push(cell as u32);
            }
            self.count[cell] += 1;
            for (sum, color) in self.sum[cell].iter_mut().zip(pixel) {
                *sum += u64::from(*color);
            }
        }
        let mut groups = vec![self.group(used)];
        while groups.len() < most {
            let all = groups.iter().enumerate();
            let widest = all.max_by(|a, b| a.1.gain.total_cmp(&b.1.gain));
            let Some((n, _)) = widest.filter(|(_, group)| group.gain > 0.) else { break };
            let Group { cells, axis, middle, .. } = groups.swap_remove(n);
            let below = |cell: &u32| f64::from(side(*cell, axis)) <= middle;
            let (lower, upper): (Vec<_>, Vec<_>) = cells.into_iter().partition(below);
            groups.extend([self.group(lower), self.group(upper)]);
        }
        let mut colors = Vec::with_capacity(groups.len() * 3);
        for (n, group) in groups.iter().enumerate() {
            let mut sums = [0; 3];
            for cell in &group.cells {
                let cell = *cell as usize;
                self.index[cell] = n as u8;
                for (sum, part) in sums.iter_mut().zip(self.sum[cell]) {
                    *sum += part;
                }
                // For the next picture.
                (self.count[cell], self.sum[cell]) = (0, [0; 3]);
            }
            colors.extend(sums.map(|sum| ((sum + group.pixels / 2) / group.pixels.max(1)) as u8));
        }
        colors
    }
}

/// What one picture of a GIF has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub left: usize,
    pub top: usize,
    pub width: usize,
    pub height: usize,
    /// Red, green and blue of each, at most 256.
    pub colors: Vec<u8>,
    /// Where the picture before shows through.
    pub clear: Option<u8>,
    /// For each pixel, row after row.
    pub indices: Vec<u8>,
}

/// Turns pictures that follow each other into parts.
pub struct Changes {
    size: (usize, usize),
    /// What is to be seen so far, before its colours were chosen. None before
    /// the first picture.
    shown: Option<Vec<Pixel>>,
    changed: Vec<bool>,
    colors: Colors,
}

/// A film is never quite still. Less than this is not seen, and what moves
/// leaves no trace.
const STILL: u8 = 2;

impl Changes {
    pub fn new(size: (usize, usize)) -> Self {
        Self { size, shown: None, changed: vec![true; size.0 * size.1], colors: Colors::new() }
    }

    /// None if it looks as the one before.
    pub fn next(&mut self, picture: &[Pixel]) -> Option<Part> {
        let (width, height) = self.size;
        assert_eq!(picture.len(), width * height);
        let (mut left, mut right, mut top, mut bottom) = (0, width, 0, height);
        if let Some(shown) = &self.shown {
            (left, right, top, bottom) = (width, 0, height, 0);
            let rows = picture.chunks_exact(width).zip(shown.chunks_exact(width));
            for (y, ((new, old), changed)) in rows.zip(self.changed.chunks_exact_mut(width)).enumerate() {
                if new == old {
                    changed.fill(false);
                    continue;
                }
                for ((new, old), changed) in new.iter().zip(old).zip(&mut *changed) {
                    *changed = (0..3).any(|n| new[n].abs_diff(old[n]) > STILL);
                }
                if let Some(first) = changed.iter().position(|changed| *changed) {
                    let last = changed.iter().rposition(|changed| *changed).unwrap_or(first);
                    (left, right) = (left.min(first), right.max(last + 1));
                    (top, bottom) = (top.min(y), y + 1);
                }
            }
            if right == 0 {
                return None;
            }
        }
        let changed = || picture.iter().zip(&self.changed).filter(|(_, changed)| **changed);
        let mut colors = self.colors.choose(changed().map(|(pixel, _)| pixel), 255);
        let Some(shown) = &mut self.shown else {
            self.shown = Some(picture.to_vec());
            let indices = picture.iter().map(|pixel| self.colors.index[cell(pixel)]).collect();
            return Some(Part { left, top, width, height, colors, clear: None, indices });
        };
        let clear = (colors.len() / 3) as u8;
        colors.extend([0; 3]);
        let mut indices = Vec::with_capacity((right - left) * (bottom - top));
        for y in top..bottom {
            let row = y * width + left..y * width + right;
            let pixels = picture[row.clone()].iter().zip(&mut shown[row.clone()]);
            indices.extend(pixels.zip(&self.changed[row]).map(|((new, old), changed)| {
                if *changed {
                    *old = *new;
                    self.colors.index[cell(new)]
                } else {
                    clear
                }
            }));
        }
        Some(Part { left, top, width: right - left, height: bottom - top, colors, clear: Some(clear), indices })
    }
}
