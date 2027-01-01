//! What the store's page of a plug-in shows besides its manifest: one line about it, what it does, what is new, its icon
//! and its screenshots. An entry of `index.json` may carry it as `page`; the index's signature covers it, and each
//! picture's SHA-256 with it. It is for reading alone: nothing here decides what is installed or what runs, so an entry
//! whose page is off its shape is listed without one, and stays installable.
//!
//! This file and `news` stand alone: the plug-in repository's `ft-store` builds pages with a copy of both, so both sides
//! hold one rule set.

use std::borrow::Cow;
use std::fmt;

use serde::de::{DeserializeOwned, Error, IgnoredAny};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::news::News;

pub const MAX_SUMMARY: usize = 40;
/// Any other line.
pub const MAX_LINE: usize = 100;
pub const MAX_LINES: usize = 8;
pub const MAX_SHOTS: usize = 5;
pub const MAX_SHOT_TITLE: usize = 24;
/// The same in English takes about twice the letters, on no more room.
pub const MAX_SUMMARY_EN: usize = 80;
pub const MAX_LINE_EN: usize = 200;
pub const MAX_SHOT_TITLE_EN: usize = 48;
/// The largest file of an icon and of a screenshot.
pub const MAX_ICON: u64 = 1 << 20;
pub const MAX_SHOT: u64 = 2 << 20;

/// The page as written.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    /// The one line under the name.
    pub summary: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
    /// What the listed version changed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<String>,
    /// The day the listed version came out, `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub released: String,
    /// What it needs besides FinalTools.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub needs: String,
    /// What it connects to.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub network: String,
    /// Whether it goes on when its panel is closed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub running: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cost: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Image>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shots: Vec<Shot>,
    /// What is new in it, told at length: one that cannot be read leaves the page without it, and [`News::held`] says
    /// whether it is shown. It has its own English.
    #[serde(default, deserialize_with = "lenient_part", skip_serializing_if = "Option::is_none")]
    pub news: Option<News>,
    /// Where the store lists it besides 全部; one this build does not know is none.
    #[serde(default, deserialize_with = "lenient_word", skip_serializing_if = "Option::is_none")]
    pub category: Option<Category>,
    /// Whether it connects to anything, the local network too. What is not said is not known.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub online: Option<bool>,
    /// The same in English, for an interface that is not in Chinese.
    #[serde(default, deserialize_with = "object", skip_serializing_if = "Option::is_none")]
    pub en: Option<English>,
}

/// The store's categories.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Files,
    Ask,
    Media,
    System,
}

/// A part that is an object. A list would be read as the fields in their order.
fn of_object<T: DeserializeOwned, E: Error>(part: Value) -> Result<T, E> {
    if !part.is_object() {
        return Err(E::custom("not an object"));
    }
    serde_json::from_value(part).map_err(E::custom)
}

pub(crate) fn part<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<T, D::Error> {
    of_object(Value::deserialize(from)?)
}

/// A list of such parts.
pub(crate) fn parts<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Vec<T>, D::Error> {
    Vec::<Value>::deserialize(from)?.into_iter().map(of_object).collect()
}

/// Such a part, or one that is not there.
pub(crate) fn object<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Option<T>, D::Error> {
    match Value::deserialize(from)? {
        Value::Null => Ok(None),
        part => of_object(part).map(Some),
    }
}

/// Such a part, or none when it is anything else.
pub(crate) fn lenient_part<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Option<T>, D::Error> {
    Ok(of_object::<T, serde_json::Error>(Value::deserialize(from)?).ok())
}

/// One of an enumeration's names. An object of one field that is null would be read as its name.
pub(crate) fn word<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<T, D::Error> {
    serde_json::from_value(Value::String(String::deserialize(from)?)).map_err(Error::custom)
}

/// Such a name, or none when it is anything else.
fn lenient_word<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Option<T>, D::Error> {
    Ok(lenient::<D, String>(from)?.and_then(|name| serde_json::from_value(Value::String(name)).ok()))
}

/// What is said, or anything else in its place. Not by way of a [`Value`], which takes an object with a key of
/// `serde_json`'s own for what its text spells.
#[derive(Deserialize)]
#[serde(untagged)]
enum Said<T> {
    It(T),
    Else(IgnoredAny),
}

/// A value, or none when it is of another type.
fn lenient<'de, D: Deserializer<'de>, T: Deserialize<'de>>(from: D) -> Result<Option<T>, D::Error> {
    Ok(match Said::deserialize(from)? {
        Said::It(said) => Some(said),
        Said::Else(_) => None,
    })
}

/// A page's texts in English, and its screenshots where there are ones of the English interface.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct English {
    pub summary: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub needs: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub network: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub running: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cost: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shots: Vec<Shot>,
}

/// A `.png` beside the packages.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Image {
    pub url: String,
    pub size: u64,
    /// 64 lower-case hexadecimal digits.
    pub sha256: String,
}

impl Image {
    /// Whether it is a `.png` at an address that is an `asset`, of at most `max` bytes.
    pub(crate) fn holds(&self, asset: &dyn Fn(&str) -> bool, max: u64) -> bool {
        asset(&self.url) && self.url.ends_with(".png") && (1..=max).contains(&self.size) && is_hash(&self.sha256)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shot {
    pub title: String,
    #[serde(flatten)]
    pub image: Image,
}

/// The part of a page that is off, by its name in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal(pub &'static str);

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the page's {} is missing, too long, or off its shape", self.0)
    }
}

impl std::error::Error for Refusal {}

impl Page {
    /// The first rule the page breaks, its `news` apart, which is held to its own ([`News::check`]). `asset` tells whether an address is a file on the plug-in repository's releases.
    pub fn check(&self, asset: &dyn Fn(&str) -> bool) -> Result<(), Refusal> {
        let rule = |holds: bool, part: &'static str| if holds { Ok(()) } else { Err(Refusal(part)) };
        let lines = |lines: &[String], max: usize| lines.len() <= MAX_LINES && lines.iter().all(|l| is_line(l, max, true));
        let image = |i: &Image, max: u64| i.holds(asset, max);
        rule(is_line(&self.summary, MAX_SUMMARY, true), "summary")?;
        rule(lines(&self.features, MAX_LINE), "features")?;
        rule(lines(&self.changes, MAX_LINE), "changes")?;
        rule(self.released.is_empty() || is_day(&self.released), "released")?;
        for (text, part) in [(&self.needs, "needs"), (&self.network, "network"), (&self.running, "running"), (&self.cost, "cost"), (&self.note, "note")] {
            rule(is_line(text, MAX_LINE, false), part)?;
        }
        rule(self.icon.as_ref().is_none_or(|i| image(i, MAX_ICON)), "icon")?;
        let shots = |shots: &[Shot], title: usize| shots.len() <= MAX_SHOTS && shots.iter().all(|s| is_line(&s.title, title, true) && image(&s.image, MAX_SHOT));
        rule(shots(&self.shots, MAX_SHOT_TITLE), "shots")?;
        let Some(en) = &self.en else { return Ok(()) };
        let others = [&en.needs, &en.network, &en.running, &en.cost, &en.note];
        let texts = is_line(&en.summary, MAX_SUMMARY_EN, true) && lines(&en.features, MAX_LINE_EN) && lines(&en.changes, MAX_LINE_EN) && others.iter().all(|l| is_line(l, MAX_LINE_EN, false));
        rule(texts && shots(&en.shots, MAX_SHOT_TITLE_EN), "English")
    }

    /// The page with its English in place of the texts, where it has that. The screenshots stay where there are no others,
    /// and `news` has its own ([`News::in_english`]).
    pub fn in_english(&self) -> Cow<'_, Page> {
        let Some(en) = self.en.clone() else { return Cow::Borrowed(self) };
        Cow::Owned(Page {
            summary: en.summary,
            features: en.features,
            changes: en.changes,
            released: self.released.clone(),
            needs: en.needs,
            network: en.network,
            running: en.running,
            cost: en.cost,
            note: en.note,
            icon: self.icon.clone(),
            shots: if en.shots.is_empty() { self.shots.clone() } else { en.shots },
            news: self.news.clone(),
            category: self.category,
            online: self.online,
            en: None,
        })
    }
}

fn is_line(s: &str, max: usize, required: bool) -> bool {
    let n = s.chars().count();
    (!required || n > 0) && n <= max && !s.chars().any(char::is_control) && s.trim() == s
}

fn is_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `YYYY-MM-DD`, a day there is in the calendar.
pub(crate) fn is_day(s: &str) -> bool {
    let b = s.as_bytes();
    let number = |from: usize, to: usize| s.get(from..to).and_then(|n| n.parse::<u32>().ok()).unwrap_or(0);
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() })
        && (1..=days_in(number(0, 4), number(5, 7))).contains(&number(8, 10))
}

/// The days from the first of year 0 to `s`, for how far two days are apart; none for what [`is_day`] does not take.
pub(crate) fn day_number(s: &str) -> Option<u32> {
    if !is_day(s) {
        return None;
    }
    let mut parts = s.split('-').filter_map(|n| n.parse::<u32>().ok());
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    let leaps = year.div_ceil(4) - year.div_ceil(100) + year.div_ceil(400);
    Some(year * 365 + leaps + (1..month).map(|m| days_in(year, m)).sum::<u32>() + day - 1)
}

/// None in what is no month.
fn days_in(year: u32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => 29,
        2 => 28,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image() -> Image {
        Image { url: "https://a.example/roon.png".into(), size: 1000, sha256: "0a".repeat(32) }
    }

    fn page() -> Page {
        Page {
            summary: "不打开 Roon，也能播歌".into(),
            features: vec!["看正在播放的歌曲".into()],
            changes: vec!["加了全局快捷键".into()],
            released: "2026-12-20".into(),
            needs: "Roon Server".into(),
            icon: Some(image()),
            shots: vec![Shot { title: "正在播放".into(), image: image() }],
            ..Page::default()
        }
    }

    #[test]
    fn a_page_reads_back_as_it_was_written() {
        let text = serde_json::to_string(&page()).unwrap();
        assert!(!text.contains("cost"), "what is not said is not written");
        assert_eq!(serde_json::from_str::<Page>(&text).unwrap(), page());
        let least: Page = serde_json::from_str(r#"{"summary":"一句话","later":1}"#).unwrap();
        assert_eq!(least, Page { summary: "一句话".into(), ..Page::default() });
        assert_eq!(least.check(&|_| true), Ok(()));
    }

    #[test]
    fn what_the_store_sorts_by_is_left_out_by_itself() {
        let read = |more: &str| serde_json::from_str::<Page>(&format!(r#"{{"summary":"一句话"{more}}}"#)).unwrap();
        let said = read(r#","category":"media","online":false"#);
        assert_eq!((said.category, said.online, said.in_english().category), (Some(Category::Media), Some(false), Some(Category::Media)));
        assert_eq!(serde_json::to_string(&said).unwrap(), r#"{"summary":"一句话","category":"media","online":false}"#);
        for off in [r#","category":"games","online":"no","news":{"kind":"new"}"#, r#","category":3,"online":0,"news":["new"]"#, r#","category":{"files":null},"online":{},"news":"new""#, r#","category":{"$serde_json::private::RawValue":"\"files\""},"online":{"$serde_json::private::RawValue":"false"}"#, r#","category":["files"],"online":[false]"#, r#","category":null,"online":null,"news":null"#] {
            assert_eq!(read(off), read(""), "{off}");
        }
    }

    #[test]
    fn days_are_counted_through_the_calendar() {
        assert_eq!(day_number("0000-01-01"), Some(0));
        assert_eq!(day_number("0001-01-01"), Some(366));
        assert_eq!(day_number("1970-01-01"), Some(719_528));
        for (from, to, days) in [("2026-12-02", "2027-01-01", 30), ("2028-02-28", "2028-03-01", 2), ("2027-02-28", "2027-03-01", 1), ("2000-01-01", "2001-01-01", 366), ("2100-01-01", "2101-01-01", 365)] {
            assert_eq!(day_number(to).unwrap() - day_number(from).unwrap(), days, "{from} {to}");
        }
        assert_eq!(day_number("2027-02-29"), None);
        assert_eq!(day_number("2027-1-1"), None);
    }

    #[test]
    fn the_english_takes_the_place_of_the_texts() {
        let shot = |title: &str| Shot { title: title.into(), image: image() };
        let en = English { summary: "Play music without opening Roon".into(), needs: "Roon Server".into(), ..English::default() };
        let both = Page { en: Some(en.clone()), ..page() };
        assert_eq!(both.check(&|_| true), Ok(()));
        let shown = both.in_english();
        assert_eq!((shown.summary.as_str(), shown.released.as_str(), shown.icon.is_some()), ("Play music without opening Roon", "2026-12-20", true));
        assert_eq!((shown.features.len(), shown.shots[0].title.as_str()), (0, "正在播放"), "no Chinese text, but the picture there is");
        let own = Page { en: Some(English { shots: vec![shot("Now playing")], ..en.clone() }), ..page() };
        assert_eq!(own.in_english().shots[0].title, "Now playing");
        assert_eq!(*page().in_english(), page(), "one without English is as it is");
        let long = |n: usize| "x".repeat(n);
        for (off, held) in [
            (English { summary: long(80), features: vec![long(200)], shots: vec![shot(&long(48))], ..en.clone() }, Ok(())),
            (English { summary: String::new(), ..en.clone() }, Err(Refusal("English"))),
            (English { summary: long(81), ..en.clone() }, Err(Refusal("English"))),
            (English { changes: vec![long(201)], ..en.clone() }, Err(Refusal("English"))),
            (English { note: "two\nlines".into(), ..en.clone() }, Err(Refusal("English"))),
            (English { shots: vec![shot(&long(49))], ..en }, Err(Refusal("English"))),
        ] {
            assert_eq!(Page { en: Some(off), ..page() }.check(&|_| true), held);
        }
    }

    #[test]
    fn each_part_is_held_to_its_rule() {
        let of = |f: &dyn Fn(&mut Page)| {
            let mut p = page();
            f(&mut p);
            p.check(&|url| url.starts_with("https://a.example/"))
        };
        let off = |part| Err(Refusal(part));
        assert_eq!(of(&|_| {}), Ok(()));
        assert_eq!(of(&|p| p.summary.clear()), off("summary"));
        assert_eq!(of(&|p| p.summary = "长".repeat(MAX_SUMMARY + 1)), off("summary"));
        assert_eq!(of(&|p| p.summary = "两\n行".into()), off("summary"));
        assert_eq!(of(&|p| p.features = vec!["x".into(); MAX_LINES + 1]), off("features"));
        assert_eq!(of(&|p| p.features = vec![String::new()]), off("features"));
        assert_eq!(of(&|p| p.changes = vec![" x".into()]), off("changes"));
        assert_eq!(of(&|p| p.note = "x".repeat(MAX_LINE + 1)), off("note"));
        for day in ["2026-13-01", "2026-12-32", "2026-12-0", "2026-00-01", "2026-12-00", "2026-04-31", "2026-02-29", "2100-02-29", "2026/12/01", "+026-12-01", "二026-1-1"] {
            assert_eq!(of(&|p| p.released = day.into()), off("released"), "{day}");
        }
        for day in ["2026-04-30", "2026-12-31", "2028-02-29", "2000-02-29"] {
            assert_eq!(of(&|p| p.released = day.into()), Ok(()), "{day}");
        }
        assert_eq!(of(&|p| p.icon = Some(Image { url: "https://b.example/roon.png".into(), ..image() })), off("icon"));
        assert_eq!(of(&|p| p.icon = Some(Image { url: "https://a.example/roon.jpg".into(), ..image() })), off("icon"));
        assert_eq!(of(&|p| p.icon = Some(Image { size: MAX_ICON + 1, ..image() })), off("icon"));
        assert_eq!(of(&|p| p.icon = Some(Image { sha256: "0A".repeat(32), ..image() })), off("icon"));
        assert_eq!(of(&|p| p.shots[0].image.size = 0), off("shots"));
        assert_eq!(of(&|p| p.shots[0].title.clear()), off("shots"));
        assert_eq!(of(&|p| p.shots = vec![p.shots[0].clone(); MAX_SHOTS + 1]), off("shots"));
    }
}
