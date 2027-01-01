//! What the store's first page opens with: of all that is new, the cards to show large, and their order
//! (`docs/08-plugins/news.md`, section 2).

use std::borrow::Cow;
use std::cmp::Reverse;

use ft_common::lang::{self, Lang};

use crate::index::Entry;
use crate::news::{Collection, Kind, News};
use crate::page::day_number;

/// The most cards.
pub const MAX_CARDS: usize = 10;
/// A card is shown up to this many days after its day.
pub const DAYS: u32 = 30;

/// What an index says beside its plug-ins.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Front {
    /// The features of FinalTools itself.
    pub news: Vec<News>,
    pub collections: Vec<Collection>,
}

/// A large card. Whether it is installed already does not matter: a feature often comes with an update nobody asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Card<'a> {
    /// The plug-in it is of, or none when it is of FinalTools itself.
    pub entry: Option<&'a Entry>,
    pub news: &'a News,
}

impl News {
    /// As it is shown in the language of the interface: its Chinese where it has no English.
    pub fn shown(&self) -> Cow<'_, News> {
        if lang::current() == Lang::Zh { Cow::Borrowed(self) } else { self.in_english() }
    }
}

impl Collection {
    /// Its title and the line under it, in the language of the interface.
    pub fn shown(&self) -> (&str, &str) {
        match self.en.as_ref().filter(|_| lang::current() != Lang::Zh) {
            Some(en) => (&en.title, &en.lead),
            None => (&self.title, &self.lead),
        }
    }
}

/// All of `own` and of `plugins` that is new on the day `today` (`YYYY-MM-DD`, this computer's), the newest first and what has a later day before it.
/// On one day, FinalTools' own come before the plug-ins', a feature before what is new, and then by id. A plug-in this build
/// cannot install is left out. The first page takes [`MAX_CARDS`] of them.
pub fn news<'a>(own: &'a [News], plugins: &'a [Entry], today: &str) -> Vec<Card<'a>> {
    let Some(today) = day_number(today) else { return Vec::new() };
    let own = own.iter().map(|news| Card { entry: None, news });
    let plugins = plugins.iter().filter(|e| e.runnable()).filter_map(|e| Some(Card { entry: Some(e), news: e.page.as_ref()?.news.as_ref()? }));
    let mut cards: Vec<(u32, Card)> = own.chain(plugins).filter_map(|c| Some((day_number(&c.news.date)?, c))).filter(|(day, _)| day + DAYS >= today).collect();
    cards.sort_by_key(|(day, c)| (Reverse(*day), c.entry.is_some(), c.news.kind == Kind::New, c.entry.map(|e| e.id.as_str())));
    cards.into_iter().map(|(_, c)| c).collect()
}

/// The plug-ins there is no card for that have a version of the last [`DAYS`] days, the newest first and then by id.
pub fn updated<'a>(plugins: &'a [Entry], today: &str) -> Vec<(&'a Entry, &'a str)> {
    let Some(today) = day_number(today) else { return Vec::new() };
    let recent = |date: &str| day_number(date).filter(|day| day + DAYS >= today);
    let of = |e: &'a Entry| {
        let page = e.page.as_ref().filter(|p| e.runnable() && p.news.as_ref().is_none_or(|n| recent(&n.date).is_none()))?;
        Some((recent(&page.released)?, e, page.released.as_str()))
    };
    let mut all: Vec<_> = plugins.iter().filter_map(of).collect();
    all.sort_by_key(|(day, e, _)| (Reverse(*day), e.id.as_str()));
    all.into_iter().map(|(_, e, day)| (e, day)).collect()
}

/// How long ago a day was, as the page of all that is new has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ago {
    /// Today, or a day that is yet to come.
    Today,
    Yesterday,
    Earlier,
}

/// What the day `date` is on the day `today`.
pub fn ago(date: &str, today: &str) -> Ago {
    match day_number(date).zip(day_number(today)) {
        Some((date, today)) if date >= today => Ago::Today,
        Some((date, today)) if date + 1 == today => Ago::Yesterday,
        _ => Ago::Earlier,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{self, File, Index, tests::entry};
    use crate::news::tests::{feature, new};
    use serde_json::{Value, json};

    /// An index with a plug-in for each id, day and whether it is new, and features of FinalTools itself on `own`.
    fn listed(plugins: &[(&str, &str, bool)], own: &[&str]) -> Index {
        let on = |mut news: Value, day: &str| {
            news["date"] = json!(day);
            news["since"] = json!("0.1.0");
            let text = news.to_string().replace("https://a.example", &format!("{}/download/store-index", crate::RELEASES));
            serde_json::from_str::<Value>(&text).unwrap()
        };
        let of = |(id, day, is_new): &(&str, &str, bool)| {
            let mut e = entry(id, "0.1.0");
            e.page = json!({ "summary": "一句话", "news": on(if *is_new { new() } else { feature() }, day) });
            if id.starts_with("later") {
                e.api += 1;
            }
            e
        };
        let file = File { v: 1, plugins: plugins.iter().map(of).collect(), news: own.iter().map(|day| on(feature(), day)).collect(), ..File::default() };
        index::decode(&index::encode(&file), crate::RELEASES).unwrap()
    }

    fn news<'a>(index: &'a Index, today: &str) -> Vec<Card<'a>> {
        super::news(&index.news, &index.plugins, today)
    }

    fn ids(cards: &[Card]) -> Vec<String> {
        cards.iter().map(|c| c.entry.map_or("FinalTools".into(), |e| e.id.clone())).collect()
    }

    #[test]
    fn the_newest_come_first_and_one_day_has_its_order() {
        let day = "2026-12-28";
        let index = listed(&[("new-b", day, true), ("new-a", day, true), ("feature-b", day, false), ("old", "2026-12-27", false), ("feature-a", day, false), ("ahead", "2027-01-05", true)], &["2026-12-20", day]);
        assert_eq!(ids(&news(&index, "2027-01-01")), ["ahead", "FinalTools", "feature-a", "feature-b", "new-a", "new-b", "old", "FinalTools"]);
    }

    #[test]
    fn a_card_goes_after_thirty_days_and_one_that_cannot_be_installed_never_comes() {
        let index = listed(&[("kept", "2026-12-02", true), ("gone", "2026-12-01", true), ("later-host", "2026-12-31", true)], &[]);
        assert_eq!(ids(&news(&index, "2027-01-01")), ["kept"]);
        assert_eq!(news(&index, "2027-01-02"), [], "nothing is new");
        assert_eq!(news(&index, "today"), []);
    }

    #[test]
    fn a_plug_in_without_a_card_is_among_the_updated_ones() {
        let mut index = listed(&[("card", "2026-12-28", false), ("old-card", "2026-11-01", false), ("none", "2026-11-01", true), ("early", "2026-11-01", true), ("later-host", "2026-11-01", true)], &[]);
        for (e, day) in index.plugins.iter_mut().zip(["2026-12-31", "2026-12-30", "2026-12-31", "2026-12-01", "2026-12-31"]) {
            e.page.as_mut().unwrap().released = day.into();
        }
        index.plugins[2].page.as_mut().unwrap().news = None;
        let got: Vec<_> = updated(&index.plugins, "2027-01-01").into_iter().map(|(e, day)| (e.id.as_str(), day)).collect();
        assert_eq!(got, [("none", "2026-12-31"), ("old-card", "2026-12-30")]);
    }

    #[test]
    fn a_day_is_today_yesterday_or_earlier() {
        let on = |date| ago(date, "2027-01-01");
        assert_eq!([on("2027-01-03"), on("2027-01-01"), on("2026-12-31"), on("2026-12-30")], [Ago::Today, Ago::Today, Ago::Yesterday, Ago::Earlier]);
    }
}
