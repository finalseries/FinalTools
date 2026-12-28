//! One long picture from frames of a region whose content the user scrolls
//! up. Every frame is compared with the last one that was added. Where that
//! leaves any doubt nothing is added, and the user can scroll back.
mod near;

use near::{Near, Profile};
use std::{cell::OnceCell, collections::HashMap, ops::RangeInclusive};

/// Columns are compared in groups, so that a scroll bar, a side bar or a
/// moving picture cannot hide that the rest was scrolled.
const STRIPS: usize = 12;
/// Rows with something on them that have to agree on a distance.
const PROOF: usize = 12;
/// What a long picture may take. Pinning it needs as much again for a moment.
const MAX_BYTES: usize = 512 << 20;
const MAX_ROWS: usize = crate::source::MAX_SIDE as usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing was scrolled.
    Still,
    /// This many new rows were added.
    Added(usize),
    /// The content is above where it was before.
    Behind,
    /// It fits, though not pixel for pixel. Nothing was added yet: the next one
    /// can fit better, and is added even if it does not once the view rests.
    Near,
    /// The frame does not fit the picture. Nothing was added.
    Lost,
    /// There is no room for more. The picture stays as it is.
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not width × height pixels of four bytes, or more than a picture may have.
    Size,
    OutOfMemory,
}

/// A part of a row, and whether it is all of one colour.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Cell {
    mark: u64,
    flat: bool,
}

type Row = [Cell; STRIPS];

/// How far the content went up, and which strips show it.
struct Shift {
    rows: usize,
    moving: [bool; STRIPS],
    /// How many cells went along.
    cells: usize,
    /// Whether that is enough to go by.
    sure: bool,
    /// How many strips show something else now that did not go along.
    another: usize,
    /// Whether what stays above and below is higher than what went, or what does
    /// not go along beside it a lot wider.
    low: bool,
    /// Whether that can be a page all the same: it goes to an edge of the frame,
    /// or is a quarter of it. Else it is more likely something that plays.
    page: bool,
}

impl Shift {
    /// By width first: a page is wider than what moves beside it.
    fn weight(&self) -> (usize, usize) {
        (self.wide(), self.cells)
    }

    fn wide(&self) -> usize {
        self.moving.iter().filter(|m| **m).count()
    }

    /// Whether the lighter `other` can be the page as well: as wide beside this
    /// one, or for the same strips. Any distance that fits those is one too
    /// many: after a long way there is little left to show for it.
    fn rivals(&self, other: &Shift) -> bool {
        let same = (0..STRIPS).any(|s| self.moving[s] && other.moving[s]);
        same || other.wide() == self.wide()
    }
}

/// How many rows of a strip, and from the first to the last of them.
struct Spread {
    rows: usize,
    high: usize,
}

impl Spread {
    fn of(rows: impl Iterator<Item = usize>) -> Self {
        let mut ends = None;
        let mut count = 0;
        for y in rows {
            count += 1;
            ends = Some((ends.map_or(y, |(first, _)| first), y));
        }
        Self {
            rows: count,
            high: ends.map_or(0, |(first, last)| last - first),
        }
    }
}

/// What the distances of one kind come to.
enum Best {
    None,
    /// One that is less than what stays around it, and can be the page.
    Low,
    /// More than one can be the page.
    Doubt,
    /// Up by this much, or down if it is less than zero.
    One(isize, Shift),
}

enum Match {
    Still,
    Up(Shift),
    Behind,
    Lost,
    /// More than one distance fits. To look less closely can not settle that.
    Doubt,
}

/// Where a cell of the picture is from, for the rows of the last frame.
#[derive(Clone, Copy, PartialEq, Eq)]
enum From {
    /// The last frame. What comes next tells whether something is over it.
    New,
    /// The page.
    Page,
    /// Something that stays in place and hides the page, which may still come up.
    Bar,
}

type Origin = [From; STRIPS];

/// Which cells of the picture show something that is over the page, for the rows
/// of the last frame. `Origin` is about where cells can be taken from. This is
/// also for strips where that is not clear, and only for the hint.
type Covered = Vec<[bool; STRIPS]>;

/// What the bars of a strip hide in both frames.
enum Misses {
    Nothing,
    /// A part of the page.
    Page,
    /// The same, if the few rows between them are a page. In a side bar they can
    /// be what was marked in it.
    Slit,
}

/// How a frame is added.
struct Join {
    /// The row of the new frame that takes over.
    seam: usize,
    /// For its rows.
    from: Vec<Origin>,
    covered: Covered,
    /// How many rows of each strip went away with something over the page.
    gone: [usize; STRIPS],
    /// Whether a part can be missing in a strip that shows little of the page.
    slit: bool,
    /// How many rows of each can still come up.
    open: [usize; STRIPS],
}

/// While this frame waits, the picture it was matched against cannot change.
/// The next step takes it before comparing a new frame.
struct Pending {
    near: Near,
    frame: Vec<u8>,
    analysis: Option<(Vec<Row>, Profile)>,
}

pub struct Stitcher {
    width: usize,
    height: usize,
    /// Tightly packed, top-down BGRA8.
    out: Vec<u8>,
    /// Of the frame at the end of the picture.
    last: Vec<Row>,
    /// Of the same rows of the picture.
    from: Vec<Origin>,
    covered: Covered,
    /// How many rows before them are covered, and stay so.
    gone: [usize; STRIPS],
    /// Whether something beside the page went its own way.
    beside: bool,
    /// The same for these rows, for which more can come up.
    open: [usize; STRIPS],
    max_bytes: usize,
    /// Of the last frame.
    profile: Profile,
    near: Option<Pending>,
    /// Earlier frames, by the row of the picture where they begin.
    past: Vec<(usize, Profile)>,
    /// Which of them is looked at next, from the last one on.
    look: usize,
    /// A frame that fits none so far, and how many are left to look at.
    lost: Option<(Profile, usize)>,
}

fn mark(part: &[[u8; 4]]) -> Cell {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &pixel in part {
        hash = (hash ^ u64::from(u32::from_le_bytes(pixel))).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        hash ^= hash >> 29;
    }
    Cell {
        mark: hash,
        flat: part.windows(2).all(|p| p[0] == p[1]),
    }
}

fn rows(width: usize, height: usize, bgra: &[u8]) -> Result<Vec<Row>, Error> {
    let (pixels, rest) = bgra.as_chunks::<4>();
    if width == 0
        || height == 0
        || !rest.is_empty()
        || width.checked_mul(height) != Some(pixels.len())
    {
        return Err(Error::Size);
    }
    let mut rows = Vec::new();
    rows.try_reserve_exact(height)
        .map_err(|_| Error::OutOfMemory)?;
    rows.extend(pixels.chunks_exact(width).map(|row| {
        std::array::from_fn(|s| mark(&row[width * s / STRIPS..width * (s + 1) / STRIPS]))
    }));
    Ok(rows)
}

/// Two frames of the same size, one after the other.
struct Pair<'a> {
    old: &'a [Row],
    new: &'a [Row],
    pinned: OnceCell<Vec<[bool; STRIPS]>>,
}

impl<'a> Pair<'a> {
    fn new(old: &'a [Row], new: &'a [Row]) -> Self {
        Self {
            old,
            new,
            pinned: OnceCell::new(),
        }
    }

    /// Not blank, and at the same place in both: a bar that does not scroll.
    fn fixed(&self, y: usize, s: usize) -> bool {
        !self.old[y][s].flat && self.old[y][s] == self.new[y][s]
    }

    /// Fixed for certain, by cells: there once, alone or with the row above or
    /// below it. Else, such as the lines of a table, it looks as if it stayed
    /// wherever the page is.
    fn pinned(&self) -> Result<&[[bool; STRIPS]], Error> {
        if let Some(pinned) = self.pinned.get() {
            return Ok(pinned);
        }
        let height = self.old.len();
        // The row above and the row itself, or only the row itself.
        let key = |y: usize, s: usize, above: bool| {
            let above = above.then(|| self.old[y - 1][s].mark);
            (s, above, self.old[y][s].mark)
        };
        let mut seen: HashMap<_, usize> = HashMap::new();
        seen.try_reserve(2 * STRIPS * height)
            .map_err(|_| Error::OutOfMemory)?;
        for y in 0..height {
            for s in 0..STRIPS {
                *seen.entry(key(y, s, false)).or_default() += 1;
                if y > 0 {
                    *seen.entry(key(y, s, true)).or_default() += 1;
                }
            }
        }
        let same = |y: usize, s: usize| self.old[y][s] == self.new[y][s];
        // Rows `y - 1` and `y`.
        let both = |y: usize, s: usize| {
            y > 0 && y < height && same(y - 1, s) && same(y, s) && seen[&key(y, s, true)] == 1
        };
        let once = |y: usize, s: usize| seen[&key(y, s, false)] == 1;
        let cell = |y: usize, s: usize| {
            let near = !self.old[y][s].flat && (both(y, s) || both(y + 1, s));
            same(y, s) && (once(y, s) || near)
        };
        let row = |y| std::array::from_fn(|s| cell(y, s));
        let mut rows = Vec::new();
        rows.try_reserve_exact(height)
            .map_err(|_| Error::OutOfMemory)?;
        rows.extend((0..height).map(row));
        Ok(self.pinned.get_or_init(|| rows))
    }

    /// Whether what was at `y` is now `up` rows above. None where blank or
    /// fixed content says nothing about it.
    fn agrees(&self, y: usize, up: usize, s: usize) -> Option<bool> {
        let (old, new) = (self.old[y][s], self.new[y - up][s]);
        if old.flat && new.flat || self.fixed(y, s) || self.fixed(y - up, s) {
            return None;
        }
        Some(old == new)
    }

    /// Whether what was at `y` should be `up` rows above, and something else is
    /// there. Two blank rows prove nothing by being alike. Another colour at
    /// both places is another page, though, and not a ground that stays.
    fn gone(&self, y: usize, up: usize, s: usize) -> bool {
        if y < up {
            return false;
        }
        let (old, new) = (self.old[y][s], self.new[y - up][s]);
        let other = |y: usize| self.old[y][s] != self.new[y][s];
        let shade = old.flat && new.flat && old != new && other(y) && other(y - up);
        shade || self.agrees(y, up, s) == Some(false)
    }

    /// Blank and as before, where the blank rows `up` above or below have
    /// another colour: a ground that did not go along.
    fn shaded(&self, y: usize, up: usize, s: usize) -> bool {
        let cell = self.old[y][s];
        let differs = |other: Cell| other.flat && other != cell;
        let above = y >= up && differs(self.new[y - up][s]);
        let below = y + up < self.old.len() && differs(self.old[y + up][s]);
        cell.flat && cell == self.new[y][s] && (above || below)
    }

    /// The distances that the cells of a strip suggest, with the row of the old
    /// frame. Only what is there once in each frame has a say: rows that repeat
    /// fit many distances.
    fn suggests(&self, s: usize, mut each: impl FnMut(isize, usize)) -> Result<(), Error> {
        #[derive(Default)]
        struct Seen {
            old: (usize, usize),
            new: (usize, usize),
        }
        let mut seen: HashMap<u64, Seen> = HashMap::new();
        seen.try_reserve(2 * self.old.len())
            .map_err(|_| Error::OutOfMemory)?;
        for (y, (old, new)) in self.old.iter().zip(self.new).enumerate() {
            if !old[s].flat {
                let seen = seen.entry(old[s].mark).or_default();
                seen.old = (seen.old.0 + 1, y);
            }
            if !new[s].flat {
                let seen = seen.entry(new[s].mark).or_default();
                seen.new = (seen.new.0 + 1, y);
            }
        }
        for Seen { old, new } in seen.into_values() {
            if old.0 == 1 && new.0 == 1 && old.1 != new.1 {
                each(old.1 as isize - new.1 as isize, old.1);
            }
        }
        Ok(())
    }

    /// Distances by the number of rows that suggest them. Many cells of one row
    /// are one row: a short part that is there twice can be wider than a page.
    fn votes(&self) -> Result<Vec<(isize, usize)>, Error> {
        let full = |_| Error::OutOfMemory;
        let mut each: Vec<(isize, usize)> = Vec::new();
        each.try_reserve_exact(STRIPS * self.old.len())
            .map_err(full)?;
        for s in 0..STRIPS {
            self.suggests(s, |up, y| each.push((up, y)))?;
        }
        each.sort_unstable();
        each.dedup();
        let same = || each.chunk_by(|a, b| a.0 == b.0);
        let mut votes = Vec::new();
        votes.try_reserve_exact(same().count()).map_err(full)?;
        votes.extend(same().map(|rows| (rows[0].0, rows.len())));
        votes.sort_unstable_by_key(|&(up, n)| (std::cmp::Reverse(n), up));
        Ok(votes)
    }

    /// What is not blank mostly stayed: a caret, a hover or a video, not a
    /// scroll that went too far. A side bar can not speak for the page beside
    /// it, nor can the bars above and below, also if a row in them is new.
    fn mostly_fixed(&self) -> Result<bool, Error> {
        let height = self.old.len();
        let pinned = self.pinned()?;
        let stayed = |y: usize, s: usize| pinned[y][s];
        let changed = |y: usize, s: usize| self.old[y][s] != self.new[y][s];
        let count = |part: &RangeInclusive<usize>, s: usize| {
            let fixed = part.clone().filter(|&y| stayed(y, s)).count();
            (fixed, part.clone().filter(|&y| changed(y, s)).count())
        };
        let all = 0..=height - 1;
        let mut rows = all.clone().filter(|&y| (0..STRIPS).any(|s| changed(y, s)));
        let Some(first) = rows.next() else {
            return Ok(true);
        };
        let mut part = first..=rows.next_back().unwrap_or(first);
        if self.adds_little(&part)? {
            return Ok(true);
        }
        // Bars can be higher than the page. If what changed is not a quarter of
        // the frame, a video on a page that stayed is more likely.
        let more = if part.clone().count() * 4 >= height {
            3
        } else {
            1
        };
        // Between rows that stayed there can be a page, if that is enough.
        let page: [_; STRIPS] = std::array::from_fn(|s| {
            let (page, high) = self.widest(|y| stayed(y, s), |y| changed(y, s))?;
            (high * more > count(&all, s).0).then_some(page)
        });
        let go: [bool; STRIPS] = std::array::from_fn(|s| {
            let (fixed, changed) = count(&part, s);
            changed > fixed || page[s].is_some()
        });
        let ends = page.iter().flatten();
        if let (Some(first), Some(last)) = (
            ends.clone().map(|p| *p.start()).min(),
            ends.map(|p| *p.end()).max(),
        ) {
            part = first..=last;
        }
        // As in `verify`. A hint too many does less harm than one that is
        // missing: the user can still finish.
        let side: [bool; STRIPS] = std::array::from_fn(|s| {
            let stays = Spread::of(part.clone().filter(|&y| stayed(y, s)));
            let page = stays.high > 0 && stays.high * 4 >= part.clone().count();
            !go[s] && (stays.rows >= PROOF || page)
        });
        // What is blank next to the part can be more of the page.
        let bar = |y: usize| (0..STRIPS).any(|s| !side[s] && stayed(y, s));
        let above = (0..*part.start()).rev().take_while(|&y| !bar(y)).count();
        let below = (*part.end() + 1..height).take_while(|&y| !bar(y)).count();
        let bars = (0..height).filter(|y| !part.contains(y) && bar(*y)).count();
        if bars > more * (above + part.clone().count() + below) {
            return Ok(true);
        }
        // A quarter of the width that is new from top to bottom can be a narrow
        // page. A video is mostly not as high.
        let tall = |s: &usize| {
            let rows = Spread::of((0..height).filter(|&y| changed(y, *s)));
            go[*s] && rows.high * 2 > height
        };
        if (0..STRIPS).filter(tall).count() * 4 >= STRIPS {
            return Ok(false);
        }
        let stay = side.iter().filter(|s| **s).count();
        // As many as a scroll needs go along here, so it can be one.
        Ok(stay >= 2 * go.iter().filter(|g| **g).count())
    }

    /// Something small came up where nothing was, or went from there, in a few
    /// strips, and what the others have is as before: a caret or a hint.
    fn adds_little(&self, part: &RangeInclusive<usize>) -> Result<bool, Error> {
        let height = self.old.len();
        let pinned = self.pinned()?;
        let blank = |of: &[Row]| {
            let mut rows = part.clone();
            rows.all(|y| (0..STRIPS).all(|s| of[y][s].flat || self.old[y][s] == self.new[y][s]))
        };
        if part.clone().count() * 4 > height || !blank(self.old) && !blank(self.new) {
            return Ok(false);
        }
        let new = |&s: &usize| part.clone().any(|y| self.old[y][s] != self.new[y][s]);
        // At the top and at the bottom that can be bars.
        let inner = height / 4..height - height / 4;
        let stay = |s: &usize| {
            !new(s)
                && inner
                    .clone()
                    .any(|y| pinned[y][*s] && !self.old[y][*s].flat)
        };
        let (new, stay) = (
            (0..STRIPS).filter(new).count(),
            (0..STRIPS).filter(stay).count(),
        );
        Ok(stay >= 2 * new)
    }

    /// The part that has the most rows over those that `stayed` in it, of all
    /// with one that `changed`: from the first to the last of these, and how
    /// many rows did not stay. So a line across a page does not cut it in two.
    fn widest(
        &self,
        stayed: impl Fn(usize) -> bool,
        changed: impl Fn(usize) -> bool,
    ) -> Option<(RangeInclusive<usize>, usize)> {
        // By how many rows, and where it begins.
        type Part = (isize, usize);
        let more = |a: Part, b: Part| if b.0 > a.0 { b } else { a };
        // The best ones that end at the row, without and with a change in them.
        let (mut plain, mut page) = ((0, 0), None::<Part>);
        let mut widest = None::<(Part, usize)>;
        for y in 0..self.old.len() {
            let one = if stayed(y) { -1 } else { 1 };
            if plain.0 <= 0 {
                plain = (0, y);
            }
            if changed(y) {
                page = Some(page.map_or(plain, |page| more(page, plain)));
            }
            plain.0 += one;
            if let Some(page) = &mut page {
                page.0 += one;
                if widest.is_none_or(|(most, _)| page.0 > most.0) {
                    widest = Some((*page, y));
                }
            }
        }
        let ((_, from), to) = widest?;
        let mut rows = (from..=to).filter(|&y| changed(y));
        let first = rows.next()?;
        let last = rows.next_back().unwrap_or(first);
        let others = (from..=to).filter(|&y| !stayed(y)).count();
        // A page that stayed is mostly blank as well.
        let went = (first..=last).filter(|&y| changed(y)).count();
        let fixed = (from..=to).filter(|&y| stayed(y)).count();
        (went > fixed).then_some((first..=last, others))
    }

    fn compare(&self) -> Result<Match, Error> {
        if self.old == self.new {
            return Ok(Match::Still);
        }
        let votes = self.votes()?;
        // A browser puts a bar that stays on whole pixels by itself, so it can
        // go back and forth by one row while the page scrolls by many.
        let far = self.best(votes.iter().filter(|v| v.0.abs() != 1))?;
        let near = self.best(votes.iter().filter(|v| v.0.abs() == 1))?;
        let (up, shift) = match (far, near) {
            (Best::Doubt, _) | (_, Best::Doubt) => return Ok(Match::Doubt),
            // Such a bar, or a page beside something that is faster. The next
            // frame is as far from this one, and tells which.
            (Best::One(_, far), Best::One(_, near)) if near.wide() >= far.wide() => {
                return Ok(Match::Doubt);
            }
            (Best::One(up, shift), _) => (up, shift),
            (Best::None, Best::One(up, shift)) if shift.sure => (up, shift),
            // A hint too many does less harm than one that is missing.
            (Best::Low, _) | (_, Best::Low) => return Ok(Match::Lost),
            _ => {
                return Ok(if self.mostly_fixed()? {
                    Match::Still
                } else {
                    Match::Lost
                });
            }
        };
        // What no more strips do than show another page can be a list.
        let pair = if up > 0 {
            self
        } else {
            &Pair::new(self.new, self.old)
        };
        if self.fits_elsewhere(up, &shift.moving)? {
            return Ok(Match::Doubt);
        }
        if pair.differs(&shift) || shift.another >= shift.wide() {
            return Ok(Match::Lost);
        }
        Ok(if up > 0 {
            Match::Up(shift)
        } else {
            Match::Behind
        })
    }

    /// The one that most goes along with, of the distances with the most votes.
    fn best<'v>(&self, votes: impl Iterator<Item = &'v (isize, usize)>) -> Result<Best, Error> {
        let back = Pair::new(self.new, self.old);
        const MOST: usize = 8;
        let mut found: [Option<(isize, Shift)>; MOST] = Default::default();
        for (i, &(up, _)) in votes.take_while(|v| v.1 >= PROOF).enumerate() {
            // Each takes long to look at, and any that is left out can be it.
            if i == MOST {
                return Ok(Best::Doubt);
            }
            let pair = if up > 0 { self } else { &back };
            found[i] = pair.verify(up.unsigned_abs())?.map(|shift| (up, shift));
        }
        let low = found
            .iter()
            .flatten()
            .any(|(_, s)| s.low && s.page && s.sure);
        let mut found = found.into_iter().flatten().filter(|(_, s)| !s.low);
        let Some(mut best) = found.next() else {
            return Ok(if low { Best::Low } else { Best::None });
        };
        let mut rest: [Option<Shift>; MOST] = Default::default();
        for (rest, next) in rest.iter_mut().zip(found) {
            let next = if next.1.weight() > best.1.weight() {
                std::mem::replace(&mut best, next)
            } else {
                next
            };
            *rest = Some(next.1);
        }
        let mut rest = rest.iter().flatten();
        Ok(if rest.any(|other| best.1.rivals(other)) {
            Best::Doubt
        } else {
            Best::One(best.0, best.1)
        })
    }

    /// Whether too many rows speak against a distance, more than bars that the
    /// page shines through have at both ends. Something that is there twice can
    /// fit as well as this one.
    fn differs(&self, shift: &Shift) -> bool {
        let (up, shared) = (shift.rows, self.old.len() - shift.rows);
        // None if nothing is there that tells anything.
        let row = |y: usize| {
            let (mut same, mut other) = (0, 0);
            for s in (0..STRIPS).filter(|&s| shift.moving[s]) {
                match self.told(y, up, s) {
                    Some(true) => same += usize::from(!self.new[y][s].flat),
                    Some(false) => other += 1,
                    None => {}
                }
            }
            (same + other > 0).then_some(other > same)
        };
        let bar = self.old.len() / 6;
        let (mut against, mut before) = (0, None);
        for y in 0..shared {
            match row(y) {
                Some(true) => {
                    let first = before.map_or(y, |before| before + 1);
                    let part =
                        (first..=y).filter(|y| (bar..shared.saturating_sub(bar)).contains(y));
                    against += part.count();
                    before = Some(y);
                }
                Some(false) => before = None,
                None => {}
            }
        }
        against * 6 > shared
    }

    /// Whether the frames can as well be another distance apart than `up`, or
    /// are more likely to be. Rows that repeat have no vote, so nothing else
    /// says so if all that both frames share is there twice. Only the strips
    /// that go along count: what moves beside them fits nowhere.
    fn fits_elsewhere(&self, up: isize, moving: &[bool; STRIPS]) -> Result<bool, Error> {
        let height = self.old.len();
        // A bit for each strip, since this looks at every distance there is:
        // what is blank in the old and in the new frame, and what changed.
        let bits =
            |of: &dyn Fn(usize) -> bool| (0..STRIPS).fold(0, |b, s| b | u16::from(of(s)) << s);
        let moving = bits(&|s| moving[s]);
        let mut masks: Vec<[u16; 3]> = Vec::new();
        masks
            .try_reserve_exact(height)
            .map_err(|_| Error::OutOfMemory)?;
        masks.extend(self.old.iter().zip(self.new).map(|(old, new)| {
            [
                bits(&|s| old[s].flat),
                bits(&|s| new[s].flat),
                bits(&|s| old[s] != new[s]),
            ]
        }));
        // How many cells of a row went along, and how many did not: what
        // `agrees` and `gone` say.
        let row = |by: isize, y: usize| {
            let to = y - by.unsigned_abs();
            let (y, to) = if by > 0 { (y, to) } else { (to, y) };
            let (from, into) = (&self.old[y], &self.new[to]);
            let differs =
                (0..STRIPS).fold(0, |b, s| b | u16::from(from[s].mark != into[s].mark) << s);
            let ([blank, _, a], [bare, clear, b]) = (masks[y], masks[to]);
            let flat = blank & clear;
            // Fixed is what did not change and is not blank.
            let told = !flat & (a | blank) & (b | bare);
            (
                (moving & told & !differs).count_ones() as usize,
                (moving & differs & (told | flat & a & b)).count_ones() as usize,
            )
        };
        let add = |a: (usize, usize), b: (usize, usize)| (a.0 + b.0, a.1 + b.1);
        let (same, gone) = (up.unsigned_abs()..height)
            .map(|y| row(up, y))
            .fold((0, 0), add);
        let mut proof: Vec<Row> = Vec::new();
        proof
            .try_reserve_exact(height)
            .map_err(|_| Error::OutOfMemory)?;
        // One row is left to what `compare` does about it.
        let most = height.saturating_sub(PROOF) as isize;
        for by in (-most..=most).filter(|&by| by.abs() > 1 && by != up) {
            let rows = by.unsigned_abs()..height;
            // With a video on the page something else always fits a bit better.
            let fits = |of: (usize, usize)| 2 * of.1 * same <= gone * of.0;
            let mut sum = (0, 0);
            let could = rows.clone().all(|y| {
                sum = add(sum, row(by, y));
                fits((sum.0 + (height - 1 - y) * STRIPS, sum.1))
            });
            if !could || sum.0 < PROOF {
                continue;
            }
            proof.clear();
            let along = rows.filter(|&y| row(by, y).0 > 0);
            // What does not go along would make every row another one.
            proof.extend(along.map(|y| -> Row {
                let of = if by > 0 { &self.old[y] } else { &self.new[y] };
                let none = Cell {
                    mark: 0,
                    flat: true,
                };
                std::array::from_fn(|s| if moving >> s & 1 == 1 { of[s] } else { none })
            }));
            let rows = proof.len();
            proof.sort_unstable();
            proof.dedup();
            // Some can be there twice in it, but not all: that is a frame's edge.
            let twice = rows >= 2 * PROOF && proof.len() * 2 >= PROOF;
            if proof.len() >= PROOF || twice {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Every row of the overlap, not only those that voted.
    fn verify(&self, up: usize) -> Result<Option<Shift>, Error> {
        let height = self.old.len();
        let same: [usize; STRIPS] = std::array::from_fn(|s| {
            let told = (up..height).filter_map(|y| self.agrees(y, up, s));
            let (mut same, mut all) = (0, 0);
            for agrees in told {
                all += 1;
                same += usize::from(agrees);
            }
            if same * 2 > all {
                same
            } else {
                0
            }
        });
        let mut shift = Shift {
            rows: up,
            moving: same.map(|n| n > 0),
            cells: 0,
            sure: false,
            another: 0,
            low: false,
            page: false,
        };
        let Some((first, last)) = self.extent(&shift) else {
            return Ok(None);
        };
        let stays = self.staying(up, first, last)?;
        // A small thing that moves in a strip that does not is no scroll. The
        // strips that are left have to do without the others.
        shift.moving = std::array::from_fn(|s| same[s] > 0 && same[s] >= stays[s].rows);
        let Some((first, last)) = self.extent(&shift) else {
            return Ok(None);
        };
        let stays = self.staying(up, first, last)?;
        let moving = shift.moving;
        // The votes came from all strips, and can be from others only. Many
        // cells of one row are one proof.
        let mut proof = Vec::new();
        proof
            .try_reserve_exact(height)
            .map_err(|_| Error::OutOfMemory)?;
        proof.resize(height, false);
        for s in (0..STRIPS).filter(|&s| shift.moving[s]) {
            self.suggests(s, |by, y| proof[y] |= by == up as isize)?;
        }
        let proof = proof.into_iter().filter(|p| *p).count();
        let whole = |a: &Row, b: &Row| (0..STRIPS).all(|s| !moving[s] || a[s] == b[s]);
        // Rows of another colour count here, and not in a single strip: there
        // can be more of them under a bar that the page shines through.
        let gone = (up..height).filter(|&y| {
            let of = |f: &dyn Fn(usize) -> bool| {
                let strips = (0..STRIPS).filter(|&s| shift.moving[s]);
                strips.filter(|&s| f(s)).count()
            };
            of(&|s| self.gone(y, up, s)) > of(&|s| self.agrees(y, up, s) == Some(true))
        });
        // Blank rows of the same colour as well: a page is not all text.
        let like = (up..height).filter(|&y| whole(&self.old[y], &self.new[y - up]));
        if proof < PROOF || gone.count() > like.count() {
            return Ok(None);
        }
        // A band that rolls has more above and below it that stays than bars
        // take up. A side bar is no such bar, however long it is.
        // However little there is, it is all over the strip.
        let page = |spread: &Spread| spread.high > 0 && spread.high * 4 >= last - first;
        let side = |s: usize| !shift.moving[s] && (stays[s].rows >= PROOF || page(&stays[s]));
        let stay =
            |y: usize, s: usize| self.fixed(y, s) || self.shaded(y, up, s) || self.gone(y, up, s);
        let bar = |&y: &usize| (0..STRIPS).any(|s| !side(s) && stay(y, s));
        let above = (0..first).filter(bar).count();
        let below = (last + up + 1..height).filter(bar).count();
        let high = last + up + 1 - first;
        shift.low = above + below > high;
        shift.page = above.min(below) < PROOF || high * 4 >= height;
        let part = first..=last + up;
        let right: usize = (0..STRIPS)
            .filter(|&s| shift.moving[s])
            .map(|s| same[s])
            .sum();
        // Nor is a list or a picture that moves by itself on a page that does
        // not, or on one that shows something else now. Over a third of the
        // strips that tell anything have to go along. A video that is low, next
        // to what both frames share, tells nothing about its strips.
        let (mut against, mut another, mut others) = (0, 0, 0);
        for s in (0..STRIPS).filter(|&s| !shift.moving[s]) {
            // After a long way there are rows between those that both frames
            // share. If they are not as before there, that can be another page.
            let between = |y: usize| {
                let (old, new) = (self.old[y][s], self.new[y][s]);
                y > last && y < first + up && old != new && !(old.flat && new.flat)
            };
            let gone = |&y: &usize| self.gone(y, up, s) || between(y);
            let gone = Spread::of(part.clone().filter(gone));
            against += usize::from(side(s) || page(&gone));
            another += usize::from(!side(s) && page(&gone) && !self.shakes(s));
            others += gone.rows;
        }
        shift.cells = right;
        shift.another = another;
        let moving = shift.wide();
        if against >= 2 * moving {
            shift.low = true;
            shift.page &= moving * 4 >= STRIPS;
        }
        // After a long way, most of the frame has no place in the other one. If
        // it looks as before there, and is a lot more, then only the edges are
        // new. Rows that repeat are not pinned, so `stays` does not have them.
        let alike = |s: usize| {
            let between = (last + 1)..(first + up).max(last + 1);
            between.filter(|&y| self.fixed(y, s)).count()
        };
        let along = (0..STRIPS).filter(|&s| shift.moving[s]);
        if along.map(alike).sum::<usize>() > 2 * right {
            return Ok(None);
        }
        // Whole rows tell more than their cells do: each cell can be as the one
        // `up` rows away, and the row be another one.
        let still = |&y: &usize| {
            let (old, new) = (&self.old[y], &self.new[y]);
            let above = y >= first + up && !whole(old, &self.new[y - up]);
            let below = y <= last && !whole(old, &self.old[y + up]);
            let blank = (0..STRIPS).all(|s| !shift.moving[s] || old[s].flat);
            !blank && whole(old, new) && (above || below)
        };
        let went = (first..=last).filter(|&y| self.scrolled(y, &shift)).count();
        if part.clone().filter(still).count() > went {
            return Ok(None);
        }
        // One row alone is only a scroll if most of the part goes along, by
        // strips and by rows. If not, it can still speak against another one.
        let stayed: usize = stays.iter().map(|s| s.rows).sum();
        shift.sure = up > 1 || against < moving && right > others + stayed;
        Ok(Some(shift))
    }

    /// Whether a strip went by one row at most: a browser does that to a side
    /// bar while the page scrolls.
    fn shakes(&self, s: usize) -> bool {
        let ink = self.old.iter().filter(|row| !row[s].flat).count();
        let by = |old: usize, new: usize| {
            let rows = self.old.iter().skip(old).zip(self.new.iter().skip(new));
            rows.filter(|(a, b)| !a[s].flat && a[s] == b[s]).count()
        };
        [(0, 0), (1, 0), (0, 1)]
            .iter()
            .any(|&(old, new)| 2 * by(old, new) > ink)
    }

    /// The outermost rows of the new frame that moved. None if there are too
    /// few. Many strips of a single row are still one row: a line that two
    /// places far apart have in common.
    fn extent(&self, shift: &Shift) -> Option<(usize, usize)> {
        let shared = self.old.len() - shift.rows;
        let mut rows = (0..shared).filter(|&y| self.scrolled(y, shift));
        let (first, last) = (rows.next()?, rows.nth(PROOF - 2)?);
        Some((first, rows.next_back().unwrap_or(last)))
    }

    /// How many rows of each strip can not have moved. `first` and `last` are
    /// the outermost rows of the new frame that did. What stays above or below
    /// those is a bar, and says nothing about its strips.
    fn staying(&self, up: usize, first: usize, last: usize) -> Result<[Spread; STRIPS], Error> {
        let pinned = self.pinned()?;
        Ok(std::array::from_fn(|s| {
            let stays = |&y: &usize| {
                let cell = self.old[y][s];
                // Rows that repeat can seem to stay although they moved.
                let above = y >= first + up && self.new[y - up][s] != cell;
                let below = y <= last && self.old[y + up][s] != cell;
                // After a long way there are rows that have no such place.
                let between = y > last && y < first + up && pinned[y][s];
                // Blank rows as well: a ground whose shade goes from row to row.
                cell == self.new[y][s] && (above || below) || between
            };
            Spread::of((first..=last + up).filter(stays))
        }))
    }

    /// Whether most of row `y` of the new frame was lower in the old one.
    fn scrolled(&self, y: usize, shift: &Shift) -> bool {
        let told = (0..STRIPS)
            .filter(|&s| shift.moving[s])
            .filter_map(|s| self.agrees(y + shift.rows, shift.rows, s));
        let (mut same, mut all) = (0, 0);
        for agrees in told {
            all += 1;
            same += usize::from(agrees);
        }
        same * 2 > all
    }

    /// Where the new frame takes over: a row that both show scrolled, near the
    /// middle of what they share. Of those around it, up to where the frames
    /// differ, it is the one that leaves the least of what floats over the page.
    /// With it those rows, and all around it that can be from either frame.
    fn seam(&self, shift: &Shift) -> Option<(usize, [RangeInclusive<usize>; 2])> {
        let (up, shared) = (shift.rows, self.old.len() - shift.rows);
        let far = |y: usize| y.abs_diff(shared / 2);
        let middle = (0..shared)
            .filter(|&y| self.scrolled(y, shift))
            .min_by_key(|&y| far(y))?;
        // Bars that the page shines through begin where it does not fit.
        let fits = |y: &usize| {
            let differs = |&s: &usize| self.old[y + up][s] != self.new[*y][s];
            let moving = (0..STRIPS).filter(|&s| shift.moving[s]);
            moving.filter(differs).count() * 2 <= shift.wide()
        };
        let around = |from: usize, to: usize, can: &dyn Fn(&usize) -> bool| {
            let first = (0..from).rev().take_while(can).last();
            let last = (to + 1..shared).take_while(can).last();
            first.unwrap_or(from)..=last.unwrap_or(to)
        };
        let part = around(middle, middle, &fits);
        // How much at `at`, in the row that is `y` in the new frame, stays
        // there and hides what the other frame shows. A ground that is blank in
        // both can also be the page's own.
        let hides = |y: usize, at: usize| -> usize {
            let stays = (0..STRIPS).filter(|&s| self.covers(y, at, up, s));
            stays
                .map(|s| if self.old[at][s].flat { 1 } else { 2 })
                .sum()
        };
        // Above the seam is the old frame, and below it the new one.
        let mut hidden: usize = part.clone().map(|y| hides(y, y)).sum();
        let mut best = ((usize::MAX, 0), middle);
        for y in part.clone() {
            if self.scrolled(y, shift) {
                best = best.min(((hidden, far(y)), y));
            }
            hidden = hidden - hides(y, y) + hides(y, y + up);
        }
        // Every strip that moves fits or is under something that stays. A bar that
        // the page shines through is neither, and can be over all strips.
        let solid = |&y: &usize| {
            (0..STRIPS).all(|s| !shift.moving[s] || self.told(y, up, s) != Some(false))
        };
        let either = around(*part.start(), *part.end(), &solid);
        Some((best.1, [part, either]))
    }

    /// Whether what is at `at`, in the row that is `y` in the new frame, stayed
    /// there while the other frame shows something else for that row.
    // Called for every cell. Left to the compiler, a frame can take 1.6 times as long.
    #[inline]
    fn covers(&self, y: usize, at: usize, up: usize, s: usize) -> bool {
        self.old[y + up][s] != self.new[y][s] && self.old[at][s] == self.new[at][s]
    }

    /// The cells that stay over the page, by row and strip: the other frame has
    /// something else for that row, and that did not stay. So are those between
    /// two of them, for the page can be blank there, or both frames have the
    /// same over it. Where the row is not in the `page` it can be the other way
    /// round, so both frames have to say so, for it or for rows next to each
    /// other that are the same as it, have one colour each or are a pattern.
    fn plates(
        &self,
        up: usize,
        page: &RangeInclusive<usize>,
    ) -> Result<Vec<[bool; STRIPS]>, Error> {
        let height = self.old.len();
        let stays = |y: usize, s: usize| self.old[y][s] == self.new[y][s];
        // By the old frame, and by the new one.
        let hides = |y: usize, s: usize| {
            let moved = |of: &[Row], at: usize| {
                // One blank row over another can be a ground that changes.
                let tells = !of[at][s].flat || !self.old[y][s].flat;
                tells && !stays(at, s) && of[at][s] != self.old[y][s]
            };
            let below = y + up < height && moved(self.old, y + up);
            (below, y >= up && moved(self.new, y - up))
        };
        let mut plates = Vec::new();
        plates
            .try_reserve_exact(height)
            .map_err(|_| Error::OutOfMemory)?;
        plates.resize(height, [false; STRIPS]);
        for s in 0..STRIPS {
            let (mut last, mut end, mut both) = (None, 0, false);
            for y in 0..height {
                if !stays(y, s) {
                    last = None;
                    continue;
                }
                if y >= end {
                    // Where it is over the page in both frames, a pattern is the
                    // same as `up` rows further on.
                    let again = |at: usize| {
                        let same = |to: usize| stays(to, s) && self.old[to][s] == self.old[at][s];
                        // Blank rows are the same everywhere.
                        !self.old[at][s].flat
                            && (at + up < height && same(at + up) || at >= up && same(at - up))
                    };
                    let (first, pattern) = (self.old[y][s], again(y));
                    let same = |&at: &usize| {
                        let cell = self.old[at][s];
                        let alike = cell == first || cell.flat && first.flat;
                        stays(at, s) && (alike || pattern && again(at))
                    };
                    end = y + (y..height).take_while(same).count();
                    let says = (y..end).map(|at| hides(at, s));
                    let says = says.fold((false, false), |a, b| (a.0 || b.0, a.1 || b.1));
                    both = says == (true, true);
                }
                let (below, above) = hides(y, s);
                if below && (both || page.contains(&y))
                    || above && (both || page.contains(&(y - up)))
                {
                    for row in &mut plates[last.unwrap_or(y)..=y] {
                        row[s] = true;
                    }
                    last = Some(y);
                }
            }
        }
        Ok(plates)
    }

    /// Whether row `y` of the new frame is as in the old one. None if it is not,
    /// for something is over it in one of them.
    fn told(&self, y: usize, up: usize, s: usize) -> Option<bool> {
        let covered = self.covers(y, y, up, s) || self.covers(y, y + up, up, s);
        (!covered).then(|| self.old[y + up][s] == self.new[y][s])
    }

    /// What the picture has where the new frame is. Where only one of them shows
    /// the page, that counts more than the seam. None if a part of it would be
    /// missing. `first`: the picture is still the first frame.
    fn join(
        &self,
        shift: &Shift,
        (was, covered): (&[Origin], &[[bool; STRIPS]]),
        first: bool,
    ) -> Result<Option<Join>, Error> {
        let height = self.old.len();
        let (up, shared) = (shift.rows, height - shift.rows);
        let Some((seam, [part, either])) = self.seam(shift) else {
            return Ok(None);
        };
        let mut slit = false;
        for s in 0..STRIPS {
            match self.misses(shift, s) {
                Misses::Page => return Ok(None),
                Misses::Slit => slit = true,
                Misses::Nothing => {}
            }
        }
        // Strips with more of the page than of a side bar.
        let paged: [bool; STRIPS] = std::array::from_fn(|s| {
            let along = |&y: &usize| self.old[y + up][s] == self.new[y][s] && !self.new[y][s].flat;
            let along = (0..shared).filter(along).count();
            let changed = (0..height).filter(|&y| self.old[y][s] != self.new[y][s]);
            let changed = changed.count();
            let ink = |&y: &usize| self.old[y][s] == self.new[y][s] && !self.old[y][s].flat;
            let ink = (0..height).filter(ink).count();
            changed * 3 >= ink && (along >= PROOF || changed * 8 >= height)
        });
        // Only for strips where that explains every row. A small thing beside the
        // text of the same strip, or what moves in its own way, would come out
        // in pieces, and so would a side bar.
        let clear: [bool; STRIPS] = std::array::from_fn(|s| {
            paged[s] && either.clone().all(|y| self.told(y, up, s) != Some(false))
        });
        // For the hint a few rows may be unexplained, but not right beside what
        // stays: there it is the thumb of a scroll bar, which went a bit.
        let told_well: [bool; STRIPS] = std::array::from_fn(|s| {
            let odd = |y: usize| self.told(y, up, s) == Some(false);
            let over = |y: usize| {
                let over = |at: usize| self.covers(y, at, up, s) && !self.old[at][s].flat;
                over(y) || over(y + up)
            };
            let count = |f: &dyn Fn(usize) -> bool| either.clone().filter(|&y| f(y)).count();
            let next =
                |y: usize| y + 1 < shared && (odd(y) && over(y + 1) || over(y) && odd(y + 1));
            paged[s] && count(&odd) * 10 <= count(&over) && count(&next) == 0
        });
        // Bars, by what is in a row of a frame: most strips have one in the row,
        // and the strip has a part of one. Then it is the bar also where a
        // scroll bar on it has changed. A strip can be free of what the others
        // have.
        let stays = |y: usize, s: usize| self.old[y][s] == self.new[y][s];
        let has = |more: usize| -> [bool; STRIPS] {
            let part = |s| (0..shared).any(|y| !part.contains(&y) && stays(y + more, s));
            std::array::from_fn(part)
        };
        let (old, new) = (has(up), has(0));
        let across = |y: usize, blank: bool| {
            let moving = (0..STRIPS).filter(|&s| shift.moving[s]);
            let bar = moving.filter(|&s| stays(y, s) && (blank || !self.old[y][s].flat));
            bar.count() * 2 > shift.wide()
        };
        // Something blank is over what the other frame has there, and that in
        // both, or it can be a blank row of the page and a bar over it.
        let hides = |y: usize, at: usize| {
            let other = |s: usize| match at == y {
                true => self.old[y + up][s],
                false => self.new[y][s],
            };
            let moving = (0..STRIPS).filter(|&s| shift.moving[s]);
            let over = moving.filter(|&s| self.covers(y, at, up, s) && !other(s).flat);
            over.count() * 2 > shift.wide()
        };
        let empty = |at: usize| at >= up && at < shared && hides(at - up, at) && hides(at, at);
        let plates = self.plates(up, &part)?;
        // The rows of a bar, also blank ones between two with something on them.
        let mut bar = Vec::new();
        bar.try_reserve_exact(height)
            .map_err(|_| Error::OutOfMemory)?;
        bar.resize(height, false);
        let mut last = None;
        for y in 0..height {
            if !across(y, true) {
                last = None;
            } else if across(y, false) {
                bar[last.unwrap_or(y)..=y].fill(true);
                last = Some(y);
            }
        }
        // Whether all that moves in a row is the page or under something.
        let known = |y: usize| {
            let over = |at: usize, s: usize| {
                self.covers(y, at, up, s) && (!self.old[at][s].flat || plates[at][s])
            };
            let mut moving = (0..STRIPS).filter(|&s| shift.moving[s]);
            moving.all(|s| over(y, s) || over(y + up, s) || self.old[y + up][s] == self.new[y][s])
        };
        // What is at the top of the first frame belongs there.
        let top: [usize; STRIPS] =
            std::array::from_fn(|s| (0..height).take_while(|&y| stays(y, s)).count());
        let head = if first { top } else { [0; STRIPS] };
        // Now that it is known whether something is over it in the old frame.
        let seen = |y: usize, s: usize, over: bool| match was[y][s] {
            From::New if over && y >= head[s] => From::Bar,
            From::New => From::Page,
            known => known,
        };
        // Of the rows that only the new frame has: what is over them was over a
        // row that it shows further up. That is enough for a hint, but the next
        // frame tells better which cells it is.
        let foot: [usize; STRIPS] = std::array::from_fn(|s| {
            let rows = (0..height).rev().take_while(|&y| stays(y, s));
            rows.count()
        });
        let hidden = |y: usize, s: usize| {
            let shown = (up..up + shared).contains(&y) && {
                let blank = self.old[y][s].flat && self.new[y - up][s].flat;
                either.contains(&(y - up)) && self.covers(y - up, y, up, s) && !blank
            };
            told_well[s] && (plates[y][s] || shown)
        };
        let mut now = Vec::new();
        now.try_reserve_exact(height)
            .map_err(|_| Error::OutOfMemory)?;
        now.extend((0..height).map(|y| -> Origin {
            if y >= shared {
                return [From::New; STRIPS];
            }
            let page = part.contains(&y);
            let bars = (!page && across(y + up, true), !page && across(y, true));
            // The page shines through what does not stay. Blank rows say nothing,
            // unless they hide something.
            let blank = (!page && empty(y + up), !page && empty(y));
            let known = page || known(y);
            let solid = known || bar[y + up] || bar[y] || blank.0 || blank.1;
            let either = solid && either.contains(&y);
            std::array::from_fn(|s| {
                let can = clear[s] && either;
                let ink = (!self.old[y + up][s].flat, !self.new[y][s].flat);
                // What is blank tells nothing where there is a bar, unless the
                // bar is.
                let plate = match known {
                    true => (plates[y + up][s], plates[y][s]),
                    false => (
                        blank.0 || bar[y + up] && stays(y + up, s),
                        blank.1 || bar[y] && stays(y, s),
                    ),
                };
                let under = self.covers(y, y + up, up, s) && ink.0 || plate.0;
                let over = self.covers(y, y, up, s) && ink.1 || plate.1;
                let before = was[y + up][s] != From::New;
                let was = seen(y + up, s, can && under);
                match (was == From::Bar, can && over) {
                    (true, false) if can && !(bars.1 && new[s]) => From::New,
                    (false, true) if before || !(bars.0 && old[s]) => was,
                    _ if y < seam => was,
                    (_, true) if was == From::Bar => From::Bar,
                    _ => From::New,
                }
            })
        }));
        // What was over the page when it went up from the frame.
        let pinned = self.pinned()?;
        let left = |y: usize, s: usize| pinned[y][s] && !self.old[y][s].flat || plates[y][s];
        // The same for what stays there and hides what the other frame has. If
        // that is a bar at the edge, it can be what hides a page with little on it.
        let over = |y: usize, at: usize, s: usize| {
            let over = self.covers(y, at, up, s) && !self.old[at][s].flat || plates[at][s];
            let bar = match at == y {
                true => y + up >= height - foot[s],
                false => y < top[s],
            };
            told_well[s] && either.contains(&y) && over && (!bar || pinned[at][s])
        };
        // Of the old frame, by where the picture has it from.
        let before = |y: usize, s: usize| {
            let over = match y < up {
                true => told_well[s] && left(y, s),
                false => over(y - up, y, s),
            };
            covered[y][s] || was[y][s] == From::New && y >= head[s] && over
        };
        let gone = std::array::from_fn(|s| {
            let bar = |y: usize| seen(y, s, clear[s] && left(y, s)) == From::Bar;
            (0..up).filter(|&y| bar(y) || before(y, s)).count()
        });
        let mut covered = Vec::new();
        covered
            .try_reserve_exact(height)
            .map_err(|_| Error::OutOfMemory)?;
        covered.extend((0..height).map(|y| -> [bool; STRIPS] {
            std::array::from_fn(|s| match now[y][s] {
                _ if y >= shared => false,
                From::Page => before(y + up, s),
                From::Bar if y < seam => before(y + up, s),
                _ => over(y, y, s),
            })
        }));
        // A few rows are the edge of a scroll bar or the like. What is at the
        // bottom of the last frame belongs there, as at the top of the first.
        let open = std::array::from_fn(|s| {
            let rows = 0..height - foot[s];
            rows.filter(|&y| now[y][s] == From::Bar || covered[y][s] || y >= shared && hidden(y, s))
                .count()
        });
        Ok(Some(Join {
            seam,
            slit,
            from: now,
            covered,
            gone,
            open,
        }))
    }

    /// Whether the bars of a strip, which can have others than the rest, are
    /// over a part of the page in both frames.
    fn misses(&self, shift: &Shift, s: usize) -> Misses {
        let up = shift.rows;
        let height = self.old.len();
        // From an edge to the last row there that has something on it. Blank rows
        // are a bar as well if the other frame has something for enough of them.
        let bar = |rows: &mut dyn Iterator<Item = usize>, other: &dyn Fn(usize) -> bool| {
            let rows = rows.take_while(|&y| self.old[y][s] == self.new[y][s]);
            let (mut ink, mut all, mut proof) = (0, 0, 0);
            for y in rows {
                all += 1;
                if !self.old[y][s].flat {
                    ink = all;
                }
                proof += usize::from(self.old[y][s].flat && other(y));
            }
            if proof >= PROOF {
                all
            } else {
                ink
            }
        };
        let head = bar(&mut (0..height), &|y| {
            y + up < height && self.covers(y, y, up, s) && !self.old[y + up][s].flat
        });
        let foot = bar(&mut (0..height).rev(), &|y| {
            y >= up && self.covers(y - up, y, up, s) && !self.new[y - up][s].flat
        });
        // A side bar hides no page, and little on it changes.
        let changed = (0..height).filter(|&y| self.old[y][s] != self.new[y][s]);
        let changed = changed.count();
        if up + head + foot <= height {
            Misses::Nothing
        } else if changed * 3 >= head + foot {
            Misses::Page
        } else {
            // The thumb of a scroll bar only goes to another place. On a bar at an
            // edge it looks new, but the others do not scroll there.
            let page = |y: usize| y < height - up && self.scrolled(y, shift);
            let other = |&y: &usize| {
                let cell = self.new[y][s];
                let new = cell != self.old[y][s] && !cell.flat;
                new && (page(y) || y >= up && page(y - up))
                    && self.old.iter().all(|row| row[s] != cell)
            };
            let other = (0..height).filter(other).count();
            let most = other * 2 > height.saturating_sub(head + foot);
            if other >= PROOF && most {
                Misses::Slit
            } else {
                Misses::Nothing
            }
        }
    }
}

impl Stitcher {
    /// The first frame, whose size all others share.
    pub fn new(width: usize, height: usize, bgra: &[u8]) -> Result<Self, Error> {
        if bgra.len() > MAX_BYTES || height > MAX_ROWS {
            return Err(Error::Size);
        }
        let last = rows(width, height, bgra)?;
        let mut out = Vec::new();
        out.try_reserve_exact(bgra.len())
            .map_err(|_| Error::OutOfMemory)?;
        out.extend_from_slice(bgra);
        let mut from = Vec::new();
        from.try_reserve_exact(height)
            .map_err(|_| Error::OutOfMemory)?;
        from.resize(height, [From::New; STRIPS]);
        let mut covered = Vec::new();
        covered
            .try_reserve_exact(height)
            .map_err(|_| Error::OutOfMemory)?;
        covered.resize(height, [false; STRIPS]);
        Ok(Self {
            width,
            height,
            out,
            last,
            from,
            covered,
            gone: [0; STRIPS],
            beside: false,
            open: [0; STRIPS],
            max_bytes: MAX_BYTES,
            profile: Profile::new(width, height, bgra)?,
            near: None,
            past: Vec::new(),
            look: 0,
            lost: None,
        })
    }

    #[cfg(test)]
    fn limited(mut self, max_bytes: usize) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    pub fn width(&self) -> usize {
        self.width
    }

    /// Of the picture so far.
    pub fn height(&self) -> usize {
        self.out.len() / (self.width * 4)
    }

    /// Whether something that does not scroll is over a part of the page that no
    /// frame has shown so far. More of it may come up with the next ones. Or
    /// whether something beside the page went its own way, so that a part of it
    /// can be missing.
    pub fn covered(&self) -> bool {
        let mut rows = self.gone.iter().zip(&self.open);
        self.beside || rows.any(|(gone, open)| gone + open >= PROOF)
    }

    /// An error leaves the picture as it was, or as the frame before made it.
    pub fn feed(&mut self, bgra: &[u8]) -> Result<Step, Error> {
        self.step(bgra, false)
    }

    /// As `feed`, for a frame that no better one comes after.
    pub fn feed_last(&mut self, bgra: &[u8]) -> Result<Step, Error> {
        self.step(bgra, true)
    }

    /// The screen still shows the frame that was fed last, so no better one
    /// comes: it is added now if it was only near. If it was lost, the next one
    /// of the earlier frames is looked at. None if nothing was left to do.
    pub fn rest(&mut self) -> Option<Result<Step, Error>> {
        if let Some(pending) = self.near.take() {
            return Some(self.add_pending(pending));
        }
        let (profile, left) = self.lost.take()?;
        Some(self.look_back(profile, left))
    }

    fn add_pending(&mut self, pending: Pending) -> Result<Step, Error> {
        let Pending {
            near,
            frame,
            analysis,
        } = pending;
        let (new, profile) = match analysis {
            Some(saved) => saved,
            None => (
                rows(self.width, self.height, &frame)?,
                Profile::new(self.width, self.height, &frame)?,
            ),
        };
        let join = self.join_near(&near)?;
        self.add(
            &frame,
            new,
            profile,
            (near.up.unsigned_abs(), join, near.over),
        )
    }

    fn step(&mut self, bgra: &[u8], end: bool) -> Result<Step, Error> {
        let before = self.near.take();
        self.lost = None;
        let new = rows(self.width, self.height, bgra)?;
        let pair = Pair::new(&self.last, &new);
        let exact = match pair.compare()? {
            Match::Still => return Ok(Step::Still),
            Match::Behind => return Ok(Step::Behind),
            Match::Doubt => return Ok(Step::Lost),
            Match::Lost => None,
            Match::Up(shift) => {
                let first = self.height() == self.height;
                let Some(join) = pair.join(&shift, (&self.from, &self.covered), first)? else {
                    return Ok(Step::Lost);
                };
                Some((shift.rows, join, shift.another > 0))
            }
        };
        let profile = Profile::new(self.width, self.height, bgra)?;
        let (up, join, beside) = match exact {
            Some(exact) => exact,
            None => {
                let Some(near) = near::find(&self.profile, &profile)? else {
                    // The one before is the way to this one.
                    return match before {
                        Some(pending) => match self.add_pending(pending)? {
                            Step::Added(some) => Ok(match self.step(bgra, end)? {
                                Step::Added(more) => Step::Added(some + more),
                                other => other,
                            }),
                            other => Ok(other),
                        },
                        None => self.look_back(profile, self.past.len()),
                    };
                };
                if near.up.abs() <= 2 {
                    return Ok(Step::Still);
                }
                if near.up < 0 {
                    return Ok(Step::Behind);
                }
                let up = near.up.unsigned_abs();
                // What is drawn between two pixels while it scrolls is sharp again
                // when it rests. Not if there is soon too little in common.
                let rests = before.is_some_and(|before| before.near.up == near.up);
                if !end && !rests && up * 3 < self.height {
                    let mut frame = Vec::new();
                    frame
                        .try_reserve_exact(bgra.len())
                        .map_err(|_| Error::OutOfMemory)?;
                    frame.extend_from_slice(bgra);
                    // Keep at most 4096 rows of analysis (448 bytes each on
                    // x64). A tall narrow frame can be much smaller than that.
                    let analysis = (self.height <= 4096).then_some((new, profile));
                    self.near = Some(Pending {
                        near,
                        frame,
                        analysis,
                    });
                    return Ok(Step::Near);
                }
                (up, self.join_near(&near)?, near.over)
            }
        };
        self.add(bgra, new, profile, (up, join, beside))
    }

    /// The frame does not go on from the last one. Whether it is further up in
    /// the picture, where the user has to scroll down to go on, and not back.
    /// One of the earlier frames at a time, for a long picture has many: the next
    /// frame goes on with the next one, and so does `rest` until none is `left`.
    fn look_back(&mut self, profile: Profile, left: usize) -> Result<Step, Error> {
        if left == 0 {
            return Ok(Step::Lost);
        }
        self.look %= self.past.len();
        let (top, past) = &self.past[self.past.len() - 1 - self.look];
        let end = (self.height() - self.height) as isize;
        if near::find(past, &profile)?.is_some_and(|n| *top as isize + n.up < end) {
            return Ok(Step::Behind);
        }
        self.look += 1;
        self.lost = (left > 1).then_some((profile, left - 1));
        Ok(Step::Lost)
    }

    /// Old above the seam and new below it, for all strips alike.
    fn join_near(&self, near: &Near) -> Result<Join, Error> {
        let (up, height) = (near.up.unsigned_abs(), self.height);
        let mut from = Vec::new();
        from.try_reserve_exact(height)
            .map_err(|_| Error::OutOfMemory)?;
        from.extend((0..height).map(|y| match y < near.seam {
            true => self.from[y + up].map(|f| if f == From::New { From::Page } else { f }),
            false => [From::New; STRIPS],
        }));
        let mut covered = Vec::new();
        covered
            .try_reserve_exact(height)
            .map_err(|_| Error::OutOfMemory)?;
        covered.extend((0..height).map(|y| match y < near.seam {
            true => self.covered[y + up],
            false => [false; STRIPS],
        }));
        let hidden = |from: &[Origin], covered: &Covered, y: usize, s: usize| {
            usize::from(from[y][s] == From::Bar || covered[y][s])
        };
        let count = |from: &[Origin], covered: &Covered, end: usize| {
            std::array::from_fn(|s| (0..end).map(|y| hidden(from, covered, y, s)).sum())
        };
        Ok(Join {
            seam: near.seam,
            gone: count(&self.from, &self.covered, up),
            open: count(&from, &covered, near.seam),
            from,
            covered,
            slit: false,
        })
    }

    fn add(
        &mut self,
        bgra: &[u8],
        new: Vec<Row>,
        profile: Profile,
        (up, join, beside): (usize, Join, bool),
    ) -> Result<Step, Error> {
        let row = self.width * 4;
        let added = up * row;
        let len = self.out.len() + added;
        if len > self.max_bytes || len / row > MAX_ROWS {
            return Ok(Step::Full);
        }
        if self.out.capacity() < len {
            // In steps, or a slow scroll would copy the picture every time.
            let more = added.max((self.out.len() / 2).min(self.max_bytes - self.out.len()));
            if self.out.try_reserve_exact(more).is_err()
                && self.out.try_reserve_exact(added).is_err()
            {
                return Ok(Step::Full);
            }
        }
        // So that some of them show every row, and not every small step.
        let top = (self.out.len() / row) - self.height;
        if self
            .past
            .last()
            .is_none_or(|p| p.0 + self.height / 3 <= top)
        {
            self.past.try_reserve(1).map_err(|_| Error::OutOfMemory)?;
            self.past
                .push((top, std::mem::replace(&mut self.profile, profile)));
        } else {
            self.profile = profile;
        }
        self.look = 0;
        // The old frame ends where the picture does.
        let top = len - self.height * row;
        let shared = self.height - up;
        for (y, from) in join.from.iter().enumerate().take(shared) {
            // The new frame has the page, or both have something over it.
            let taken =
                |s: &usize| from[*s] == From::New || y >= join.seam && from[*s] == From::Bar;
            for s in (0..STRIPS).filter(taken) {
                let at = |s: usize| y * row + self.width * s / STRIPS * 4;
                let part = at(s)..at(s + 1);
                self.out[top + part.start..top + part.end].copy_from_slice(&bgra[part]);
            }
        }
        self.out.extend_from_slice(&bgra[shared * row..]);
        self.from = join.from;
        self.covered = join.covered;
        for (all, gone) in self.gone.iter_mut().zip(join.gone) {
            *all += gone;
        }
        self.beside |= join.slit || beside;
        self.open = join.open;
        self.last = new;
        Ok(Step::Added(up))
    }

    /// The picture so far, in the format of the frames.
    pub fn pixels(&self) -> &[u8] {
        &self.out
    }
}

#[cfg(test)]
mod tests;
