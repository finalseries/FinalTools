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
        // Korean separates words with spaces (GAP-78).
        (Hangul, Hangul) => false,
        (Wide | Hangul, Wide | Hangul) | (Wide, Ambiguous) | (Ambiguous, Wide) => true,
        _ => false,
    }
}

/// Feed the words of each line in order, then end the line. A line without
/// any character leaves no trace.
#[derive(Default)]
pub struct Text {
    out: Vec<u16>,
    /// End of the current line, or None before its first word.
    last: Option<Class>,
}

impl Text {
    pub fn word(&mut self, word: &[u16]) -> Result<(), TryReserveError> {
        // White space inside a reported word follows the same rule. A control
        // character would break the line or cut off the text in a window.
        word.split(|&unit| {
            char::from_u32(unit.into()).is_some_and(|c| c.is_whitespace() || c.is_control())
        })
        .filter(|part| !part.is_empty())
        .try_for_each(|part| self.part(part))
    }

    pub fn end_line(&mut self) {
        self.last = None;
    }

    /// Lines are separated by CR LF. Empty if nothing was recognised (SC-EDGE-801).
    pub fn finish(self) -> Vec<u16> {
        self.out
    }

    fn part(&mut self, part: &[u16]) -> Result<(), TryReserveError> {
        // An unpaired surrogate is kept, but belongs to no script.
        let mut classes = char::decode_utf16(part.iter().copied())
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .filter(|&c| !mark(c))
            .map(class);
        let first = classes.next().unwrap_or(Class::Other);
        let (mut last, mut ambiguous) = (first, first == Class::Ambiguous);
        for class in classes {
            last = class;
            ambiguous &= class == Class::Ambiguous;
        }

        let gap: &[u16] = match self.last {
            Some(left) if joined(left, first) => {
                // Punctuation attached to Chinese stays full-width for what follows.
                if ambiguous && left == Class::Wide {
                    last = Class::Wide;
                }
                &[]
            }
            Some(_) => &[b' ' as u16],
            None if self.out.is_empty() => &[],
            None => &[b'\r' as u16, b'\n' as u16],
        };
        self.out.try_reserve(gap.len() + part.len())?;
        self.out.extend_from_slice(gap);
        self.out.extend_from_slice(part);
        self.last = Some(last);
        Ok(())
    }
}
