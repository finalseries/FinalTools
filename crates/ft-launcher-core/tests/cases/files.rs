//! Files in the result area (14's REQ-1413, REQ-1417, REQ-1418, REQ-1420 to REQ-1424; K-1412). The host finds them: the
//! session asks for them with [`Effect::FindFiles`].

use ft_actions_core::offer::ContentAction;
use ft_actions_core::registry::ContentKind;
use ft_launcher_core::catalog::{CatalogBuilder, ScanOutcome, SOURCES};
use ft_launcher_core::files::{FileItem, FilePath, FileRow, FileUse, FEW_FILES, MAX_FILES};
use ft_launcher_core::placement::{Dpi, MonitorInfo, PlaceInput, RectPx};
use ft_launcher_core::session::{
    Action, ActionSettings, Attachment, Command, Copied, Effect, Event, Key, LaunchOutcome, LaunchRequest, Line, NoteRow, Notice, Pick, Section,
    Session,
};
use ft_launcher_core::settings::Settings;
use ft_launcher_core::user::{UserData, UserItem};

const AT: PlaceInput = PlaceInput { pointer_monitor: 0, foreground_monitor: 0 };
const SEARCH: &str = "用Google搜索";
const SAVE: &str = "存为笔记";
const MORE: &str = "more";

struct H {
    s: Session,
    now: u64,
    /// The questions so far: their ids, texts, and whether for all.
    questions: Vec<(u64, String, bool)>,
}

fn path(name: &str) -> FilePath {
    FilePath(format!(r"D:\文件\{name}").encode_utf16().collect())
}

fn row(name: &str) -> FileRow {
    FileRow { name: name.into(), name_marks: vec![0], folder: r"D:\文件".into(), is_folder: false, changed: None, path: path(name) }
}

/// The question among the effects: the text, whether for all, how many.
fn asked(fx: &[Effect]) -> Option<(String, bool, usize)> {
    fx.iter().find_map(|e| if let Effect::FindFiles { text, limit, .. } = e { Some((text.clone(), *limit >= MAX_FILES, *limit)) } else { None })
}

impl H {
    fn new(items: &[&str]) -> H {
        let b = RectPx { left: 0, top: 0, right: 1920, bottom: 1080 };
        let monitors = vec![MonitorInfo { primary: true, bounds: b, work: RectPx { bottom: 1032, ..b }, dpi: Dpi(96) }];
        let mut h = H { s: Session::with_actions(Settings::default(), UserData::default(), monitors, ActionSettings::default()), now: 0, questions: Vec::new() };
        let mut b = CatalogBuilder::new();
        for src in SOURCES {
            b.apply(src, ScanOutcome::Ok(Vec::new()));
        }
        h.ev(Event::CatalogReady(std::sync::Arc::new(b.build())));
        for p in items {
            h.ev(Event::Command(Command::AddUserItem { path: (*p).into(), is_dir: false }));
        }
        h.ev(Event::FilesOn(true));
        h.ev(Event::Hotkey { focused: false, at: AT });
        h
    }

    fn ev(&mut self, e: Event) -> Vec<Effect> {
        self.now += 1;
        let fx = self.s.handle(self.now, e);
        self.questions.extend(fx.iter().filter_map(|e| match e {
            Effect::FindFiles { id, text, limit } => Some((*id, text.clone(), *limit >= MAX_FILES)),
            _ => None,
        }));
        fx
    }

    fn type_text(&mut self, text: &str) -> Vec<Effect> {
        let fx = self.ev(Event::TextChanged(text.into()));
        if let Some(text) = self.s.notes_wanted().map(str::to_string) {
            self.ev(Event::NotesFound { text, notes: Vec::new() });
        }
        fx
    }

    /// The answer to the last question of this kind.
    fn found(&mut self, text: &str, all: bool, total: u64, names: &[&str]) -> Vec<Effect> {
        let id = self.questions.iter().rev().find(|q| q.1 == text && q.2 == all).map_or(0, |q| q.0);
        self.answer(id, total, names)
    }

    fn answer(&mut self, id: u64, total: u64, names: &[&str]) -> Vec<Effect> {
        self.ev(Event::FilesFound { id, total, files: names.iter().map(|n| row(n)).collect() })
    }

    /// Types `text`, and gives the files the way the host does.
    fn type_with(&mut self, text: &str, names: &[&str]) {
        assert_eq!(asked(&self.type_text(text)).map(|a| a.0).as_deref(), Some(text));
        self.found(text, false, names.len() as u64, names);
        self.drawn(1);
    }

    /// A frame with the files is on the screen at `at`.
    fn drawn(&mut self, at: u32) {
        if let Some(generation) = self.s.files_unshown() {
            self.ev(Event::FilesShown { generation, at });
        }
    }

    fn key(&mut self, key: Key, made: u32) -> Vec<Effect> {
        self.ev(Event::KeyMade { key, composing: false, held: false, made })
    }

    fn picks(&self) -> Vec<String> {
        self.s.view().picks().map(|(_, p)| shown(p)).collect()
    }

    fn selected(&self) -> String {
        let v = self.s.view();
        v.selected.and_then(|n| v.pick(n)).map(shown).unwrap_or_default()
    }
}

fn shown(p: Pick<'_>) -> String {
    match p {
        Pick::Entry(r) => r.entry.name.display.to_string(),
        Pick::Extension(r) => r.extension.display.to_string(),
        Pick::Note(n) => n.name.clone(),
        Pick::File(f) => f.name.clone(),
        Pick::MoreFiles => MORE.into(),
        Pick::Shot(_) | Pick::MoreShots(_) | Pick::ReadAnswer(_) => unreachable!("nothing of 15 is looked for here"),
        Pick::Action(a) => a.action.display().into_owned(),
    }
}

fn opened(name: &str) -> LaunchRequest {
    LaunchRequest::File { path: path(name), how: FileUse::Open }
}

fn launched(fx: &[Effect]) -> Option<&LaunchRequest> {
    fx.iter().find_map(|e| if let Effect::Launch { request, .. } = e { Some(request) } else { None })
}

fn names(n: usize) -> Vec<String> {
    (0..n).map(|n| format!("报告 {n:03}.docx")).collect()
}

fn refs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

/// REQ-1413.
#[test]
fn asked_for_once_and_only_when_they_show() {
    let mut h = H::new(&[]);
    assert_eq!(asked(&h.type_text("r")), None, "one letter");
    assert_eq!(asked(&h.type_text(" r ")), None, "still one");
    assert_eq!(asked(&h.type_text("报")), Some(("报".into(), false, 9)), "one with a reading");
    assert_eq!(asked(&h.type_text("re")), Some(("re".into(), false, 9)));
    assert_eq!(asked(&h.ev(Event::NotesChanged)), None, "once");
    assert_eq!(asked(&h.ev(Event::FilesChanged)), Some(("re".into(), false, 9)), "others may be there now");
    assert_eq!(asked(&h.ev(Event::Pasted(ft_launcher_core::session::PastedPaths(vec![r"C:\a".into()])))), None);
    assert_eq!(asked(&h.type_text("rep")), None, "with something attached");

    let mut h = H::new(&[]);
    h.ev(Event::FilesOn(false));
    assert_eq!(asked(&h.type_text("report")), None, "not searched");
    h.found("report", false, 1, &["report"]);
    assert_eq!(h.picks(), [SEARCH, SAVE]);
    assert_eq!(asked(&h.ev(Event::FilesOn(true))), Some(("report".into(), false, 9)));
    h.found("report", false, 1, &["report"]);
    h.ev(Event::FilesOn(false));
    assert_eq!(h.picks(), [SEARCH, SAVE], "gone at once");
}

/// After the notes, before the web searches; the answer to an earlier text is not shown.
#[test]
fn they_stand_between_the_notes_and_the_web_searches() {
    let mut h = H::new(&[r"D:\docs\报告.txt"]);
    h.type_text("报告");
    let note = NoteRow { note: [1; 16], name: "笔记".into(), name_marks: vec![], text: String::new(), text_marks: vec![] };
    h.ev(Event::NotesChanged);
    h.ev(Event::NotesFound { text: "报告".into(), notes: vec![note] });
    h.found("报", false, 1, &["报表.xlsx"]);
    assert_eq!(h.picks(), ["报告.txt", "笔记", SEARCH, SAVE]);
    h.found("报告", false, 2, &["报告 1.docx", "报告 2.docx"]);
    assert_eq!(h.picks(), ["报告.txt", "笔记", "报告 1.docx", "报告 2.docx", SEARCH, SAVE]);
    // Another text: gone until the answer comes.
    h.type_text("报告 1");
    assert_eq!(h.picks(), [SEARCH, SAVE]);
    // Without the actions after them too.
    let mut off = ActionSettings::default();
    for k in [ContentKind::WebSearch, ContentKind::SaveAsNote] {
        off.disabled.insert(k.into());
    }
    h.ev(Event::ActionSettingsChanged(off));
    h.found("报告 1", false, 1, &["报告 1.docx"]);
    assert_eq!(h.picks(), ["报告 1.docx"]);
    assert_eq!(h.selected(), "报告 1.docx");
}

/// REQ-1418, K-1412: what stands above the files does not move, and neither does the selection.
#[test]
fn files_that_come_late_leave_the_selection() {
    let mut h = H::new(&[r"D:\docs\报告.txt"]);
    h.type_with("报告", &["报告 1.docx"]);
    assert_eq!(h.selected(), "报告.txt");
    assert_eq!(h.s.view().line_of_pick(0), Some(0));

    // Nothing above them: the first of them is selected.
    let mut h = H::new(&[]);
    h.type_text("报告");
    assert_eq!(h.selected(), SEARCH);
    h.found("报告", false, 2, &["报告 1.docx", "报告 2.docx"]);
    assert_eq!(h.selected(), "报告 1.docx");

    // Unless the person went somewhere.
    h.type_text("报");
    h.key(Key::Down, 5);
    assert_eq!(h.selected(), SAVE);
    h.found("报", false, 1, &["报告 1.docx"]);
    assert_eq!((h.selected().as_str(), h.picks().len()), (SAVE, 3));

    // Others found since, while the person is on one of them.
    let mut h = H::new(&[]);
    h.type_with("报告", &["报告 1.docx", "报告 2.docx"]);
    h.key(Key::Down, 5);
    h.ev(Event::FilesChanged);
    h.found("报告", false, 3, &["报告 0.docx", "报告 1.docx", "报告 2.docx"]);
    assert_eq!(h.selected(), "报告 2.docx");
    h.ev(Event::FilesChanged);
    h.found("报告", false, 1, &["报告 0.docx"]);
    assert_eq!(h.selected(), SAVE, "gone: what stands in its place now");
}

/// Enter is for what was on the screen when it was pressed, and a click for what it was on.
#[test]
fn input_from_before_the_files_showed() {
    let mut h = H::new(&[]);
    h.type_text("报告");
    h.found("报告", false, 1, &["报告 1.docx"]);
    assert_eq!(h.selected(), "报告 1.docx");
    assert!(h.s.files_unshown().is_some());
    let fx = h.key(Key::Enter, 90);
    assert!(fx.iter().any(|e| matches!(e, Effect::Run { action: Action::Content(ContentAction::WebSearch(_)), .. })), "{fx:?}");

    for (made, opens) in [(100, false), (101, true)] {
        let mut h = H::new(&[]);
        h.type_text("报告");
        h.found("报告", false, 1, &["报告 1.docx"]);
        h.drawn(100);
        assert_eq!(h.s.files_unshown(), None);
        let fx = h.key(Key::Enter, made);
        assert_eq!(launched(&fx) == Some(&opened("报告 1.docx")), opens, "{made}: {fx:?}");
    }

    let click = |h: &mut H, n: usize, made: u32| {
        let spot = ft_launcher_core::session::Spot::Elsewhere;
        h.ev(Event::Pressed { spot, double: false, double_click_ms: 500, made });
        h.ev(Event::RowClicked(n))
    };
    let mut h = H::new(&[r"D:\docs\报告.txt"]);
    h.type_text("报告");
    h.found("报告", false, 1, &["报告 1.docx"]);
    h.drawn(100);
    assert!(click(&mut h, 1, 90).is_empty(), "the web search stood there");
    assert_eq!(launched(&click(&mut h, 1, 110)), Some(&opened("报告 1.docx")));
    let mut h = H::new(&[r"D:\docs\报告.txt"]);
    h.type_text("报告");
    h.found("报告", false, 1, &["报告 1.docx"]);
    assert!(launched(&click(&mut h, 0, 90)).is_some(), "what is above them did not move");
}

/// REQ-1417.
#[test]
fn eight_and_then_all_with_their_number() {
    let mut h = H::new(&[]);
    let all = names(300);
    h.type_text("报告");
    h.found("报告", false, 300, &refs(&all[..16]));
    h.drawn(1);
    let mut want: Vec<&str> = refs(&all[..FEW_FILES]);
    want.extend([MORE, SEARCH, SAVE]);
    assert_eq!(h.picks(), want);
    assert_eq!(h.s.view().pick_count(), want.len());
    (0..FEW_FILES).for_each(|_| drop(h.key(Key::Down, 5)));
    assert_eq!(h.selected(), MORE);
    let fx = h.key(Key::Enter, 6);
    assert_eq!(asked(&fx), Some(("报告".into(), true, MAX_FILES)));
    assert!(launched(&fx).is_none() && h.s.visible());
    assert_eq!(asked(&h.key(Key::Enter, 7)), None, "once");
    h.found("报告", false, 300, &refs(&all[..16]));
    assert_eq!(h.selected(), MORE, "the answer to the question before");
    h.found("报告", true, 300, &refs(&all[..MAX_FILES]));
    let v = h.s.view();
    assert_eq!((v.files.len(), v.files_total, v.lines[0]), (MAX_FILES, 300, Line::Header(Section::Files)));
    assert!(!v.lines.contains(&Line::MoreFiles));
    assert_eq!(h.selected(), all[FEW_FILES], "the first of the new ones");
    let line = v.line_of_pick(v.selected.unwrap()).unwrap();
    assert!((v.top..v.top + h.s.session_lines()).contains(&line), "and it is seen");
    // For another text it begins anew.
    assert_eq!(asked(&h.type_text("报告 0")).map(|a| a.1), Some(false));
}

/// REQ-1420.
#[test]
fn a_file_that_shows_as_an_entry_is_not_there_twice() {
    let mut h = H::new(&[r"d:/文件/报告.docx"]);
    let mut all = names(10);
    all.insert(0, "报告.docx".into());
    h.type_text("报告");
    h.found("报告", false, 11, &refs(&all));
    let v = h.s.view();
    assert_eq!((v.files.len(), v.files_total), (FEW_FILES, 11));
    assert_eq!(h.picks().iter().filter(|p| *p == "报告.docx").count(), 1);
    h.type_text("报告.");
    h.found("报告.", false, 1, &["报告.docx"]);
    assert_eq!(h.picks(), ["报告.docx", SEARCH, SAVE]);
}

/// REQ-1421, REQ-1423, REQ-1424.
#[test]
fn a_file_opens_and_leaves_no_trace() {
    let mut h = H::new(&[]);
    h.type_with("报告", &["报告 1.docx"]);
    let fx = h.key(Key::Enter, 9);
    assert!(fx.contains(&Effect::Hide { restore_previous: false }));
    assert_eq!(launched(&fx), Some(&opened("报告 1.docx")));
    let Some(Effect::Launch { ticket, .. }) = fx.iter().find(|e| matches!(e, Effect::Launch { .. })) else { panic!() };
    assert!(h.s.has_pending_actions());
    let fx = h.ev(Event::LaunchFinished { ticket: *ticket, outcome: LaunchOutcome::Failed });
    assert_eq!(fx, [Effect::Notify(Notice::FileFailed { name: "报告 1.docx".into() })]);
    assert!(!h.s.has_pending_actions() && h.s.user().recents.is_empty());
    // Nothing of them is kept while the window is hidden, and they are looked for again when it shows.
    assert!(h.s.view().files.is_empty());
    let fx = h.ev(Event::Hotkey { focused: false, at: AT });
    assert_eq!(asked(&fx).map(|a| a.0).as_deref(), Some("报告"));
    h.found("报告", false, 1, &["报告 1.docx"]);
    let n = h.s.view().selected.unwrap();
    assert_eq!(h.s.view().pick(n).unwrap().pin_key(), None);
    assert!(h.ev(Event::PinToggled).is_empty());
}

/// REQ-1422.
#[test]
fn the_menu_of_a_file() {
    let mut h = H::new(&[]);
    let menu = |h: &mut H, n: usize| {
        let fx = h.ev(Event::RowMenu(n));
        fx.into_iter().find_map(|e| if let Effect::ShowFileMenu { items, .. } = e { Some(items) } else { None }).unwrap()
    };
    h.type_with("setup", &["setup.exe", "setup.txt"]);
    let plain = [FileItem::OpenLocation, FileItem::Info(true), FileItem::CopyPath, FileItem::AddUserItem, FileItem::Preview(false)];
    assert_eq!(menu(&mut h, 1), plain);
    assert_eq!(h.selected(), "setup.txt");
    assert_eq!(menu(&mut h, 0), [FileItem::OpenLocation, FileItem::Info(true), FileItem::RunAsAdmin, FileItem::CopyPath, FileItem::AddUserItem, FileItem::Preview(false)]);
    let odd = FileRow { path: FilePath([path("a").0, vec![0xD800]].concat()), ..row("a") };
    assert_eq!(odd.menu(), [FileItem::OpenLocation], "its path is no text");
    let choose = |h: &mut H, name: &str, item| h.ev(Event::FileMenuChosen { path: path(name), item });
    assert!(choose(&mut h, "setup.txt", FileItem::RunAsAdmin).is_empty(), "it was not offered");
    assert!(choose(&mut h, "gone.exe", FileItem::RunAsAdmin).is_empty());

    choose(&mut h, "setup.txt", FileItem::AddUserItem);
    assert_eq!(h.s.user().user_items, [UserItem { path: r"D:\文件\setup.txt".into(), is_dir: false }]);
    assert_eq!(h.picks(), ["setup.txt", "setup.exe", SEARCH, SAVE], "an entry now");

    let fx = choose(&mut h, "setup.exe", FileItem::CopyPath);
    let copied = fx.iter().find_map(|e| match e {
        Effect::Run { action: Action::Content(ContentAction::CopyPath(c)), .. } => c.text().ok(),
        _ => None,
    });
    assert_eq!(copied, Some(r"D:\文件\setup.exe"));
    for (item, how) in [(FileItem::OpenLocation, FileUse::OpenLocation), (FileItem::RunAsAdmin, FileUse::RunAsAdmin)] {
        let mut h = H::new(&[]);
        h.type_with("setup", &["setup.exe"]);
        assert_eq!(launched(&choose(&mut h, "setup.exe", item)), Some(&LaunchRequest::File { path: path("setup.exe"), how }));
    }
}

/// REQ-1441: the menu switches 预览文件 the other way than it is, and the change leaves the selection where it is.
#[test]
fn the_menu_switches_the_preview() {
    let mut h = H::new(&[]);
    h.type_with("报告", &["报告 1.docx", "报告 2.docx"]);
    let settings = |h: &H, on| Settings { preview_files: on, ..h.s.settings().clone() };
    for on in [false, true] {
        let fx = h.ev(Event::RowMenu(1));
        let items = fx.iter().find_map(|e| if let Effect::ShowFileMenu { items, .. } = e { Some(items.clone()) } else { None }).unwrap();
        assert_eq!(items.last(), Some(&FileItem::Preview(on)));
        assert_eq!(h.ev(Event::FileMenuChosen { path: path("报告 2.docx"), item: FileItem::Preview(on) }), [Effect::PreviewFiles(on)]);
        assert!(h.ev(Event::FileMenuChosen { path: path("gone"), item: FileItem::Preview(on) }).is_empty());
        let next = settings(&h, on);
        assert_eq!(h.ev(Event::SettingsChanged(next)), [Effect::SaveSettings]);
        assert_eq!((h.selected(), h.s.settings().preview_files), ("报告 2.docx".into(), on));
    }
}

/// The menu switches 信息 the other way than it is, for as long as there is a preview it can be beside.
#[test]
fn the_menu_switches_the_info() {
    let mut h = H::new(&[]);
    h.type_with("报告", &["报告 1.docx", "报告 2.docx"]);
    let items = |h: &mut H| h.ev(Event::RowMenu(1)).into_iter().find_map(|e| if let Effect::ShowFileMenu { items, .. } = e { Some(items) } else { None }).unwrap();
    for on in [true, false] {
        assert_eq!(items(&mut h)[1], FileItem::Info(on));
        assert_eq!(h.ev(Event::FileMenuChosen { path: path("报告 2.docx"), item: FileItem::Info(on) }), [Effect::PreviewInfo(on)]);
        let next = Settings { preview_info: on, ..h.s.settings().clone() };
        assert_eq!(h.ev(Event::SettingsChanged(next)), [Effect::SaveSettings]);
        assert_eq!(h.selected(), "报告 2.docx");
    }
    h.ev(Event::SettingsChanged(Settings { preview_files: false, ..h.s.settings().clone() }));
    assert!(!items(&mut h).iter().any(|i| matches!(i, FileItem::Info(_))));
}

/// REQ-1435: the window has room for more lines while it shows a file beside them, and what is selected stays in them.
#[test]
fn more_lines_beside_a_file() {
    let mut h = H::new(&[]);
    let all = names(8);
    h.type_with("报告", &refs(&all));
    let own = h.s.session_lines();
    h.s.set_more_lines(3);
    assert_eq!(h.s.session_lines(), own + 3);
    h.s.set_reserved_lines(2);
    assert_eq!(h.s.session_lines(), own + 1);
    for n in 1..h.s.view().pick_count() {
        h.key(Key::Down, n as u32);
    }
    h.s.set_more_lines(0);
    let v = h.s.view();
    let line = v.line_of_pick(v.selected.unwrap()).unwrap();
    assert!((v.top..v.top + own - 2).contains(&line), "{line} from {}", v.top);
}

/// Nothing is known of the files from the change of the text until the first answer; one that is asked for anew is no such time.
#[test]
fn files_are_awaited_until_the_first_answer() {
    let mut h = H::new(&[]);
    assert!(!h.s.files_awaited());
    h.type_text("报告");
    assert!(h.s.files_awaited());
    h.found("报告", false, 1, &["报告 1.docx"]);
    assert!(!h.s.files_awaited());
    h.ev(Event::FilesChanged);
    assert!(!h.s.files_awaited(), "what was found is still there");
    h.type_text("报告 1");
    assert!(h.s.files_awaited());
    h.ev(Event::Deactivated);
    assert!(!h.s.files_awaited());
    let mut h = H::new(&[]);
    h.type_text("a");
    assert!(!h.s.files_awaited(), "too short to be looked for");
}

/// REQ-1424: the window may show again before it is known that the file is gone.
#[test]
fn a_file_that_is_gone_goes() {
    let mut h = H::new(&[]);
    h.type_with("报告", &["报告 1.docx", "报告 2.docx"]);
    let fx = h.key(Key::Enter, 9);
    let Some(Effect::Launch { ticket, .. }) = fx.iter().find(|e| matches!(e, Effect::Launch { .. })) else { panic!() };
    h.ev(Event::Hotkey { focused: false, at: AT });
    h.found("报告", false, 2, &["报告 1.docx", "报告 2.docx"]);
    let fx = h.ev(Event::LaunchFinished { ticket: *ticket, outcome: LaunchOutcome::Gone });
    assert!(fx.contains(&Effect::Notify(Notice::FileFailed { name: "报告 1.docx".into() })));
    assert!(fx.contains(&Effect::FileGone { path: path("报告 1.docx") }));
    assert_eq!((h.picks(), h.s.view().files_total), (vec!["报告 2.docx".into(), SEARCH.into(), SAVE.into()], 1));
    // Not in the next showing either, until its folder was looked at. Another change says nothing of it.
    h.ev(Event::Deactivated);
    h.ev(Event::Hotkey { focused: false, at: AT });
    h.found("报告", false, 2, &["报告 1.docx", "报告 2.docx"]);
    assert_eq!(h.picks(), ["报告 2.docx", SEARCH, SAVE]);
    for other in [Event::FilesChanged, Event::FileGoneKnown(path("报告 2.docx"))] {
        h.ev(other);
        h.found("报告", false, 2, &["报告 1.docx", "报告 2.docx"]);
        assert_eq!(h.picks(), ["报告 2.docx", SEARCH, SAVE]);
    }
    // The answer to a question from before that is no news of it.
    h.ev(Event::FilesChanged);
    h.ev(Event::FileGoneKnown(path("报告 1.docx")));
    let ids: Vec<u64> = h.questions.iter().rev().take(2).map(|q| q.0).collect();
    for (id, picks) in [(ids[1], 3), (ids[0], 4)] {
        h.answer(id, 2, &["报告 1.docx", "报告 2.docx"]);
        assert_eq!(h.picks().len(), picks, "it was put back");
    }
}

/// An answer never replaces a later one, and is shown even when it is asked again in the meantime.
#[test]
fn answers_out_of_order() {
    let mut h = H::new(&[]);
    h.type_text("报告");
    h.ev(Event::FilesChanged);
    h.ev(Event::FilesChanged);
    let ids: Vec<u64> = h.questions.iter().map(|q| q.0).collect();
    assert_eq!(ids.len(), 3);
    h.answer(ids[0], 1, &["报告 0.docx"]);
    assert_eq!(h.selected(), "报告 0.docx");
    h.answer(ids[2], 1, &["报告 2.docx"]);
    h.answer(ids[1], 1, &["报告 1.docx"]);
    assert_eq!(h.selected(), "报告 2.docx");
    // The same text again is another question.
    h.type_text("报");
    h.type_text("报告");
    h.answer(ids[2], 1, &["报告 2.docx"]);
    assert_eq!(h.picks(), [SEARCH, SAVE]);
}

/// REQ-1418: notes that are looked for again stay while files come.
#[test]
fn files_do_not_take_the_notes_away() {
    let mut h = H::new(&[]);
    h.type_text("报告");
    let note = NoteRow { note: [1; 16], name: "笔记".into(), name_marks: vec![], text: String::new(), text_marks: vec![] };
    h.ev(Event::NotesChanged);
    h.ev(Event::NotesFound { text: "报告".into(), notes: vec![note] });
    h.ev(Event::NotesChanged);
    h.found("报告", false, 1, &["报告 1.docx"]);
    assert_eq!(h.picks(), ["笔记", "报告 1.docx", SEARCH, SAVE]);
    assert_eq!((h.selected().as_str(), h.s.notes_wanted()), ("笔记", Some("报告")));
}

/// REQ-1418: `Enter` before the frame opens the file that was selected, wherever it is now, and nothing that took its place.
#[test]
fn enter_before_the_frame_of_a_second_answer() {
    let mut h = H::new(&[]);
    let all = names(9);
    h.type_text("报告");
    h.found("报告", false, 8, &refs(&all[1..]));
    h.drawn(100);
    (0..7).for_each(|_| drop(h.key(Key::Down, 101)));
    assert_eq!(h.selected(), all[8]);
    h.ev(Event::FilesChanged);
    h.found("报告", false, 9, &refs(&all));
    assert!(!h.picks().contains(&all[8]));
    assert_eq!(launched(&h.key(Key::Enter, 102)), Some(&opened(&all[8])));

    // 显示更多文件 went, and a web search stands there.
    let mut h = H::new(&[]);
    h.type_text("报告");
    h.found("报告", false, 9, &refs(&all));
    h.drawn(100);
    (0..8).for_each(|_| drop(h.key(Key::Down, 101)));
    assert_eq!(h.selected(), MORE);
    h.ev(Event::FilesChanged);
    h.found("报告", false, 8, &refs(&all[..8]));
    assert_eq!(h.selected(), SEARCH);
    assert!(h.key(Key::Enter, 102).is_empty());
    h.drawn(110);
    assert!(!h.key(Key::Enter, 111).is_empty());
}

/// REQ-1417: all of the first ones show as entries, and there are more.
#[test]
fn more_files_when_the_first_ones_are_entries() {
    let all = names(17);
    let items: Vec<String> = all[..16].iter().map(|n| format!(r"D:\文件\{n}")).collect();
    let mut h = H::new(&refs(&items));
    h.type_text("报告");
    h.found("报告", false, 17, &refs(&all[..16]));
    let at = h.picks().iter().position(|p| p == MORE).expect("there is another");
    assert!(h.s.view().files.is_empty());
    h.ev(Event::RowClicked(at));
    h.found("报告", true, 17, &refs(&all));
    assert_eq!((h.s.view().files.len(), h.selected()), (1, all[16].clone()));

    // Notes that come then stand above that line.
    let mut h = H::new(&refs(&items));
    h.type_text("报告");
    h.found("报告", false, 17, &refs(&all[..16]));
    h.ev(Event::NotesChanged);
    let note = NoteRow { note: [1; 16], name: "笔记".into(), name_marks: vec![], text: String::new(), text_marks: vec![] };
    h.ev(Event::NotesFound { text: "报告".into(), notes: vec![note] });
    assert_eq!(h.picks()[16..], ["笔记", MORE, SEARCH, SAVE]);
}

/// REQ-1418: keys wait in the queue while files come more than once, and an arrow is for what showed too.
#[test]
fn keys_from_before_earlier_frames() {
    let searches = |fx: &[Effect]| fx.iter().any(|e| matches!(e, Effect::Run { action: Action::Content(ContentAction::WebSearch(_)), .. }));
    let twice = || {
        let mut h = H::new(&[]);
        h.type_text("报告");
        h.found("报告", false, 1, &["报告 1.docx"]);
        h.drawn(100);
        h.ev(Event::FilesChanged);
        h.found("报告", false, 2, &["报告 0.docx", "报告 1.docx"]);
        h
    };
    let mut h = twice();
    assert!(searches(&h.key(Key::Enter, 90)), "before any file showed");
    let mut h = twice();
    assert_eq!(launched(&h.key(Key::Enter, 105)), Some(&opened("报告 1.docx")), "the first ones showed");
    let mut h = twice();
    h.drawn(110);
    assert!(searches(&h.key(Key::Enter, 90)));
    let mut h = twice();
    h.drawn(110);
    assert_eq!(launched(&h.key(Key::Enter, 111)), Some(&opened("报告 0.docx")));

    // From the web search one down is 存为笔记, before the files showed.
    let mut h = twice();
    h.key(Key::Down, 90);
    assert_eq!(h.selected(), SAVE);
    let fx = h.key(Key::Enter, 91);
    assert!(fx.iter().any(|e| matches!(e, Effect::Run { action: Action::Content(ContentAction::SaveAsNote(_)), .. })), "{fx:?}");
    let mut h = twice();
    h.key(Key::Down, 105);
    assert_eq!(h.selected(), SEARCH, "from the only file that showed");

    // An arrow that waited while a frame showed: what that frame showed stays what `Enter` was for.
    let mut h = twice();
    h.key(Key::Down, 90);
    assert_eq!(launched(&h.key(Key::Enter, 105)), Some(&opened("报告 1.docx")));
    for (made, opens) in [(105, true), (121, false)] {
        let mut h = H::new(&[]);
        h.type_with("报告", &["报告 1.docx"]);
        h.key(Key::Down, 0);
        assert_eq!(h.selected(), SAVE);
        h.drawn(120);
        assert_eq!(launched(&h.key(Key::Enter, made)).is_some(), opens, "{made}");
    }
}

/// REQ-1417: 显示更多文件 stands only where there is another to show.
#[test]
fn no_more_files_when_the_rest_are_entries() {
    let all = names(17);
    let items: Vec<String> = all[8..].iter().map(|n| format!(r"D:\文件\{n}")).collect();
    let mut h = H::new(&refs(&items));
    let limit = asked(&h.type_text("报告")).unwrap().2;
    h.found("报告", false, 17, &refs(&all[..limit.min(17)]));
    assert_eq!(h.s.view().files.len(), FEW_FILES);
    assert!(!h.picks().contains(&MORE.into()));
}

/// A click on a file that did not move opens it, whatever came below.
#[test]
fn a_click_on_a_file_that_stayed() {
    for (n, opens) in [(0, true), (1, false)] {
        let mut h = H::new(&[]);
        h.type_with("报告", &["报告 1.docx", "报告 2.docx"]);
        h.ev(Event::Pressed { spot: ft_launcher_core::session::Spot::Elsewhere, double: false, double_click_ms: 500, made: 50 });
        h.ev(Event::FilesChanged);
        h.found("报告", false, 2, &["报告 1.docx", "报告 3.docx"]);
        assert_eq!(launched(&h.ev(Event::RowClicked(n))), opens.then(|| opened("报告 1.docx")).as_ref());
    }
}

/// Files that come scroll the list to keep the selection in sight: what was pressed is somewhere else then.
#[test]
fn a_click_on_an_entry_that_was_scrolled_away() {
    let mut h = H::new(&[r"D:\docs\报告 a.txt", r"D:\docs\报告 b.txt"]);
    h.type_text("报告");
    h.key(Key::Up, 5);
    assert_eq!((h.selected().as_str(), h.s.view().top), (SAVE, 0));
    h.ev(Event::Pressed { spot: ft_launcher_core::session::Spot::Elsewhere, double: false, double_click_ms: 500, made: 50 });
    h.found("报告", false, 8, &refs(&names(8)));
    assert!(h.s.view().top > 0);
    assert!(h.ev(Event::RowClicked(1)).is_empty());
}

/// The menu is for the row that shows, not for one that comes with the next frame.
#[test]
fn no_menu_for_a_file_that_does_not_show_yet() {
    let mut h = H::new(&[r"D:\docs\报告.txt"]);
    h.type_text("报告");
    h.found("报告", false, 1, &["报告 1.docx"]);
    assert!(h.ev(Event::RowMenu(1)).is_empty(), "the web search stands there");
    assert!(!h.ev(Event::RowMenu(0)).is_empty());
    h.drawn(100);
    assert!(!h.ev(Event::RowMenu(1)).is_empty());
}

/// A press is over when the list is scrolled: its release opens nothing that came under the pointer.
#[test]
fn a_click_across_a_scroll() {
    let mut h = H::new(&[]);
    let all = names(30);
    h.type_text("报告");
    h.found("报告", false, 30, &refs(&all[..9]));
    h.ev(Event::RowClicked(FEW_FILES));
    h.found("报告", true, 30, &refs(&all));
    h.drawn(100);
    let press = |h: &mut H, made| {
        let spot = ft_launcher_core::session::Spot::Elsewhere;
        h.ev(Event::Pressed { spot, double: false, double_click_ms: 500, made })
    };
    press(&mut h, 110);
    h.ev(Event::Scrolled(3));
    assert!(h.ev(Event::RowClicked(9)).is_empty());
    press(&mut h, 120);
    assert_eq!(launched(&h.ev(Event::RowClicked(9))), Some(&opened(&all[9])));
}

/// The menu waits in the queue as keys do.
#[test]
fn a_menu_from_before_the_frame() {
    let menu = |fx: Vec<Effect>| fx.into_iter().find_map(|e| if let Effect::ShowFileMenu { path, .. } = e { Some(path) } else { None });
    for (made, by_click, by_key) in [(105, None, Some("报告 1.docx")), (111, Some("报告 0.docx"), Some("报告 0.docx"))] {
        for (n, want) in [(Some(0), by_click), (None, by_key)] {
            let mut h = H::new(&[]);
            h.type_text("报告");
            h.found("报告", false, 1, &["报告 1.docx"]);
            h.drawn(100);
            h.ev(Event::FilesChanged);
            h.found("报告", false, 2, &["报告 0.docx", "报告 1.docx"]);
            h.drawn(110);
            assert_eq!(menu(h.ev(Event::RowMenuMade { n, made })), want.map(path), "{made} {n:?}");
        }
    }
}

/// One that is gone may still be among those that are found: another one is asked for in its place.
#[test]
fn a_file_that_is_gone_takes_no_place() {
    let mut h = H::new(&[]);
    let all = names(201);
    h.type_with("报告", &refs(&all[..9]));
    let fx = h.key(Key::Enter, 9);
    let Some(Effect::Launch { ticket, .. }) = fx.iter().find(|e| matches!(e, Effect::Launch { .. })) else { panic!() };
    h.ev(Event::LaunchFinished { ticket: *ticket, outcome: LaunchOutcome::Gone });
    assert_eq!(asked(&h.ev(Event::Hotkey { focused: false, at: AT })).unwrap().2, 10);
    h.found("报告", false, 201, &refs(&all[..10]));
    let more = h.picks().iter().position(|p| p == MORE).unwrap();
    assert_eq!(asked(&h.ev(Event::RowClicked(more))), Some(("报告".into(), true, 201)));
    h.found("报告", true, 201, &refs(&all));
    assert_eq!((h.s.view().files.len(), h.s.view().files_total), (200, 200));
}

/// Another entry may be one of the files that were found: they are asked for again, and stay until then.
#[test]
fn another_entry_leaves_enough_files() {
    let mut h = H::new(&[]);
    let all = names(201);
    h.type_text("报告");
    h.found("报告", false, 201, &refs(&all[..9]));
    h.ev(Event::RowClicked(FEW_FILES));
    h.found("报告", true, 201, &refs(&all[..200]));
    let fx = h.ev(Event::FileMenuChosen { path: path(&all[0]), item: FileItem::AddUserItem });
    assert_eq!(asked(&fx), Some(("报告".into(), true, 201)));
    assert_eq!(h.s.view().files.len(), 199);
    h.found("报告", true, 201, &refs(&all));
    assert_eq!(h.s.view().files.len(), 200);
}

/// An arrow is for what showed, also when nothing is there any more.
#[test]
fn an_arrow_before_the_frame_without_files() {
    let mut h = H::new(&[]);
    let mut off = ActionSettings::default();
    for k in [ContentKind::WebSearch, ContentKind::SaveAsNote] {
        off.disabled.insert(k.into());
    }
    h.ev(Event::ActionSettingsChanged(off));
    h.type_with("报告", &["报告 1.docx", "报告 2.docx"]);
    h.ev(Event::FilesChanged);
    h.found("报告", false, 0, &[]);
    assert_eq!(h.selected(), "");
    h.key(Key::Down, 90);
    assert_eq!(launched(&h.key(Key::Enter, 91)), Some(&opened("报告 2.docx")));
}

/// What was gone before files were switched off is no news after that.
#[test]
fn switched_off_nothing_is_kept_of_files_that_were_gone() {
    for when in 0..3 {
        let mut h = H::new(&[]);
        h.type_with("报告", &["报告 1.docx"]);
        let fx = h.key(Key::Enter, 9);
        let Some(Effect::Launch { ticket, .. }) = fx.iter().find(|e| matches!(e, Effect::Launch { .. })) else { panic!() };
        let gone = Event::LaunchFinished { ticket: *ticket, outcome: LaunchOutcome::Gone };
        let mut events = vec![Event::FilesOn(false), Event::FilesOn(true)];
        events.insert(when, gone);
        events.into_iter().for_each(|e| drop(h.ev(e)));
        h.ev(Event::Hotkey { focused: false, at: AT });
        h.found("报告", false, 1, &["报告 1.docx"]);
        assert_eq!(h.selected(), "报告 1.docx", "{when}");
    }
}

/// A key that waited for more frames than are kept does nothing, as nobody knows what it was for.
#[test]
fn a_key_from_before_all_that_is_known_does_nothing() {
    let after = |frames: u32| {
        let mut h = H::new(&[]);
        h.type_text("报告");
        for n in 0..frames {
            h.ev(Event::FilesChanged);
            h.found("报告", false, 1, &[&format!("报告 {n}.docx")]);
            h.drawn(100 + n * 10);
        }
        h
    };
    assert!(!after(8).key(Key::Enter, 90).is_empty());
    let mut h = after(9);
    let was = h.selected();
    assert!(h.key(Key::Enter, 90).is_empty() && h.key(Key::Down, 90).is_empty());
    assert_eq!(h.selected(), was);
    assert_eq!(launched(&h.key(Key::Enter, 105)), Some(&opened("报告 0.docx")));
}

/// Without a frame between them the same holds, and the first frame ends it.
#[test]
fn keys_while_no_frame_comes() {
    let mut h = H::new(&[]);
    h.type_text("报告");
    for n in 0..9 {
        h.ev(Event::FilesChanged);
        // The first row stays the same: the kept views do not tell that another one is on the screen.
        h.found("报告", false, 2, &["报告 8.docx", &format!("另一份报告 {n}.docx")]);
    }
    assert!(h.key(Key::Enter, 90).is_empty() && h.ev(Event::RowMenu(0)).is_empty());
    h.drawn(100);
    assert!(h.key(Key::Enter, 100).is_empty() && !h.ev(Event::RowMenu(0)).is_empty());
    assert_eq!(launched(&h.key(Key::Enter, 101)), Some(&opened("报告 8.docx")));
}

/// It may be told of a frame only after the next files came.
#[test]
fn a_frame_that_is_reported_late() {
    for (made, opens) in [(95, None), (105, Some("报告 1.docx")), (115, Some("报告 2.docx"))] {
        let mut h = H::new(&[]);
        h.type_text("报告");
        h.found("报告", false, 1, &["报告 1.docx"]);
        let first = h.s.files_unshown().unwrap();
        h.ev(Event::FilesChanged);
        h.found("报告", false, 1, &["报告 2.docx"]);
        let second = h.s.files_unshown().unwrap();
        h.ev(Event::FilesShown { generation: first, at: 100 });
        assert_eq!(h.s.files_unshown(), Some(second));
        h.ev(Event::FilesShown { generation: second, at: 110 });
        assert_eq!(launched(&h.key(Key::Enter, made)), opens.map(opened).as_ref(), "{made}");
    }
    // Before the second is reported.
    let mut h = H::new(&[]);
    h.type_text("报告");
    h.found("报告", false, 1, &["报告 1.docx"]);
    let first = h.s.files_unshown().unwrap();
    h.ev(Event::FilesChanged);
    h.found("报告", false, 1, &["报告 2.docx"]);
    h.ev(Event::FilesShown { generation: first, at: 100 });
    assert_eq!(launched(&h.key(Key::Enter, 105)), Some(&opened("报告 1.docx")));
}

/// Files that come after there were none are selected, also when the person had moved among those before.
#[test]
fn files_after_none_are_selected() {
    let mut h = H::new(&[]);
    let mut off = ActionSettings::default();
    for k in [ContentKind::WebSearch, ContentKind::SaveAsNote] {
        off.disabled.insert(k.into());
    }
    h.ev(Event::ActionSettingsChanged(off));
    h.type_with("报告", &["报告 1.docx", "报告 2.docx"]);
    h.key(Key::Down, 5);
    for names in [&[][..], &["报告 3.docx"][..]] {
        h.ev(Event::FilesChanged);
        h.found("报告", false, names.len() as u64, names);
        assert_eq!(h.selected(), names.first().copied().unwrap_or_default());
    }
}

/// An arrow that led nowhere is no choice of the person.
#[test]
fn an_arrow_that_stays_does_not_hold_the_selection() {
    let mut h = H::new(&[]);
    let mut off = ActionSettings::default();
    off.disabled.insert(ContentKind::SaveAsNote.into());
    h.ev(Event::ActionSettingsChanged(off));
    h.type_text("报告");
    h.key(Key::Down, 5);
    assert_eq!(h.picks(), [SEARCH]);
    h.found("报告", false, 1, &["报告 1.docx"]);
    assert_eq!(h.selected(), "报告 1.docx");
}

/// A path that is no text is not the entry whose name it would read as.
#[test]
fn a_path_that_is_no_text_is_no_entry() {
    let mut h = H::new(&["D:\\文件\\报告\u{FFFD}"]);
    h.type_text("报告");
    let id = h.questions.last().unwrap().0;
    let odd = FileRow { path: FilePath([path("报告").0, vec![0xD800]].concat()), ..row("报告\u{FFFD}") };
    h.ev(Event::FilesFound { id, total: 1, files: vec![odd] });
    assert_eq!(h.s.view().files.len(), 1);
}

/// SAFE-1404: what may be written into a log says nothing about the files.
#[test]
fn nothing_of_a_file_is_printed() {
    let all = format!("{:?} {:?} {:?}", row("报告.docx"), path("报告.docx"), opened("报告.docx"));
    assert!(!all.contains("报告") && !all.contains("文件"), "{all}");
}

/// With something attached there are none, and they come back without it.
#[test]
fn none_with_something_attached() {
    let mut h = H::new(&[]);
    h.type_with("报告", &["报告 1.docx"]);
    h.ev(Event::Deactivated);
    h.ev(Event::LastCopy(Copied { age_ms: 0, content: Attachment::text("牛奶".into()) }));
    let fx = h.ev(Event::Hotkey { focused: false, at: AT });
    assert_eq!(asked(&fx), None);
    assert!(h.s.attachment().is_some() && !h.picks().contains(&"报告 1.docx".into()));
}
