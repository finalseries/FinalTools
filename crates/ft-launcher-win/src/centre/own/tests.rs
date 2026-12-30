//! What the page makes of a plug-in's settings and what it tells the plug-in, without a window.

use super::super::plugins::tests::{installed_now, now};
use super::*;
use ft_plugin_core::protocol::{Gauge as Row, Ring};
use ft_plugin_core::settings::{Group as Part, Page, Place, Trouble};

fn with_settings() -> InstalledNow {
    InstalledNow { settings: true, ..installed_now("echo", "1.0.0") }
}

fn page() -> Page {
    let ring = Row { rings: vec![Ring { value: 64, ..Ring::default() }], ..Row::default() };
    Page::new()
        .group(
            Part::titled("提醒")
                .preview(Preview::gauge(ring, None))
                .toggle("rings", "圆环", true)
                .segments("days", "提前几天", &[(1, "1"), (2, "2")], "2")
                .choice("room", "音箱", &[("a", "客厅"), ("b", "书房")], "b")
                .note("越近越明显。"),
        )
        .group(Part::new().list("language", "歌词语言", &[("auto", "跟随"), ("zh", "中文")], "auto"))
        .group(Part::new().hotkey("play", "播放", "ctrl+alt+p").hotkey("next", "下一首", "").text("name", "名称", "Echo", "").danger("clear", "清空…", "不能恢复。", "清空"))
        .group(Part::new().row("account", "密钥", Kind::Link { page: "keys".into(), value: "已填入".into(), level: Level::Info }).panel("editor", "打开编辑器", "edit"))
        .page("keys", "密钥", vec![Part::new().secret("key", "密钥", true, "key-…")])
}

fn here(page: Page) -> PluginsNow {
    let own = OwnNow::Here(Arc::new(OwnPage::new(Arc::new(page), Vec::new())));
    PluginsNow { installed: vec![with_settings()], own: Some(("echo".into(), own)), ..now() }
}

struct At {
    own: Own,
    now: PluginsNow,
}

impl At {
    fn new(page: Page) -> At {
        let mut at = At { own: Own::default(), now: here(page) };
        at.follow();
        at
    }

    fn follow(&mut self) {
        self.own.follow(Some("echo"), &self.now);
    }

    fn comes(&mut self, page: Page) {
        self.now = here(page);
        self.follow();
    }

    fn groups(&self) -> Vec<Group> {
        self.own.items(&self.now, &with_settings(), false, None).into_iter().map(|i| if let Item::Group(g) = i { g } else { panic!("{i:?}") }).collect()
    }

    fn row(&self, id: &str) -> Setting {
        let id = self.id(id);
        self.groups().into_iter().flat_map(|g| g.rows).find(|r| r.id == id).expect("the row")
    }

    fn set_of(&self, id: &str) -> Set {
        self.row(id).set
    }

    fn id(&self, id: &str) -> Id {
        self.own.number(id)
    }

    /// What the plug-in is told after `event`.
    fn told(&mut self, event: Event) -> Vec<(String, Value)> {
        match self.own.event(&event).expect("an event of these") {
            Did::Acts(acts) => sets(acts),
            _ => panic!("something else came of {event:?}"),
        }
    }

    fn clicked(&mut self, id: &str) -> Vec<(String, Value)> {
        self.told(Event::Click(self.id(id)))
    }

    fn typed(&mut self, id: &str, text: &str) {
        assert_eq!(self.told(Event::Typed(self.id(id), text.into())), []);
    }

    /// What the field holds, what it says while it is empty, and whether it has a cross.
    fn holds(&self, id: &str) -> (String, String, bool) {
        let Set::Field { field, clears, .. } = self.set_of(id) else { panic!("{id} is no field") };
        let Item::Field { placeholder, .. } = *field else { panic!("{id} is no field") };
        (self.own.fields[id].text().to_string(), placeholder, clears)
    }

    /// The person presses `keys` for the row.
    fn recorded(&mut self, id: &str, keys: Hotkey, taken: bool) -> Option<PluginsAct> {
        assert!(matches!(self.own.event(&Event::Click(self.id(id))), Some(Did::Records)));
        self.own.recorded(keys, taken)
    }

    fn warns(&self) -> Vec<String> {
        self.groups().into_iter().map(|g| g.warns).filter(|w| !w.is_empty()).collect()
    }
}

fn sets(acts: Vec<PluginsAct>) -> Vec<(String, Value)> {
    let of = |act| if let PluginsAct::Set { id, row, value } = act { assert_eq!(id, "echo"); (row, value) } else { panic!("{act:?}") };
    acts.into_iter().map(of).collect()
}

fn text(row: &str, text: &str) -> (String, Value) {
    (row.into(), Value::Text(text.into()))
}

fn keys(virtual_key: u16) -> Hotkey {
    Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key }
}

#[test]
fn the_groups_are_what_the_plug_in_says() {
    let at = At::new(page());
    let groups = at.groups();
    let says = |g: &Group| (g.title.clone(), g.note.clone(), g.stage.is_some(), g.rows.iter().map(|r| r.title.clone()).collect::<Vec<_>>());
    assert_eq!(says(&groups[0]), ("提醒".into(), "越近越明显。".into(), true, ["圆环", "提前几天", "音箱"].map(String::from).to_vec()));
    assert_eq!(says(&groups[1]), ("歌词语言".into(), String::new(), false, vec![String::new()]), "a list alone on its card is named over it");
    assert!(matches!(groups[0].stage.as_ref().unwrap(), Stage { place: Place::InputRow, view: View::Gauge(_) }));
    assert_eq!((at.set_of("rings"), at.set_of("days"), at.set_of("room")), (Set::Switch(true), Set::Segments(vec!["1".into(), "2".into()], Some(1)), Set::Menu("书房".into())));
    assert_eq!(at.set_of("language"), Set::Listed(vec!["跟随".into(), "中文".into()], Some(0)));
    assert_eq!(at.set_of("play"), Set::Hotkey { keys: ["Ctrl", "Alt", "P"].map(String::from).to_vec(), says: text::NOT_SET.to_string(), recording: false, clears: true });
    assert_eq!(at.set_of("clear"), Set::Button { label: String::new(), danger: true, busy: false }, "the whole row is the button");
    assert_eq!((at.set_of("account"), at.holds("name").0.as_str()), (Set::Link("已填入".into(), Level::Info), "Echo"));
}

/// A row of a kind that this program is too old for stands there and says so.
#[test]
fn a_row_of_a_later_kind_asks_for_a_newer_program() {
    let mut at = At::new(Page::new().group(Part::new().row("map", "地图", Kind::Unknown)));
    let row = at.row("map");
    assert_eq!((row.title.as_str(), row.detail.as_str(), row.off), ("地图", text::NEEDS_NEWER.s(), true));
    assert_eq!(at.clicked("map"), []);
}

/// What is set shows at once; the next page says how it is.
#[test]
fn what_is_set_shows_at_once_until_the_plug_in_answers() {
    let mut at = At::new(page());
    assert_eq!(at.clicked("rings"), [("rings".into(), Value::On(false))]);
    assert_eq!(at.set_of("rings"), Set::Switch(false));
    assert_eq!(at.clicked("rings"), [("rings".into(), Value::On(true))], "from how it is shown");
    at.clicked("rings");
    let choose = |at: &At, id: &str, i| Event::Choose(at.id(id), i);
    for (id, i, value) in [("days", 0, "1"), ("room", 0, "a"), ("language", 1, "zh")] {
        assert_eq!(at.told(choose(&at, id, i)), [(id.to_string(), Value::Chosen(value.into()))]);
        assert_eq!(at.told(choose(&at, id, i)), [], "{id} is that already");
        assert_eq!(at.told(choose(&at, id, 9)), [], "{id} has no such option");
    }
    assert_eq!((at.set_of("days"), at.set_of("room")), (Set::Segments(vec!["1".into(), "2".into()], Some(0)), Set::Menu("客厅".into())));
    at.comes(page());
    assert_eq!((at.set_of("rings"), at.set_of("room")), (Set::Switch(true), Set::Menu("书房".into())), "it did not take them");
}

#[test]
fn a_menu_marks_what_is_chosen() {
    let mut at = At::new(page());
    let id = at.id("room");
    let Some(Did::Menu { of, row, options, entries, at: place }) = at.own.event(&Event::Menu { id, row: 0, at: (3, 4) }) else { panic!("no menu") };
    assert_eq!((entries, options, place), (vec![MenuEntry::plain("客厅"), MenuEntry::with_glyph("书房", '\u{E73E}')], vec!["a".to_string(), "b".into()], (3, 4)));
    // The page may be another by the time one is chosen.
    let mut chose = |option: &str| sets(at.own.chose(&of, &row, option).into_iter().collect());
    assert_eq!((chose("b"), chose("a"), chose("a"), chose("gone")), (vec![], vec![("room".into(), Value::Chosen("a".into()))], vec![], vec![]));
    at.comes(Page::new().group(Part::new().choice("room", "音箱", &[("b", "书房"), ("a", "客厅")], "b")));
    assert_eq!((sets(at.own.chose("echo", "room", "a").into_iter().collect()), at.own.chose("other", "room", "b")), (vec![("room".into(), Value::Chosen("a".into()))], None));
}

#[test]
fn a_row_that_is_off_is_not_set() {
    let mut at = At::new(Page::new().group(Part::new().toggle("rings", "圆环", false).enabled(false).segments("days", "几天", &[(1, "1"), (2, "2")], "2").enabled(false)));
    assert!(at.row("rings").off && at.clicked("rings").is_empty());
    assert_eq!(at.told(Event::Choose(at.id("days"), 0)), []);
    assert_eq!(at.set_of("rings"), Set::Switch(false));
}

#[test]
fn a_text_is_told_once_the_person_is_done_with_it() {
    let mut at = At::new(page());
    let id = at.id("name");
    at.typed("name", "Ech");
    at.comes(page());
    assert_eq!(at.holds("name").0, "Ech", "a page that comes meanwhile leaves it");
    at.typed("name", "Echo 2");
    assert_eq!(at.told(Event::Enter(id)), [text("name", "Echo 2")]);
    assert_eq!(at.told(Event::Blur(id)), [], "it was told");
    at.typed("name", "x");
    assert_eq!((at.told(Event::Escape(id)), at.holds("name").0.as_str()), (vec![], "Echo 2"));
    assert!(at.own.event(&Event::Escape(id)).is_none(), "the second one leaves the page");
    at.typed("name", "Echo 3");
    assert_eq!(at.told(Event::Blur(id)), [text("name", "Echo 3")]);
    at.typed("name", "Echo 4");
    assert_eq!(sets(at.own.commit_all()), [text("name", "Echo 4")], "another plug-in is about to show");
    assert!(at.own.commit_all().is_empty());
}

#[test]
fn a_secret_is_not_shown_again_and_only_the_cross_takes_it_away() {
    let mut at = At::new(page());
    at.clicked("account");
    let id = at.id("key");
    assert_eq!(at.holds("key"), (String::new(), text::FILLED.to_string(), true));
    at.typed("key", "key-2");
    assert_eq!(at.told(Event::Enter(id)), [text("key", "key-2")]);
    assert_eq!(at.holds("key"), (String::new(), text::FILLED.to_string(), true));
    at.typed("key", "k");
    at.typed("key", "");
    assert_eq!(at.told(Event::Blur(id)), [], "an empty field is not a wish to have none");
    assert_eq!(at.told(Event::Press(id, 0)), [text("key", "")]);
    assert_eq!(at.holds("key"), (String::new(), "key-…".to_string(), false));
}

/// What the plug-in says is wrong stands under the row's own card, until the row is set again.
#[test]
fn what_is_wrong_stands_by_its_row() {
    let mut at = At::new(Page { trouble: Some(Trouble { row: "name".into(), text: "名称不能是空的".into() }), ..page() });
    assert_eq!((at.groups()[2].warns.as_str(), at.warns().len()), ("名称不能是空的", 1));
    at.typed("name", "E");
    at.told(Event::Enter(at.id("name")));
    assert_eq!(at.warns(), Vec::<String>::new());
}

/// While the settings open again the last ones show, and are set once the plug-in hears of it: nothing is lost with a page
/// that is left before, and no button does what the next page asks about first.
#[test]
fn nothing_is_set_before_the_plug_in_can_hear_it() {
    let mut at = At::new(page());
    at.own.follow(Some("other"), &at.now);
    assert!(at.own.items(&at.now, &with_settings(), false, None).is_empty(), "another is looked at");
    at.now.own = Some(("echo".into(), OwnNow::Coming));
    at.follow();
    assert_eq!(at.groups().len(), 4, "as they were");
    let off = |at: &At| ["rings", "days", "room", "language", "play", "name", "clear"].map(|id| at.row(id).off);
    assert_eq!((off(&at), at.row("account").off, at.row("editor").off), ([true; 7], false, false), "what only leads on does");
    assert_eq!((at.clicked("rings"), at.set_of("rings"), at.clicked("clear"), at.own.sheet(None).is_none()), (vec![], Set::Switch(true), vec![], true));
    at.comes(page());
    assert_eq!((off(&at), at.clicked("rings")), ([false; 7], vec![("rings".into(), Value::On(false))]));
    // They open anew while a text is typed and a button asks.
    at.typed("name", "Echo 2");
    at.own.event(&Event::Click(at.id("clear")));
    at.now.own = Some(("echo".into(), OwnNow::Coming));
    at.follow();
    assert_eq!((at.own.commit_all().len(), at.own.sheet(None).is_none(), at.holds("name").0.as_str()), (0, true, "Echo 2"));
    at.comes(page());
    assert_eq!(sets(at.own.commit_all()), [text("name", "Echo 2")]);
}

/// What was typed in a row is not told as the secret, or the text, that the row became meanwhile.
#[test]
fn what_is_typed_does_not_become_another_kind_of_text() {
    let plain: fn() -> Page = || Page::new().group(Part::new().text("key", "名称", "Echo", ""));
    let secret: fn() -> Page = || Page::new().group(Part::new().secret("key", "密钥", false, "key-…"));
    for (first, then, shows) in [(plain(), secret(), ""), (secret(), plain(), "Echo")] {
        let mut at = At::new(first);
        at.typed("key", "typed");
        at.comes(then);
        assert_eq!((at.own.commit_all().len(), at.holds("key").0.as_str()), (0, shows));
    }
    // Gone for a while, or no text: the window, which may have kept the field, is told to show it anew.
    let epoch = |at: &At| if let Set::Field { field, .. } = at.set_of("key") { if let Item::Field { epoch, .. } = *field { epoch } else { 0 } } else { 0 };
    for (kind, shows) in [(plain, "Echo"), (secret, "")] {
        for without in [Page::new().group(Part::new().toggle("key", "开关", true)), Page::new().group(Part::new().toggle("other", "开关", true))] {
            let mut at = At::new(kind());
            at.typed("key", "typed");
            let before = epoch(&at);
            at.comes(without);
            at.comes(kind());
            assert_eq!((at.own.commit_all().len(), at.holds("key").0.as_str()), (0, shows));
            assert_ne!(epoch(&at), before);
        }
    }
}

#[test]
fn before_the_first_page_and_after_the_process_ended_one_row_says_so() {
    let mut at = At { own: Own::default(), now: PluginsNow { own: None, ..here(page()) } };
    at.follow();
    assert_eq!((at.groups().len(), at.groups()[0].rows[0].title.as_str()), (1, text::LOADING.s()));
    at.comes(page());
    at.clicked("account");
    at.now.own = Some(("echo".into(), OwnNow::Gone("它停了".into())));
    at.follow();
    let row = at.groups().remove(0).rows.remove(0);
    assert_eq!((row.title.as_str(), row.set, at.own.place()), ("它停了", Set::Button { label: text::AGAIN.to_string(), danger: false, busy: false }, None));
    let Some(Did::Acts(acts)) = at.own.event(&Event::Click(row.id)) else { panic!("nothing starts it") };
    assert_eq!(acts, [PluginsAct::Own { id: Some("echo".into()), again: true }]);
}

#[test]
fn a_button_that_asks_first_acts_once_it_was_confirmed() {
    let mut at = At::new(page());
    let clear = at.id("clear");
    for no in [Event::Click(CANCEL), Event::Escape(SHEET)] {
        assert!(matches!(at.own.event(&Event::Click(clear)), Some(Did::Asks(CANCEL))));
        let Some(Sheet::Ask { title, texts, buttons, .. }) = at.own.sheet(None) else { panic!("nothing asks") };
        assert_eq!((title.as_str(), texts, buttons.iter().map(|b| b.label.as_str()).collect::<Vec<_>>()), ("清空", vec![kit::text("不能恢复。")], vec![ft_plugin_store::text::CANCEL.s(), "清空"]));
        assert_eq!((at.told(no), at.own.sheet(None).is_none()), (vec![], true));
    }
    at.own.event(&Event::Click(clear));
    assert_eq!((at.told(Event::Click(DO)), at.own.sheet(None).is_none()), (vec![("clear".into(), Value::Pressed)], true));
    // Another page comes while it asks: the same question stays, one that says something else has to be asked anew.
    at.own.event(&Event::Click(clear));
    at.comes(page());
    assert!(at.own.sheet(None).is_some());
    at.comes(Page::new().group(Part::new().danger("clear", "清空…", "连备份一起清空。", "清空")));
    assert!(at.own.sheet(None).is_none());
    at.comes(page());
    // It is gone from the page while it asks.
    at.own.event(&Event::Click(clear));
    at.comes(Page::new().group(Part::new().toggle("rings", "圆环", true)));
    assert!(at.own.sheet(None).is_none());
}

#[test]
fn a_page_below_the_first_is_gone_to_and_back_from() {
    let mut at = At::new(page());
    at.typed("name", "typed");
    assert!(at.own.bar("echo tool").is_none() && !at.own.step_back());
    assert_eq!(at.clicked("account"), [text("name", "typed")], "the page is left");
    let bar = at.own.bar("echo tool").unwrap();
    assert_eq!((bar.title.as_str(), bar.back, at.own.place(), at.own.comes()), ("密钥", Some((BACK, "echo tool".into())), Some("keys"), Comes::Right));
    assert_eq!(at.groups().len(), 1);
    at.comes(page());
    assert_eq!(at.own.place(), Some("keys"), "a page that comes leaves the person where they are");
    at.typed("key", "key-3");
    assert_eq!(at.told(Event::Click(BACK)), [text("key", "key-3")]);
    assert_eq!((at.own.place(), at.own.comes(), at.groups().len()), (None, Comes::Left, 4));
    at.clicked("account");
    let mut without = page();
    without.pages.clear();
    without.groups.pop();
    at.comes(without);
    assert_eq!((at.own.place(), at.own.comes()), (None, Comes::There), "the plug-in has it no more");
}

#[test]
fn the_row_of_the_panel_says_what_is_typed_there() {
    let at = At::new(page());
    assert_eq!((at.own.opens(at.id("editor")), at.own.opens(at.id("account"))), (Some("edit".into()), None));
}

#[test]
fn keys_are_told_as_the_plug_in_reads_them_or_refused_with_the_reason() {
    let mut at = At::new(page());
    let f8 = Hotkey { shift: true, ..keys(0x77) };
    assert_eq!(sets(at.recorded("next", f8, false).into_iter().collect()), [text("next", "ctrl+alt+shift+f8")]);
    assert!(matches!(at.set_of("next"), Set::Hotkey { keys, .. } if keys == ["Ctrl", "Alt", "Shift", "F8"]));
    let bare = Hotkey { ctrl: false, alt: false, shift: true, win: false, virtual_key: 0x41 };
    let refused = [
        (bare, false, text::NEEDS_HELD.to_string()),
        (keys(0xBA), false, text::NOT_A_KEY.to_string()),
        (keys(0x50), false, "Ctrl+Alt+P 已经用于「播放」。".to_string()),
        (keys(0x51), true, "Ctrl+Alt+Q 已被 FinalTools 使用。".to_string()),
    ];
    for (pressed, taken, why) in refused {
        assert_eq!((at.recorded("next", pressed, taken), at.warns()), (None, vec![why]));
    }
    assert_eq!(at.told(Event::Press(at.id("next"), 0)), [text("next", "")]);
    assert_eq!((at.warns(), at.own.recorded(keys(0x51), false)), (vec![], None), "nothing records");
}

/// Every key that is told is one the plug-in may be told, and is told apart from the others.
#[test]
fn each_key_has_one_name() {
    let mut named: Vec<String> = (0..=0xFFu16).filter_map(|vk| written(keys(vk))).collect();
    assert_eq!(named.len(), 10 + 26 + 24 + NAMED.len());
    named.sort();
    named.dedup();
    assert_eq!(named.len(), 10 + 26 + 24 + NAMED.len());
    assert_eq!((caps("ctrl+pageup"), caps("win+f12"), caps("")), (vec!["Ctrl".into(), "PageUp".into()], vec!["Win".into(), "F12".into()], Vec::<String>::new()));
}

#[test]
fn they_open_for_the_one_that_is_looked_at_and_may_run() {
    let chosen = with_settings();
    let mut n = PluginsNow { own: None, ..here(page()) };
    assert_eq!(wanted(&n, Some(&chosen)).as_deref(), Some("echo"));
    for p in [InstalledNow { settings: false, ..with_settings() }, InstalledNow { may_run: false, ..with_settings() }, InstalledNow { enabled: Some(false), ..with_settings() }] {
        assert_eq!(wanted(&n, Some(&p)), None);
    }
    assert!(!left_open(&n, None));
    n.own = Some(("echo".into(), OwnNow::Coming));
    assert_eq!((wanted(&n, Some(&chosen)), left_open(&n, Some(&chosen)), left_open(&n, None)), (None, false, true));
    assert!(left_open(&n, Some(&InstalledNow { enabled: Some(false), ..with_settings() })), "it was switched off meanwhile");
}
