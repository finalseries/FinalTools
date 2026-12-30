//! Notes in the result area (11's REQ-1131, REQ-1138; 03's REQ-301) and save as note (11's REQ-1104; K-1114, K-1115,
//! K-1117). The host finds the notes: the session asks for them by [`Session::notes_wanted`].

use ft_actions_core::offer::ContentAction;
use ft_actions_core::registry::ContentKind;
use ft_launcher_core::catalog::{CatalogBuilder, ScanOutcome, SOURCES};
use ft_launcher_core::persist::encode_user_data;
use ft_launcher_core::placement::{Dpi, MonitorInfo, PlaceInput, RectPx};
use ft_launcher_core::session::{
    Action, ActionOutcome, ActionSettings, Attachment, Command, Copied, Effect, Event, Failure, Key, Line, NoteRow, Notice, Pick, Section, Session,
    Status, MAX_NOTES,
};
use ft_launcher_core::settings::Settings;
use ft_launcher_core::user::UserData;

const AT: PlaceInput = PlaceInput { pointer_monitor: 0, foreground_monitor: 0 };
const SEARCH: &str = "用Google搜索";
const SAVE: &str = "存为笔记";

struct H {
    s: Session,
    now: u64,
}

fn row(n: u8) -> NoteRow {
    NoteRow { note: [n; 16], name: format!("笔记{n}"), name_marks: Vec::new(), text: "要买牛奶".into(), text_marks: vec![2, 3] }
}

impl H {
    /// A hidden session with every source scanned and these user items.
    fn hidden(settings: Settings, actions: ActionSettings, items: &[&str]) -> H {
        let b = RectPx { left: 0, top: 0, right: 1920, bottom: 1080 };
        let monitors = vec![MonitorInfo { primary: true, bounds: b, work: RectPx { bottom: 1032, ..b }, dpi: Dpi(96) }];
        let mut h = H { s: Session::with_actions(settings, UserData::default(), monitors, actions), now: 0 };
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

    fn new(items: &[&str]) -> H {
        let mut h = H::hidden(Settings::default(), ActionSettings::default(), items);
        h.summon();
        h
    }

    fn summon(&mut self) {
        self.ev(Event::Hotkey { focused: false, at: AT });
    }

    /// A summon right after `text` was copied.
    fn summon_with(&mut self, text: &str) {
        assert!(self.s.may_bring_in());
        self.ev(Event::LastCopy(Copied { age_ms: 100, content: Attachment::text(text.to_string()) }));
        self.summon();
    }

    fn ev(&mut self, e: Event) -> Vec<Effect> {
        self.now += 1;
        self.s.handle(self.now, e)
    }

    fn key(&mut self, key: Key) -> Vec<Effect> {
        self.ev(Event::Key { key, composing: false })
    }

    /// Types `text`, and gives the notes as the host does when they are asked for.
    fn type_with(&mut self, text: &str, notes: &[u8]) {
        self.ev(Event::TextChanged(text.into()));
        self.find(notes);
    }

    fn find(&mut self, notes: &[u8]) {
        if let Some(text) = self.s.notes_wanted().map(str::to_string) {
            self.ev(Event::NotesFound { text, notes: notes.iter().map(|n| row(*n)).collect() });
        }
    }

    fn picks(&self) -> Vec<String> {
        self.s.view().picks().map(|(_, p)| shown(p)).collect()
    }

    fn selected(&self) -> Option<String> {
        let v = self.s.view();
        v.selected.and_then(|n| v.pick(n)).map(shown)
    }

    fn pick(&self, name: &str) -> usize {
        self.picks().iter().position(|p| p == name).unwrap_or_else(|| panic!("{name} in {:?}", self.picks()))
    }

    /// Runs save as note by a click; the ticket and the text.
    fn save(&mut self) -> (u64, String) {
        let n = self.pick(SAVE);
        let fx = self.ev(Event::RowClicked(n));
        saved(&fx)
    }
}

fn shown(p: Pick<'_>) -> String {
    match p {
        Pick::Entry(r) => r.entry.name.display.to_string(),
        Pick::Extension(r) => r.extension.display.to_string(),
        Pick::Note(n) => n.name.clone(),
        Pick::File(f) => f.name.clone(),
        Pick::MoreFiles => "显示更多文件".into(),
        Pick::Shot(_) | Pick::MoreShots(_) | Pick::ReadAnswer(_) => unreachable!("nothing of 15 is looked for here"),
        Pick::Action(a) => a.action.display().into_owned(),
    }
}

fn saved(fx: &[Effect]) -> (u64, String) {
    fx.iter()
        .find_map(|e| match e {
            Effect::Run { ticket, action: Action::Content(ContentAction::SaveAsNote(s)) } => Some((*ticket, s.text().to_string())),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the text is saved: {fx:?}"))
}

fn off(kinds: &[ContentKind]) -> ActionSettings {
    let mut s = ActionSettings::default();
    for k in kinds {
        s.disabled.insert((*k).into());
    }
    s
}

/// 03's REQ-301: the entries, the recognized actions, the notes, the web searches, save as note.
#[test]
fn notes_stand_between_the_recognized_actions_and_the_web_searches() {
    let mut h = H::new(&[r"D:\docs\readme.txt"]);
    h.type_with("readme.txt", &[1, 2]);
    assert_eq!(h.picks(), ["readme.txt", "打开网址", "笔记1", "笔记2", SEARCH, SAVE]);
    assert_eq!(h.selected().as_deref(), Some("readme.txt"), "an entry comes before a note");
    let v = h.s.view();
    assert_eq!(v.lines[1..4], [Line::Action(0), Line::Note(0), Line::Note(1)]);
    let sections: Vec<Section> = v.actions.iter().map(|a| a.section).collect();
    assert_eq!(sections, [Section::Recognized, Section::WebSearch, Section::SaveNote]);
    // With neither a web search nor save as note they are the last.
    let mut h = H::hidden(Settings::default(), off(&[ContentKind::WebSearch, ContentKind::SaveAsNote]), &[]);
    h.summon();
    h.type_with("牛奶", &[1]);
    assert_eq!(h.picks(), ["笔记1"]);
}

/// REQ-1131: with no entry and no action that matches, the first note is highlighted.
#[test]
fn the_first_note_is_the_default_with_nothing_before_it() {
    let mut h = H::new(&[]);
    h.type_with("牛奶", &[1, 2]);
    assert_eq!(h.picks(), ["笔记1", "笔记2", SEARCH, SAVE]);
    assert_eq!(h.selected().as_deref(), Some("笔记1"));
}

#[test]
fn at_most_three_notes_show() {
    let mut h = H::new(&[]);
    h.type_with("牛奶", &[1, 2, 3, 4, 5]);
    assert_eq!(h.s.view().notes.len(), MAX_NOTES);
    assert_eq!(h.picks(), ["笔记1", "笔记2", "笔记3", SEARCH, SAVE]);
}

/// REQ-1131, REQ-1138: asked for once a text, and only where they would show.
#[test]
fn notes_are_asked_for_when_they_would_show() {
    let mut h = H::hidden(Settings::default(), ActionSettings::default(), &[]);
    assert_eq!(h.s.notes_wanted(), None, "hidden");
    h.summon();
    assert_eq!(h.s.notes_wanted(), None, "no text");
    h.ev(Event::TextChanged("  ".into()));
    assert_eq!(h.s.notes_wanted(), None, "blank");
    h.ev(Event::TextChanged("牛奶".into()));
    assert_eq!(h.s.notes_wanted(), Some("牛奶"));
    h.find(&[]);
    assert_eq!(h.s.notes_wanted(), None, "none is an answer too");
    h.ev(Event::NotesChanged);
    assert_eq!(h.s.notes_wanted(), Some("牛奶"), "other notes are there now");
    h.find(&[1]);
    assert_eq!(h.selected().as_deref(), Some("笔记1"));
    h.ev(Event::TextChanged("牛".into()));
    assert_eq!(h.picks(), [SEARCH, SAVE], "what was found for another text does not show");
    assert_eq!(h.s.notes_wanted(), Some("牛"));
}

/// K-1115.
#[test]
fn switched_off_no_note_shows() {
    let settings = Settings { show_notes: false, ..Settings::default() };
    let mut h = H::hidden(settings, ActionSettings::default(), &[]);
    h.summon();
    h.ev(Event::TextChanged("牛奶".into()));
    assert_eq!(h.s.notes_wanted(), None);
    h.ev(Event::NotesFound { text: "牛奶".into(), notes: vec![row(1)] });
    assert_eq!(h.picks(), [SEARCH, SAVE]);
}

/// REQ-1131: only without an attachment.
#[test]
fn with_an_attachment_no_note_shows() {
    let mut h = H::hidden(Settings::default(), ActionSettings::default(), &[]);
    h.summon_with("hello");
    h.ev(Event::TextChanged("牛奶".into()));
    assert_eq!(h.s.notes_wanted(), None);
    h.ev(Event::NotesFound { text: "牛奶".into(), notes: vec![row(1)] });
    assert!(h.s.view().notes.is_empty());
}

/// REQ-1131: Enter and a click open it; the launcher hides when the notes' window is there, as for a tool.
#[test]
fn enter_and_a_click_open_the_note() {
    let mut h = H::new(&[]);
    h.type_with("牛奶", &[1, 2]);
    let opened = |n: u8| Effect::OpenNote { note: [n; 16], text: "牛奶".into() };
    assert_eq!(h.key(Key::Enter), [opened(1)]);
    let second = h.pick("笔记2");
    assert!(h.ev(Event::RowClicked(second)).contains(&opened(2)));
    assert_eq!(h.ev(Event::ToolOpened { hand_back: false }), [Effect::Hide { restore_previous: false }]);
    assert!(h.s.view().notes.is_empty(), "no text of a note stays");
}

/// Also when they are to be found again at that moment.
#[test]
fn no_note_stays_in_the_hidden_window() {
    let mut h = H::new(&[]);
    h.type_with("牛奶", &[1]);
    h.ev(Event::NotesChanged);
    assert_eq!(h.ev(Event::Deactivated), [Effect::Hide { restore_previous: false }]);
    assert!(h.s.view().notes.is_empty());
}

/// REQ-1131: the menu has 打开 alone, which the host shows.
#[test]
fn the_menu_of_a_note_opens_it() {
    let mut h = H::new(&[]);
    h.type_with("牛奶", &[1, 2]);
    let second = h.pick("笔记2");
    let fx = h.ev(Event::RowMenu(second));
    assert!(fx.contains(&Effect::ShowNoteMenu { note: [2; 16] }), "{fx:?}");
    assert!(!fx.iter().any(|e| matches!(e, Effect::ShowMenu { .. })));
    assert_eq!(h.selected().as_deref(), Some("笔记2"));
    assert_eq!(h.ev(Event::NoteMenuChosen([2; 16])), [Effect::OpenNote { note: [2; 16], text: "牛奶".into() }]);
    assert!(h.ev(Event::NoteMenuChosen([9; 16])).is_empty(), "gone meanwhile");
}

#[test]
fn a_moved_note_keeps_the_selection_and_menu_choice() {
    let mut h = H::new(&[r"D:\docs\牛奶.txt"]);
    h.type_with("牛奶", &[1, 2]);
    let second = h.pick("笔记2");
    h.ev(Event::RowMenu(second));
    h.ev(Event::NotesChanged);
    h.find(&[2, 1]);
    assert_ne!(h.pick("笔记2"), second);
    assert_eq!(h.selected().as_deref(), Some("笔记2"));
    assert_eq!(h.ev(Event::NoteMenuChosen([2; 16])), [Effect::OpenNote { note: [2; 16], text: "牛奶".into() }]);
}

/// 11's 1.3: never pinned, recent or learned.
#[test]
fn a_note_is_not_pinned_and_leaves_nothing_behind() {
    let mut h = H::new(&[r"D:\docs\readme.txt"]);
    let before = encode_user_data(h.s.user());
    h.type_with("牛奶", &[1]);
    assert!(h.s.view().pick(0).is_some_and(|p| p.pin_key().is_none()));
    h.ev(Event::PinToggled);
    h.key(Key::Enter);
    h.ev(Event::ToolOpened { hand_back: false });
    assert_eq!(encode_user_data(h.s.user()), before);
}

/// The first pick stays the selected one when notes come, and a pick that the person went to stays theirs.
#[test]
fn late_notes_do_not_move_the_choice() {
    let mut h = H::new(&[]);
    h.ev(Event::TextChanged("牛奶".into()));
    assert_eq!(h.selected().as_deref(), Some(SEARCH));
    h.find(&[1]);
    assert_eq!(h.selected().as_deref(), Some("笔记1"));
    h.ev(Event::NotesChanged);
    h.key(Key::Down);
    h.key(Key::Down);
    assert_eq!(h.selected().as_deref(), Some(SAVE));
    h.find(&[2, 1]);
    assert_eq!(h.selected().as_deref(), Some(SAVE));
    assert_eq!(h.picks(), ["笔记2", "笔记1", SEARCH, SAVE]);
}

/// K-1114: the launcher hides first; saved is said when it is, and nothing of the text stays.
#[test]
fn a_text_is_saved_as_a_note() {
    let mut h = H::hidden(Settings::default(), ActionSettings::default(), &[]);
    h.summon_with("hello\r\n  world");
    let n = h.pick(SAVE);
    let fx = h.ev(Event::RowClicked(n));
    assert_eq!(fx[0], Effect::Hide { restore_previous: true });
    let (ticket, text) = saved(&fx);
    assert_eq!(text, "hello\r\n  world");
    assert_eq!(h.ev(Event::ActionFinished { ticket, outcome: ActionOutcome::Done }), [Effect::Notify(Notice::NoteSaved)]);
}

#[test]
fn a_text_that_was_not_saved_is_told_without_the_text() {
    let mut h = H::new(&[]);
    h.type_with("  买牛奶 ", &[]);
    let (ticket, text) = h.save();
    assert_eq!(text, "  买牛奶 ", "as it is");
    let failure = Failure::Refused;
    let fx = h.ev(Event::ActionFinished { ticket, outcome: ActionOutcome::Failed(failure) });
    assert_eq!(fx, [Effect::Notify(Notice::AttachedFailed { kind: ContentKind::SaveAsNote, engine: None, failure })]);
}

/// REQ-1104: never the default, unless it is the only result; not for blank text.
#[test]
fn saving_is_the_default_only_when_alone() {
    let mut h = H::hidden(Settings::default(), off(&[ContentKind::WebSearch]), &[r"D:\docs\readme.txt"]);
    h.summon();
    h.type_with("牛奶", &[1]);
    assert_eq!(h.selected().as_deref(), Some("笔记1"));
    h.type_with("无", &[]);
    assert_eq!((h.picks(), h.selected()), (vec![SAVE.to_string()], Some(SAVE.to_string())));
    h.type_with(" ", &[]);
    assert!(!h.picks().contains(&SAVE.to_string()));
}

/// K-1117.
#[test]
fn with_attached_text_saving_is_last_and_is_found_by_its_name() {
    let mut h = H::hidden(Settings::default(), ActionSettings::default(), &[]);
    h.summon_with("hello");
    assert_eq!(h.picks(), [SEARCH, SAVE]);
    assert_eq!(h.selected().as_deref(), Some(SEARCH));
    h.ev(Event::TextChanged(SAVE.into()));
    assert_eq!(h.selected().as_deref(), Some(SAVE));
    assert_eq!(saved(&h.key(Key::Enter)).1, "hello");
}

/// Text that nothing matches still says so.
#[test]
fn no_note_is_no_line() {
    let mut h = H::hidden(Settings::default(), off(&[ContentKind::WebSearch, ContentKind::SaveAsNote]), &[]);
    h.summon();
    h.type_with("牛奶", &[]);
    assert!(h.s.view().lines.iter().all(|l| matches!(l, Line::Status(Status::NoMatch { .. }))));
}

/// 11's SAFE-1105.
#[test]
fn a_note_does_not_print_its_text() {
    let printed = format!("{:?}", row(1));
    assert!(!printed.contains("牛奶") && !printed.contains("笔记"), "{printed}");
}
