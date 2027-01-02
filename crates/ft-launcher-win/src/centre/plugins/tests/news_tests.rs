//! What is new, on the store's first page and on the pages it leads to. It is 2027-01-01 in all of them.

use serde_json::{json, Value};

use super::*;

/// A picture of the store's, told from the others by `digit`.
fn image(digit: char) -> Value {
    json!({ "url": format!("{}/download/store-index/{digit}.png", ft_plugin_store::RELEASES), "size": 9, "sha256": digit.to_string().repeat(64) })
}

fn sha(digit: char) -> String {
    digit.to_string().repeat(64)
}

fn cover(digit: char) -> Value {
    let mut made = image(digit);
    made["background"] = json!("#15142B");
    made["ink"] = json!("light");
    made
}

/// A feature of version `since` with the picture `digit`.
fn feature(title: &str, since: &str, date: &str, digit: char) -> Value {
    json!({
        "kind": "feature", "since": since, "date": date, "title": title, "lead": "一句话", "cover": cover(digit),
        "points": ["一", "二", "三"], "sections": [{ "title": "有图", "text": "说明", "image": image('e') }, { "title": "没有图", "text": "说明" }],
        "steps": ["打开", "按一下"], "before": "以前这样", "now": "现在那样", "requires": "先装好它",
        "en": { "title": "In English", "lead": "A line", "points": ["1", "2", "3"], "sections": [{ "title": "One", "text": "Text" }, { "title": "Two", "text": "Text" }], "steps": ["Open", "Press"], "before": "So", "now": "Thus", "requires": "It" },
    })
}

fn new(date: &str, digit: char) -> Value {
    json!({ "kind": "new", "since": "0.1.0", "date": date, "title": "新来的", "lead": "能做的事", "cover": cover(digit) })
}

fn with_news(id: &str, news: Value) -> Entry {
    listed(id, "0.2.0", false, json!({ "summary": id, "changes": ["头一条", "第二条"], "released": "2026-12-30", "category": "files", "news": news }))
}

/// `feat` has a feature since yesterday, `fresh` is new since three days ago, `plain` has a version of the 30th and no card,
/// and FinalTools has a feature of today that is later than the one that runs, and an old one.
fn stocked() -> PluginsNow {
    let entries = vec![with_news("feat", feature("拖进来，就认得", "0.2.0", "2026-12-31", 'a')), with_news("fresh", new("2026-12-29", 'b')), with_news("plain", Value::Null)];
    let own = [feature("直接算", "0.22.0", "2027-01-01", 'c'), feature("早就有", "0.20.0", "2026-12-20", 'd')];
    let front = Front {
        news: own.into_iter().map(|n| serde_json::from_value(n).unwrap()).collect(),
        collections: vec![serde_json::from_value(json!({ "title": "文件一把抓", "lead": "一句", "background": "#123456", "ink": "light", "plugins": ["plain", "feat"] })).unwrap()],
    };
    PluginsNow { index: IndexNow::Ready { entries: entries.into(), front: front.into(), age_secs: 1, refresh_failed: None }, installed: vec![installed_now("feat", "0.2.0")], ..now() }
}

fn item<T>(pick: impl Fn(Item) -> Option<T>) -> Option<T> {
    drawn().items.into_iter().find_map(pick)
}

fn board() -> Option<Board> {
    item(|i| if let Item::Board(b) = i { Some(b) } else { None })
}

/// The rows of small cards, each by its title and the keys on it.
fn groups() -> Vec<(Id, String, Vec<String>)> {
    drawn().items.into_iter().filter_map(|i| if let Item::Tales { id, title, tales } = i { Some((id, title, tales.into_iter().map(|t| t.key).collect())) } else { None }).collect()
}

/// The pictures asked for last, each by its digit and how it is cut.
fn wanted() -> Vec<(char, Cut)> {
    NEW.lock().unwrap().last().map(|all| all.iter().map(|(i, cut)| (i.sha256.chars().next().unwrap(), *cut)).collect()).unwrap_or_default()
}

fn goes_to(event: Event) -> Place {
    match leads(&event) {
        Some(Way::Page(place)) => {
            if !go_on(&place) {
                turn_to(&place);
                assert!(create(PageId::PluginPage, false));
            }
            place
        }
        other => panic!("{event:?} leads to {other:?}"),
    }
}

#[test]
fn the_store_opens_with_what_is_new() {
    with_fake(stocked(), || {
        enter(PageId::PluginStore);
        let b = board().unwrap();
        assert_eq!(b.tales.iter().map(|t| t.key.as_str()).collect::<Vec<_>>(), ["FinalTools 直接算", "feat", "fresh", "FinalTools 早就有"]);
        assert_eq!(b.tales.iter().map(|t| t.mark.as_str()).collect::<Vec<_>>(), ["新功能", "新功能", "新扩展", "新功能"]);
        assert_eq!(b.tales.iter().map(|t| t.when.as_str()).collect::<Vec<_>>(), ["今天 · 版本 0.22.0", "昨天 · 版本 0.2.0", "12 月 29 日", "12 月 20 日 · 版本 0.20.0"]);
        assert_eq!(b.tales.iter().map(|t| t.end.as_ref().map(|a| a.label.as_str())).collect::<Vec<_>>(), [Some("更新"), Some("打开"), Some("安装"), None]);
        assert_eq!(b.tales.iter().map(|t| (t.fresh, t.more.as_str())).collect::<Vec<_>>(), [(false, "更新介绍"), (false, "更新介绍"), (true, ""), (false, "更新介绍")]);
        let t = &b.tales[1];
        assert_eq!((t.title.as_str(), t.points.len(), t.cover.ground, t.cover.ink, t.name.as_str()), ("拖进来，就认得", 3, [0x15, 0x14, 0x2b], [0xff; 3], "feat tool"));
        assert_eq!((b.shown, b.all.unwrap().id, b.tales[0].picture.is_some()), (0, ids::ALL_NEW, true));
        // Over the plug-ins that go together, and those over the categories.
        let order: Vec<u8> = drawn().items.iter().filter_map(|i| match i { Item::Board(_) => Some(0), Item::Sets { .. } => Some(1), Item::Goods { .. } => Some(2), _ => None }).collect();
        assert_eq!(order, [0, 1, 2]);
        // Each leads where it says.
        let select = |i| leads(&Event::Select(ids::BOARD, i));
        assert_eq!([select(0), select(1), select(2), select(4)], [Some(Way::Page(Place::Own("直接算".into()))), Some(Way::Page(Place::Story("feat".into()))), Some(Way::Page("fresh".into())), None]);
        let press = |i| leads(&Event::Press(ids::BOARD, i));
        assert_eq!([press(0), press(1), press(2), press(3)], [Some(Way::Update), Some(Way::Open("feat".into())), None, None]);
        did(Event::Press(ids::BOARD, 2));
        assert_eq!(asking(), Some("安装「fresh tool」？".into()));
        // In a category, in all of it and among what is found there are no cards.
        for e in [Event::Choose(ids::TABS, 1), Event::Choose(ids::TABS, 2), Event::Search("feat".into())] {
            did(e);
            assert!(board().is_none() && item(|i| matches!(i, Item::Sets { .. }).then_some(())).is_none());
        }
    });
}

#[test]
fn the_card_that_shows_stays_while_the_pages_change_and_only_few_pictures_are_there() {
    with_fake(stocked(), || {
        enter(PageId::PluginStore);
        assert_eq!(wanted(), [('c', Cut::Large), ('a', Cut::Large), ('d', Cut::Large)], "it, and those beside it");
        did(Event::Choose(ids::BOARD, 2));
        assert_eq!((board().unwrap().shown, wanted()), (2, vec![('b', Cut::Large), ('d', Cut::Large), ('a', Cut::Large), ('c', Cut::Large)]), "the one that goes too");
        did(Event::Choose(ids::BOARD, 9));
        assert_eq!(board().unwrap().shown, 2, "there is no such card");
        // On another tab and among what is found no card shows, and none of their pictures is kept.
        for (away, back) in [(Event::Choose(ids::TABS, 1), Event::Choose(ids::TABS, 0)), (Event::Search("feat".into()), Event::Search(String::new()))] {
            did(away);
            assert_eq!(wanted(), []);
            did(back);
            assert_eq!((board().unwrap().shown, wanted().len()), (2, 4));
        }
        // The page it leads to has no large one of its own: the card that shows is kept for the way back.
        assert_eq!(goes_to(Event::Select(ids::BOARD, 2)), "fresh".into());
        assert_eq!(wanted(), [('b', Cut::Large)]);
        assert!(create(PageId::PluginStore, true));
        assert_eq!((board().unwrap().shown, wanted().len()), (2, 3));
        // It is known again in a list that has another order.
        let mut n = stocked();
        if let IndexNow::Ready { front, .. } = &mut n.index {
            *front = Default::default();
        }
        set(n);
        refresh();
        assert_eq!((board().unwrap().shown, wanted()), (1, vec![('b', Cut::Large), ('a', Cut::Large)]));
        let picture = Picture::from_premultiplied_bgra(1, 1, &[0, 0, 0, 255]).unwrap();
        set(PluginsNow { pictures: [(Cut::Large.key(&sha('b')), picture.clone())].into(), ..current().unwrap() });
        refresh();
        assert_eq!(board().unwrap().tales.into_iter().map(|t| t.cover.picture).collect::<Vec<_>>(), [None, Some(picture)]);
        assert!(create(PageId::PluginsInstalled, false));
        assert_eq!(wanted(), [], "no page of the store shows");
    });
    with_fake(PluginsNow { store_allowed: false, ..stocked() }, || {
        enter(PageId::PluginStore);
        assert_eq!(wanted(), [], "the store may not connect");
    });
}

#[test]
fn a_feature_has_a_page_that_tells_of_it() {
    with_fake(stocked(), || {
        enter(PageId::PluginStore);
        assert_eq!(goes_to(Event::Select(ids::BOARD, 1)), Place::Story("feat".into()));
        assert_eq!(wanted(), [('a', Cut::Large), ('e', Cut::Beside), ('c', Cut::Large)]);
        assert_eq!(leads_back(true), Some(text::FRONT.to_string()));
        let kinds: Vec<_> = drawn().items.iter().filter_map(|i| match i { Item::Opening(_) => Some("opening"), Item::Banner(_) => Some("whose"), Item::Change(_) => Some("change"), Item::Told { .. } => Some("told"), Item::Steps { .. } => Some("steps"), Item::About { .. } => Some("in full"), _ => None }).collect();
        assert_eq!(kinds, ["opening", "whose", "change", "told", "steps", "in full"]);
        let told = item(|i| if let Item::Told { told, .. } = i { Some(told) } else { None }).unwrap();
        assert_eq!(told.iter().map(|t| t.shown.clone()).collect::<Vec<_>>(), [Some(None), None], "only the first has a picture, which is to come");
        assert_eq!(says("需要：先装好它"), 1);
        assert_eq!(leads(&Event::Click(ids::OPEN)), Some(Way::Open("feat".into())));
        // To the plug-in's page, which leads here as well.
        assert_eq!(goes_to(Event::Click(ids::DETAILS)), "feat".into());
        assert_eq!((leads_back(true), says(text::CHANGED.s())), (Some(text::STORY.to_string()), 1));
        assert_eq!(goes_to(Event::Click(ids::STORY)), Place::Story("feat".into()));
        assert!(step_back() && step_back());
        assert_eq!(leads_back(true), Some(text::FRONT.to_string()));
        // Where a later version is listed its changes are not this feature's.
        let mut n = stocked();
        if let IndexNow::Ready { entries, .. } = &mut n.index {
            *entries = vec![with_news("feat", feature("拖进来，就认得", "0.1.9", "2026-12-31", 'a'))].into();
        }
        n.installed.clear();
        set(n);
        refresh();
        assert!(item(|i| matches!(i, Item::About { .. }).then_some(())).is_none());
        click(ids::GET);
        assert_eq!(asking(), Some("安装「feat tool」？".into()));
        // The list that came has no such feature any more, but the plug-in as a new one: that is not told of here.
        set(PluginsNow { index: ready(vec![with_news("feat", new("2026-12-31", 'a'))]), ..now() });
        refresh();
        assert_eq!((says(text::NOT_LISTED.s()), item(|i| matches!(i, Item::Opening(_)).then_some(()))), (1, None));
        // Gone from the list, the page says so.
        set(PluginsNow { index: ready(vec![entry("echo", "1.0.0")]), ..now() });
        refresh();
        assert_eq!(says(text::NOT_LISTED.s()), 1);
    });
}

#[test]
fn a_feature_of_finaltools_itself_leads_to_its_update() {
    with_fake(stocked(), || {
        enter(PageId::PluginStore);
        goes_to(Event::Select(ids::BOARD, 0));
        assert_eq!(leads(&Event::Click(ids::TO_UPDATE)), Some(Way::Update));
        assert!(button(ids::DETAILS).is_none() && says("你现在用的是版本 0.21.0") == 1);
        assert!(create(PageId::PluginStore, true));
        goes_to(Event::Select(ids::BOARD, 3));
        assert!(button(ids::TO_UPDATE).is_none() && leads(&Event::Click(ids::TO_UPDATE)).is_none(), "it is here");
    });
}

#[test]
fn all_that_is_new_stands_by_its_day() {
    with_fake(stocked(), || {
        enter(PageId::PluginStore);
        assert_eq!(goes_to(Event::Click(ids::ALL_NEW)), Place::News);
        let row = |id: Id, title: Text, keys: &[&str]| (id, title.to_string(), keys.iter().map(|k| k.to_string()).collect::<Vec<_>>());
        assert_eq!(groups(), [row(ids::CARDS, text::TODAY, &["FinalTools 直接算"]), row(ids::CARDS + 1, text::YESTERDAY, &["feat"]), row(ids::CARDS + 2, text::EARLIER, &["fresh", "FinalTools 早就有"])]);
        let rows = shelves_of(ids::UPDATED + 2);
        assert_eq!((rows[0].0.as_str(), rows[0].1[0].key.as_str(), rows[0].1[0].line.as_str()), ("", "plain", "版本 0.2.0：头一条"), "its time is said over the cards");
        assert_eq!(leads(&Event::Select(ids::UPDATED + 2, 0)), Some(Way::Page("plain".into())));
        assert_eq!(leads(&Event::Select(ids::CARDS + 2, 1)), Some(Way::Page(Place::Own("早就有".into()))));
        assert_eq!(leads(&Event::Press(ids::CARDS + 1, 0)), Some(Way::Open("feat".into())));
        // Only the pictures in sight are there.
        assert_eq!(wanted(), [('c', Cut::Large)]);
        did(Event::Seen(ids::CARDS, 0, true));
        did(Event::Seen(ids::CARDS + 1, 0, true));
        assert_eq!(wanted(), [('c', Cut::Small), ('a', Cut::Small), ('c', Cut::Large)]);
        did(Event::Seen(ids::CARDS, 0, false));
        assert_eq!(wanted(), [('a', Cut::Small), ('c', Cut::Large)]);
        did(Event::Press(ids::CARDS + 2, 0));
        assert_eq!(asking(), Some("安装「fresh tool」？".into()));
        did(Event::Click(ids::CLOSE));
        goes_to(Event::Select(ids::CARDS + 1, 0));
        assert_eq!(leads_back(true), Some(text::ALL_NEW.to_string()));
    });
    // Without a card the way there stands alone, and with nothing new there is none.
    with_fake(PluginsNow { index: ready(vec![with_news("plain", Value::Null)]), ..now() }, || {
        enter(PageId::PluginStore);
        assert_eq!(board().map(|b| (b.tales.len(), b.all.is_some())), Some((0, true)));
        goes_to(Event::Click(ids::ALL_NEW));
        assert_eq!(shelves_of(ids::UPDATED + 2)[0].0, text::EARLIER.to_string());
        set(PluginsNow { index: ready(vec![entry("echo", "1.0.0")]), ..now() });
        refresh();
        assert_eq!(says(text::NOTHING_NEW.s()), 1);
        assert!(create(PageId::PluginStore, true) && board().is_none());
    });
}

#[test]
fn what_goes_together_has_a_page() {
    with_fake(stocked(), || {
        enter(PageId::PluginStore);
        assert_eq!(goes_to(Event::Select(ids::SETS, 0)), Place::Together("文件一把抓".into()));
        assert_eq!(shelves_of(ids::GROUP)[0].1.iter().map(|w| w.key.as_str()).collect::<Vec<_>>(), ["plain", "feat"], "in its own order");
        assert_eq!(goes_to(Event::Select(ids::GROUP, 1)), "feat".into());
        assert_eq!(leads_back(true), Some("文件一把抓".into()));
        assert_eq!(leads(&Event::Select(ids::SETS, 0)), None, "no such card is on this page");
    });
}
