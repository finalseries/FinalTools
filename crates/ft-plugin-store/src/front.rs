//! What the store's first page opens with: of all that is new, the cards to show large, and their order
//! (`docs/08-plugins/news.md`, section 2).

use std::cmp::Reverse;

use crate::index::{Entry, Index};
use crate::news::{Kind, News};
use crate::page::day_number;

/// The most cards.
pub const MAX_CARDS: usize = 10;
/// A card is shown up to this many days after its day.
pub const DAYS: u32 = 30;

/// A large card. Whether it is installed already does not matter: a feature often comes with an update nobody asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Card<'a> {
    /// The plug-in it is of, or none when it is of FinalTools itself.
    pub entry: Option<&'a Entry>,
    pub news: &'a News,
}

/// All that is new on the day `today` (`YYYY-MM-DD`, this computer's), the newest first and what has a later day before it.
/// On one day, FinalTools' own come before the plug-ins', a feature before what is new, and then by id. A plug-in this build
/// cannot install is left out. The first page takes [`MAX_CARDS`] of them.
pub fn news<'a>(index: &'a Index, today: &str) -> Vec<Card<'a>> {
    let Some(today) = day_number(today) else { return Vec::new() };
    let own = index.news.iter().map(|news| Card { entry: None, news });
    let plugins = index.plugins.iter().filter(|e| e.runnable()).filter_map(|e| Some(Card { entry: Some(e), news: e.page.as_ref()?.news.as_ref()? }));
    let mut cards: Vec<(u32, Card)> = own.chain(plugins).filter_map(|c| Some((day_number(&c.news.date)?, c))).filter(|(day, _)| day + DAYS >= today).collect();
    cards.sort_by_key(|(day, c)| (Reverse(*day), c.entry.is_some(), c.news.kind == Kind::New, c.entry.map(|e| e.id.as_str())));
    cards.into_iter().map(|(_, c)| c).collect()
}

/// The cards of the first page.
pub fn cards<'a>(index: &'a Index, today: &str) -> Vec<Card<'a>> {
    let mut cards = news(index, today);
    cards.truncate(MAX_CARDS);
    cards
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{self, File, tests::entry};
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

    fn ids(cards: &[Card]) -> Vec<String> {
        cards.iter().map(|c| c.entry.map_or("FinalTools".into(), |e| e.id.clone())).collect()
    }

    #[test]
    fn the_newest_come_first_and_one_day_has_its_order() {
        let day = "2026-12-28";
        let index = listed(&[("new-b", day, true), ("new-a", day, true), ("feature-b", day, false), ("old", "2026-12-27", false), ("feature-a", day, false), ("ahead", "2027-01-05", true)], &["2026-12-20", day]);
        assert_eq!(ids(&cards(&index, "2027-01-01")), ["ahead", "FinalTools", "feature-a", "feature-b", "new-a", "new-b", "old", "FinalTools"]);
    }

    #[test]
    fn a_card_goes_after_thirty_days_and_one_that_cannot_be_installed_never_comes() {
        let index = listed(&[("kept", "2026-12-02", true), ("gone", "2026-12-01", true), ("later-host", "2026-12-31", true)], &[]);
        assert_eq!(ids(&cards(&index, "2027-01-01")), ["kept"]);
        assert_eq!(cards(&index, "2027-01-02"), [], "nothing is new");
        assert_eq!(cards(&index, "today"), []);
    }

    #[test]
    fn the_first_page_takes_ten() {
        let many: Vec<String> = (10..22).map(|n| format!("p{n}")).collect();
        let index = listed(&many.iter().map(|id| (id.as_str(), "2026-12-31", true)).collect::<Vec<_>>(), &[]);
        assert_eq!(ids(&cards(&index, "2027-01-01")), many[..MAX_CARDS]);
        assert_eq!(news(&index, "2027-01-01").len(), 12);
    }
}
