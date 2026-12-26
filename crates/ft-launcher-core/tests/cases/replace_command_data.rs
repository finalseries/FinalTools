//! 04-preferences' import in the session (REQ-434, D3): `Command::ReplaceCommandData` replaces the user items, the
//! aliases and the pinned list whole, and keeps recents and usage history, a dropped user item's included.

use std::collections::BTreeMap;
use std::sync::Arc;

use ft_launcher_core::catalog::{CatalogBuilder, EntryKey, ScanOutcome, SOURCES};
use ft_launcher_core::placement::{Dpi, MonitorInfo, PlaceInput, RectPx};
use ft_launcher_core::session::{Command, Effect, Event, Pick, Section, Session};
use ft_launcher_core::settings::Settings;
use ft_launcher_core::user::{UserData, UserItem};

const AT: PlaceInput = PlaceInput { pointer_monitor: 0, foreground_monitor: 0 };

fn monitors() -> Vec<MonitorInfo> {
    let b = RectPx { left: 0, top: 0, right: 1920, bottom: 1080 };
    vec![MonitorInfo { primary: true, bounds: b, work: RectPx { bottom: 1032, ..b }, dpi: Dpi(96) }]
}

fn session(user: UserData) -> Session {
    let mut s = Session::new(Settings::default(), user, monitors());
    let mut b = CatalogBuilder::new();
    for src in SOURCES {
        b.apply(src, ScanOutcome::Ok(Vec::new()));
    }
    s.handle(1, Event::CatalogReady(Arc::new(b.build())));
    s.handle(2, Event::Hotkey { focused: false, at: AT });
    s
}

fn names(s: &Session, section: Option<Section>) -> Vec<String> {
    s.view()
        .picks()
        .filter_map(|(_, p)| match p {
            Pick::Entry(e) if section.is_none_or(|x| x == e.section) => Some(e.entry.name.display.to_string()),
            _ => None,
        })
        .collect()
}

const OLD: &str = r"C:\Old\Beta.exe";
const NEW: &str = r"C:\New\Alpha.exe";

fn before() -> UserData {
    let mut u = UserData::default();
    u.add_user_item(OLD, false);
    let b = EntryKey::for_user_item(OLD);
    u.record_open(Some("beta"), &b);
    u.record_open(Some("beta"), &b);
    u.set_aliases(&b, vec!["bb".to_string()]);
    u.pin(&b);
    u
}

#[test]
fn an_import_replaces_the_command_data_and_keeps_usage() {
    let mut s = session(before());
    let old = before();
    let a = EntryKey::for_user_item(NEW);
    let effects = s.handle(
        3,
        Event::Command(Command::ReplaceCommandData {
            user_items: vec![UserItem { path: NEW.to_string(), is_dir: false }],
            aliases: BTreeMap::from([(a.clone(), vec!["zb".to_string()])]),
            pinned: vec![a.clone()],
        }),
    );
    assert!(effects.contains(&Effect::SaveUserData));
    let u = s.user();
    assert_eq!(u.user_items, vec![UserItem { path: NEW.to_string(), is_dir: false }]);
    assert_eq!(u.aliases, BTreeMap::from([(a.clone(), vec!["zb".to_string()])]));
    assert_eq!(u.pinned, vec![a]);
    // D3: the dropped item's usage history and the recents stay.
    assert_eq!(u.history, old.history);
    assert_eq!(u.recents, old.recents);
    // At once: the new item is pinned and found by its alias; the old one is gone from both.
    assert_eq!(names(&s, Some(Section::Pinned)), vec!["Alpha.exe".to_string()]);
    s.handle(4, Event::TextChanged("zb".into()));
    assert_eq!(names(&s, None), vec!["Alpha.exe".to_string()]);
    s.handle(5, Event::TextChanged("bb".into()));
    assert!(names(&s, None).is_empty(), "the old alias went with the old data");
}

#[test]
fn the_same_item_imported_back_finds_its_usage_again() {
    let mut s = session(before());
    let b = EntryKey::for_user_item(OLD);
    s.handle(3, Event::Command(Command::ReplaceCommandData { user_items: Vec::new(), aliases: BTreeMap::new(), pinned: Vec::new() }));
    assert!(s.user().user_items.is_empty());
    assert_eq!(s.user().history.total(&b), 2, "kept while the item is gone");
    s.handle(4, Event::Command(Command::ReplaceCommandData { user_items: vec![UserItem { path: OLD.to_string(), is_dir: false }], aliases: BTreeMap::new(), pinned: Vec::new() }));
    assert_eq!(s.user().history.learned("beta", &b).0, 2, "learned again for its query");
}
