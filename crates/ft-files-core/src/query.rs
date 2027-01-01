//! What was typed, and how well a kept name answers it (14's REQ-1413 to REQ-1416).

use ft_common::name::{Class, IndexedName};
use ft_common::text::fold_into;

use crate::kinds;
use crate::name::{char_count, first_char, fold, DATE, DATED, FOLDED, LAST_DATE};
use crate::reading::Letters;
use crate::scan::Needle;

/// A name is at most 255 UTF-16 units, so nothing longer than this can be in one.
const LONGEST: usize = 255 * 9;

pub struct Query {
    /// Everything typed, folded, white space at both ends left out.
    pub phrase: Needle,
    /// The words between white space, the longest first; empty when there is only one.
    words: Vec<Needle>,
    pub letters: Option<Letters>,
    /// Nothing but this kind of files was typed: they come first, by their dates (REQ-1449).
    pub kind: Option<&'static str>,
}

/// How well a name answers, better ones first: REQ-1416's order within the names that are not in secondary places. Files
/// of the kind that was typed come before all of these, the later the date the better.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rank(u64);

/// It is not there for its date.
const NAMED: u64 = 1 << 40;

impl Rank {
    /// `scattered`: only the words are there, not the whole of what was typed (REQ-1415).
    fn new(scattered: bool, place: Place, name: &[u8], odd: bool) -> Rank {
        let len = char_count(name).min(0xFFFF) as u64;
        Rank(NAMED | u64::from(scattered) << 19 | (place as u64) << 17 | len << 1 | u64::from(odd))
    }

    /// No name is better in which what was typed first comes after the beginning.
    pub const INSIDE: Rank = Rank(NAMED | (Place::Word as u64) << 17);

    pub fn secondary(self, yes: bool) -> Rank {
        let bit = if self.0 & NAMED == 0 { 39 } else { 20 };
        Rank(self.0 | u64::from(yes) << bit)
    }

    /// The date it has its place by, in seconds since 1601.
    pub fn date(self) -> Option<u64> {
        let date = LAST_DATE - (self.0 & LAST_DATE);
        (self.0 & NAMED == 0 && date > 0).then_some(date)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    Whole,
    Start,
    Word,
    Inside,
}

impl Query {
    /// `None` when no file is searched for: nothing typed, or a single character that is not Han (REQ-1413).
    pub fn parse(raw: &str) -> Option<Query> {
        let mut folded = Vec::new();
        raw.trim().chars().for_each(|c| fold_into(c, &mut folded));
        let text: String = folded.iter().collect();
        let text = text.trim();
        let mut some = text.chars();
        let (first, second) = (some.next()?, some.next());
        if text.len() > LONGEST || (second.is_none() && !is_han(first)) {
            return None;
        }
        let mut words: Vec<&str> = text.split_whitespace().collect();
        let joined = words.concat();
        words.sort_by_key(|w| (std::cmp::Reverse(w.len()), *w));
        words.dedup();
        if words.len() == 1 && words[0] == text {
            words.clear();
        }
        Some(Query {
            phrase: Needle::new(text.as_bytes()),
            words: words.into_iter().map(|w| Needle::new(w.as_bytes())).collect(),
            letters: Letters::new(&joined),
            kind: kinds::typed(text),
        })
    }

    /// Whether every name with the [`Query::anchor`] in it matches.
    pub fn is_one(&self) -> bool {
        self.words.is_empty()
    }

    /// What every name that matches as written contains.
    pub fn anchor(&self) -> &Needle {
        self.words.first().unwrap_or(&self.phrase)
    }

    /// The pieces of text a matching name has, for a block's filter.
    pub fn needed(&self) -> impl Iterator<Item = &[u8]> {
        let whole = self.words.is_empty().then_some(&self.phrase);
        whole.into_iter().chain(&self.words).map(Needle::word)
    }

    /// `name` as written; `folded` is its folded form where that differs by more than ASCII case.
    pub fn as_written(&self, name: &[u8], folded: Option<&[u8]>) -> Option<Rank> {
        let text = folded.unwrap_or(name);
        let phrase = self.phrase.word();
        if text.len() >= phrase.len() && text[..phrase.len()].eq_ignore_ascii_case(phrase) {
            let rest = &text[phrase.len()..];
            let whole = rest.is_empty() || (rest[0] == b'.' && !rest[1..].contains(&b'.'));
            return Some(Rank::new(false, if whole { Place::Whole } else { Place::Start }, name, false));
        }
        // Where words begin depends on upper case, which the folded form does not show.
        let mut starts = None;
        let mut begins = |p: usize| match folded {
            Some(_) => starts.get_or_insert_with(|| word_starts(name)).binary_search(&p).is_ok(),
            None => begins_word(text, p),
        };
        if let Some(place) = self.phrase.place_in(text, &mut begins) {
            return Some(Rank::new(false, place, name, false));
        }
        // The block scan already looked for the anchor. Try the other words first so a miss
        // can skip scoring the anchor and, for folded names, finding word starts.
        let (anchor, others) = self.words.split_first()?;
        let mut worst = Place::Word;
        for w in others.iter().chain([anchor]) {
            worst = worst.max(w.place_in(text, &mut begins)?);
        }
        Some(Rank::new(true, worst, name, false))
    }

    /// A file of the kind that was typed; `text` is its name, folded if it has such a form.
    pub fn by_date(&self, text: &[u8], date: Option<u64>) -> Option<Rank> {
        let meant = kinds::is_meant(self.kind?, kinds::of(text)?);
        meant.then(|| Rank(LAST_DATE - date.unwrap_or(0).min(LAST_DATE)))
    }

    /// Through readings: like a name that begins with what was typed (01's REQ-86).
    pub fn by_reading(&self, name: &[u8]) -> Option<Rank> {
        let odd = self.letters.as_ref()?.matches(name)?;
        Some(Rank::new(false, Place::Start, name, odd))
    }
}

impl Needle {
    /// Once a match begins a word, no later occurrence can rank higher.
    fn place_in(&self, name: &[u8], mut begins: impl FnMut(usize) -> bool) -> Option<Place> {
        let word = self.word();
        let last = name.len().checked_sub(word.len())?;
        let mut best = None;
        for p in 0..=last {
            if name[p].eq_ignore_ascii_case(&word[0]) && name[p..p + word.len()].eq_ignore_ascii_case(word) {
                if p == 0 || begins(p) {
                    return Some(Place::Word);
                }
                best = Some(Place::Inside);
            }
        }
        best
    }
}

fn is_han(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3134F)
}

/// Whether a word begins with `c` when `prev` stands before it: after anything that is not a letter or digit, where
/// letters and digits meet, where Han and other letters meet, and at a capital after a small letter.
fn between_words(prev: char, c: char) -> bool {
    if !prev.is_alphanumeric() {
        return true;
    }
    c.is_alphanumeric()
        && ((prev.is_lowercase() && c.is_uppercase())
            || prev.is_numeric() != c.is_numeric()
            || is_han(prev) != is_han(c))
}

/// Whether a word begins at byte `p` of a name, `p` being the start of a character other than the first.
fn begins_word(name: &[u8], p: usize) -> bool {
    let (prev, c) = (name[p - 1], name[p]);
    let char_at = |p: usize| first_char(&name[p..]).and_then(|(c, _)| c.ok()).unwrap_or('\0');
    if prev < 0x80 {
        let c = if c < 0x80 { c as char } else { char_at(p) };
        return between_words(prev as char, c);
    }
    let from = name[..p].iter().rposition(|b| b & 0xC0 != 0x80).unwrap_or(0);
    between_words(char_at(from), char_at(p))
}

/// The places in the folded form of `name` where words begin.
fn word_starts(name: &[u8]) -> Vec<usize> {
    let (mut out, mut at, mut p, mut prev) = (Vec::new(), 0, 0, None);
    while let Some((c, len)) = first_char(&name[p..]) {
        let shown = c.unwrap_or('\0');
        if prev.is_none_or(|prev| between_words(prev, shown)) {
            out.push(at);
        }
        at += match &name[p..p + len] {
            // Folding printable ASCII can change its case but never its byte length.
            [b' '..=b'~'] => 1,
            bytes => fold(bytes).len(),
        };
        p += len;
        prev = Some(shown);
    }
    out
}

/// Splits what follows a file or folder tag: the name, its folded form if there is one, and the bytes used with those of
/// its date.
pub fn entry(d: &[u8]) -> (&[u8], Option<&[u8]>, usize) {
    let end = |d: &[u8]| d.iter().position(|b| *b < 32).unwrap_or(d.len());
    let dated = |n: usize| if d.get(n) == Some(&DATED) { (n + DATE).min(d.len()) } else { n };
    let n = end(d);
    if d.get(n) != Some(&FOLDED) {
        return (&d[..n], None, dated(n));
    }
    let rest = &d[n + 1..];
    let m = end(rest);
    (&d[..n], Some(&rest[..m]), dated(n + 1 + m))
}

/// The characters of a shown name to mark (REQ-1419), by their places: the whole of what was typed, or else each
/// word, or else the characters a reading used.
pub fn marks(name: &str, raw: &str) -> Vec<u32> {
    let mut folded: Vec<(char, u32)> = Vec::new();
    let mut buf = Vec::new();
    for (i, c) in name.chars().enumerate() {
        buf.clear();
        fold_into(c, &mut buf);
        folded.extend(buf.iter().map(|c| (*c, i as u32)));
    }
    buf.clear();
    raw.trim().chars().for_each(|c| fold_into(c, &mut buf));
    let find = |word: &[char]| {
        let at = folded.windows(word.len().max(1)).position(|w| w.iter().map(|c| c.0).eq(word.iter().copied()))?;
        Some(folded[at..at + word.len()].iter().map(|c| c.1).collect::<Vec<_>>())
    };
    if let Some(all) = find(&buf) {
        return unique(all);
    }
    let words: Option<Vec<_>> = buf.split(|c| c.is_whitespace()).filter(|w| !w.is_empty()).map(find).collect();
    match words {
        Some(words) if !words.is_empty() => unique(words.concat()),
        _ => readings_marks(name, &buf),
    }
}

fn unique(mut v: Vec<u32>) -> Vec<u32> {
    v.sort_unstable();
    v.dedup();
    v
}

fn readings_marks(name: &str, typed: &[char]) -> Vec<u32> {
    let q = ft_common::text::Query::parse(&typed.iter().collect::<String>());
    let name = IndexedName::new(name);
    if !name.chars.first().is_some_and(|c| matches!(c.class, Class::Han(_))) {
        return Vec::new();
    }
    q.and_then(|q| ft_common::matcher::Matcher::new().match_name(&q, &name)).map(|m| m.highlights).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::name::push_entry;

    /// The names that match, best first.
    fn order(q: &str, names: &[&str]) -> Vec<String> {
        let q = Query::parse(q).unwrap();
        let mut out: Vec<(Rank, &str)> = Vec::new();
        for n in names {
            let mut kept = Vec::new();
            push_entry(&mut kept, false, &n.encode_utf16().collect::<Vec<_>>());
            let (name, folded, used) = entry(&kept[1..]);
            assert_eq!(used, kept.len() - 1);
            out.extend(q.as_written(name, folded).into_iter().chain(q.by_reading(name)).min().map(|r| (r, *n)));
        }
        out.sort();
        out.into_iter().map(|(_, n)| n.to_owned()).collect()
    }

    #[test]
    fn files_are_searched_from_two_characters_or_one_han() {
        for (q, yes) in [
            ("", false),
            ("  ", false),
            ("a", false),
            (" 1 ", false),
            ("ab", true),
            ("报", true),
            (" 报 ", true),
            ("é", false),
        ] {
            assert_eq!(Query::parse(q).is_some(), yes, "{q}");
        }
    }

    #[test]
    fn whole_names_then_beginnings_then_words_then_the_rest() {
        let names = [
            "myreport.txt",
            "report",
            "a report.txt",
            "Report.md",
            "reports",
            "AnnualReport.docx",
            "reporting.md",
            "x",
        ];
        assert_eq!(
            order("report", &names),
            ["report", "Report.md", "reports", "reporting.md", "a report.txt", "AnnualReport.docx", "myreport.txt"]
        );
    }

    #[test]
    fn a_kind_goes_by_the_date_and_before_every_name() {
        let q = Query::parse(" .ＰＤＦ ").unwrap();
        let rank = |name: &str, date| q.by_date(name.as_bytes(), date);
        let (new, old, none) = (rank("b.pdf", Some(9)).unwrap(), rank("a.PDF", Some(8)).unwrap(), rank("c.pdf", None).unwrap());
        assert!(new < old && old < none && none < new.secondary(true));
        assert!(none.secondary(true) < Query::parse("pdf").unwrap().as_written(b"pdf", None).unwrap());
        assert_eq!([new, new.secondary(true), none, Rank::INSIDE].map(Rank::date), [Some(9), Some(9), None, None]);
        assert_eq!([rank("pdf", None), rank("a.docx", None)], [None, None]);
        assert!(["pdf a", "a.pdf", "pd"].iter().all(|q| Query::parse(q).unwrap().kind.is_none()));
    }

    #[test]
    fn case_and_width_do_not_matter_but_spaces_inside_do() {
        assert_eq!(order("ＲＥport", &["REPORT", "ｒｅｐｏｒｔ.txt"]), ["REPORT", "ｒｅｐｏｒｔ.txt"]);
        assert_eq!(order("é1", &["É1.txt", "e1"]), ["É1.txt"]);
        assert!(order("newfile", &["new file.txt"]).is_empty());
    }

    #[test]
    fn word_offsets_follow_the_folded_bytes() {
        for byte in b' '..=b'~' {
            assert_eq!(fold(&[byte]).len(), 1);
        }
        // A full-width letter, ASCII, an expanding lowercase mapping, a control and a lone surrogate.
        let mut kept = Vec::new();
        let units: Vec<_> = "Ａbcİ".encode_utf16().chain([1, 0xD800]).chain("-A".encode_utf16()).collect();
        push_entry(&mut kept, false, &units);
        let (name, folded, _) = entry(&kept[1..]);
        assert_eq!(word_starts(name).last().copied(), Some(folded.unwrap().len() - 1));
        assert_eq!(order("report", &["xreport", "ＡnnualReport"]), ["ＡnnualReport", "xreport"]);
    }

    #[test]
    fn words_in_any_order_come_after_the_whole() {
        let names = ["预算 2026.xlsx", "旧的2026 预算表(最终版本).xlsx", "2026.xlsx", "预算2026"];
        assert_eq!(order("2026 预算", &names), ["旧的2026 预算表(最终版本).xlsx", "预算2026", "预算 2026.xlsx"]);
    }

    #[test]
    fn scattered_words_need_the_anchor_and_rank_by_the_worst_boundary() {
        let names = ["Ｒeport", "Ｔax", "Ｔax-xreport", "Report-xtax", "TaxＲeport", "old report tax"];
        assert_eq!(order("report tax", &names), ["old report tax", "TaxＲeport", "Report-xtax", "Ｔax-xreport"]);
        assert_eq!(order("tax report", &names), ["TaxＲeport", "old report tax", "Report-xtax", "Ｔax-xreport"]);
        assert_eq!(order("report report", &["Ｒeport", "report report"]), ["report report", "Ｒeport"]);
    }

    #[test]
    fn a_later_word_start_beats_an_earlier_match_inside_a_word() {
        let names = ["xreport tax", "xreport tax - report tax", "xreport-tax", "xreport-tax-report"];
        assert_eq!(order("report tax", &names), [names[1], names[0], names[3], names[2]]);
    }

    #[test]
    fn readings_begin_at_the_first_character() {
        for q in ["报告", "jdbg", "jidubaogao", "jidu baogao"] {
            assert_eq!(order(q, &["季度报告.docx", "readme"]), ["季度报告.docx"], "{q}");
        }
        assert!(order("baogao", &["季度报告.docx"]).is_empty());
    }

    #[test]
    fn marks_what_was_found() {
        for (name, q, want) in [
            ("Annual Report.md", " report ", vec![7, 8, 9, 10, 11, 12]),
            ("预算 2026.xlsx", "2026 预算", vec![0, 1, 3, 4, 5, 6]),
            ("季度报告.docx", "jdb", vec![0, 1, 2]),
            ("readme", "zz", vec![]),
        ] {
            assert_eq!(marks(name, q), want, "{name}");
        }
    }
}
