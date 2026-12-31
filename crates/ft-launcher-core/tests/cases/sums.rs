//! The result of a sum in the result area (03's 2.9: REQ-338, REQ-346, SAFE-308; K-28, K-35, K-36). What a text comes to is
//! tested where it is worked out: here is where its row stands, what stays when others come, and what Enter on it does.

use ft_actions_core::offer::ContentAction;
use ft_actions_core::registry::{Builtin, ContentKind};
use ft_launcher_core::catalog::{CatalogBuilder, EntryKey, ScanOutcome, SOURCES};
use ft_launcher_core::files::{FilePath, FileRow, MAX_FILES};
use ft_launcher_core::persist::encode_user_data;
use ft_launcher_core::placement::{Dpi, MonitorInfo, PlaceInput, RectPx};
use ft_launcher_core::session::{
    Action, ActionOutcome, ActionSettings, Attachment, Command, Copied, Effect, Event, Extension, Failure, Key, LaunchOutcome, Line, NoteRow, Notice, Pick,
    Section, Session, Status,
};
use ft_launcher_core::settings::{ReadPictures, Settings};
use ft_launcher_core::user::UserData;
use ft_shots_core::index::{Found, Hit};
use ft_shots_core::query::Asked;
use ft_shots_core::{Class, Place};

const AT: PlaceInput = PlaceInput { pointer_monitor: 0, foreground_monitor: 0 };
const SEARCH: &str = "用Google搜索";
const SAVE: &str = "存为笔记";
const MORE: &str = "more";

struct H {
    s: Session,
    now: u64,
    /// The last question for files: its id.
    asked: u64,
}

fn monitors() -> Vec<MonitorInfo> {
    let b = RectPx { left: 0, top: 0, right: 1920, bottom: 1080 };
    vec![MonitorInfo { primary: true, bounds: b, work: RectPx { bottom: 1032, ..b }, dpi: Dpi(96) }]
}

impl H {
    /// A hidden session with every source scanned, these user items and files searched.
    fn from(s: Session, items: &[&str]) -> H {
        let mut h = H { s, now: 0, asked: 0 };
        let mut b = CatalogBuilder::new();
        for src in SOURCES {
            b.apply(src, ScanOutcome::Ok(Vec::new()));
        }
        h.ev(Event::CatalogReady(std::sync::Arc::new(b.build())));
        for p in items {
            h.ev(Event::Command(Command::AddUserItem { path: (*p).into(), is_dir: false }));
        }
        h.ev(Event::FilesOn(true));
        h
    }

    fn hidden(actions: ActionSettings, items: &[&str]) -> H {
        H::from(Session::with_actions(Settings::default(), UserData::default(), monitors(), actions), items)
    }

    fn new(items: &[&str]) -> H {
        let mut h = H::hidden(ActionSettings::default(), items);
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
        let fx = self.s.handle(self.now, e);
        for e in &fx {
            if let Effect::FindFiles { id, limit, .. } = e {
                assert!(*limit < MAX_FILES);
                self.asked = *id;
            }
        }
        fx
    }

    fn type_text(&mut self, text: &str) {
        self.ev(Event::TextChanged(text.into()));
    }

    fn key(&mut self, key: Key) -> Vec<Effect> {
        self.ev(Event::Key { key, composing: false })
    }

    fn notes_come(&mut self, notes: &[u8]) {
        let text = self.s.notes_wanted().expect("the notes are asked for").to_string();
        let row = |n: u8| NoteRow { note: [n; 16], name: format!("笔记{n}"), name_marks: vec![], text: String::new(), text_marks: vec![] };
        self.ev(Event::NotesFound { text, notes: notes.iter().map(|n| row(*n)).collect() });
    }

    fn files_come(&mut self, names: &[&str], total: u64) {
        let path = |n: &str| FilePath(format!(r"D:\文件\{n}").encode_utf16().collect());
        let row = |n: &&str| FileRow { name: (*n).into(), name_marks: vec![], folder: r"D:\文件".into(), is_folder: false, changed: None, path: path(n) };
        self.ev(Event::FilesFound { id: self.asked, total, files: names.iter().map(row).collect() });
    }

    fn picks(&self) -> Vec<String> {
        self.s.view().picks().map(|(_, p)| shown(p)).collect()
    }

    fn selected(&self) -> Option<String> {
        let v = self.s.view();
        v.selected.and_then(|n| v.pick(n)).map(shown)
    }

    /// The results of sums that show.
    fn sums(&self) -> Vec<String> {
        self.s.view().actions.iter().filter_map(|a| sum_of(&a.action)).collect()
    }

    /// The sum's row is the first pick and the first line, selected, and gives way to no plug-in the text only begins.
    fn assert_leads(&self, result: &str) {
        let v = self.s.view();
        assert_eq!(self.picks().first().map(String::as_str), Some(result), "{:?}", self.picks());
        assert!(matches!(v.pick(0), Some(Pick::Action(a)) if a.section == Section::Sum && a.matched.is_none() && a.highlights.is_empty()));
        assert_eq!((v.selected, v.top, v.line_of_pick(0)), (Some(0), 0, Some(0)));
        assert!(v.first_is_settled);
        assert_eq!(self.sums().len(), 1, "one row");
    }
}

fn shown(p: Pick<'_>) -> String {
    match p {
        Pick::Entry(r) => r.entry.name.display.to_string(),
        Pick::Extension(r) => r.extension.display.to_string(),
        Pick::Note(n) => n.name.clone(),
        Pick::File(f) => f.name.clone(),
        Pick::MoreFiles => MORE.into(),
        Pick::Action(a) => a.action.display().into_owned(),
        Pick::Shot(h) => h.name.clone(),
        Pick::MoreShots(_) | Pick::ReadAnswer(_) => unreachable!("no test here has them"),
    }
}

/// What a sum comes to as it is copied.
fn sum_of(a: &Action) -> Option<String> {
    match a {
        Action::Content(ContentAction::Calculate(s)) => Some(s.plain().to_string()),
        _ => None,
    }
}

/// The effects are a hide that gives the focus back, then the run of a sum with this result; its ticket.
fn copied(fx: &[Effect], result: &str) -> u64 {
    let [Effect::Hide { restore_previous: true }, Effect::Run { ticket, action }] = fx else { panic!("{fx:?}") };
    assert_eq!(sum_of(action).as_deref(), Some(result));
    *ticket
}

fn off(kinds: &[ContentKind]) -> ActionSettings {
    let mut s = ActionSettings::default();
    s.disabled.extend(kinds.iter().map(|k| Builtin::from(*k)));
    s
}

/// K-28: the row is the first and the selected one; the web search and save as note follow.
#[test]
fn k28_the_result_is_first_and_selected() {
    let mut h = H::new(&[]);
    h.type_text("128*1.13");
    h.assert_leads("144.64");
    assert_eq!(h.picks(), ["144.64", SEARCH, SAVE]);
    let v = h.s.view();
    assert_eq!(v.lines, [Line::Action(0), Line::SumRest(1), Line::SumRest(2), Line::Action(1), Line::Action(2)]);
    assert_eq!(v.actions.iter().map(|a| a.section).collect::<Vec<_>>(), [Section::Sum, Section::WebSearch, Section::SaveNote]);
    // Every other text is as it was before there was a calculation.
    h.type_text("128");
    assert_eq!((h.picks(), h.s.view().first_is_settled), (vec![SEARCH.to_string(), SAVE.to_string()], false));
}

/// REQ-345: its three lines are one pick, on each of which it is pressed; in a result area of less than four lines it has one.
#[test]
fn it_has_three_lines_where_there_is_room() {
    let work = |bottom| RectPx { left: 0, top: 0, right: 1920, bottom };
    let mut seen = Vec::new();
    for bottom in (100..=480).step_by(20) {
        let screen = MonitorInfo { primary: true, bounds: work(bottom), work: work(bottom), dpi: Dpi(96) };
        for attached in [false, true] {
            let mut h = H::from(Session::with_actions(Settings::default(), UserData::default(), vec![screen], ActionSettings::default()), &[]);
            if attached {
                h.summon_with("12*34");
            } else {
                h.summon();
                h.type_text("12*34");
            }
            let room = h.s.placement().expect("shown").max_lines as usize;
            let v = h.s.view();
            let picks = if room >= 4 { [0, 0, 0, 1, 2] } else { [0, 1, 2, 3, 4] };
            assert_eq!((v.sum_lines(), v.lines.len()), if room >= 4 { (3, 5) } else { (1, 3) }, "{room} lines");
            assert_eq!(((0..v.lines.len()).map(|l| v.pick_at_line(l)).collect::<Vec<_>>(), v.line_of_pick(0)), (picks[..v.lines.len()].iter().map(|p| Some(*p)).collect(), Some(0)), "{room} lines");
            assert_eq!(h.picks(), ["408", SEARCH, SAVE]);
            seen.push(room);
            // To the last one and round to the first: what is selected is in sight, and the first with all of its lines.
            for _ in 0..3 {
                h.key(Key::Down);
                let v = h.s.view();
                let line = v.selected.and_then(|n| v.line_of_pick(n)).expect("a pick");
                assert!(v.top <= line && line < v.top + room.max(1), "{room} lines");
            }
            assert_eq!((h.s.view().selected, h.s.view().top), (Some(0), 0));
        }
    }
    assert!([1, 3, 4, 8].iter().all(|n| seen.contains(n)), "{seen:?}");
}

/// REQ-346, REQ-306: Enter and a click hide, give the focus back and run it.
#[test]
fn k28_enter_and_a_click_copy_it() {
    let mut h = H::new(&[]);
    h.type_text("128*1.13");
    copied(&h.key(Key::Enter), "144.64");
    assert!(!h.s.visible());
    h.summon();
    h.type_text("128*1.13");
    copied(&h.ev(Event::RowClicked(0)), "144.64");
    assert!(h.key(Key::Enter).is_empty(), "hidden");
}

/// REQ-338: above the names that match, also one that was learned for this text, which is still learned and opened below it.
#[test]
fn it_is_above_the_names_that_match() {
    let mut h = H::new(&[r"D:\docs\1+1.txt"]);
    for _ in 0..3 {
        h.type_text("1+1");
        h.assert_leads("2");
        assert_eq!(h.picks(), ["2", "1+1.txt", SEARCH, SAVE]);
        assert_eq!(h.s.view().lines[..4], [Line::Action(0), Line::SumRest(1), Line::SumRest(2), Line::Row(0)]);
        h.key(Key::Down);
        let fx = h.key(Key::Enter);
        let ticket = fx.iter().find_map(|e| if let Effect::Launch { ticket, .. } = e { Some(*ticket) } else { None }).expect("the entry opens");
        h.ev(Event::LaunchFinished { ticket, outcome: LaunchOutcome::Started });
        h.summon();
    }
    assert!(encode_user_data(h.s.user()).contains("1+1"), "learned for the text");
}

/// Notes and files that come later stand under it, and leave it selected.
#[test]
fn what_comes_late_leaves_it_first_and_selected() {
    // With an entry the notes alone are put in place; without one the whole view is built again.
    for items in [&[][..], &[r"D:\docs\1+1.txt"]] {
        let mut h = H::new(items);
        h.type_text("1+1");
        let own = items.iter().map(|_| "1+1.txt");
        let expect = |late: &[&'static str]| -> Vec<&str> { ["2"].into_iter().chain(own.clone()).chain(late.iter().copied()).chain([SEARCH, SAVE]).collect() };
        h.notes_come(&[1, 2]);
        h.assert_leads("2");
        assert_eq!(h.picks(), expect(&["笔记1", "笔记2"]));
        h.ev(Event::NotesChanged);
        h.notes_come(&[2]);
        h.assert_leads("2");
        assert_eq!(h.picks(), expect(&["笔记2"]));
        h.files_come(&["1+1 a.docx", "1+1 b.docx"], 9);
        h.assert_leads("2");
        assert_eq!(h.picks(), expect(&["笔记2", "1+1 a.docx", "1+1 b.docx", MORE]));
        h.ev(Event::NotesChanged);
        h.notes_come(&[1, 2, 3]);
        h.assert_leads("2");
        assert_eq!(h.picks(), expect(&["笔记1", "笔记2", "笔记3", "1+1 a.docx", "1+1 b.docx", MORE]));
        h.ev(Event::FilesChanged);
        h.files_come(&[], 0);
        h.ev(Event::NotesChanged);
        h.notes_come(&[]);
        h.assert_leads("2");
        assert_eq!(h.picks(), expect(&[]));
    }
    // Files first, with neither of the actions that follow them.
    let mut h = H::hidden(off(&[ContentKind::WebSearch, ContentKind::SaveAsNote]), &[]);
    h.summon();
    h.type_text("1+1");
    h.assert_leads("2");
    h.files_come(&["1+1 a.docx"], 1);
    h.notes_come(&[1]);
    h.assert_leads("2");
    assert_eq!(h.picks(), ["2", "笔记1", "1+1 a.docx"]);
}

/// A pick that the person went to stays theirs.
#[test]
fn what_comes_late_leaves_a_choice_by_hand() {
    let mut h = H::new(&[]);
    h.type_text("1+1");
    h.key(Key::Down);
    assert_eq!(h.selected().as_deref(), Some(SEARCH));
    h.notes_come(&[1]);
    h.files_come(&["1+1 a.docx"], 1);
    assert_eq!(h.selected().as_deref(), Some(SEARCH));
    h.key(Key::Up);
    h.key(Key::Up);
    h.key(Key::Up);
    assert_eq!(h.selected().as_deref(), Some("2"));
    h.ev(Event::NotesChanged);
    h.notes_come(&[2, 1]);
    h.assert_leads("2");
}

/// 14's REQ-1418: Enter pressed before the files were on the screen is for the row that was selected then, the same one.
#[test]
fn enter_from_before_the_files_showed_copies_it() {
    let mut h = H::new(&[]);
    h.type_text("1+1");
    h.files_come(&["1+1 a.docx"], 1);
    assert!(h.s.files_unshown().is_some());
    copied(&h.ev(Event::KeyMade { key: Key::Enter, composing: false, held: false, made: 5 }), "2");
}

/// REQ-338: it follows the text, and nothing of the one before stays.
#[test]
fn editing_the_text_replaces_it() {
    let mut h = H::new(&[]);
    let mut typed = |text: &str, result: Option<&str>| {
        h.type_text(text);
        assert_eq!(h.sums(), Vec::from_iter(result), "{text}");
        assert_eq!(h.s.view().first_is_settled, result.is_some(), "{text}");
        assert_eq!(h.s.view().selected, Some(0), "{text}");
        h.key(Key::Down);
    };
    typed("128", None);
    typed("128*", None);
    typed("128*2", Some("256"));
    typed("128*21", Some("2688"));
    typed("128*21=", Some("2688"));
    typed("128*21=x", None);
    typed("128+21", Some("149"));
    typed("hello", None);
    h.type_text("");
    assert!(h.sums().is_empty() && !h.s.view().first_is_settled);
}

/// K-35: switched off while it shows, before a summon, and for what is attached.
#[test]
fn k35_switched_off_it_is_gone() {
    let mut h = H::new(&[]);
    h.type_text("1+1");
    h.assert_leads("2");
    assert_eq!(h.ev(Event::ActionSettingsChanged(off(&[ContentKind::Calculate]))), [Effect::Redraw]);
    assert_eq!((h.picks(), h.s.view().first_is_settled), (vec![SEARCH.to_string(), SAVE.to_string()], false));
    h.ev(Event::ActionSettingsChanged(ActionSettings::default()));
    h.assert_leads("2");

    let mut h = H::hidden(off(&[ContentKind::Calculate]), &[]);
    h.summon_with("12*34");
    assert_eq!(h.picks(), [SEARCH, SAVE]);

    // The others switched off leave it alone.
    let mut h = H::hidden(off(&[ContentKind::WebSearch, ContentKind::SaveAsNote]), &[]);
    h.summon();
    h.type_text("1+1");
    h.assert_leads("2");
    assert_eq!(h.s.view().lines, [Line::Action(0), Line::SumRest(1), Line::SumRest(2)], "and there is no line that says nothing matches");
    h.ev(Event::ActionSettingsChanged(off(&[ContentKind::Calculate, ContentKind::WebSearch, ContentKind::SaveAsNote])));
    assert_eq!(h.s.view().lines, [Line::Status(Status::NoMatch { loading: false })]);
}

/// K-36: first of the actions on what is attached. What runs keeps the kind of the action alone (REQ-307, SAFE-308).
#[test]
fn k36_an_attached_sum_is_first() {
    let mut h = H::hidden(ActionSettings::default(), &[r"D:\docs\readme.txt"]);
    h.summon_with("12*34");
    assert_eq!(h.picks(), ["408", SEARCH, SAVE]);
    assert_eq!(h.selected().as_deref(), Some("408"));
    assert_eq!(h.s.view().actions[0].section, Section::Sum);
    let ticket = copied(&h.key(Key::Enter), "408");
    assert!(!h.s.visible() && h.s.attachment().is_none());
    assert!(h.sums().is_empty(), "nothing of it stays in the hidden window");
    let failure = Failure::ClipboardBusy;
    let fx = h.ev(Event::ActionFinished { ticket, outcome: ActionOutcome::Failed(failure) });
    assert_eq!(fx, [Effect::Notify(Notice::AttachedFailed { kind: ContentKind::Calculate, engine: None, failure })]);
}

/// REQ-302: with something attached what is typed is a name to look for, the calculation's among them, and never a sum.
#[test]
fn with_an_attachment_the_typed_text_is_a_name() {
    let mut h = H::hidden(ActionSettings::default(), &[r"D:\docs\readme.txt"]);
    h.summon_with("12*34");
    for name in ["计算", "calculate", "計算", "jisuan"] {
        h.type_text(name);
        assert_eq!(h.picks(), ["408"], "{name}");
        assert_eq!(h.s.view().actions[0].section, Section::Results);
    }
    h.type_text("readme");
    assert_eq!(h.picks(), ["readme.txt"]);
    h.type_text("1+1");
    assert!(h.sums().is_empty() && !h.s.view().first_is_settled);
    h.type_text("计算");
    let ticket = copied(&h.key(Key::Enter), "408");
    let before = encode_user_data(h.s.user());
    assert!(h.ev(Event::ActionFinished { ticket, outcome: ActionOutcome::Done }).is_empty());
    assert_eq!(encode_user_data(h.s.user()), before, "not learned for the name either");
    // Attached text that is no sum has no calculation to find.
    h.summon_with("hello");
    h.type_text("计算");
    assert!(h.sums().is_empty());
}

/// REQ-302, REQ-338: digits typed beside an attached sum find the entry of that name, not the result.
#[test]
fn an_attached_result_is_no_name() {
    let mut h = H::hidden(ActionSettings::default(), &[r"D:\apps\7-Zip.exe", r"D:\apps\360.exe"]);
    for (sum, typed, name) in [("7*10", "7", "7-Zip.exe"), ("300+60", "360", "360.exe")] {
        h.summon_with(sum);
        h.type_text(typed);
        assert_eq!((h.picks(), h.selected()), (vec![name.to_string()], Some(name.into())));
        h.key(Key::Escape);
        h.key(Key::Escape);
    }
}

/// REQ-305: a content action is never pinned, recent or learned.
#[test]
fn it_is_not_pinned_and_leaves_nothing_behind() {
    let mut h = H::new(&[r"D:\docs\1+1.txt"]);
    let before = encode_user_data(h.s.user());
    h.type_text("1+1");
    assert!(h.s.view().pick(0).is_some_and(|p| p.pin_key().is_none()));
    assert!(h.ev(Event::PinToggled).is_empty());
    h.ev(Event::Command(Command::Pin(EntryKey::new("action|calculate"))));
    let ticket = copied(&h.key(Key::Enter), "2");
    assert!(h.ev(Event::ActionFinished { ticket, outcome: ActionOutcome::Done }).is_empty(), "done, nothing is said");
    assert_eq!(encode_user_data(h.s.user()), before);
    h.summon();
    h.type_text("");
    assert!(h.picks().is_empty(), "{:?}", h.picks());
}

/// A content action has no menu, asked for by the pointer or by the key.
#[test]
fn it_has_no_menu() {
    let mut h = H::new(&[]);
    h.type_text("1+1");
    assert!(h.ev(Event::RowMenu(0)).is_empty());
    assert!(h.ev(Event::RowMenuMade { n: Some(0), made: 5 }).is_empty());
    assert!(h.ev(Event::RowMenuMade { n: None, made: 5 }).is_empty());
    h.assert_leads("2");
}

/// REQ-307: a failure says so once, records nothing, and prints neither the sum nor its result (SAFE-308).
#[test]
fn a_failure_is_told_and_prints_neither_the_sum_nor_its_result() {
    let mut h = H::new(&[]);
    let before = encode_user_data(h.s.user());
    h.type_text("128*1.13");
    let run = h.key(Key::Enter);
    let ticket = copied(&run, "144.64");
    let told = h.ev(Event::ActionFinished { ticket, outcome: ActionOutcome::Failed(Failure::TooLate) });
    let [Effect::Notify(Notice::ActionFailed { action, failure: Failure::TooLate })] = &told[..] else { panic!("{told:?}") };
    assert_eq!(sum_of(action).as_deref(), Some("144.64"));
    let printed = format!("{run:?} {told:?}");
    assert!(!printed.contains("128") && !printed.contains("144"), "{printed}");
    assert_eq!(encode_user_data(h.s.user()), before);
    assert!(h.ev(Event::ActionFinished { ticket, outcome: ActionOutcome::Failed(Failure::TooLate) }).is_empty(), "once");
}

/// 01's session has no actions, this one neither.
#[test]
fn a_session_built_by_new_calculates_nothing() {
    let mut h = H::from(Session::new(Settings::default(), UserData::default(), monitors()), &[]);
    h.summon();
    h.type_text("1+1");
    assert_eq!(h.s.view().lines, [Line::Status(Status::NoMatch { loading: false })]);
}

/// REQ-338, K-37: an extension that the typed text finds by its name, even one that leads the results for it, is not there with a sum.
#[test]
fn no_extension_found_by_its_name_stands_with_a_sum() {
    let mut h = H::new(&[]);
    h.s.replace_extensions([Extension { key: EntryKey::new("sums"), display: "12+34".into(), aliases: &[], glyph: 'x', leads: &["12+34"] }], None);
    h.type_text("12+34");
    let view = h.s.view();
    assert!(view.leads_with_sum() && view.first_is_settled);
    assert!(view.extensions.is_empty());
    h.type_text("12+");
    assert_eq!(h.s.view().extensions.len(), 1, "without a sum it is found as before");
}

/// 15's REQ-1519: pictures with the sum in their text come later, and leave it first and selected.
#[test]
fn pictures_that_come_late_stand_under_it() {
    let mut settings = Settings::default();
    settings.shots.read = ReadPictures::On;
    let mut h = H::from(Session::with_actions(settings, UserData::default(), monitors(), ActionSettings::default()), &[]);
    h.ev(Event::ShotsOn(true));
    h.summon();
    let fx = h.ev(Event::TextChanged("12+34".into()));
    let id = fx.iter().find_map(|e| if let Effect::FindShots { id, .. } = e { Some(*id) } else { None }).expect("pictures were asked for");
    let place = Place::File(r"D:\图\a.png".encode_utf16().collect());
    let hit = Hit { place, class: Class::Shot, name: "a.png".into(), name_marks: vec![], at: 0, program: None, length_ms: None, size: None, snippet: None };
    h.ev(Event::ShotsFound { id, found: Found { asked: Asked::Text, main_total: 1, main: vec![hit], others_total: 0, others: vec![], needs_reading: false } });
    h.assert_leads("46");
    assert_eq!(h.picks(), ["46", "a.png", SEARCH, SAVE]);
}
