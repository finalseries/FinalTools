//! 04-preferences' disabled commands in the session (REQ-425, K-419, K-420): a disabled entry is in no result, no
//! pinned and no recent area, and everything of it is kept, so enabling it shows it again where it was; an action is
//! disabled through 03's own switch; aliases follow D4.

use std::collections::BTreeSet;
use std::sync::Arc;

use ft_actions_core::registry::{Builtin, Named};
use ft_launcher_core::catalog::{CatalogBuilder, EntryKey, RawItem, RawTarget, ScanOutcome, SourceId, SOURCES};
use ft_launcher_core::placement::{Dpi, MonitorInfo, PlaceInput, RectPx};
use ft_launcher_core::session::{Action, ActionSettings, Command, Effect, Event, Key, LaunchOutcome, MenuItem, Pick, Section, Session};
use ft_launcher_core::settings::Settings;
use ft_launcher_core::user::UserData;

const AT: PlaceInput = PlaceInput { pointer_monitor: 0, foreground_monitor: 0 };

fn monitors() -> Vec<MonitorInfo> {
    let b = RectPx { left: 0, top: 0, right: 1920, bottom: 1080 };
    vec![MonitorInfo { primary: true, bounds: b, work: RectPx { bottom: 1032, ..b }, dpi: Dpi(96) }]
}

fn app(name: &str) -> RawItem {
    RawItem {
        source: SourceId::StartMenuUser,
        file: Some(format!(r"C:\Menu\{name}.lnk")),
        display_name: name.into(),
        target: RawTarget::File { path: format!(r"C:\Apps\{name}.exe"), arguments: String::new(), working_dir: String::new() },
    }
}

struct H {
    s: Session,
    now: u64,
}

impl H {
    fn new(user: UserData, actions: ActionSettings, apps: &[&str]) -> H {
        let mut h = H { s: Session::with_actions(Settings::default(), user, monitors(), actions), now: 1_000 };
        let mut b = CatalogBuilder::new();
        for src in SOURCES {
            let items = if src == SourceId::StartMenuUser { apps.iter().map(|a| app(a)).collect() } else { Vec::new() };
            b.apply(src, ScanOutcome::Ok(items));
        }
        h.ev(Event::CatalogReady(Arc::new(b.build())));
        h.ev(Event::Hotkey { focused: false, at: AT });
        h
    }

    fn ev(&mut self, e: Event) -> Vec<Effect> {
        self.now += 1;
        self.s.handle(self.now, e)
    }

    fn key_of(&self, name: &str) -> EntryKey {
        self.s.entries().items.iter().find(|i| &*i.entry.name.display == name).map(|i| i.entry.key.clone()).expect(name)
    }

    fn type_text(&mut self, text: &str) {
        self.ev(Event::TextChanged(text.into()));
    }

    /// What shows, in display order: an entry by its name, an action by its id.
    fn picks(&self) -> Vec<(String, Section)> {
        self.s
            .view()
            .picks()
            .map(|(_, p)| match p {
                Pick::Action(a) => match &a.action {
                    Action::Named(n) => (format!("action {}", n.row().id), a.section),
                    Action::Content(c) => (format!("content {}", c.kind().row().id), a.section),
                },
                Pick::Entry(e) => (e.entry.name.display.to_string(), e.section),
                Pick::Extension(e) => (e.extension.display.to_string(), e.section),
                Pick::Note(n) => (n.name.clone(), Section::Notes),
                Pick::File(f) => (f.name.clone(), Section::Files),
                Pick::MoreFiles => ("显示更多文件".into(), Section::Files),
                Pick::Shot(_) | Pick::MoreShots(_) | Pick::ReadAnswer(_) => unreachable!("nothing of 15 is looked for here"),
            })
            .collect()
    }

    fn shown(&self, name: &str) -> bool {
        self.picks().iter().any(|(p, _)| p == name)
    }

    fn pinned(&self) -> Vec<String> {
        self.picks().into_iter().filter(|(_, s)| *s == Section::Pinned).map(|(p, _)| p).collect()
    }

    fn disable(&mut self, keys: &[&EntryKey]) -> Vec<Effect> {
        self.ev(Event::DisabledEntries(keys.iter().map(|k| (*k).clone()).collect()))
    }
}

/// K-419 in the session: a pinned app with an alias, disabled, is found neither by its name nor by its alias and is not
/// in the pinned area; enabled again, it is back in its place among the pins and its alias still finds it.
#[test]
fn k419_a_disabled_entry_is_hidden_and_comes_back_in_its_place() {
    let mut h = H::new(UserData::default(), ActionSettings::default(), &["Alpha", "Bravo", "Charlie"]);
    let (a, b, c) = (h.key_of("Alpha"), h.key_of("Bravo"), h.key_of("Charlie"));
    for k in [&b, &a, &c] {
        h.ev(Event::Command(Command::Pin(k.clone())));
    }
    h.ev(Event::Command(Command::AddAlias { key: a.clone(), alias: "zz-first".into() }));
    h.type_text("");
    assert_eq!(h.pinned(), ["Bravo", "Alpha", "Charlie"]);

    let fx = h.disable(&[&a]);
    assert!(fx.contains(&Effect::Redraw), "a shown window is drawn again: {fx:?}");
    assert!(!fx.iter().any(|e| matches!(e, Effect::SaveUserData)), "nothing of the entry's data is saved over: {fx:?}");
    assert_eq!(h.pinned(), ["Bravo", "Charlie"]);
    h.type_text("Alpha");
    assert!(!h.shown("Alpha"), "{:?}", h.picks());
    h.type_text("zz-first");
    assert!(!h.shown("Alpha"), "the alias finds nothing: {:?}", h.picks());
    assert!(h.s.disabled(&a) && !h.s.disabled(&b));
    assert_eq!(h.s.user().pinned, [b.clone(), a.clone(), c.clone()], "the pin and its place are kept");
    assert_eq!(h.s.user().aliases[&a], ["zz-first"], "the alias is kept");

    h.disable(&[]);
    h.type_text("");
    assert_eq!(h.pinned(), ["Bravo", "Alpha", "Charlie"], "back in its place");
    h.type_text("zz-first");
    assert_eq!(h.picks().first().map(|p| p.0.as_str()), Some("Alpha"), "the alias works again");
}

/// REQ-425: a disabled entry is in no recent area, keeps its usage history, and a row shown before the change opens
/// nothing.
#[test]
fn a_disabled_entry_leaves_the_recents_and_keeps_its_history() {
    let mut h = H::new(UserData::default(), ActionSettings::default(), &["Alpha", "Bravo"]);
    let a = h.key_of("Alpha");
    h.type_text("alpha");
    let ticket = match h.ev(Event::KeyMade { key: Key::Enter, composing: false, held: false, made: 0 })[..] {
        [Effect::Hide { .. }, Effect::Launch { ticket, .. }] => ticket,
        ref other => panic!("{other:?}"),
    };
    h.ev(Event::LaunchFinished { ticket, outcome: LaunchOutcome::Started });
    h.ev(Event::Hotkey { focused: false, at: AT });
    h.type_text("");
    assert!(h.picks().contains(&("Alpha".to_string(), Section::Recent)), "{:?}", h.picks());
    h.type_text("alpha");
    assert_eq!(h.picks().first().map(|p| p.0.as_str()), Some("Alpha"));

    h.disable(&[&a]);
    assert!(!h.shown("Alpha"), "the view was rebuilt without the row: {:?}", h.picks());
    h.type_text("");
    assert!(!h.shown("Alpha"), "{:?}", h.picks());
    assert_eq!(h.s.user().recents, std::slice::from_ref(&a), "the recent record stays");
    assert_eq!(h.s.user().history.total(&a), 1, "the usage history stays");
    h.disable(&[]);
    assert!(h.picks().contains(&("Alpha".to_string(), Section::Recent)), "{:?}", h.picks());
}

/// A menu shown before its entry was disabled launches nothing; pinning stays possible.
#[test]
fn a_menu_shown_before_the_change_launches_nothing() {
    let mut h = H::new(UserData::default(), ActionSettings::default(), &["Alpha"]);
    let a = h.key_of("Alpha");
    h.type_text("alpha");
    let row = h.s.view().picks().find(|(_, p)| matches!(p, Pick::Entry(_))).map(|(n, _)| n).unwrap();
    let fx = h.ev(Event::RowMenu(row));
    let items = fx.iter().find_map(|e| if let Effect::ShowMenu { items, .. } = e { Some(items.clone()) } else { None }).expect("a menu");
    assert!(items.contains(&MenuItem::RunAsAdmin));
    h.disable(&[&a]);
    let fx = h.ev(Event::MenuChosen { key: a.clone(), item: MenuItem::RunAsAdmin });
    assert!(!fx.iter().any(|e| matches!(e, Effect::Launch { .. } | Effect::Hide { .. })), "{fx:?}");
    h.ev(Event::Command(Command::Pin(a.clone())));
    assert_eq!(h.s.user().pinned, [a], "a disabled entry can still be pinned from the settings window");
}

/// K-420 in the session: 关机 switched off in 03's settings is not found by its name, and 设置 cannot be switched off.
#[test]
fn k420_a_disabled_action_is_not_found_and_settings_stays() {
    let mut off = ActionSettings::default();
    off.disabled.insert(Builtin::Named(Named::ShutDown));
    off.disabled.insert(Builtin::Named(Named::Settings));
    let mut h = H::new(UserData::default(), ActionSettings::default(), &[]);
    h.type_text("关机");
    assert!(h.shown("action shut-down"), "{:?}", h.picks());
    h.ev(Event::ActionSettingsChanged(off));
    h.type_text("关机");
    assert!(!h.shown("action shut-down"), "{:?}", h.picks());
    assert!(h.s.disabled(&EntryKey::for_named(Named::ShutDown)));
    h.type_text("设置");
    assert!(h.shown("action settings"), "{:?}", h.picks());
    assert!(!h.s.disabled(&EntryKey::for_named(Named::Settings)));
}

/// The same set given again changes nothing and draws nothing.
#[test]
fn the_same_set_again_draws_nothing() {
    let mut h = H::new(UserData::default(), ActionSettings::default(), &["Alpha"]);
    let a = h.key_of("Alpha");
    h.disable(&[&a]);
    assert!(h.disable(&[&a]).is_empty());
    assert_eq!(h.s.disabled_entries(), &BTreeSet::from([a]));
}

/// D4 through the session: an alias equal after folding is not added twice; a rename keeps the place.
#[test]
fn d4_aliases_through_the_session() {
    let mut h = H::new(UserData::default(), ActionSettings::default(), &["Alpha"]);
    let a = h.key_of("Alpha");
    h.ev(Event::Command(Command::AddAlias { key: a.clone(), alias: "Web".into() }));
    h.ev(Event::Command(Command::AddAlias { key: a.clone(), alias: " ＷＥＢ ".into() }));
    assert_eq!(h.s.user().aliases[&a], ["Web"]);
    h.ev(Event::Command(Command::AddAlias { key: a.clone(), alias: "two".into() }));
    h.ev(Event::Command(Command::RenameAlias { key: a.clone(), old: "Web".into(), new: "net".into() }));
    assert_eq!(h.s.user().aliases[&a], ["net", "two"]);
    h.ev(Event::Command(Command::RenameAlias { key: a.clone(), old: "net".into(), new: "TWO".into() }));
    assert_eq!(h.s.user().aliases[&a], ["net", "two"], "refused: equal to the other alias after folding");
    h.type_text("net");
    assert_eq!(h.picks().first().map(|p| p.0.as_str()), Some("Alpha"), "the renamed alias finds it");
}
