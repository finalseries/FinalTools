//! Boxes that can be seen in a frozen picture: panels, cards, buttons, fields
//! and images. Worked out from the pixels alone, so nothing is asked of other
//! programs, and every kind of interface is treated the same.
//!
//! Three passes, each over runs of a row that are joined to the row above:
//!
//! 1. Areas of one flat colour, or of a slow gradient. A panel is one of them,
//!    with holes where something lies on it.
//! 2. Whatever lies between the large ones of those: the frame around a
//!    field, or a photo.
//! 3. Whatever lies between the ones of those that are boxes: a picture with
//!    large flat parts of its own.
//!
//! An area counts as a box if it reaches most of the way along all four sides
//! of the rectangle around it. A line of text does not.
use super::DesktopRect;
use std::collections::TryReserveError;

/// Largest step between neighbours in one area, for each colour channel.
const STEP: u8 = 2;
/// Shorter runs are the insides of letters and icons.
const RUN: usize = 4;
/// The smallest box, in logical pixels.
const SMALLEST: (i32, i32) = (28, 18);
/// How far a round corner may take a side inwards, in logical pixels.
const CORNER: i32 = 3;
/// A picture of noise has an area for every few pixels. Give up on those.
const AREAS: usize = 1 << 20;
const BOXES: usize = 4096;

type Pixel = [u8; 4];

fn alike(a: Pixel, b: Pixel) -> bool {
    (0..3).all(|c| a[c].abs_diff(b[c]) <= STEP)
}

#[derive(Clone, Copy)]
struct Area {
    left: u16,
    top: u16,
    right: u16,
    bottom: u16,
}

impl Area {
    fn width(self) -> i32 {
        i32::from(self.right) - i32::from(self.left)
    }
    fn height(self) -> i32 {
        i32::from(self.bottom) - i32::from(self.top)
    }
}

#[derive(Clone, Copy)]
struct Run {
    left: u16,
    right: u16,
    area: u32,
}

/// How far an area reaches along the sides of the rectangle around it.
#[derive(Clone, Copy, Default)]
struct Sides {
    /// Top and bottom: the longest of the rows close to them.
    level: [Longest; 2],
    /// Left and right: the number of rows that come close to them.
    upright: [u32; 2],
}

#[derive(Clone, Copy, Default)]
struct Longest {
    best: u32,
    row: u32,
    sum: u32,
}

impl Longest {
    /// Rows come in order. `row` counts from one, so that none is new.
    fn add(&mut self, row: u32, long: u32) {
        if self.row != row {
            (self.row, self.sum) = (row, 0);
        }
        self.sum += long;
        self.best = self.best.max(self.sum);
    }
}

/// Runs in row order and the areas they were joined to.
struct Areas {
    runs: Vec<Run>,
    /// Where each row starts, with the end of the last one.
    rows: Vec<u32>,
    parent: Vec<u32>,
    around: Vec<Area>,
}

impl Areas {
    /// `split` lists the runs of a row. `joined` says whether two of them that
    /// overlap in columns `left..right` belong together, given the lower row.
    /// None if there are too many areas.
    fn new(
        height: usize,
        reach: u16,
        mut split: impl FnMut(usize, &mut dyn FnMut(u16, u16)),
        joined: impl Fn(usize, usize) -> bool,
    ) -> Result<Option<Self>, TryReserveError> {
        let mut all = Self {
            runs: Vec::new(),
            rows: Vec::new(),
            parent: Vec::new(),
            around: Vec::new(),
        };
        all.rows.try_reserve_exact(height + 1)?;
        all.rows.push(0);
        let mut row: Vec<(u16, u16)> = Vec::new();
        for y in 0..height {
            row.clear();
            split(y, &mut |left, right| row.push((left, right)));
            all.runs.try_reserve(row.len())?;
            all.parent.try_reserve(row.len())?;
            all.around.try_reserve(row.len())?;
            let above = match y {
                0 => 0..0,
                _ => all.rows[y - 1] as usize..all.rows[y] as usize,
            };
            let mut first = above.start;
            for &(left, right) in &row {
                let mut area = None;
                while first < above.end && all.runs[first].right + reach <= left {
                    first += 1;
                }
                let mut i = first;
                while i < above.end && all.runs[i].left < right + reach {
                    let run = all.runs[i];
                    let (lo, hi) = (left.max(run.left), right.min(run.right));
                    let column = usize::from(lo.min(hi)).midpoint(usize::from(lo.max(hi)));
                    if joined(y, column) {
                        let other = all.root(run.area);
                        area = Some(match area {
                            Some(mine) => all.join(mine, other),
                            None => other,
                        });
                    }
                    i += 1;
                }
                let here = Area {
                    left,
                    top: y as u16,
                    right,
                    bottom: y as u16 + 1,
                };
                let area = match area {
                    Some(area) => {
                        all.grow(area, here);
                        area
                    }
                    None if all.parent.len() == AREAS => return Ok(None),
                    None => {
                        all.parent.push(all.parent.len() as u32);
                        all.around.push(here);
                        all.parent.len() as u32 - 1
                    }
                };
                all.runs.push(Run { left, right, area });
            }
            all.rows.push(all.runs.len() as u32);
        }
        for i in 0..all.runs.len() {
            all.runs[i].area = all.root(all.runs[i].area);
        }
        Ok(Some(all))
    }

    fn root(&mut self, mut area: u32) -> u32 {
        while self.parent[area as usize] != area {
            let up = self.parent[area as usize];
            self.parent[area as usize] = self.parent[up as usize];
            area = up;
        }
        area
    }

    fn grow(&mut self, area: u32, by: Area) {
        let a = &mut self.around[area as usize];
        *a = Area {
            left: a.left.min(by.left),
            top: a.top.min(by.top),
            right: a.right.max(by.right),
            bottom: a.bottom.max(by.bottom),
        };
    }

    fn join(&mut self, a: u32, b: u32) -> u32 {
        // The older one stays, which keeps the chains short.
        let (keep, gone) = (a.min(b), a.max(b));
        if keep != gone {
            self.parent[gone as usize] = keep;
            self.grow(keep, self.around[gone as usize]);
        }
        keep
    }

    fn row(&self, y: usize) -> &[Run] {
        &self.runs[self.rows[y] as usize..self.rows[y + 1] as usize]
    }

    /// Which areas have at least this size and reach along `percent` of each
    /// side.
    fn boxes(
        &self,
        (width, height): (i32, i32),
        corner: i32,
        percent: u32,
    ) -> Result<Vec<bool>, TryReserveError> {
        let mut sides: Vec<Sides> = Vec::new();
        sides.try_reserve_exact(self.around.len())?;
        sides.resize(self.around.len(), Sides::default());
        for y in 0..self.rows.len() - 1 {
            for run in self.row(y) {
                let a = self.around[run.area as usize];
                if a.width() < width || a.height() < height {
                    continue;
                }
                let Sides { level, upright } = &mut sides[run.area as usize];
                let long = u32::from(run.right - run.left);
                let row = y as u32 + 1;
                if y as i32 <= i32::from(a.top) + corner {
                    level[0].add(row, long);
                }
                if y as i32 >= i32::from(a.bottom) - 1 - corner {
                    level[1].add(row, long);
                }
                upright[0] += u32::from(i32::from(run.left) <= i32::from(a.left) + corner);
                upright[1] += u32::from(i32::from(run.right) >= i32::from(a.right) - corner);
            }
        }
        let mut found = Vec::new();
        found.try_reserve_exact(self.around.len())?;
        found.extend(self.around.iter().zip(&sides).map(|(a, sides)| {
            let along = |n: u32, of: i32| u64::from(n) * 100 >= of as u64 * u64::from(percent);
            a.width() >= width
                && a.height() >= height
                && sides.level.iter().all(|l| along(l.best, a.width()))
                && sides.upright.iter().all(|n| along(*n, a.height()))
        }));
        Ok(found)
    }

    fn collect(&self, chosen: &[bool], out: &mut Vec<Area>) -> Result<(), TryReserveError> {
        for (&area, _) in self
            .around
            .iter()
            .zip(chosen)
            .filter(|(_, chosen)| **chosen)
        {
            out.try_reserve(1)?;
            out.push(area);
        }
        Ok(())
    }

    /// What lies between the runs of the areas in `ground`.
    fn between(&self, w: usize, ground: &[bool]) -> Result<Option<Self>, TryReserveError> {
        let split = |y, add: &mut dyn FnMut(u16, u16)| {
            let mut left = 0;
            for run in self.row(y).iter().filter(|run| ground[run.area as usize]) {
                if run.left > left {
                    add(left, run.left);
                }
                left = run.right;
            }
            if usize::from(left) < w {
                add(left, w as u16);
            }
        };
        Self::new(self.rows.len() - 1, 1, split, |_, _| true)
    }
}

/// The boxes on one monitor, the smallest first. Empty for a picture that is
/// nothing but noise.
pub fn boxes(
    screen: DesktopRect,
    bgra: &[u8],
    dpi: u32,
) -> Result<Vec<DesktopRect>, TryReserveError> {
    let (w, h) = (screen.width() as usize, screen.height() as usize);
    let pixels = bgra.as_chunks::<4>().0;
    let mut found = Vec::new();
    if w.max(h) >= usize::from(u16::MAX) || pixels.len() != w * h || pixels.is_empty() {
        return Ok(found);
    }
    let px = |n: i32| (i64::from(n) * i64::from(dpi) / 96).max(1) as i32;
    let smallest = (px(SMALLEST.0), px(SMALLEST.1));
    let corner = px(CORNER);

    let flat = Areas::new(
        h,
        0,
        |y, add| {
            let row = &pixels[y * w..][..w];
            let mut left = 0;
            for x in 1..=w {
                if x == w || !alike(row[x - 1], row[x]) {
                    if x - left >= RUN {
                        add(left as u16, x as u16);
                    }
                    left = x;
                }
            }
        },
        |y, x| alike(pixels[(y - 1) * w + x], pixels[y * w + x]),
    )?;
    let Some(flat) = flat else {
        return Ok(Vec::new());
    };
    let mut areas = Vec::new();
    let panels = flat.boxes(smallest, corner, 40)?;
    flat.collect(&panels, &mut areas)?;
    let mut large = Vec::new();
    large.try_reserve_exact(flat.around.len())?;
    large.extend((flat.around.iter()).map(|a| a.width() >= smallest.0 && a.height() >= smallest.1));
    for ground in [large, panels] {
        if let Some(rest) = flat.between(w, &ground)? {
            rest.collect(&rest.boxes(smallest, corner, 60)?, &mut areas)?;
        }
    }

    // A frame and the panel within are one box, the outer one. In the order of
    // their left edges only close neighbours can be such a pair.
    areas.sort_unstable_by_key(|a| (a.left, a.top, u16::MAX - a.right, u16::MAX - a.bottom));
    found.try_reserve_exact(areas.len())?;
    let near = |a: u16, b: u16| i32::from(a.abs_diff(b)) <= corner;
    for (i, a) in areas.iter().enumerate() {
        let twin = |b: &Area| {
            near(a.top, b.top)
                && near(a.right, b.right)
                && near(a.bottom, b.bottom)
                && (b.width() * b.height()) > (a.width() * a.height())
        };
        let before = areas[..i].iter().rev().take_while(|b| near(b.left, a.left));
        let after = areas[i + 1..].iter().take_while(|b| near(b.left, a.left));
        if !before.chain(after).any(twin) {
            found.push(DesktopRect {
                left: screen.left + i32::from(a.left),
                top: screen.top + i32::from(a.top),
                right: screen.left + i32::from(a.right),
                bottom: screen.top + i32::from(a.bottom),
            });
        }
    }
    found.sort_unstable_by_key(|r| (i64::from(r.width()) * i64::from(r.height()), *r));
    found.dedup();
    if found.len() > BOXES {
        found.drain(..found.len() - BOXES);
    }
    Ok(found)
}
