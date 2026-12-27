//! SC-REQ-811. Joins the words the system reports into lines of text.
//! Ranges: https://www.unicode.org/Public/UCD/latest/ucd/Blocks.txt
use std::collections::TryReserveError;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    /// Chinese, Japanese and full-width punctuation.
    Wide,
    Hangul,
    /// Quotes, dashes and dots shared by Chinese and Western text. Unicode
    /// leaves their width to the context (UAX #11, ambiguous).
    Ambiguous,
    Other,
}

fn class(c: char) -> Class {
    match c as u32 {
        0x1100..=0x11FF
        | 0x3130..=0x318F
        | 0xA960..=0xA97F
        | 0xAC00..=0xD7FF
        | 0xFFA0..=0xFFDC => Class::Hangul,
        // Radicals, CJK punctuation, kana, bopomofo, enclosed and squared forms, ideographs.
        0x2E80..=0x312F
        | 0x3190..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xF900..=0xFAFF
        // Vertical and full-width punctuation, half-width kana. Not full-width letters or digits.
        | 0xFE10..=0xFE1F
        | 0xFE30..=0xFE4F
        | 0xFF01..=0xFF0F
        | 0xFF1A..=0xFF20
        | 0xFF3B..=0xFF40
        | 0xFF5B..=0xFF9F
        // Kana supplements, then the two planes set aside for ideographs.
        | 0x1AFF0..=0x1B16F
        | 0x20000..=0x3FFFD => Class::Wide,
        0x00B7 | 0x2014 | 0x2018 | 0x2019 | 0x201C | 0x201D | 0x2026 => Class::Ambiguous,
        _ => Class::Other,
    }
}

/// Marks that belong to the character before them.
fn mark(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x302A..=0x302F | 0x3099 | 0x309A | 0xFE00..=0xFE0F | 0xE0100..=0xE01EF)
}

fn joined(left: Class, right: Class) -> bool {
    use Class::*;
    match (left, right) {
        // Korean separates words with spaces.
        (Hangul, Hangul) => false,
        (Wide | Hangul, Wide | Hangul) | (Wide, Ambiguous) | (Ambiguous, Wide) => true,
        _ => false,
    }
}

/// Whether these two words are written without a space between them.
pub(super) fn joins(left: &[u16], right: &[u16]) -> bool {
    let seen = |c: &char| !mark(*c) && !c.is_whitespace();
    let last = chars(left).filter(seen).last();
    let first = chars(right).find(seen);
    last.zip(first).is_some_and(|(l, r)| joined(class(l), class(r)))
}

/// How wide a text is in a font where a Chinese character takes two places.
/// White space and control characters count for nothing.
pub(super) fn cells(text: &[u16]) -> usize {
    let seen = |c: &char| !mark(*c) && !c.is_whitespace() && !c.is_control();
    (chars(text).filter(seen))
        .map(|c| if wide(c) || class(c) == Class::Hangul { 2 } else { 1 })
        .sum()
}

pub(super) fn wide(c: char) -> bool {
    class(c) == Class::Wide
}

/// Feed the words of each line in order, then end the line. A line without
/// any character leaves no trace. The result does not depend on where the
/// engine splits a run of wide characters and shared punctuation.
#[derive(Default)]
pub struct Text {
    out: Vec<u16>,
    /// End of the current line, or None before its first word.
    last: Option<Class>,
    /// Start of the last run in `out`, used while that run is ambiguous.
    run: usize,
}

const SPACE: u16 = b' ' as u16;

impl Text {
    pub fn word(&mut self, word: &[u16]) -> Result<(), TryReserveError> {
        // White space inside a reported word follows the same rule. A control
        // character would break the line or cut off the text in a window.
        word.split(|&unit| {
            char::from_u32(unit.into()).is_some_and(|c| c.is_whitespace() || c.is_control())
        })
        .try_for_each(|part| self.part(part))
    }

    pub fn end_line(&mut self) {
        self.last = None;
    }

    /// Lines are separated by CR LF. Empty if nothing was recognised (SC-EDGE-801).
    pub fn finish(self) -> Vec<u16> {
        self.out
    }

    fn part(&mut self, mut part: &[u16]) -> Result<(), TryReserveError> {
        if self.last.is_some() {
            // Marks reported apart from their character still belong to it.
            let marks = chars(part).take_while(|&c| mark(c)).map(char::len_utf16);
            let (marks, rest) = part.split_at(marks.sum());
            self.out.try_reserve(marks.len())?;
            self.out.extend_from_slice(marks);
            part = rest;
        }
        if part.is_empty() {
            return Ok(());
        }

        let first = chars(part).find(|&c| !mark(c)).map_or(Class::Other, class);
        let gap: &[u16] = match self.last {
            Some(left) if joined(left, first) => &[],
            Some(_) => &[SPACE],
            None if self.out.is_empty() => &[],
            None => &[b'\r' as u16, b'\n' as u16],
        };
        self.out.try_reserve(gap.len() + part.len())?;
        self.out.extend_from_slice(gap);

        let mut rest = part;
        for c in chars(part) {
            if !mark(c) {
                self.last = Some(match (self.last, class(c)) {
                    // Attached to Chinese, it is full-width for what follows.
                    (Some(Class::Wide), Class::Ambiguous) => Class::Wide,
                    (Some(Class::Ambiguous), Class::Wide) => {
                        self.close_run();
                        Class::Wide
                    }
                    (Some(Class::Ambiguous), Class::Ambiguous) => Class::Ambiguous,
                    (_, class) => {
                        self.run = self.out.len();
                        class
                    }
                });
            }
            let (units, tail) = rest.split_at(c.len_utf16());
            self.out.extend_from_slice(units);
            rest = tail;
        }
        self.last.get_or_insert(Class::Other);
        Ok(())
    }

    /// The ambiguous run turned out to be full-width, so its own gaps go too.
    fn close_run(&mut self) {
        // Only the run is read, so many runs in one long text stay cheap.
        let mut end = self.run;
        for at in self.run..self.out.len() {
            if self.out[at] != SPACE {
                self.out[end] = self.out[at];
                end += 1;
            }
        }
        self.out.truncate(end);
    }
}

/// An unpaired surrogate becomes one unit of no particular script.
fn chars(text: &[u16]) -> impl Iterator<Item = char> + '_ {
    char::decode_utf16(text.iter().copied()).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
}
