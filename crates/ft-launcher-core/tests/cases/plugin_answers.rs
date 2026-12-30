//! The plug-ins' answers above the result lines (08-plugins): the host asks, and keeps the rows, their selection and
//! whether they were seen. Here is what it goes by: when to ask, what a key is for that it hands on to the session, and
//! what is left once a panel opened from one.

use ft_actions_core::registry::ContentKind;
use ft_launcher_core::catalog::{CatalogBuilder, EntryKey, ScanOutcome, SOURCES};
use ft_launcher_core::placement::{Dpi, MonitorInfo, PlaceInput, RectPx};
use ft_launcher_core::session::{Action, ActionSettings, Attachment, Command, Copied, Effect, Event, Key, Section, Session};
use ft_launcher_core::settings::Settings;
use ft_launcher_core::user::UserData;

const AT: PlaceInput = PlaceInput { pointer_monitor: 0, foreground_monitor: 0 };

struct H {
    s: Session,
    now: u64,
}

impl H {
    /// A hidden session with these user items, on a monitor this high.
    fn new(items: &[&str], high: i32) -> H {
        let b = RectPx { left: 0, top: 0, right: 1920, bottom: high };
        let monitors = vec![MonitorInfo { primary: true, bounds: b, work: b, dpi: Dpi(96) }];
        let mut h = H { s: Session::with_actions(Settings::default(), UserData::default(), monitors, ActionSettings::default()), now: 0 };
        let mut b = CatalogBuilder::new();
        for src in SOURCES {
            b.apply(src, ScanOutcome::Ok(Vec::new()));
        }
        h.ev(Event::CatalogReady(std::sync::Arc::new(b.build())));
        for p in items {
            h.ev(Event::Command(Command::AddUserItem { path: (*p).into(), is_dir: false }));
        }
        h
    }

    /// Shown with this text just copied.
    fn attached(text: &str) -> H {
        let mut h = H::new(&[], 1080);
        h.ev(Event::LastCopy(Copied { age_ms: 0, content: Attachment::text(text.into()) }));
        h.summon();
        h
    }

    fn ev(&mut self, e: Event) -> Vec<Effect> {
        self.now += 1;
        self.s.handle(self.now, e)
    }

    fn summon(&mut self) -> Vec<Effect> {
        self.ev(Event::Hotkey { focused: false, at: AT })
    }

    fn key(&mut self, key: Key) -> Vec<Effect> {
        self.ev(Event::KeyMade { key, composing: false, held: false, made: 100 })
    }

    /// The attached text the plug-ins are asked about: nothing is typed, and no confirm step is over it.
    fn asked_about(&self) -> Option<&str> {
        let bare = self.s.visible() && self.s.text().is_empty() && self.s.confirm().is_none();
        self.s.attachment().filter(|_| bare)?.as_text()
    }

    /// Whether an entry, a named action or something recognized goes by the typed text.
    fn matched(&self) -> bool {
        let v = self.s.view();
        !v.rows.is_empty() || !v.extensions.is_empty() || v.actions.iter().any(|a| matches!(a.section, Section::Results | Section::Recognized))
    }
}

#[test]
fn the_session_tells_when_to_ask_about_what_is_attached() {
    let mut h = H::attached("serendipity");
    assert_eq!(h.asked_about(), Some("serendipity"));
    h.ev(Event::TextChanged("s".into()));
    assert_eq!(h.asked_about(), None);
    h.ev(Event::TextChanged(String::new()));
    assert_eq!(h.asked_about(), Some("serendipity"));

    let hotkey = h.s.settings().hotkey;
    h.ev(Event::CommandHotkey { key: EntryKey::for_named(ft_actions_core::registry::Named::ClearUsageHistory), hotkey, at: AT });
    assert_eq!(h.asked_about(), None, "a confirm step");
    h.key(Key::Escape);
    assert_eq!(h.asked_about(), Some("serendipity"));
    h.ev(Event::Deactivated);
    assert_eq!(h.asked_about(), None);
}

/// Web searches and save as note are there for any text, and are no match.
#[test]
fn the_view_tells_what_goes_by_the_typed_text() {
    let mut h = H::new(&[r"D:\code.exe"], 1080);
    h.summon();
    for (text, matched) in [
        ("code", true),
        ("notes", true),
        ("https://example.com", true),
        (r"C:\Windows", true),
        ("serendipity", false),
        ("take off", false),
    ] {
        h.ev(Event::TextChanged(text.into()));
        assert_eq!(h.matched(), matched, "{text}");
        assert!(h.s.view().pick_count() > 0, "{text}");
    }
}

/// A row of the host's that comes over the lines leaves the session's selection where it was, also where it has to
/// scroll for it: Enter made before that row was seen is handed on, and opens what was selected then.
#[test]
fn a_row_of_the_hosts_leaves_what_enter_opens() {
    let mut h = H::attached("serendipity");
    h.s.set_reserved_lines(1);
    let ran = h.key(Key::Enter).into_iter().find_map(|e| if let Effect::Run { action: Action::Content(c), .. } = e { Some(c.kind()) } else { None });
    assert_eq!(ran, Some(ContentKind::WebSearch));

    let items: Vec<String> = (0..12).map(|n| format!(r"D:\love {n}.txt")).collect();
    let mut h = H::new(&items.iter().map(String::as_str).collect::<Vec<_>>(), 300);
    h.summon();
    h.ev(Event::TextChanged("love".into()));
    let all = h.s.session_lines();
    assert!(all > 1 && all < 12, "{all}");
    for _ in 1..all {
        h.key(Key::Down);
    }
    let (picked, top) = (h.s.view().selected, h.s.view().top);
    h.s.set_reserved_lines(1);
    assert_eq!((h.s.view().selected, h.s.view().top), (picked, top + 1));
    assert!(h.key(Key::Enter).iter().any(|e| matches!(e, Effect::Launch { .. })));
    assert_eq!(h.s.view().selected, picked);
}

/// A panel opened from what is attached takes it along, as Backspace on the empty box takes it away. One Esc, which has
/// no text to clear then, hides the window and gives the focus back, and nothing of it is there the next time.
#[test]
fn a_panel_takes_what_is_attached_along_and_one_esc_hides_all() {
    let mut h = H::attached("serendipity");
    h.ev(Event::Key { key: Key::Backspace, composing: false });
    assert!(h.s.visible() && h.s.attachment().is_none());
    assert_eq!(h.ev(Event::Key { key: Key::Escape, composing: false }), [Effect::Hide { restore_previous: true }]);
    h.summon();
    assert!(h.s.attachment().is_none() && h.s.text().is_empty());
}

/// Where a plug-in gives a text back, the window goes at once, whatever was typed to open the plug-in.
#[test]
fn the_window_gives_the_focus_back_with_text_in_the_box() {
    let mut h = H::new(&[], 1080);
    h.summon();
    h.ev(Event::TextChanged("fy love".into()));
    assert_eq!(h.ev(Event::ToolOpened { hand_back: true }), [Effect::Hide { restore_previous: true }]);
}
