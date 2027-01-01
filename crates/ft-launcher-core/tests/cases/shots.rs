//! Screenshots, recordings and pictures in the result area (15's REQ-1512, REQ-1513, REQ-1517 to REQ-1519, REQ-1521 to
//! REQ-1523; K-1507, K-1508, K-1518). The host finds them: the session asks for them with [`Effect::FindShots`].

use ft_actions_core::offer::ContentAction;
use ft_common::lang::Text;
use ft_launcher_core::catalog::{CatalogBuilder, ScanOutcome, SOURCES};
use ft_launcher_core::files::{FilePath, FileRow, FEW_FILES};
use ft_launcher_core::placement::{Dpi, MonitorInfo, PlaceInput, RectPx};
use ft_launcher_core::session::{
    Action, ActionOutcome, ActionSettings, Command, Effect, Event, Failure, Key, LaunchOutcome, Line, NoteRow, Notice, PastedPaths, Pick, Section, Session, Spot,
};
use ft_launcher_core::settings::{ReadPictures, Settings};
use ft_launcher_core::shots::{ShotItem, ShotPart};
use ft_launcher_core::user::UserData;
use ft_shots_core::index::{Found, Hit, Snippet, FEW, MOST};
use ft_shots_core::query::Asked;
use ft_shots_core::{Class, Place};

const AT: PlaceInput = PlaceInput { pointer_monitor: 0, foreground_monitor: 0 };
const SEARCH: &str = "用Google搜索";
const SAVE: &str = "存为笔记";
const ACTION: &str = "截图";
const MORE: &str = "more";
const MORE_FILES: &str = "more files";
const YES: &str = "yes";
const NO: &str = "no";

struct H {
    s: Session,
    now: u64,
    /// The questions so far: their ids, texts, and whether for all.
    questions: Vec<(u64, String, bool)>,
    files: Vec<(u64, usize)>,
}

fn place(name: &str) -> Place {
    Place::File(format!(r"D:\图\{name}").encode_utf16().collect())
}

fn hit(name: &str, class: Class) -> Hit {
    Hit { place: place(name), class, name: name.into(), name_marks: vec![], at: 0, program: None, length_ms: None, size: None, snippet: None }
}

fn clip(id: u64) -> Hit {
    Hit { place: Place::Clip(id), name: String::new(), size: Some((1200, 800)), ..hit("", Class::Shot) }
}

fn shots(names: &[&str]) -> Vec<Hit> {
    names.iter().map(|n| hit(n, Class::Shot)).collect()
}

fn found(asked: Asked, main: Vec<Hit>, others: Vec<Hit>) -> Found {
    Found { asked, main_total: main.len() as u64, main, others_total: others.len() as u64, others, needs_reading: false }
}

/// What the host's side says of a text: here every text that has one of these words.
fn asks(text: &str, reading: bool) -> bool {
    text.starts_with("截图") || text.starts_with("录屏") || reading && !text.is_empty()
}

/// The question among the effects.
fn asked(fx: &[Effect]) -> Option<(String, bool)> {
    fx.iter().find_map(|e| if let Effect::FindShots { text, all, .. } = e { Some((text.clone(), *all)) } else { None })
}

fn used(fx: &[Effect]) -> Option<(u64, Place, ShotItem)> {
    fx.iter().find_map(|e| if let Effect::UseShot { ticket, place, item } = e { Some((*ticket, place.clone(), *item)) } else { None })
}

impl H {
    fn new() -> H {
        H::with(Settings::default(), &[])
    }

    fn with(settings: Settings, items: &[&str]) -> H {
        let b = RectPx { left: 0, top: 0, right: 1920, bottom: 1080 };
        let monitors = vec![MonitorInfo { primary: true, bounds: b, work: RectPx { bottom: 1032, ..b }, dpi: Dpi(96) }];
        let s = Session::with_actions(settings, UserData::default(), monitors, ActionSettings::default());
        let mut h = H { s, now: 0, questions: Vec::new(), files: Vec::new() };
        h.s.ask_for_shots_by(asks);
        let mut b = CatalogBuilder::new();
        for src in SOURCES {
            b.apply(src, ScanOutcome::Ok(Vec::new()));
        }
        h.ev(Event::CatalogReady(std::sync::Arc::new(b.build())));
        for p in items {
            h.ev(Event::Command(Command::AddUserItem { path: (*p).into(), is_dir: false }));
        }
        h.ev(Event::ShotsOn(true));
        h.ev(Event::Hotkey { focused: false, at: AT });
        h
    }

    fn reading() -> H {
        let mut settings = Settings::default();
        settings.shots.read = ReadPictures::On;
        H::with(settings, &[])
    }

    fn ev(&mut self, e: Event) -> Vec<Effect> {
        self.now += 1;
        let fx = self.s.handle(self.now, e);
        for e in &fx {
            match e {
                Effect::FindShots { id, text, all } => self.questions.push((*id, text.clone(), *all)),
                Effect::FindFiles { id, limit, .. } => self.files.push((*id, *limit)),
                _ => {}
            }
        }
        fx
    }

    fn type_text(&mut self, text: &str) -> Vec<Effect> {
        let fx = self.ev(Event::TextChanged(text.into()));
        if let Some(text) = self.s.notes_wanted().map(str::to_string) {
            self.ev(Event::NotesFound { text, notes: Vec::new() });
        }
        fx
    }

    /// The answer to the last question.
    fn answer(&mut self, found: Found) -> Vec<Effect> {
        let id = self.questions.last().expect("it was asked").0;
        self.ev(Event::ShotsFound { id, found })
    }

    fn answer_files(&mut self, names: &[&str]) {
        let id = self.files.last().expect("files were asked for").0;
        let row = |n: &&str| {
            let Place::File(path) = place(n) else { unreachable!() };
            FileRow { name: (*n).into(), name_marks: vec![], folder: r"D:\图".into(), is_folder: false, changed: None, path: FilePath(path) }
        };
        self.ev(Event::FilesFound { id, total: names.len() as u64, files: names.iter().map(row).collect() });
    }

    /// Types `text`, and gives the answer the way the host does.
    fn type_with(&mut self, text: &str, found: Found) {
        assert_eq!(asked(&self.type_text(text)), Some((text.into(), false)));
        self.answer(found);
        self.drawn(1);
    }

    fn drawn(&mut self, at: u32) {
        if let Some(generation) = self.s.files_unshown() {
            self.ev(Event::FilesShown { generation, at });
        }
    }

    fn key(&mut self, key: Key, made: u32) -> Vec<Effect> {
        self.ev(Event::KeyMade { key, composing: false, held: false, made })
    }

    fn click(&mut self, n: usize, made: u32) -> Vec<Effect> {
        self.ev(Event::Pressed { spot: Spot::Elsewhere, double: false, double_click_ms: 500, made });
        self.ev(Event::RowClicked(n))
    }

    fn picks(&self) -> Vec<String> {
        self.s.view().picks().map(|(_, p)| shown(p)).collect()
    }

    fn headings(&self) -> Vec<Section> {
        self.s.view().lines.iter().filter_map(|l| if let Line::Header(s) = l { Some(*s) } else { None }).collect()
    }

    fn selected(&self) -> String {
        let v = self.s.view();
        v.selected.and_then(|n| v.pick(n)).map(shown).unwrap_or_default()
    }

    /// Down until this is selected, with keys made at `made`.
    fn go_to(&mut self, name: &str, made: u32) {
        for _ in 0..self.s.view().pick_count() {
            if self.selected() == name {
                return;
            }
            self.key(Key::Down, made);
        }
        assert_eq!(self.selected(), name);
    }

    /// What the host does with [`Effect::ReadPictures`].
    fn read_pictures(&mut self, fx: &[Effect]) -> Vec<Effect> {
        let [Effect::ReadPictures { on }] = fx else { panic!("{fx:?}") };
        let mut settings = self.s.settings().clone();
        settings.shots.read = if *on { ReadPictures::On } else { ReadPictures::Off };
        self.ev(Event::SettingsChanged(settings))
    }

    fn menu(&mut self, name: &str) -> Vec<ShotItem> {
        let n = self.picks().iter().position(|p| p == name).unwrap();
        let fx = self.ev(Event::RowMenu(n));
        fx.into_iter().find_map(|e| if let Effect::ShowShotMenu { items, .. } = e { Some(items) } else { None }).unwrap()
    }
}

fn shown(p: Pick<'_>) -> String {
    match p {
        Pick::Entry(r) => r.entry.name.display.to_string(),
        Pick::Extension(r) => r.extension.display.to_string(),
        Pick::Note(n) => n.name.clone(),
        Pick::File(f) => f.name.clone(),
        Pick::MoreFiles => MORE_FILES.into(),
        Pick::Shot(h) if h.name.is_empty() => format!("{:?}", h.place),
        Pick::Shot(h) => h.name.clone(),
        Pick::MoreShots(_) => MORE.into(),
        Pick::ReadAnswer(on) => if on { YES } else { NO }.into(),
        Pick::Action(a) => a.action.display().into_owned(),
    }
}

fn names(n: usize) -> Vec<String> {
    (0..n).map(|n| format!("{n:03}.png")).collect()
}

fn refs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

/// REQ-1512.
#[test]
fn asked_for_once_and_only_when_they_show() {
    let mut h = H::new();
    assert_eq!(asked(&h.type_text("chrome")), None, "no word for them");
    assert_eq!(asked(&h.type_text("截图")), Some(("截图".into(), false)));
    assert_eq!(asked(&h.ev(Event::NotesChanged)), None, "once");
    assert_eq!(asked(&h.ev(Event::ShotsChanged)), Some(("截图".into(), false)), "others may be there now");
    h.answer(found(Asked::Shots, shots(&["a.png"]), vec![]));
    h.ev(Event::Pasted(PastedPaths(vec![r"C:\a".into()])));
    assert!(h.s.view().shots.is_empty());
    assert_eq!(asked(&h.type_text("截图 a")), None, "with something attached");

    let mut h = H::new();
    h.ev(Event::ShotsOn(false));
    assert_eq!(asked(&h.type_text("截图")), None, "not searched");
    assert_eq!(asked(&h.ev(Event::ShotsOn(true))), Some(("截图".into(), false)));
    h.answer(found(Asked::Shots, shots(&["a.png"]), vec![]));
    assert_eq!(h.picks(), [ACTION, "a.png", SEARCH, SAVE]);
    h.ev(Event::ShotsOn(false));
    assert_eq!(h.picks(), [ACTION, SEARCH, SAVE], "gone at once");
}

/// REQ-1512, REQ-1514: after the actions and the notes, before the files, each part under its heading.
#[test]
fn where_they_stand() {
    let mut h = H::new();
    h.ev(Event::FilesOn(true));
    h.type_text("截图");
    h.ev(Event::NotesChanged);
    let note = NoteRow { note: [1; 16], name: "笔记".into(), name_marks: vec![], text: String::new(), text_marks: vec![] };
    h.ev(Event::NotesFound { text: "截图".into(), notes: vec![note] });
    h.answer_files(&["截图.txt"]);
    h.answer(found(Asked::Shots, vec![hit("a.png", Class::Shot), clip(7)], vec![hit("b.png", Class::Picture)]));
    assert_eq!(h.picks(), [ACTION, "笔记", "a.png", "Clip(7)", "b.png", "截图.txt", SEARCH, SAVE]);
    assert_eq!(h.headings(), [Section::Shots, Section::OtherPictures]);
    assert_eq!(h.s.view().pick_count(), h.picks().len());
    // Notes that come later still go above them.
    h.ev(Event::NotesChanged);
    h.ev(Event::NotesFound { text: "截图".into(), notes: vec![] });
    assert_eq!(h.picks(), [ACTION, "a.png", "Clip(7)", "b.png", "截图.txt", SEARCH, SAVE]);

    h.type_text("录屏");
    assert!(h.s.view().shots.is_empty(), "of another text");
    h.answer(found(Asked::Films, vec![hit("a.mp4", Class::Film)], vec![]));
    assert_eq!(h.headings(), [Section::Films]);
    h.type_with("截图 b", found(Asked::Shots, vec![], vec![hit("b.png", Class::Picture)]));
    assert_eq!(h.headings(), [Section::OtherPictures], "no heading of nothing");
    assert_eq!(h.selected(), "b.png", "nothing is above it");
}

/// REQ-1513, REQ-1519, K-1501: Enter does what it did without them. The word alone has the other pictures too.
#[test]
fn the_action_stays_the_selected_one() {
    let mut h = H::new();
    h.type_with("截图", found(Asked::Shots, shots(&["a.png"]), vec![hit("b.png", Class::Picture)]));
    assert_eq!((h.picks(), h.headings()), ([ACTION, "a.png", "b.png", SEARCH, SAVE].map(String::from).to_vec(), vec![Section::Shots, Section::OtherPictures]));
    h.type_text("");
    h.type_with("截图", found(Asked::Shots, shots(&["a.png"]), vec![]));
    assert_eq!((h.selected().as_str(), h.s.view().line_of_pick(0), h.s.view().top), (ACTION, Some(0), 0));
    let fx = h.key(Key::Enter, 9);
    assert!(fx.iter().any(|e| matches!(e, Effect::Run { action: Action::Named(_), .. })), "{fx:?}");
}

/// REQ-1519: keys and clicks are for what was on the screen when they were made.
#[test]
fn input_from_before_they_showed() {
    let answer = || found(Asked::Shots, shots(&["a.png"]), vec![]);
    let mut h = H::new();
    h.type_text("截图 发票");
    h.answer(answer());
    assert_eq!(h.selected(), "a.png");
    assert!(h.s.files_unshown().is_some());
    let fx = h.key(Key::Enter, 90);
    assert!(fx.iter().any(|e| matches!(e, Effect::Run { action: Action::Content(ContentAction::WebSearch(_)), .. })), "{fx:?}");

    let mut h = H::new();
    h.type_text("截图 发票");
    h.answer(answer());
    h.drawn(100);
    assert!(h.click(0, 90).is_empty(), "the web search stood there");
    assert_eq!(used(&h.click(0, 110)).map(|u| u.1), Some(place("a.png")));

    // One that was on the screen opens, also where it does not show any more.
    let mut h = H::new();
    h.type_with("截图 发票", answer());
    h.ev(Event::ShotsChanged);
    h.answer(found(Asked::Shots, shots(&["b.png"]), vec![]));
    assert_eq!(used(&h.key(Key::Enter, 90)).map(|u| u.1), Some(place("a.png")));

    // Unless the person went somewhere, the first is selected; else what they went to.
    let mut h = H::new();
    h.type_text("截图 发票");
    h.key(Key::Down, 5);
    h.answer(answer());
    assert_eq!(h.selected(), SAVE);
}

/// An answer never replaces a later one.
#[test]
fn answers_out_of_order() {
    let mut h = H::new();
    h.type_text("截图 发票");
    h.ev(Event::ShotsChanged);
    let ids: Vec<u64> = h.questions.iter().map(|q| q.0).collect();
    h.ev(Event::ShotsFound { id: ids[1], found: found(Asked::Shots, shots(&["new.png"]), vec![]) });
    h.ev(Event::ShotsFound { id: ids[0], found: found(Asked::Shots, shots(&["old.png"]), vec![]) });
    assert_eq!(h.selected(), "new.png");
    h.type_text("截图");
    h.type_text("截图 发票");
    h.ev(Event::ShotsFound { id: ids[1], found: found(Asked::Shots, shots(&["new.png"]), vec![]) });
    assert!(h.s.view().shots.is_empty(), "the same text again is another question");
}

/// REQ-1517.
#[test]
fn eight_of_each_part_and_then_all_with_their_number() {
    let all = names(300);
    let answer = |n: usize| {
        let (main, others) = (shots(&refs(&all[..n.min(300)])), names(n.min(20)).iter().map(|n| hit(&format!("p{n}"), Class::Picture)).collect());
        Found { main_total: 300, others_total: 20, ..found(Asked::Shots, main, others) }
    };
    let mut h = H::new();
    h.type_with("截图 a", answer(FEW));
    let v = h.s.view();
    assert_eq!(v.lines.iter().filter(|l| matches!(l, Line::Shot(_))).count(), 2 * FEW);
    assert_eq!(v.lines.iter().filter(|l| matches!(l, Line::MoreShots(_))).count(), 2);
    assert_eq!((v.shots_totals, v.pick_count()), ([None, None], h.picks().len()));

    h.go_to(MORE, 50);
    let fx = h.key(Key::Enter, 60);
    assert_eq!(asked(&fx), Some(("截图 a".into(), true)));
    assert!(h.s.visible() && used(&fx).is_none());
    assert_eq!(asked(&h.key(Key::Enter, 61)), None, "once");
    h.answer(answer(MOST));
    h.drawn(70);
    let v = h.s.view();
    assert_eq!((v.shots.len(), v.shots_totals), (MOST + FEW, [Some(300), None]));
    assert!(!v.lines.contains(&Line::MoreShots(ShotPart::Main)) && v.lines.contains(&Line::MoreShots(ShotPart::Others)));
    assert_eq!(h.selected(), all[FEW], "the first of the new ones");
    let line = v.line_of_pick(v.selected.unwrap()).unwrap();
    assert!((v.top..v.top + h.s.session_lines()).contains(&line), "and it is seen");

    // The other part is there already.
    h.go_to(MORE, 75);
    assert_eq!(asked(&h.key(Key::Enter, 80)), None);
    assert_eq!((h.s.view().shots.len(), h.s.view().shots_totals), (MOST + 20, [Some(300), Some(20)]));
    assert_eq!(h.selected(), "p008.png");
    assert_eq!(asked(&h.type_text("截图 b")), Some(("截图 b".into(), false)), "for another text it begins anew");
}

/// REQ-1515, K-1508: without a word for them, three at most, and no heading.
#[test]
fn by_the_text_in_pictures_alone() {
    let mut h = H::with(Settings { shots: ft_launcher_core::settings::ShotSearch { read: ReadPictures::On, ..Default::default() }, ..Settings::default() }, &[r"D:\docs\发票.txt"]);
    let snippet = Some(Snippet { text: "发票金额".into(), marks: vec![0, 1] });
    let main: Vec<Hit> = shots(&["a.png", "b.png", "c.png", "d.png"]).into_iter().map(|h| Hit { snippet: snippet.clone(), ..h }).collect();
    h.type_with("发票", Found { main_total: 9, ..found(Asked::Text, main, vec![]) });
    assert_eq!(h.picks(), ["发票.txt", "a.png", "b.png", "c.png", SEARCH, SAVE]);
    assert!(h.headings().is_empty());
    assert_eq!(h.selected(), "发票.txt");
    // Notes of a later answer do not take their place.
    let note = NoteRow { note: [1; 16], name: "笔记".into(), name_marks: vec![], text: String::new(), text_marks: vec![] };
    h.ev(Event::NotesChanged);
    h.ev(Event::NotesFound { text: "发票".into(), notes: vec![note] });
    assert_eq!(h.picks(), ["发票.txt", "笔记", "a.png", "b.png", "c.png", SEARCH, SAVE]);
    // Switched off, there is nothing to find any more.
    let mut settings = h.s.settings().clone();
    settings.shots.read = ReadPictures::Off;
    assert_eq!(asked(&h.ev(Event::SettingsChanged(settings))), None);
    assert!(h.s.view().shots.is_empty());
}

/// 1.3 of the spec: whichever of the two answers comes first.
#[test]
fn a_file_is_not_there_twice() {
    for shots_first in [true, false] {
        let mut h = H::new();
        h.ev(Event::FilesOn(true));
        h.type_text("截图 a");
        let answer = || found(Asked::Shots, shots(&["a1.png", "a2.png"]), vec![]);
        // Of another case, as Windows takes it for the same.
        let files = ["A1.PNG", "a3.png"];
        if shots_first {
            h.answer(answer());
            h.answer_files(&files);
        } else {
            h.answer_files(&files);
            assert_eq!(h.selected(), "A1.PNG");
            h.drawn(10);
            h.answer(answer());
        }
        assert_eq!(h.picks(), ["a1.png", "a2.png", "a3.png", SEARCH, SAVE], "{shots_first}");
        assert_eq!(h.selected(), "a1.png");
    }
    // More files are asked for in the place of those that show above them.
    let mut h = H::new();
    h.ev(Event::FilesOn(true));
    h.type_text("截图 a");
    let all = names(FEW_FILES + 1);
    h.answer_files(&refs(&all));
    assert_eq!(h.files.len(), 1);
    h.answer(found(Asked::Shots, shots(&["000.png", "001.png", "other.png"]), vec![]));
    assert_eq!(h.files.last().unwrap().1, FEW_FILES + 3);
    // One that the person went to stays selected where it shows now.
    let mut h = H::new();
    h.ev(Event::FilesOn(true));
    h.type_text("截图 a");
    h.answer_files(&["a1.png", "a2.png"]);
    h.drawn(1);
    h.key(Key::Down, 5);
    h.answer(found(Asked::Shots, shots(&["a0.png", "a2.png"]), vec![]));
    assert_eq!((h.selected().as_str(), h.picks().len()), ("a2.png", 5));
}

/// REQ-1518, K-1507.
#[test]
fn the_question_about_reading_pictures() {
    let needs = |main| Found { needs_reading: true, ..found(Asked::Shots, main, vec![]) };
    let mut h = H::new();
    h.type_with("截图 发票", needs(vec![]));
    assert_eq!(h.picks(), [YES, NO, SEARCH, SAVE]);
    assert_eq!(h.s.view().lines[0], Line::ReadPictures);
    assert_eq!(h.selected(), SEARCH, "never the answer");
    h.type_with("截图 发票 a", needs(shots(&["a.png"])));
    assert_eq!((h.picks(), h.selected().as_str()), (["a.png", YES, NO, SEARCH, SAVE].map(String::from).to_vec(), "a.png"));

    // 开启: it is saved, and asked again with the text of the pictures.
    h.go_to(YES, 50);
    let fx = h.key(Key::Enter, 60);
    let fx = h.read_pictures(&fx);
    assert!(fx.contains(&Effect::SaveSettings) && h.s.visible());
    assert_eq!(h.s.settings().shots.read, ReadPictures::On);
    assert_eq!(asked(&fx), Some(("截图 发票 a".into(), false)));
    assert_eq!(h.picks(), ["a.png", SEARCH, SAVE]);
    assert!(used(&h.key(Key::Enter, 61)).is_none(), "a second Enter before a frame shows it opens nothing");
    h.drawn(70);
    assert!(used(&h.key(Key::Enter, 80)).is_some());

    // 不用了: for good. The pointer reaches it as well.
    let mut h = H::new();
    h.type_with("截图 发票", needs(vec![]));
    let fx = h.click(1, 60);
    h.read_pictures(&fx);
    assert_eq!((h.s.settings().shots.read, h.picks()), (ReadPictures::Off, [SEARCH, SAVE].map(String::from).to_vec()));
    h.type_with("截图 收据", needs(vec![]));
    assert_eq!(h.picks(), [SEARCH, SAVE]);

    // Recordings are not read, so nobody is asked for them.
    let mut h = H::new();
    h.type_with("录屏 发票", Found { needs_reading: true, ..found(Asked::Films, vec![hit("a.mp4", Class::Film)], vec![]) });
    assert_eq!(h.picks(), ["a.mp4", SEARCH, SAVE]);
}

/// The question alone: nothing is selected, and the arrows still reach it.
#[test]
fn the_question_with_nothing_else() {
    let mut off = ActionSettings::default();
    for k in [ft_actions_core::registry::ContentKind::WebSearch, ft_actions_core::registry::ContentKind::SaveAsNote] {
        off.disabled.insert(k.into());
    }
    let mut h = H::new();
    h.ev(Event::ActionSettingsChanged(off));
    h.type_with("截图 发票", Found { needs_reading: true, ..found(Asked::Shots, vec![], vec![]) });
    assert_eq!((h.picks(), h.s.view().selected), ([YES, NO].map(String::from).to_vec(), None));
    assert!(h.key(Key::Enter, 40).is_empty());
    h.key(Key::Up, 41);
    assert_eq!(h.selected(), NO);
    h.key(Key::Up, 42);
    assert_eq!(h.selected(), YES);
    assert!(!h.s.view().lines.iter().any(|l| matches!(l, Line::Status(_))));
}

/// The wheel takes the selection along, but not onto an answer.
#[test]
fn the_wheel_does_not_select_an_answer() {
    let mut h = H::new();
    let main = shots(&refs(&names(FEW)));
    h.type_with("截图 发票", Found { needs_reading: true, ..found(Asked::Shots, main, vec![]) });
    for lines in [1, 1, 1, 1, 1, -1, -1, -1, -1, -1] {
        h.ev(Event::Scrolled(lines));
        assert!(![YES, NO].contains(&h.selected().as_str()), "{lines}: {}", h.selected());
    }
}

/// REQ-1521: like a file, and nothing is learned of it.
#[test]
fn a_file_opens_and_leaves_no_trace() {
    let mut h = H::new();
    h.type_with("截图 a", found(Asked::Shots, shots(&["a.png", "b.png"]), vec![]));
    assert_eq!(h.s.view().pick(0).unwrap().pin_key(), None);
    assert!(h.ev(Event::PinToggled).is_empty());
    let fx = h.key(Key::Enter, 9);
    assert!(fx.contains(&Effect::Hide { restore_previous: false }));
    let (ticket, at, item) = used(&fx).unwrap();
    assert_eq!((at, item), (place("a.png"), ShotItem::Open));
    assert!(h.s.has_pending_actions() && h.s.view().shots.is_empty(), "nothing is kept while the window is hidden");
    assert!(h.ev(Event::ActionFinished { ticket, outcome: ActionOutcome::Done }).is_empty());
    assert!(!h.s.has_pending_actions() && h.s.user().recents.is_empty());

    // Gone: told, and it goes, in the next showing too until others were found since.
    h.ev(Event::Hotkey { focused: false, at: AT });
    h.answer(found(Asked::Shots, shots(&["a.png", "b.png"]), vec![]));
    h.drawn(10);
    let (ticket, ..) = used(&h.key(Key::Enter, 20)).unwrap();
    h.ev(Event::Hotkey { focused: false, at: AT });
    h.answer(found(Asked::Shots, shots(&["a.png", "b.png"]), vec![]));
    let fx = h.ev(Event::ActionFinished { ticket, outcome: ActionOutcome::Failed(Failure::Missing) });
    assert!(fx.contains(&Effect::Notify(Notice::FileFailed { name: "a.png".into() })));
    assert!(fx.contains(&Effect::ShotGone { place: place("a.png") }));
    assert_eq!(h.picks(), ["b.png", SEARCH, SAVE]);
    let before = h.questions.last().unwrap().0;
    h.ev(Event::ShotsChanged);
    h.ev(Event::ShotsFound { id: before, found: found(Asked::Shots, shots(&["a.png", "b.png"]), vec![]) });
    assert_eq!(h.picks(), ["b.png", SEARCH, SAVE], "no news of it");
    h.answer(found(Asked::Shots, shots(&["a.png", "b.png"]), vec![]));
    assert_eq!(h.picks().len(), 4, "it was put back");
    h.drawn(90);

    // Another failure is told, and it stays.
    let (ticket, ..) = used(&h.click(0, 99)).unwrap();
    let fx = h.ev(Event::ActionFinished { ticket, outcome: ActionOutcome::Failed(Failure::Refused) });
    assert_eq!(fx, [Effect::Notify(Notice::FileFailed { name: "a.png".into() })]);
}

/// A file that is gone does not come back as a file of 14's in the place it had here.
#[test]
fn a_file_that_is_gone_is_gone_from_the_files_too() {
    let mut h = H::new();
    h.ev(Event::FilesOn(true));
    let show = |h: &mut H| {
        h.answer(found(Asked::Shots, shots(&["a.png"]), vec![]));
        h.answer_files(&["a.png", "b.txt"]);
        h.drawn(10);
    };
    h.type_text("截图 a");
    show(&mut h);
    let (ticket, ..) = used(&h.key(Key::Enter, 20)).unwrap();
    h.ev(Event::Hotkey { focused: false, at: AT });
    show(&mut h);
    let fx = h.ev(Event::ActionFinished { ticket, outcome: ActionOutcome::Failed(Failure::Missing) });
    assert!(fx.iter().any(|e| matches!(e, Effect::FileGone { .. })), "{fx:?}");
    assert_eq!(h.picks(), ["b.txt", SEARCH, SAVE]);
}

/// Windows compares paths without case, and the two that look for files may write one in different ways.
#[test]
fn one_file_with_two_spellings_is_one() {
    let both = || {
        let mut h = H::new();
        h.ev(Event::FilesOn(true));
        h.type_text("截图 a");
        h
    };
    // The selection stays on it as it moves up to those of 15.
    let mut h = both();
    h.answer_files(&["A1.PNG", "A2.PNG"]);
    h.drawn(10);
    h.key(Key::Down, 20);
    assert_eq!(h.selected(), "A2.PNG");
    h.answer(found(Asked::Shots, shots(&["a2.png", "a0.png"]), vec![]));
    assert_eq!((h.selected().as_str(), h.picks().len()), ("a2.png", 5));

    // So does a key from before that showed.
    let mut h = both();
    h.answer_files(&["A1.PNG", "A2.PNG"]);
    h.drawn(10);
    h.answer(found(Asked::Shots, shots(&["a0.png", "a2.png"]), vec![]));
    h.key(Key::Down, 20);
    assert_eq!(h.selected(), "a2.png");

    // One that is gone is gone in both, whichever it was opened as.
    let mut h = both();
    h.answer(found(Asked::Shots, shots(&["a.png"]), vec![]));
    h.answer_files(&["A.PNG", "b.txt"]);
    h.drawn(10);
    let (ticket, ..) = used(&h.key(Key::Enter, 20)).unwrap();
    h.ev(Event::Hotkey { focused: false, at: AT });
    h.answer(found(Asked::Shots, shots(&["a.png"]), vec![]));
    h.answer_files(&["A.PNG", "b.txt"]);
    h.drawn(30);
    h.ev(Event::ActionFinished { ticket, outcome: ActionOutcome::Failed(Failure::Missing) });
    assert_eq!(h.picks(), ["b.txt", SEARCH, SAVE]);

    let mut h = both();
    h.answer_files(&["A.PNG", "b.txt"]);
    h.drawn(10);
    let fx = h.key(Key::Enter, 20);
    let ticket = fx.iter().find_map(|e| if let Effect::Launch { ticket, .. } = e { Some(*ticket) } else { None }).expect("a file opens");
    h.ev(Event::Hotkey { focused: false, at: AT });
    h.answer(found(Asked::Shots, shots(&["a.png"]), vec![]));
    h.answer_files(&["A.PNG", "b.txt"]);
    h.drawn(30);
    let fx = h.ev(Event::LaunchFinished { ticket, outcome: LaunchOutcome::Gone });
    assert!(fx.iter().any(|e| matches!(e, Effect::FileGone { .. })) && fx.iter().any(|e| matches!(e, Effect::ShotGone { .. })), "{fx:?}");
    assert_eq!(h.picks(), ["b.txt", SEARCH, SAVE]);
}

/// REQ-1522.
#[test]
fn one_of_the_clipboard_opens_the_history() {
    let mut h = H::new();
    h.type_with("截图 a", found(Asked::Shots, vec![clip(7)], vec![]));
    assert_eq!(h.key(Key::Enter, 9), [Effect::OpenClip { clip: 7 }]);
}

/// REQ-1523, K-1518.
#[test]
fn the_menu() {
    use ShotItem::*;
    let answer = || {
        let odd = Hit { place: Place::File(vec![0x44, 0x3A, 0x5C, 0xD800]), ..hit("odd", Class::Picture) };
        let film = Hit { name: "odd film".into(), class: Class::Film, place: Place::File(vec![0x44, 0x3A, 0x5C, 0xD801]), ..odd.clone() };
        let of_films = [hit("a.mp4", Class::Film), hit("b.gif", Class::Film), film];
        found(Asked::Shots, [hit("a.png", Class::Shot), clip(7)].into_iter().chain(of_films).collect(), vec![odd])
    };
    let mut h = H::new();
    h.type_with("截图 a", answer());
    assert_eq!(h.menu("a.png"), [CopyPicture, OpenLocation, CopyPath]);
    assert_eq!(h.selected(), "a.png");
    assert!(h.ev(Event::ShotMenuChosen { place: place("a.png"), item: Pin }).is_empty(), "it was not offered");
    h.s.replace_extensions([], Some(Text::new("FinalTools 截图", "FinalTools Screenshot")));
    assert_eq!(h.menu("a.png"), [CopyPicture, Pin, OpenLocation, CopyPath]);
    assert_eq!(h.menu("a.mp4"), [CopyFile, OpenLocation, CopyPath]);
    assert_eq!(h.menu("b.gif"), [CopyFile, OpenLocation, CopyPath], "made from a recording");
    assert_eq!(h.menu("odd film"), [OpenLocation], "its path is no text");
    assert_eq!(h.menu("Clip(7)"), [CopyPicture, Pin]);
    assert_eq!(h.menu("odd"), [CopyPicture, Pin, OpenLocation], "its path is no text");
    assert!(h.ev(Event::ShotMenuChosen { place: place("gone.png"), item: OpenLocation }).is_empty());

    for (at, item, back) in [(place("a.png"), CopyPicture, true), (place("b.gif"), CopyFile, true), (place("a.png"), OpenLocation, false), (Place::Clip(7), Pin, false)] {
        let mut h = H::new();
        h.s.replace_extensions([], Some(Text::new("FinalTools 截图", "FinalTools Screenshot")));
        h.type_with("截图 a", answer());
        let fx = h.ev(Event::ShotMenuChosen { place: at.clone(), item });
        assert!(fx.contains(&Effect::Hide { restore_previous: back }), "{item:?}: {fx:?}");
        let (ticket, used, what) = used(&fx).unwrap();
        assert_eq!((used, what), (at.clone(), item));
        let failed = |h: &mut H, failure| h.ev(Event::ActionFinished { ticket, outcome: ActionOutcome::Failed(failure) });
        if let Place::Clip(_) = at {
            assert_eq!(failed(&mut h, Failure::Missing), [Effect::Notify(Notice::ShotGone), Effect::ShotGone { place: at }]);
        } else if item == CopyFile {
            // It leaves the results as well (REQ-1521).
            let fx = failed(&mut h, Failure::Missing);
            assert!(fx.contains(&Effect::Notify(Notice::FileFailed { name: "b.gif".into() })) && fx.contains(&Effect::ShotGone { place: at }), "{fx:?}");
        } else if item == CopyPicture {
            assert_eq!(failed(&mut h, Failure::ClipboardBusy), [Effect::Notify(Notice::ShotFailed { item, failure: Failure::ClipboardBusy })]);
        }
    }
}

/// SAFE-1505: what the host logs of an effect or an event tells no names.
#[test]
fn nothing_of_them_is_printed() {
    let secret = "秘密";
    let mut h = H::reading();
    h.type_with("截图 a", found(Asked::Shots, shots(&[secret]), vec![]));
    let fx = h.key(Key::Enter, 9);
    assert!(used(&fx).is_some() && !format!("{fx:?}").contains(secret));
    assert!(!format!("{:?}", Event::ShotsFound { id: 1, found: found(Asked::Shots, shots(&[secret]), vec![]) }).contains(secret));
}
