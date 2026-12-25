//! A second look at frames that do not fit pixel for pixel: text drawn anew
//! between two pixels, a video on the page, a header that fades. It compares
//! means and allows for small differences, so it asks for more of the
//! frame to go along, and for no other distance that comes near.
use super::{Error, PROOF, STRIPS};

/// Finer than strips. A few letters of a line still make a difference.
const BINS: usize = 64;
/// Rows that are looked at for every distance.
const SAMPLES: usize = 160;
/// How far the brightness of a part can be off.
const SLACK: u8 = 3;
/// What makes a part more than its ground, from one row to the next.
const INK: u8 = 8;

/// What is told of each part: how bright it is, how much more red than blue and
/// how much more green than both it has, and how that lies in it.
const KINDS: usize = 4;
/// All parts for the first of these, then for the next.
type Line = [u8; KINDS * BINS];
/// 1 or 0 for each part.
type Mask = [u8; BINS];

/// What each part of each row looks like from afar.
pub(super) struct Profile(Vec<Line>);

/// A distance that the frames are apart, up if it is more than zero. One or two
/// rows can also be a page that was only drawn anew.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Near {
    pub up: isize,
    /// The row of the new frame that takes over.
    pub seam: usize,
    /// Something stays over the part that goes along.
    pub over: bool,
}

fn reserved<T>(n: usize) -> Result<Vec<T>, Error> {
    let mut all = Vec::new();
    all.try_reserve_exact(n).map_err(|_| Error::OutOfMemory)?;
    Ok(all)
}

/// What a row can look like when it is drawn up to half a row off.
struct Range {
    low: Line,
    high: Line,
}

impl Range {
    fn has(&self, line: &Line) -> Mask {
        self.has_of(line, &[1; BINS])
    }

    /// Only for the parts in `of`. Mostly none of them fits, and then the first
    /// kind already says so.
    fn has_of(&self, line: &Line, of: &Mask) -> Mask {
        let mut fits = *of;
        for kind in (0..KINDS * BINS).step_by(BINS) {
            let line = &line[kind..kind + BINS];
            let low = &self.low[kind..kind + BINS];
            let high = &self.high[kind..kind + BINS];
            let mut any = 0;
            for b in 0..BINS {
                fits[b] &= u8::from(line[b] >= low[b]) & u8::from(line[b] <= high[b]);
                any |= fits[b];
            }
            if any == 0 {
                break;
            }
        }
        fits
    }
}

/// Whether a colour of a pixel is added or taken away, by where it is in the
/// row. Two patterns with as much of every colour come out differently, and one
/// that is a bit off nearly the same. No two pixels depend on each other, for
/// in a page that is shown larger the ones side by side are alike.
fn signs(width: usize) -> Result<Vec<[i32; 3]>, Error> {
    let mut all = reserved(width)?;
    all.extend((0..width as u64).map(|x| {
        let mixed = (x + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let mixed = (mixed ^ mixed >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let mixed = mixed ^ mixed >> 27;
        [40, 45, 50].map(|bit| if mixed >> bit & 1 == 1 { 1 } else { -1 })
    }));
    Ok(all)
}

impl Profile {
    pub fn new(width: usize, height: usize, bgra: &[u8]) -> Result<Self, Error> {
        let mut lines = reserved(height)?;
        let signs = signs(width)?;
        lines.extend(bgra.chunks_exact(width * 4).map(|row| -> Line {
            let pixels = row.as_chunks::<4>().0;
            let mut line = [0; KINDS * BINS];
            for b in 0..BINS {
                // A narrow frame has fewer pixels than parts.
                let from = width * b / BINS;
                let part = from..(width * (b + 1) / BINS).max(from + 1);
                let (part, signs) = (&pixels[part.clone()], &signs[part]);
                let sum = |i: usize| part.iter().map(|p| u32::from(p[i])).sum::<u32>();
                let (blue, green, red) = (sum(0), sum(1), sum(2));
                let count = part.len() as u32;
                line[b] = ((blue + 2 * green + red) / (4 * count)) as u8;
                line[b + BINS] = ((255 * count + red - blue) / (2 * count)) as u8;
                let greener = 510 * count + 2 * green - red - blue;
                line[b + 2 * BINS] = (greener / (4 * count)) as u8;
                // From the middle between dark and light, so that none is too much.
                let lies = part.iter().zip(signs).map(|(p, by)| {
                    let of = |i: usize| (2 * i32::from(p[i]) - 255) * by[i];
                    of(0) + of(1) + of(2)
                });
                let lies = 128 + lies.sum::<i32>() / (6 * count as i32);
                line[b + 3 * BINS] = lies.min(255) as u8;
            }
            line
        }));
        Ok(Self(lines))
    }

    fn range(&self, y: usize) -> Range {
        let line = &self.0[y];
        let above = &self.0[y.saturating_sub(1)];
        let below = &self.0[(y + 1).min(self.0.len() - 1)];
        let mut range = Range {
            low: *line,
            high: *line,
        };
        for b in 0..KINDS * BINS {
            let halves = [line[b].midpoint(above[b]), line[b].midpoint(below[b])];
            let low = line[b].min(halves[0]).min(halves[1]);
            let high = line[b].max(halves[0]).max(halves[1]);
            // This row can be blurred in the same way, and the other one not.
            let slack = SLACK + (high - low) / 4;
            range.low[b] = low.saturating_sub(slack);
            range.high[b] = high.saturating_add(slack);
        }
        range
    }

    fn ranges(&self) -> Result<Vec<Range>, Error> {
        let mut all = reserved(self.0.len())?;
        all.extend((0..self.0.len()).map(|y| self.range(y)));
        Ok(all)
    }

    /// Where something is that could tell one row from another.
    fn inked(&self, y: usize) -> Mask {
        let line = &self.0[y];
        let above = &self.0[y.saturating_sub(1)];
        let below = &self.0[(y + 1).min(self.0.len() - 1)];
        let ink: Line = std::array::from_fn(|b| {
            u8::from(line[b].abs_diff(above[b]) > INK) | u8::from(line[b].abs_diff(below[b]) > INK)
        });
        std::array::from_fn(|b| (0..KINDS).fold(0, |any, kind| any | ink[b + kind * BINS]))
    }
}

fn sum(mask: &Mask) -> usize {
    mask.iter().map(|&m| usize::from(m)).sum()
}

/// What the parts of a row say about a distance, if there is anything on them.
struct Told {
    /// It went along, and did not stay.
    along: Mask,
    stays: Mask,
    /// It is new.
    other: Mask,
}

struct Frames<'a> {
    old: &'a Profile,
    new: &'a Profile,
    ranges: Vec<Range>,
}

impl Frames<'_> {
    fn height(&self) -> usize {
        self.new.0.len()
    }

    /// The rows of the new frame that both have at this distance.
    fn shared(&self, up: isize) -> std::ops::Range<usize> {
        let by = up.unsigned_abs();
        if up > 0 {
            0..self.height() - by
        } else {
            by..self.height()
        }
    }

    fn told(&self, y: usize, up: isize) -> Told {
        let from = y.wrapping_add_signed(up);
        let (new, ink) = (&self.new.0[y], self.new.inked(y));
        let (fits, stays) = (self.ranges[from].has(new), self.ranges[y].has(new));
        let was = self.old.inked(from);
        let of =
            |f: &dyn Fn(usize) -> u8| -> Mask { std::array::from_fn(|b| (ink[b] | was[b]) & f(b)) };
        Told {
            along: of(&|b| fits[b] & (1 - stays[b])),
            stays: of(&|b| stays[b] & (1 - fits[b])),
            // Another ground is another page, also with nothing on it.
            other: std::array::from_fn(|b| (1 - fits[b]) & (1 - stays[b])),
        }
    }

    /// The distance that explains the most of what changed, if no other one can
    /// be it as well. The frames have to share a quarter of their rows.
    fn nearest(&self) -> Result<Option<isize>, Error> {
        let height = self.height();
        // Only what is not as before tells one distance from another.
        let mut rows: Vec<(usize, Mask)> = reserved(height)?;
        rows.extend((0..height).filter_map(|y| {
            let (ink, stays) = (self.new.inked(y), self.ranges[y].has(&self.new.0[y]));
            let changed: Mask = std::array::from_fn(|b| ink[b] & (1 - stays[b]));
            (sum(&changed) > 0).then_some((y, changed))
        }));
        let step = rows.len().div_ceil(SAMPLES).max(1);
        // How many parts fit, and how many there are.
        let score = |up: isize| -> (isize, isize) {
            let shared = self.shared(up);
            let each = rows.iter().step_by(step).filter(|r| shared.contains(&r.0));
            each.fold((0, 0), |(fit, all), (y, changed)| {
                let range = &self.ranges[y.wrapping_add_signed(up)];
                let both = range.has_of(&self.new.0[*y], changed);
                (fit + sum(&both) as isize, all + sum(changed) as isize)
            })
        };
        let most = height.saturating_sub(2 * PROOF) as isize;
        let mut scores = reserved(2 * most as usize + 1)?;
        scores.extend((-most..=most).map(|up| {
            let (fit, all) = score(up);
            (2 * fit - all, all, up)
        }));
        let near = |up: isize| 4 * up.unsigned_abs() <= 3 * height;
        let Some(&(best, told, up)) = scores.iter().filter(|s| near(s.2)).max() else {
            return Ok(None);
        };
        // One that is further away has less to show for it, and can be the one
        // all the same if that fits.
        let rival = |best: isize, &(score, all, _): &(isize, isize, isize)| {
            2 * score > best || all >= BINS as isize && 3 * score > all
        };
        // The lines of a table fit in many places. If much is new, there has to be
        // a lot that goes along, and half of the frame to see it in.
        let good = |best: isize, told: isize, at: isize| {
            let half = 2 * at.unsigned_abs() <= height;
            let mut others = scores.iter().filter(|s| s.2.abs_diff(at) > 2);
            best >= PROOF as isize
                && (3 * best > told || half && best >= 2 * BINS as isize)
                && !others.any(|other| rival(best, other))
        };
        if !good(best, told, up) {
            return Ok(None);
        }
        // Rows next to each other can be as good. The one with the least between
        // them it is, by the rows that all of these have. Every one of them, for
        // those that are left out can be what tells.
        let around = up - 2..=up + 2;
        let all = |y: usize| around.clone().all(|by| self.shared(by).contains(&y));
        let off = |by: isize| -> usize {
            let each = rows.iter().filter(|r| all(r.0));
            each.map(|(y, changed)| {
                let (new, old) = (&self.new.0[*y], &self.old.0[y.wrapping_add_signed(by)]);
                let part = |i: usize| {
                    usize::from(changed[i % BINS]) * usize::from(new[i].abs_diff(old[i]))
                };
                (0..KINDS * BINS).map(part).sum::<usize>()
            })
            .sum()
        };
        let least = around.clone().min_by_key(|&by| (off(by), by.abs_diff(up)));
        // It has to be good enough by itself.
        let of = |by: isize| scores.iter().find(|s| s.2 == by);
        Ok(least.filter(|&by| of(by).is_some_and(|&(score, all, by)| good(score, all, by))))
    }

    fn check(&self, up: isize) -> Result<Option<Near>, Error> {
        let shared = self.shared(up);
        let mut told = reserved(shared.len())?;
        told.extend(shared.clone().map(|y| self.told(y, up)));
        // By part, for some of the rows: what went along, what stayed and what
        // is new.
        let count = |rows: &[Told]| {
            let mut parts = [[0usize; 3]; BINS];
            for t in rows {
                for (b, part) in parts.iter_mut().enumerate() {
                    part[0] += usize::from(t.along[b]);
                    part[1] += usize::from(t.stays[b]);
                    part[2] += usize::from(t.other[b]);
                }
            }
            parts
        };
        // A video on the page or a row under the pointer is new also where nothing
        // is on it, and what goes along counts only where something is.
        let going = |parts: &[[usize; 3]; BINS]| -> [bool; BINS] {
            parts.map(|[along, stays, other]| 3 * along > 3 * stays + other)
        };
        // Only for the parts that go along: none if nothing is there.
        let moves = |t: &Told, goes: &[bool; BINS]| {
            let of = |mask: &Mask| (0..BINS).filter(|&b| goes[b] && mask[b] == 1).count();
            let (along, others) = (of(&t.along), of(&t.stays) + of(&t.other));
            (along + others > 0).then_some(along > others)
        };
        let goes = going(&count(&told));
        let mut rows = (0..told.len()).filter(|&i| moves(&told[i], &goes) == Some(true));
        let Some(first) = rows.next() else {
            return Ok(None);
        };
        let last = rows.next_back().unwrap_or(first);
        // Bars above and below say nothing about the page between them.
        let page = &told[first..=last];
        let parts = count(page);
        let goes = going(&parts);
        let wide = goes.iter().filter(|g| **g).count();
        let tells = parts.iter().filter(|p| p.iter().any(|&n| n > 0)).count();
        let of = |i: usize| -> usize { (0..BINS).filter(|&b| goes[b]).map(|b| parts[b][i]).sum() };
        let row = |want| {
            page.iter()
                .filter(|t| moves(t, &goes) == Some(want))
                .count()
        };
        let (moved, against) = (row(true), row(false));
        // More of the width than the third that is enough for frames that fit pixel
        // for pixel, and most of the rows, all over what both frames share.
        let enough = moved >= 2 * PROOF
            && moved > against
            && 5 * wide > 2 * tells
            && 4 * page.len() > shared.len()
            && 2 * of(0) > of(2);
        if !enough {
            return Ok(None);
        }
        // Where the least is cut, near the middle.
        let cost = |i: usize| {
            let near = &page[i.saturating_sub(2)..(i + 3).min(page.len())];
            near.iter()
                .map(|t| sum(&t.stays) + sum(&t.other))
                .sum::<usize>()
        };
        let middle = told.len() / 2;
        let seam = (0..page.len()).min_by_key(|&i| (cost(i), (first + i).abs_diff(middle)));
        let over = |t: &&Told| (0..BINS).any(|b| goes[b] && t.stays[b] == 1);
        let over = page.iter().filter(over).count() >= PROOF;
        Ok(seam.map(|i| Near {
            up,
            seam: shared.start + first + i,
            over: over || self.beside(page, shared.start + first, &goes),
        }))
    }

    /// Whether something as wide as a strip went its own way beside the parts
    /// that go along, or is another one now. It is all over a quarter of the
    /// `page`, whose first row is `top`. One row up or down is no way: a browser
    /// does that to a side bar.
    fn beside(&self, page: &[Told], top: usize, goes: &[bool; BINS]) -> bool {
        let mut rows = [(0usize, 0usize, 0usize); BINS];
        for (i, t) in page.iter().enumerate() {
            let y = top + i;
            let next = [y.saturating_sub(1), (y + 1).min(self.height() - 1)];
            let next = next.map(|y| self.ranges[y].has(&self.new.0[top + i]));
            for (b, (count, first, last)) in rows.iter_mut().enumerate() {
                if t.other[b] == 1 && next[0][b] + next[1][b] == 0 {
                    if *count == 0 {
                        *first = i;
                    }
                    *count += 1;
                    *last = i;
                }
            }
        }
        let stays = |b: usize| page.iter().filter(|t| t.stays[b] == 1).count();
        let own = |b: usize| {
            let (count, first, last) = rows[b];
            let high = 4 * (last - first) >= page.len();
            !goes[b] && count >= PROOF && high && count > stays(b)
        };
        let mut wide = 0;
        (0..BINS).any(|b| {
            wide = if own(b) { wide + 1 } else { 0 };
            // The strip can begin and end within a part.
            wide >= BINS / STRIPS - 1
        })
    }
}

/// None if they share too little, or if there is any doubt.
pub(super) fn find(old: &Profile, new: &Profile) -> Result<Option<Near>, Error> {
    let ranges = old.ranges()?;
    let stays = |(range, line): (&Range, &Line)| sum(&range.has(line)) == BINS;
    if ranges.iter().zip(&new.0).all(stays) {
        // Two pages with next to nothing on them look alike as well.
        let inked = (0..new.0.len()).filter(|&y| sum(&new.inked(y)) > 0);
        return Ok((inked.count() >= PROOF).then_some(Near {
            up: 0,
            seam: 0,
            over: false,
        }));
    }
    let frames = Frames { old, new, ranges };
    match frames.nearest()? {
        Some(up) => frames.check(up),
        None => Ok(None),
    }
}
