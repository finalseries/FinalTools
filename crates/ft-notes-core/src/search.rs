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

    /// Called after ruling out a literal match anywhere in the full name.
    /// Readings and initials start at the beginning of a name and use one unit at most for each character of the
    /// query. So the head gives the whole name's answer when it has more units than that.
    fn match_start(&self, q: &text::Query, m: &mut Matcher) -> Option<Match> {
        match &self.long {
            Some(name) if self.units <= q.chars.len() => {
                // REQ-82: only Han or a word can start a match. Both word initials and
                // mixed matches must consume the word's first folded character (REQ-43, REQ-46).
                let first = self.head.chars.first()?;
                if !first.is_han() && (!first.is_word() || first.folded.first() != q.chars.first())
                {
                    return None;
                }
                m.match_name(q, &IndexedName::new(name))
            }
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

    /// The first matching line other than the title, and the hit's byte offset in the folded line.
    /// Only lines with words are counted.
    fn line(&self, q: &Query, title: usize) -> Option<(usize, usize)> {
        let mut lines = self.content.split('\n').enumerate();
        lines.find_map(|(at, line)| {
            if at == title {
                return None;
            }
            line.find(&q.content).map(|first| (at, first))
        })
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
    let mut found = Vec::new();
    for (line, text) in texts {
        find(text, &q.content, false, |range| {
            found.push(Found { line, range })
        });
    }
    // The name can match in more ways than the content does: with spaces left out, by readings or by initials.
    if let Some((line, name)) = title_line(lines) {
        let whole = lines[line].words().map_or("", |w| &w.text);
        let shift = whole.len() - whole.trim_start().len();
        let mut ranges = Vec::new();
        find(name, &q.name.key, true, |range| ranges.push(range));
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
    let mut ranges = find_visible(name, &q.content, false);
    if let Some(indexed) = &index.name {
        // Even an off-screen literal match takes precedence over readings and initials.
        if indexed.flat.contains(&*q.name.key) {
            ranges.extend(find_visible(name, &q.name.key, true));
        } else if let Some(hit) = indexed.match_start(&q.name, m) {
            ranges.extend(char_ranges(name, &hit.highlights));
        }
    }
    let name = excerpt(name, &ranges, false);
    let texts = || lines.iter().filter_map(|l| Some(&*l.words()?.text));
    let before = lines[..title].iter().filter(|l| l.words().is_some());
    let text = index.line(q, before.count()).and_then(|(at, first)| {
        let text = texts().nth(at)?;
        // Locate the first source character without building a position map for the skipped text.
        // Start there even when the hit begins partway through a case expansion.
        let mut bytes = 0;
        let (start, _) = text.char_indices().find(|&(_, c)| {
            fold(c, &mut |f| bytes += f.len_utf8());
            bytes > first
        })?;
        let mut ranges = find_visible(&text[start..], &q.content, false);
        for range in &mut ranges {
            range.start += start;
            range.end += start;
        }
        (!ranges.is_empty()).then(|| excerpt(text, &ranges, true))
    });
    let next = || excerpt(preview(lines).unwrap_or_default(), &[], false);
    (Some(name), text.unwrap_or_else(next))
}

/// The most characters of an [`Excerpt`]: more than there is room for.
const EXCERPT: usize = 120;
/// How many characters stand before the first mark.
const BEFORE: usize = 10;

/// Include matches starting at the last visible character. Each source character contributes
/// at least one folded byte, except for white space omitted from names.
fn find_visible(text: &str, needle: &str, name: bool) -> Vec<Range<usize>> {
    let end = text
        .char_indices()
        .skip(EXCERPT)
        .filter(|(_, c)| !name || !c.is_whitespace())
        .nth(needle.len());
    let mut ranges = Vec::new();
    find(
        &text[..end.map_or(text.len(), |(at, _)| at)],
        needle,
        name,
        |range| ranges.push(range),
    );
    ranges
}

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

/// Use the same folding for the search key and for counting its bytes in the source scan.
fn fold_for_match(c: char, name: bool, push: &mut impl FnMut(char)) {
    if !name {
        fold(c, push);
    } else if !c.is_whitespace() {
        if c.is_ascii() {
            push(c.to_ascii_lowercase());
        } else {
            text::full_width_to_ascii(c).to_lowercase().for_each(push);
        }
    }
}

/// Emit every content match, or just the first literal name match (ignoring white space).
fn find(text: &str, needle: &str, name: bool, mut emit: impl FnMut(Range<usize>)) {
    if needle.is_empty() {
        return;
    }
    let mut key = String::with_capacity(text.len());
    for c in text.chars() {
        fold_for_match(c, name, &mut |f| key.push(f));
    }
    let hits = key.match_indices(needle);
    // ASCII content folds byte for byte, including CR and LF. Names can lose spaces.
    if !name && text.is_ascii() {
        for (at, hit) in hits {
            emit(at..at + hit.len());
        }
        return;
    }

    // Match endpoints arrive in order. Walk the source only as far as needed, keeping
    // the current character for hits that start or end inside the same case expansion.
    let mut chars = text.char_indices();
    let mut end = 0;
    let mut range = 0..0;
    let mut source = |byte| {
        while end <= byte {
            let (at, c) = chars.next().expect("byte in folded text");
            range = at..at + c.len_utf8();
            fold_for_match(c, name, &mut |f| end += f.len_utf8());
        }
        range.clone()
    };
    for (at, hit) in hits {
        emit(source(at).start..source(at + hit.len() - 1).end);
        if name {
            break;
        }
    }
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
    use super::{
        excerpt, excerpts, find, flat, folded, marks, Index, IndexedName, Matcher, Name, Query,
        EXCERPT, HEAD,
    };
    use crate::note::{Line, LineId, Mark};

    /// REQ-1130: after a literal miss, compare the complete match, including highlights
    /// beyond the indexed head, with indexing the whole title unconditionally.
    #[test]
    fn long_title_starts_agree_with_full_index() {
        let gap = "，".repeat(HEAD);
        let mut matcher = Matcher::new();
        for title in [
            format!("B{} Milk", "u".repeat(HEAD - 1)),
            format!("Ｂ{gap}Milk Tea"),
            format!("７{gap}Pack"),
            format!("买{gap}牛奶"),
            format!("Ａ{gap}牛奶"),
            format!("牛{gap}Ａ"),
            format!("🙂{gap}Buy Milk"),
            format!("K{gap}Milk"),
            format!("İ{gap}Milk"),
        ] {
            let name = Name::new(&title);
            let full = IndexedName::new(&title);
            for raw in [
                "z",
                "bz",
                "bm",
                "Ｂ ＭＴ",
                "7p",
                "mnn",
                "mainiu",
                "ann",
                "ａ niunai",
                "anx",
                "na",
                "niuＡ",
                "km",
                "i\u{307}m",
                "牛m",
            ] {
                let q = Query::parse(raw).unwrap().name;
                assert!(!name.flat.contains(&*q.key), "{title:?} {raw:?}");
                assert_eq!(
                    name.match_start(&q, &mut matcher),
                    matcher.match_name(&q, &full),
                    "{title:?} {raw:?}"
                );
            }
        }
    }

    /// REQ-1130: compare the forward scan with a source range for every folded byte.
    #[test]
    fn matches_agree_with_byte_map() {
        for text in [
            " A aA\tA\r\nb AAaa",
            "🙂Ａ　a\u{b}Ｂ！ ＡＢ ab",
            "ßßẞs ﬃ İİ Σς 买牛奶",
        ] {
            for name in [false, true] {
                let mut key = String::new();
                let mut bytes = Vec::new();
                for (at, c) in text.char_indices() {
                    let s = c.to_string();
                    key.push_str(&if name { flat(&s) } else { folded(&s) });
                    bytes.resize(key.len(), at..at + c.len_utf8());
                }
                for needle in [
                    "a", "aa", "ab", "a  b", "!", "！", "s", "ss", "sss", "f", "fi", "i",
                    "\u{307}i", "σ", "🙂", "牛奶", "missing",
                ] {
                    let expected: Vec<_> = key
                        .match_indices(needle)
                        .take(if name { 1 } else { usize::MAX })
                        .map(|(at, hit)| bytes[at].start..bytes[at + hit.len() - 1].end)
                        .collect();
                    let mut actual = Vec::new();
                    find(text, needle, name, |range| actual.push(range));
                    assert_eq!(actual, expected, "{text:?} {needle:?} name={name}");
                }
            }
        }
    }

    /// REQ-1131: clipping the search must give the same highlights as clipping the editor's full marks.
    #[test]
    fn launcher_excerpts_agree_with_full_marks() {
        let check = |title: &str, body: &str, raw: &str| {
            let lines = [
                Line::new(LineId([1; 16]), Mark::BODY, title.to_owned()),
                Line::new(LineId([2; 16]), Mark::BODY, body.to_owned()),
            ];
            let q = Query::parse(raw).unwrap();
            let mut m = Matcher::new();
            let all = marks(&lines, &q, &mut m);
            let (name, text) = excerpts(&lines, &Index::new(&lines), &q, &mut m);
            for (line, actual, source) in [(0, name.unwrap(), title), (1, text, body)] {
                let ranges: Vec<_> = all
                    .iter()
                    .filter(|f| f.line == line)
                    .map(|f| f.range.clone())
                    .collect();
                let expected = excerpt(source, &ranges, line == 1);
                assert_eq!(actual.text, expected.text, "{raw} on line {line}");
                assert_eq!(actual.marks, expected.marks, "{raw} on line {line}");
            }
        };
        let edge = "文".repeat(EXCERPT - 1);
        let far = "🙂Ｘß".repeat(500);
        check(
            &format!("\t{edge}Ａ{}Ｂ", "　".repeat(500)),
            &format!("{far}ＡＢ"),
            "ab",
        );
        check(
            &format!(" {edge}ＡＢ"),
            &format!("ab{}ＡＢ", "文".repeat(EXCERPT - 3)),
            "ab",
        );
        check(&format!("买牛奶{far}mnn"), "preview", "mnn");
        check(&format!("买{far}牛奶"), "preview", "mnn");
        check(&format!("买{}牛奶", "，".repeat(500)), "preview", "mnn");
        check("  ßßß", &format!(" {far}İİİ"), "\u{307}i");
        check("a aa", &"aa".repeat(500), "aa");
        check(&"ß".repeat(500), &"ß".repeat(500), &"s".repeat(300));
    }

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
