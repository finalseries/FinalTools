//! Finding notes (REQ-1130, REQ-1131): a note's name matches as every name does (01, section 2.5, readings included),
//! and its content matches text that stands together in one line, whatever its case and width.

use std::ops::Range;

use ft_common::matcher::{Match, Matcher};
use ft_common::name::{flat, IndexedName};
use ft_common::text;

use crate::note::{preview, title_line, Line};

/// Characters of a name that are indexed for its readings and initials.
const HEAD: usize = 128;

pub struct Query {
    name: text::Query,
    content: String,
}

impl Query {
    /// `None` when there is nothing to look for.
    pub fn parse(raw: &str) -> Option<Query> {
        Some(Query {
            name: text::Query::parse(raw)?,
            content: folded(raw).trim().to_owned(),
        })
    }
}

/// One form for all the letter cases of a character, and the full-width forms of ASCII and the ideographic space as
/// ASCII. A line break is a space. Lower case alone is not enough: `σ` and `ς` meet only in upper case, and `ẞ` meets
/// `ß` and `SS` only when it is made lower case first.
fn fold(c: char, push: &mut impl FnMut(char)) {
    let c = match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        '\u{3000}' | '\r' | '\n' => ' ',
        _ => c,
    };
    match c {
        '\0'..='\u{7F}' => push(c.to_ascii_lowercase()),
        // Kana, Han and what stands between them have no case. Most of a note is this or the line above.
        '\u{3001}'..='\u{9FFF}' => push(c),
        _ => c
            .to_lowercase()
            .flat_map(char::to_uppercase)
            .flat_map(char::to_lowercase)
            .for_each(push),
    }
}

fn folded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    text.chars().for_each(|c| fold(c, &mut |f| out.push(f)));
    out
}

/// What a search looks through, made once for each version of a note.
pub struct Index {
    name: Option<Name>,
    /// The folded lines, each ended by a line break, which no query has.
    content: String,
}

struct Name {
    flat: String,
    head: IndexedName,
    /// Words and Han characters in the head: what initials and readings go by.
    units: usize,
    /// The name, when the head is only its beginning.
    long: Option<Box<str>>,
}

impl Name {
    fn new(name: &str) -> Name {
        let end = name.char_indices().nth(HEAD).map(|(at, _)| at);
        let head = IndexedName::new(&name[..end.unwrap_or(name.len())]);
        Name {
            flat: flat(name),
            units: head
                .chars
                .iter()
                .filter(|c| c.word_start || c.is_han())
                .count(),
            head,
            long: end.map(|_| name.into()),
        }
    }

    /// Readings and initials start at the beginning of a name and use one unit at most for each character of the
    /// query. So the head gives the whole name's answer when it has more units than that.
    fn match_start(&self, q: &text::Query, m: &mut Matcher) -> Option<Match> {
        match &self.long {
            Some(name) if self.units <= q.chars.len() => m.match_name(q, &IndexedName::new(name)),
            _ => m.match_name(q, &self.head),
        }
    }
}

impl Index {
    pub fn new(lines: &[Line]) -> Index {
        let mut content = String::new();
        for words in lines.iter().filter_map(Line::words) {
            content.push_str(&folded(&words.text));
            content.push('\n');
        }
        Index {
            name: title_line(lines).map(|(_, name)| Name::new(name)),
            content,
        }
    }

    /// The first line that the content matches in, not counting the title's. Only lines with words are counted.
    fn line(&self, q: &Query, title: usize) -> Option<usize> {
        let mut lines = self.content.split('\n').enumerate();
        lines.find_map(|(at, line)| (at != title && line.contains(&q.content)).then_some(at))
    }

    /// Whether the note's name or its content matches.
    pub fn matches(&self, q: &Query, m: &mut Matcher) -> bool {
        let name = |n: &Name| n.flat.contains(&*q.name.key) || n.match_start(&q.name, m).is_some();
        self.content.contains(&q.content) || self.name.as_ref().is_some_and(name)
    }
}

/// A part of a line to mark: byte offsets into its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub line: usize,
    pub range: Range<usize>,
}

/// REQ-1130: every place to mark in a note that matches, in order; the note is scrolled to the first one.
pub fn marks(lines: &[Line], q: &Query, m: &mut Matcher) -> Vec<Found> {
    let texts = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| Some((i, l.words()?.text.as_str())));
    let mut found: Vec<Found> = texts
        .flat_map(|(line, text)| {
            find(text, &q.content, false)
                .into_iter()
                .map(move |range| Found { line, range })
        })
        .collect();
    // The name can match in more ways than the content does: with spaces left out, by readings or by initials.
    if let Some((line, name)) = title_line(lines) {
        let whole = lines[line].words().map_or("", |w| &w.text);
        let shift = whole.len() - whole.trim_start().len();
        let mut ranges = find(name, &q.name.key, true);
        ranges.truncate(1);
        if ranges.is_empty() {
            let hit = Name::new(name).match_start(&q.name, m);
            ranges = hit.map_or_else(Vec::new, |hit| char_ranges(name, &hit.highlights));
        }
        found.extend(ranges.into_iter().map(|r| Found {
            line,
            range: r.start + shift..r.end + shift,
        }));
        found.sort_by_key(|f| (f.line, f.range.start));
        // What was found both ways is marked once.
        found.dedup_by(|next, last| {
            let same = next.line == last.line && next.range.start < last.range.end;
            if same {
                last.range.end = last.range.end.max(next.range.end);
            }
            same
        });
    }
    found
}

/// A line of a note as another window shows it: from the beginning, or from shortly before the first mark. It is the
/// user's, so it has no `Debug` (SAFE-1105).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Excerpt {
    pub text: String,
    /// The characters to mark, by their indices.
    pub marks: Vec<u32>,
}

/// REQ-1131: a note that matches, in two lines. The first is its name, and `None` when it has only pictures. The second is
/// the first other line that matches, or else the next one with words.
pub fn excerpts(
    lines: &[Line],
    index: &Index,
    q: &Query,
    m: &mut Matcher,
) -> (Option<Excerpt>, Excerpt) {
    let Some((title, name)) = title_line(lines) else {
        return (None, Excerpt::default());
    };
    let whole = lines[title].words().map_or(name, |w| &w.text);
    let marks = marks(&lines[title..=title], q, m);
    let ranges: Vec<_> = marks.into_iter().map(|f| f.range).collect();
    let name = excerpt(whole, &ranges, false);
    let texts = || lines.iter().filter_map(|l| Some(&*l.words()?.text));
    let before = lines[..title].iter().filter(|l| l.words().is_some());
    let text = index.line(q, before.count()).and_then(|at| {
        let text = texts().nth(at)?;
        let ranges = find(text, &q.content, false);
        (!ranges.is_empty()).then(|| excerpt(text, &ranges, true))
    });
    let next = || excerpt(preview(lines).unwrap_or_default(), &[], false);
    (Some(name), text.unwrap_or_else(next))
}

/// The most characters of an [`Excerpt`]: more than there is room for.
const EXCERPT: usize = 120;
/// How many characters stand before the first mark.
const BEFORE: usize = 10;

fn excerpt(text: &str, marks: &[Range<usize>], follow: bool) -> Excerpt {
    let mut start = text.len() - text.trim_start().len();
    let first = marks.first().map_or(start, |r| r.start).max(start);
    let mut out = Excerpt::default();
    if follow {
        let back = text[start..first].char_indices().rev().nth(BEFORE);
        if let Some((at, c)) = back {
            start += at + c.len_utf8();
            out.text.push('…');
        }
    }
    let shown = text[start..].trim_end();
    let from = out.text.chars().count();
    for (i, (at, c)) in shown.char_indices().take(EXCERPT).enumerate() {
        if marks.iter().any(|r| r.contains(&(start + at))) {
            out.marks.push((from + i) as u32);
        }
        out.text.push(if c.is_control() { ' ' } else { c });
    }
    if shown.chars().nth(EXCERPT).is_some() {
        out.text.push('…');
    }
    out
}

/// Where `needle` stands in `text`, one place after the other. For a name, folded as names are and with the white
/// space of `text` left out.
fn find(text: &str, needle: &str, name: bool) -> Vec<Range<usize>> {
    // For each folded character: where it is in the folded text, and the character of `text` it came from.
    let mut folded = String::with_capacity(text.len());
    let mut from: Vec<(usize, Range<usize>)> = Vec::new();
    for (at, c) in text.char_indices() {
        let source = at..at + c.len_utf8();
        let mut push = |f: char| {
            from.push((folded.len(), source.clone()));
            folded.push(f);
        };
        if !name {
            fold(c, &mut push);
        } else if !c.is_whitespace() {
            text::full_width_to_ascii(c)
                .to_lowercase()
                .for_each(&mut push);
        }
    }
    let source = |at: usize| from[from.partition_point(|(f, _)| *f <= at) - 1].1.clone();
    let hits = folded
        .match_indices(needle)
        .filter(|(_, hit)| !hit.is_empty());
    hits.map(|(at, hit)| source(at).start..source(at + hit.len() - 1).end)
        .collect()
}

/// Byte ranges of characters given by their indices, neighbours joined.
fn char_ranges(text: &str, indices: &[u32]) -> Vec<Range<usize>> {
    let mut chars = text
        .char_indices()
        .map(|(at, c)| at..at + c.len_utf8())
        .enumerate();
    let mut out: Vec<Range<usize>> = Vec::new();
    for index in indices {
        let Some((_, range)) = chars.find(|(i, _)| *i == *index as usize) else {
            break;
        };
        match out.last_mut() {
            Some(last) if last.end == range.start => last.end = range.end,
            _ => out.push(range),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::folded;

    /// REQ-1130: whatever the case a text is written in, it folds to the same.
    #[test]
    fn every_case_of_every_character_folds_to_the_same() {
        // A character that is its own lower and upper case folds to itself.
        let cased = |c: &char| !c.to_lowercase().eq([*c]) || !c.to_uppercase().eq([*c]);
        for c in ('\0'..=char::MAX).filter(cased) {
            let own = folded(&c.to_string());
            assert_eq!(
                folded(&c.to_lowercase().to_string()),
                own,
                "{c:?} in lower case"
            );
            assert_eq!(
                folded(&c.to_uppercase().to_string()),
                own,
                "{c:?} in upper case"
            );
            assert_eq!(folded(&own), own, "{c:?} folded twice");
        }
    }
}
