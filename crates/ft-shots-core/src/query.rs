//! What was typed (REQ-1512 to REQ-1516).

use crate::Time;
use ft_common::text::{fold_into, full_width_to_ascii};
use std::ops::Range;

/// A day of the calendar in use here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

/// The calendar and time zone of the computer.
pub trait Calendar {
    fn today(&self) -> Day;
    /// When this day begins.
    fn start(&self, day: Day) -> crate::Time;
}

/// Which category word the text begins with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    Shots,
    Films,
    /// None: only the text in pictures is looked at (REQ-1515).
    Text,
}

/// What was typed, ready to be compared.
pub struct Query {
    pub asked: Asked,
    /// What stands after the category word, or everything.
    pub(crate) words: Vec<Word>,
}

pub(crate) struct Word {
    /// Folded (01's REQ-41), without white space.
    pub text: String,
    /// The time it says.
    pub when: Option<Range<Time>>,
    /// It can be the readings of Chinese characters.
    pub letters: Option<ft_common::text::Query>,
}

const SHOTS: [&str; 7] = ["截图", "截屏", "截圖", "螢幕截圖", "jietu", "screenshot", "screenshots"];
const FILMS: [&str; 6] = ["录屏", "錄屏", "錄影", "luping", "recording", "recordings"];

impl Query {
    /// `None` when nothing is looked for: no category word, and too little for a search in the texts. Whether the texts
    /// are there is not known here.
    pub fn parse(text: &str, calendar: &dyn Calendar) -> Option<Query> {
        let asked = category(text).or_else(|| enough(text).then_some(Asked::Text))?;
        let mut words: Vec<Word> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for typed in text.split_whitespace().skip(usize::from(asked != Asked::Text)) {
            let text = folded(typed);
            if seen.insert(text.clone()) {
                let when = if asked == Asked::Text { None } else { when(&text, calendar) };
                let letters = text.chars().all(|c| c.is_alphabetic() && !is_han(c));
                let letters = if letters { ft_common::text::Query::parse(&text) } else { None };
                words.push(Word { text, when, letters });
            }
        }
        Some(Query { asked, words })
    }
}

/// Whether a search for this text can have results at all. Cheap: the session asks at every key.
pub fn asks(text: &str, reading: bool) -> bool {
    category(text).is_some() || reading && enough(text)
}

fn category(text: &str) -> Option<Asked> {
    let first = text.split_whitespace().next()?;
    let is = |word: &&str| first.chars().flat_map(|c| full_width_to_ascii(c).to_lowercase()).eq(word.chars());
    if SHOTS.iter().any(&is) {
        Some(Asked::Shots)
    } else {
        FILMS.iter().any(is).then_some(Asked::Films)
    }
}

/// REQ-1515: two characters, or one that is Han.
fn enough(text: &str) -> bool {
    let mut chars = text.trim().chars();
    chars.next().is_some_and(is_han) || chars.next().is_some()
}

pub(crate) fn is_han(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x323AF)
}

/// Lower case and half width, character by character.
pub(crate) fn folded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    push_folded(&mut out, text);
    out
}

pub(crate) fn push_folded(out: &mut String, text: &str) {
    let mut buf = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(may_fold) {
        out.push_str(&rest[..at]);
        let mut chars = rest[at..].chars();
        chars.next().into_iter().for_each(|c| fold_into(c, &mut buf));
        out.extend(buf.drain(..));
        rest = chars.as_str();
    }
    out.push_str(rest);
}

/// `false` for most of what is in pictures: from U+2E80 to U+A63F, where Chinese is, nothing has another case or width.
/// The first search after a while folds all the texts there are.
fn may_fold(c: char) -> bool {
    match c {
        '\0'..='\x7F' => c.is_ascii_uppercase(),
        _ => !matches!(c, '\u{2E80}'..='\u{A63F}'),
    }
}

/// REQ-1516. `word` is folded.
fn when(word: &str, calendar: &dyn Calendar) -> Option<Range<Time>> {
    let today = calendar.today();
    let monday = || back(today, weekday(today));
    let days = |from: Day, to: Day| Some(calendar.start(from)..calendar.start(to));
    let day = |d: Day| days(d, next(d));
    let month = |year: i32, month: u8| {
        let (y, m) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
        days(Day { year, month, day: 1 }, Day { year: y, month: m, day: 1 })
    };
    match word {
        "今天" | "today" => return day(today),
        "昨天" | "yesterday" => return day(back(today, 1)),
        "前天" => return day(back(today, 2)),
        "本周" | "本週" => return days(monday(), next(back(monday(), -6))),
        "上周" | "上週" => return days(back(monday(), 7), monday()),
        "本月" => return month(today.year, today.month),
        "上月" if today.month == 1 => return month(today.year - 1, 12),
        "上月" => return month(today.year, today.month - 1),
        _ => {}
    }
    if let Some(m) = word.strip_suffix('月') {
        let m = number(m).filter(|m| (1..=12).contains(m))?;
        return month(today.year - i32::from(m > today.month), m);
    }
    if let Some((m, d)) = word.strip_suffix('日').and_then(|w| w.split_once('月')) {
        return day(latest(number(m)?, number(d)?, today)?);
    }
    // Typed in full width too, which folding leaves alone as it is no letter or digit.
    let mut parts = word.split(['-', '－']);
    let (a, b, c) = (parts.next()?, parts.next()?, parts.next());
    if parts.next().is_some() {
        return None;
    }
    match c {
        None => day(latest(number(a)?, number(b)?, today)?),
        Some(d) => {
            let year = Some(a).filter(|a| a.len() == 4 && a.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()?;
            // Years that every calendar of a computer can tell the beginning of.
            let is = |d: &Day| (1970..3000).contains(&d.year) && is_day(*d);
            day(Some(Day { year, month: number(b)?, day: number(d)? }).filter(is)?)
        }
    }
}

/// One or two digits.
fn number(s: &str) -> Option<u8> {
    (s.len() <= 2 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok())?
}

/// The last one that is not after today. There can be eight years between two of February 29.
fn latest(month: u8, day: u8, today: Day) -> Option<Day> {
    (0..=8).map(|n| Day { year: today.year - n, month, day }).find(|d| is_day(*d) && *d <= today)
}

fn is_leap(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn month_length(year: i32, month: u8) -> u8 {
    match month {
        2 => 28 + u8::from(is_leap(year)),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn is_day(d: Day) -> bool {
    (1..=12).contains(&d.month) && (1..=month_length(d.year, d.month)).contains(&d.day)
}

fn next(d: Day) -> Day {
    if d.day < month_length(d.year, d.month) {
        Day { day: d.day + 1, ..d }
    } else if d.month < 12 {
        Day { month: d.month + 1, day: 1, ..d }
    } else {
        Day { year: d.year + 1, month: 1, day: 1 }
    }
}

/// So many days before, or after when it is negative.
fn back(mut d: Day, days: i32) -> Day {
    for _ in days..0 {
        d = next(d);
    }
    for _ in 0..days {
        d = if d.day > 1 {
            Day { day: d.day - 1, ..d }
        } else {
            let (year, month) = if d.month > 1 { (d.year, d.month - 1) } else { (d.year - 1, 12) };
            Day { year, month, day: month_length(year, month) }
        };
    }
    d
}

/// Days since Monday.
fn weekday(d: Day) -> i32 {
    let before = d.year - 1;
    let days = before * 365 + before / 4 - before / 100 + before / 400;
    let days = days + (1..d.month).map(|m| i32::from(month_length(d.year, m))).sum::<i32>() + i32::from(d.day);
    // January 1 of the year 1 was a Monday.
    (days - 1).rem_euclid(7)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{day, Fake, DAY, HOUR};

    fn parse(text: &str) -> Option<Query> {
        Query::parse(text, &Fake::new(2026, 12, 31))
    }

    /// The words, and which of them say a time.
    fn words(text: &str) -> Vec<(String, bool)> {
        parse(text).unwrap().words.into_iter().map(|w| (w.text, w.when.is_some())).collect()
    }

    #[test]
    fn category_words() {
        let shots = ["截图", "截屏", "截圖", "螢幕截圖", "jietu", "screenshot", "screenshots", "ScreenShot", "ＪＩＥＴＵ"];
        let films = ["录屏", "錄屏", "錄影", "luping", "recording", "recordings", "Recording", "ｌｕｐｉｎｇ"];
        for (list, asked) in [(&shots[..], Asked::Shots), (&films[..], Asked::Films)] {
            for word in list {
                for (text, n) in [
                    (word.to_string(), 0),
                    (format!("  {word} "), 0),
                    (format!("{word} 发票"), 1),
                    (format!("{word}\u{3000}a  b"), 2),
                ] {
                    let q = parse(&text).unwrap();
                    assert_eq!((q.asked, q.words.len()), (asked, n), "{text}");
                    assert!(asks(&text, false) && asks(&text, true), "{text}");
                }
            }
        }
        for text in ["截图发票", "发票 截图", "jietuu", "screenshotss", "录", "屏幕截图", "jie tu"] {
            assert!(!asks(text, false), "{text}");
            assert!(parse(text).is_none_or(|q| q.asked == Asked::Text), "{text}");
        }
    }

    #[test]
    fn texts_are_searched_from_two_characters_or_one_han() {
        for (text, yes) in [
            ("", false),
            ("  ", false),
            ("a", false),
            (" 1 ", false),
            ("ab", true),
            ("a b", true),
            ("票", true),
            ("\u{31350}", true),
            ("\u{3000}票 ", true),
            ("é", false),
            ("😀", false),
        ] {
            assert_eq!(parse(text).is_some(), yes, "{text}");
            assert_eq!(asks(text, true), yes, "{text}");
            assert!(!asks(text, false), "{text}");
        }
    }

    #[test]
    fn words_are_folded_and_said_once() {
        assert_eq!(words("截图 ＡＢc\u{3000}abC 发票"), [("abc".into(), false), ("发票".into(), false)]);
        // Without a category word only the text counts, so no word is a time.
        assert_eq!(words("昨天 today"), [("昨天".into(), false), ("today".into(), false)]);
        assert_eq!(words("截图 昨天 Today"), [("昨天".into(), true), ("today".into(), true)]);
    }

    #[test]
    fn folding_is_that_of_the_launcher() {
        for c in ('\0'..='\u{2FFFF}').filter(|c| (*c as u32) < 0x1_0000 || (*c as u32).is_multiple_of(7)) {
            let mut buf = Vec::new();
            fold_into(c, &mut buf);
            assert!(folded(c.encode_utf8(&mut [0; 4])).chars().eq(buf), "{:x}", c as u32);
        }
    }

    /// The days a word says, the last one not included, on a given day.
    fn span(word: &str, today: Day) -> Option<(Day, Day)> {
        let calendar = Fake { today, ..Fake::new(2026, 1, 1) };
        let q = Query::parse(&format!("截图 {word}"), &calendar)?;
        let when = q.words[0].when.clone()?;
        Some((calendar.day_of(when.start), calendar.day_of(when.end)))
    }

    #[test]
    fn times() {
        let thursday = day(2026, 12, 31);
        let new_year = day(2027, 1, 1);
        for (word, today, from, to) in [
            ("今天", thursday, thursday, new_year),
            ("TODAY", thursday, thursday, new_year),
            ("昨天", new_year, thursday, new_year),
            ("yesterday", day(2028, 3, 1), day(2028, 2, 29), day(2028, 3, 1)),
            ("前天", new_year, day(2026, 12, 30), thursday),
            ("本周", thursday, day(2026, 12, 28), day(2027, 1, 4)),
            ("本週", day(2027, 1, 3), day(2026, 12, 28), day(2027, 1, 4)),
            ("本周", day(2027, 1, 4), day(2027, 1, 4), day(2027, 1, 11)),
            ("上周", thursday, day(2026, 12, 21), day(2026, 12, 28)),
            ("上週", day(2027, 1, 4), day(2026, 12, 28), day(2027, 1, 4)),
            ("本月", thursday, day(2026, 12, 1), new_year),
            ("上月", thursday, day(2026, 11, 1), day(2026, 12, 1)),
            ("上月", new_year, day(2026, 12, 1), new_year),
            ("2026-12-31", new_year, thursday, new_year),
            ("２０２６－１２－３１", new_year, thursday, new_year),
            ("2024-2-29", thursday, day(2024, 2, 29), day(2024, 3, 1)),
            ("2027-06-01", thursday, day(2027, 6, 1), day(2027, 6, 2)),
            ("12-31", thursday, thursday, new_year),
            ("12-31", day(2026, 12, 30), day(2025, 12, 31), day(2026, 1, 1)),
            ("12月31日", new_year, thursday, new_year),
            ("１月２日", thursday, day(2026, 1, 2), day(2026, 1, 3)),
            ("02-29", thursday, day(2024, 2, 29), day(2024, 3, 1)),
            ("2月29日", day(2103, 5, 1), day(2096, 2, 29), day(2096, 3, 1)),
            ("12月", day(2026, 12, 1), day(2026, 12, 1), new_year),
            ("12月", day(2026, 6, 5), day(2025, 12, 1), day(2026, 1, 1)),
            ("2月", day(2028, 2, 1), day(2028, 2, 1), day(2028, 3, 1)),
        ] {
            assert_eq!(span(word, today), Some((from, to)), "{word} on {today:?}");
        }
        for word in [
            "明天", "13月", "0月", "月", "2月30日", "2月0日", "13-01", "2026-02-29", "26-12-31", "2026-12", "1-2-3-4", "-1", "1-", "-", "+1-2",
            "0001-01-01", "9999-12-31", "12月31", "2026年12月", "123-1",
        ] {
            assert_eq!(span(word, thursday), None, "{word}");
        }
    }

    #[test]
    fn days_have_the_length_the_calendar_gives_them() {
        // Clocks go forward on March 29 and back on October 25.
        let calendar = Fake { today: day(2026, 10, 26), shorter: Some(day(2026, 3, 29)), longer: Some(day(2026, 10, 25)) };
        let length = |word: &str| {
            let q = Query::parse(&format!("录屏 {word}"), &calendar).unwrap();
            let w = q.words[0].when.clone().unwrap();
            w.end - w.start
        };
        assert_eq!(length("昨天"), DAY + HOUR);
        assert_eq!(length("今天"), DAY);
        assert_eq!(length("3-29"), DAY - HOUR);
        assert_eq!(length("3月"), 31 * DAY - HOUR);
        assert_eq!(length("上周"), 7 * DAY + HOUR);
        assert_eq!(length("本月"), 31 * DAY + HOUR);
    }

    #[test]
    fn weeks_begin_on_monday() {
        // 2026-12-28 was a Monday.
        let mut d = day(2026, 12, 28);
        for n in 0..2000 {
            assert_eq!(weekday(d), n % 7);
            d = next(d);
        }
        assert_eq!(back(d, 2000), day(2026, 12, 28));
        assert_eq!(back(day(2026, 12, 28), -2000), d);
        // 2000-01-01 was a Saturday.
        assert_eq!(weekday(day(2000, 1, 1)), 5);
    }
}
