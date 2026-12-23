//! The words of a picture and where they are, so that one recognition can be
//! laid out in several ways. Places are pixels of the picture.
use super::{
    text::{cells, joins},
    Layout, OutOfMemory, Text,
};
use std::collections::TryReserveError;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Area {
    fn width(self) -> f32 {
        self.right - self.left
    }
    fn height(self) -> f32 {
        self.bottom - self.top
    }
    fn middle(self) -> f32 {
        (self.top + self.bottom) / 2.
    }
    fn with(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
    /// Shares a part of the width with the other one.
    fn over(self, other: Self) -> bool {
        self.left < other.right && other.left < self.right
    }
}

struct Word {
    text: Vec<u16>,
    at: Area,
}

/// Never empty.
struct Line(Vec<Word>);

impl Line {
    fn area(&self) -> Area {
        area(&self.0)
    }
}

fn area(words: &[Word]) -> Area {
    let mut words = words.iter().map(|w| w.at);
    let first = words.next().unwrap_or_default();
    words.fold(first, Area::with)
}

/// Words that belong together in one row.
#[derive(Clone, Copy)]
struct Piece<'a> {
    words: &'a [Word],
    at: Area,
}

/// Feed the words of each line in order, then end the line.
#[derive(Default)]
pub struct Page {
    lines: Vec<Line>,
    open: bool,
}

fn push<T>(list: &mut Vec<T>, item: T) -> Result<(), TryReserveError> {
    list.try_reserve(1)?;
    list.push(item);
    Ok(())
}

fn middle_of(mut list: Vec<f32>) -> Option<f32> {
    list.sort_unstable_by(f32::total_cmp);
    list.get(list.len().checked_sub(1)? / 2).copied()
}

const TAB: u16 = b'\t' as u16;
const SPACE: u16 = b' ' as u16;
const BREAK: [u16; 2] = [b'\r' as u16, b'\n' as u16];

impl Page {
    /// Keeps nothing of a word without any visible character.
    pub fn word(&mut self, text: &[u16], at: Area) -> Result<(), TryReserveError> {
        if cells(text) == 0 {
            return Ok(());
        }
        let mut copy = Vec::new();
        copy.try_reserve_exact(text.len())?;
        copy.extend_from_slice(text);
        let known = [at.left, at.top, at.right, at.bottom].iter().all(|n| n.is_finite());
        let word = Word {
            text: copy,
            at: if known { at } else { Area::default() },
        };
        match self.lines.last_mut() {
            Some(line) if self.open => push(&mut line.0, word),
            _ => {
                let mut words = Vec::new();
                push(&mut words, word)?;
                push(&mut self.lines, Line(words))?;
                self.open = true;
                Ok(())
            }
        }
    }

    pub fn end_line(&mut self) {
        self.open = false;
    }

    /// Nothing was recognised (SC-EDGE-801).
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Where the words are, for the frames in the picture.
    pub fn areas(&self) -> impl Iterator<Item = Area> + '_ {
        self.lines.iter().flat_map(|l| l.0.iter().map(|w| w.at))
    }

    /// Lines are separated by CR LF.
    pub fn text(&self, layout: Layout) -> Result<Vec<u16>, OutOfMemory> {
        Ok(match layout {
            Layout::Lines => self.joined(|_| false)?,
            Layout::OneLine => self.joined(|_| true)?,
            Layout::Paragraphs => {
                let gap = self.usual_gap()?;
                self.joined(|i| self.continues(i, gap))?
            }
            Layout::Table => self.table()?,
            Layout::Spaces => self.spaced()?,
        })
    }

    /// `goes_on` tells whether this line continues the one before it.
    fn joined(&self, goes_on: impl Fn(usize) -> bool) -> Result<Vec<u16>, TryReserveError> {
        let mut text = Text::default();
        for (i, line) in self.lines.iter().enumerate() {
            if i > 0 && !goes_on(i) {
                text.end_line();
            }
            for word in &line.0 {
                text.word(&word.text)?;
            }
        }
        Ok(text.finish())
    }

    /// The space between two lines that follow each other, as it mostly is.
    fn usual_gap(&self) -> Result<f32, TryReserveError> {
        let mut gaps = Vec::new();
        for pair in self.lines.windows(2) {
            let gap = pair[1].area().top - pair[0].area().bottom;
            if gap >= 0. {
                push(&mut gaps, gap)?;
            }
        }
        Ok(middle_of(gaps).unwrap_or(0.))
    }

    /// Whether this line is the next one of the same paragraph: close below,
    /// of the same size, not indented, and the line before it is a full one.
    fn continues(&self, i: usize, usual: f32) -> bool {
        let (before, line) = (self.lines[i - 1].area(), self.lines[i].area());
        let height = before.height().max(line.height());
        let least = before.height().min(line.height());
        let gap = line.top - before.bottom;
        let far = (usual * 1.4).clamp(height * 0.5, height * 2.);
        if least < height * 0.6 || gap > far || gap < -height || !before.over(line) {
            return false;
        }
        let first = &self.lines[i].0[0];
        if starts_item(&first.text) {
            return false;
        }
        let block = (self.lines.iter().map(Line::area))
            .filter(|a| a.over(before))
            .fold(before, Area::with);
        let indented = line.left - block.left > height * 1.2;
        // The next word did not fit any more.
        let full = before.right + first.at.width() + height * 1.5 >= block.right;
        full && !indented
    }

    /// Everything at the same height, from the left. The system may report the
    /// columns of a table as lines of their own.
    fn rows<'a>(
        pieces: impl Iterator<Item = Piece<'a>>,
    ) -> Result<Vec<Vec<Piece<'a>>>, TryReserveError> {
        let mut all = Vec::new();
        for piece in pieces {
            push(&mut all, piece)?;
        }
        all.sort_unstable_by(|a, b| {
            let height = a.at.middle().total_cmp(&b.at.middle());
            height.then(a.at.left.total_cmp(&b.at.left))
        });
        let mut rows: Vec<Vec<Piece>> = Vec::new();
        for piece in all {
            // By the first one, the highest: from one to the next, a piece
            // between two rows would make one of them.
            let same = |row: &Vec<Piece>| {
                let first = row[0].at;
                let least = first.height().min(piece.at.height());
                piece.at.middle() - first.middle() <= least * 0.5
            };
            match rows.last_mut() {
                Some(row) if same(row) => push(row, piece)?,
                _ => {
                    let mut row = Vec::new();
                    push(&mut row, piece)?;
                    push(&mut rows, row)?;
                }
            }
        }
        for row in &mut rows {
            row.sort_unstable_by(|a, b| a.at.left.total_cmp(&b.at.left));
        }
        Ok(rows)
    }

    /// A line, cut where a gap is too wide for one between two words.
    fn columns(line: &Line) -> impl Iterator<Item = Piece<'_>> {
        let height = line.area().height();
        let parts = (line.0).chunk_by(move |a, b| b.at.left - a.at.right <= height * 1.1);
        parts.map(|words| Piece {
            words,
            at: area(words),
        })
    }

    fn table(&self) -> Result<Vec<u16>, TryReserveError> {
        let rows = Self::rows(self.lines.iter().flat_map(Self::columns))?;
        // A heading across several columns must not make one of them.
        let wide = |piece: &Piece| {
            rows.iter()
                .any(|row| row.iter().filter(|p| p.at.over(piece.at)).count() > 1)
        };
        let mut columns: Vec<(f32, f32)> = Vec::new();
        for piece in rows.iter().flatten().filter(|p| !wide(p)) {
            push(&mut columns, (piece.at.left, piece.at.right))?;
        }
        columns.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        columns.dedup_by(|next, column| {
            let same = next.0 < column.1;
            if same {
                column.1 = column.1.max(next.1);
            }
            same
        });

        let mut out = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            if i > 0 {
                append(&mut out, &BREAK)?;
            }
            let mut at = 0;
            for (n, piece) in row.iter().enumerate() {
                let column = columns.iter().position(|c| c.1 > piece.at.left).unwrap_or(at);
                // Two pieces of one row are two cells, whatever the columns say.
                let column = column.max(if n > 0 { at + 1 } else { 0 });
                for _ in at..column {
                    append(&mut out, &[TAB])?;
                }
                at = column;
                let mut text = Text::default();
                for word in piece.words {
                    text.word(&word.text)?;
                }
                append(&mut out, &text.finish())?;
            }
        }
        Ok(out)
    }

    fn spaced(&self) -> Result<Vec<u16>, TryReserveError> {
        let mut widths = Vec::new();
        for word in self.lines.iter().flat_map(|l| &l.0) {
            push(&mut widths, word.at.width() / cells(&word.text) as f32)?;
        }
        let unit = middle_of(widths).filter(|w| *w > 0.).unwrap_or(1.);
        let left = (self.areas().map(|a| a.left)).fold(f32::INFINITY, f32::min);
        let words = self.lines.iter().flat_map(|l| {
            l.0.iter().map(|w| Piece {
                words: std::slice::from_ref(w),
                at: w.at,
            })
        });
        let rows = Self::rows(words)?;
        let usual = self.usual_gap()?;

        let mut out = Vec::new();
        let mut above: Option<Area> = None;
        for row in &rows {
            let all = row.iter().map(|p| p.at).fold(row[0].at, Area::with);
            if let Some(above) = above.replace(all) {
                append(&mut out, &BREAK)?;
                if all.top - above.bottom > usual + all.height() * 0.8 {
                    append(&mut out, &BREAK)?;
                }
            }
            let mut column = 0;
            let mut last: Option<&Word> = None;
            for word in row.iter().map(|p| &p.words[0]) {
                // Bounded, whatever the system reports.
                let target = ((word.at.left - left) / unit).round().clamp(0., 400.) as usize;
                let spaces = match last {
                    None => target,
                    Some(last) => {
                        let least = usize::from(!joins(&last.text, &word.text));
                        if word.at.left - last.at.right > unit * 1.8 {
                            target.saturating_sub(column).max(1)
                        } else {
                            least
                        }
                    }
                };
                for _ in 0..spaces {
                    append(&mut out, &[SPACE])?;
                }
                let mut text = Text::default();
                text.word(&word.text)?;
                append(&mut out, &text.finish())?;
                column += spaces + cells(&word.text);
                last = Some(word);
            }
        }
        Ok(out)
    }
}

fn append(out: &mut Vec<u16>, text: &[u16]) -> Result<(), TryReserveError> {
    out.try_reserve(text.len())?;
    out.extend_from_slice(text);
    Ok(())
}

/// A bullet or a number, as at the start of an item in a list.
fn starts_item(word: &[u16]) -> bool {
    let mut chars = char::decode_utf16(word.iter().copied()).map(|c| c.unwrap_or(' '));
    match chars.next() {
        Some('•' | '·' | '●' | '○' | '■' | '▪' | '◆' | '-' | '–' | '—' | '*') => true,
        Some(c) if c.is_ascii_digit() => {
            let next = chars.find(|c| !c.is_ascii_digit());
            matches!(next, Some('.' | '、' | ')' | '）')) && !chars.any(|c| c.is_ascii_digit())
        }
        _ => false,
    }
}
