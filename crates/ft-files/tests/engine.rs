//! The file search on folders that are really there, in the folder for temporary files. Only names made here are
//! printed.

use std::collections::BTreeSet;
use std::fs;
use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant, SystemTime};

use ft_files::engine::{Engine, Places, Setup, Times};
use ft_files::win::{open_folder, Journal};
use ft_files_core::rules::Range;
use ft_files_core::tier::Tier;
use ft_files_core::wire::{self, File, FromFiles, Settings, State, Status};

/// A folder that is gone at the end of the test.
struct Room(PathBuf);

impl Room {
    fn new(name: &str) -> Room {
        let path = std::env::temp_dir().join(format!("ft-files-test-{}-{name}", std::process::id()));
        fs::create_dir_all(path.join("docs")).unwrap();
        fs::create_dir_all(path.join("more")).unwrap();
        Room(fs::canonicalize(path).unwrap())
    }
    /// A path in it, as a person writes it.
    fn path(&self, rest: &str) -> String {
        let all = self.0.join(rest);
        all.to_str().unwrap().trim_start_matches(r"\\?\").trim_end_matches('\\').to_owned()
    }
    fn write(&self, rest: &str) {
        let path = self.0.join(rest);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Run {
    engine: Option<Engine>,
    from: Receiver<FromFiles>,
    asked: u64,
    choices: u32,
    status: Option<Status>,
}

fn settings(range: Range) -> Settings {
    Settings { range, tier: Tier::Packed, added: vec![], excluded: vec![], secondary: Some(vec![]) }
}

/// Most threads of the engine give way to every other program, so on a busy computer things take long.
const SOON: Duration = Duration::from_secs(180);

impl Run {
    fn new(room: &Room, settings: Settings, follow: bool) -> Run {
        Run::reading_again(room, settings, follow, Duration::from_millis(200))
    }
    fn reading_again(room: &Room, settings: Settings, follow: bool, again: Duration) -> Run {
        let (tell, from) = channel();
        let places =
            Places { drives: vec![room.path("")[..2].into()], personal: vec![room.path("docs")], windows: "".into() };
        let ms = Duration::from_millis;
        let times = Times { look: ms(50), places: ms(300), again, save: ms(200), retry: ms(50) };
        let setup = Setup {
            folder: room.0.join("index"),
            settings,
            places: Box::new(move || places.clone()),
            times,
            follow,
            tell: Box::new(move |m| drop(tell.send(m))),
        };
        Run { engine: Some(Engine::start(setup).unwrap()), from, asked: 0, choices: 0, status: None }
    }
    fn search(&mut self, text: &str) -> (Vec<File>, u64) {
        self.asked += 1;
        self.engine.as_ref().unwrap().search(self.asked, text.into(), 50);
        let end = Instant::now() + SOON;
        loop {
            match self.from.recv_timeout(end - Instant::now()).expect("an answer") {
                FromFiles::Found { id, total, hits } if id == self.asked => return (hits, total),
                FromFiles::Status(s) => self.status = Some(s),
                _ => {}
            }
        }
    }
    /// Waits until a search finds just these, by their paths in the room.
    fn finds(&mut self, room: &Room, text: &str, want: &[&str]) {
        let want: BTreeSet<String> = want.iter().map(|w| room.path(w)).collect();
        let end = Instant::now() + SOON;
        loop {
            let (hits, total) = self.search(text);
            let have: BTreeSet<String> = hits.iter().map(|h| format!(r"{}\{}", h.folder, h.name)).collect();
            if have == want && total == want.len() as u64 && hits.len() == want.len() {
                return;
            }
            assert!(Instant::now() < end, "{text}: {have:?}, {total} in all, not {want:?}");
            std::thread::sleep(Duration::from_millis(30));
        }
    }
    fn waits_for(&mut self, what: impl Fn(&Status) -> bool) -> Status {
        let end = Instant::now() + SOON;
        loop {
            if let Some(s) = self.status.take_if(|s| what(s)) {
                return s;
            }
            match self.from.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(FromFiles::Status(s)) => self.status = Some(s),
                Ok(_) => {}
                Err(_) => panic!("the state is {:?}", self.status),
            }
        }
    }
    /// Whether it is told that the last answer is old, within this time.
    fn changed(&mut self, within: Duration) -> bool {
        let end = Instant::now() + within;
        loop {
            match self.from.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(FromFiles::Changed {}) => return true,
                Ok(FromFiles::Status(s)) => self.status = Some(s),
                Ok(_) => {}
                Err(_) => return false,
            }
        }
    }
    /// Tells it of a gone file, and whether it has looked within this time.
    fn looks(&mut self, room: &Room, gone: &str) -> u64 {
        self.asked += 1;
        self.engine.as_ref().unwrap().look(self.asked, room.path(gone).encode_utf16().collect());
        self.asked
    }
    fn looked(&mut self, want: u64, within: Duration) -> bool {
        let end = Instant::now() + within;
        loop {
            match self.from.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(FromFiles::Looked { id }) if id == want => return true,
                Ok(_) => {}
                Err(_) => return false,
            }
        }
    }
    fn current(&mut self) -> Status {
        self.waits_for(|s| s.state == State::Current)
    }
    fn set(&mut self, s: Settings) {
        self.choices += 1;
        self.engine.as_ref().unwrap().settings(self.choices, s);
    }
    fn quit(mut self) {
        drop(self.engine.take());
    }
}

/// Whether the drive of the room can be followed. Without that a test says so and only does what needs no journal.
fn followed(room: &Room) -> bool {
    let there = Journal::open(&room.path("")[..2]).is_ok();
    if !there {
        eprintln!("no change journal on this drive: only the way without one was tested");
    }
    there
}

/// The ways a drive is kept up to date.
fn ways(room: &Room) -> Vec<bool> {
    if followed(room) {
        vec![true, false]
    } else {
        vec![false]
    }
}

#[test]
fn finds_what_is_there_and_follows_what_changes() {
    for follow in ways(&Room::new("ways")) {
        let room = Room::new(&format!("follow-{follow}"));
        room.write(r"docs\季度报告.docx");
        room.write(r"docs\a\report one.txt");
        room.write(r"more\report two.txt");
        let mut run = Run::new(&room, settings(Range::Personal), follow);
        run.finds(&room, "report", &[r"docs\a\report one.txt"]);
        run.finds(&room, "jdbg", &[r"docs\季度报告.docx"]);
        let status = run.current();
        assert_eq!((status.names, status.not_followed.is_empty(), status.full), (3, follow, false));

        room.write(r"docs\b\c\report three.txt");
        run.finds(&room, "report", &[r"docs\a\report one.txt", r"docs\b\c\report three.txt"]);
        fs::rename(room.0.join(r"docs\b"), room.0.join(r"docs\a\moved")).unwrap();
        run.finds(&room, "report", &[r"docs\a\report one.txt", r"docs\a\moved\c\report three.txt"]);
        fs::rename(room.0.join(r"docs\a\report one.txt"), room.0.join(r"docs\other.txt")).unwrap();
        run.finds(&room, "report", &[r"docs\a\moved\c\report three.txt"]);
        // Out of what is searched, and back.
        fs::rename(room.0.join(r"docs\a"), room.0.join(r"more\a")).unwrap();
        run.finds(&room, "report", &[]);
        fs::rename(room.0.join(r"more\a"), room.0.join(r"docs\a")).unwrap();
        run.finds(&room, "report", &[r"docs\a\moved\c\report three.txt"]);
        fs::remove_dir_all(room.0.join(r"docs\a")).unwrap();
        run.finds(&room, "report", &[]);
        run.finds(&room, "other", &[r"docs\other.txt"]);
    }
}

/// 14's REQ-1449 and REQ-1450, on a drive that is followed and on one that is only read again.
#[test]
fn a_kind_shows_what_changed_last_first() {
    for follow in ways(&Room::new("kind-ways")) {
        let room = Room::new(&format!("kind-{follow}"));
        let day = Duration::from_secs(24 * 3600);
        let years_ago = SystemTime::now() - day * 1000;
        // Both dates: one that was only written long ago was put here just now.
        let set = |file: &str, at: SystemTime| {
            let f = fs::OpenOptions::new().write(true).open(room.0.join(file)).unwrap();
            f.set_times(fs::FileTimes::new().set_created(at).set_modified(at)).unwrap();
        };
        for (n, name) in [r"docs\a\one.pdf", r"docs\b\two.PDF", r"docs\c\three.pdf", r"docs\pdf notes.txt"].iter().enumerate() {
            room.write(name);
            if name.ends_with("two.PDF") {
                fs::write(room.0.join(format!("{name}:beside")), "one").unwrap();
            }
            set(name, years_ago + day * n as u32);
        }
        fs::create_dir(room.0.join(r"docs\pdf")).unwrap();
        let mut run = Run::reading_again(&room, settings(Range::Personal), follow, Duration::from_millis(200));
        let mut shows = |want: &[&str]| {
            let end = Instant::now() + SOON;
            loop {
                let (hits, _) = run.search("pdf");
                let have: Vec<&str> = hits.iter().map(|h| &*h.name).collect();
                if have == want {
                    let dated: Vec<bool> = hits.iter().map(|h| h.changed.is_some()).collect();
                    assert_eq!(dated, want.iter().map(|w| w.to_lowercase().ends_with(".pdf")).collect::<Vec<_>>());
                    return;
                }
                assert!(Instant::now() < end, "{have:?}, not {want:?}");
                std::thread::sleep(Duration::from_millis(30));
            }
        };
        let rest = ["pdf", "pdf notes.txt"];
        shows(&[&["three.pdf", "two.PDF", "one.pdf"][..], &rest].concat());
        // Written.
        fs::write(room.0.join(r"docs\a\one.pdf"), "more").unwrap();
        shows(&[&["one.pdf", "three.pdf", "two.PDF"][..], &rest].concat());
        // Read, and given another name: neither is a change.
        fs::read(room.0.join(r"docs\b\two.PDF")).unwrap();
        fs::rename(room.0.join(r"docs\c\three.pdf"), room.0.join(r"docs\c\3.pdf")).unwrap();
        shows(&[&["one.pdf", "3.pdf", "two.PDF"][..], &rest].concat());
        // Put here with a date of long ago.
        std::thread::sleep(Duration::from_millis(1100));
        room.write(r"docs\b\old.pdf");
        let f = fs::OpenOptions::new().write(true).open(room.0.join(r"docs\b\old.pdf")).unwrap();
        f.set_modified(years_ago).unwrap();
        drop(f);
        shows(&[&["old.pdf", "one.pdf", "3.pdf", "two.PDF"][..], &rest].concat());
        // Written beside its content, which stays as it is.
        std::thread::sleep(Duration::from_millis(1100));
        fs::write(room.0.join(r"docs\b\two.PDF:beside"), "two").unwrap();
        shows(&[&["two.PDF", "old.pdf", "one.pdf", "3.pdf"][..], &rest].concat());
        run.quit();
    }
}

#[test]
fn an_answer_that_grew_old_is_told_once() {
    let room = Room::new("old");
    room.write(r"docs\report one.txt");
    let mut run = Run::new(&room, settings(Range::Personal), followed(&room));
    run.finds(&room, "report", &[r"docs\report one.txt"]);
    run.current();
    run.search("report");
    room.write(r"docs\report two.txt");
    assert!(run.changed(SOON));
    room.write(r"docs\report three.txt");
    assert!(!run.changed(Duration::from_millis(500)), "nobody has asked since");
    run.finds(&room, "report", &[r"docs\report one.txt", r"docs\report two.txt", r"docs\report three.txt"]);
}

#[test]
fn looks_where_a_file_turned_out_to_be_gone() {
    let room = Room::new("look");
    room.write(r"docs\report one.txt");
    room.write(r"docs\a\b\report two.txt");
    // Without a journal, and not read again by itself.
    let mut run = Run::reading_again(&room, settings(Range::Personal), false, Duration::from_secs(3600));
    run.finds(&room, "report", &[r"docs\report one.txt", r"docs\a\b\report two.txt"]);
    run.current();
    for (gone, removed, left) in [(r"docs\report one.txt", None, 1), (r"docs\a\b\report two.txt", Some(r"docs\a"), 0)] {
        match removed {
            None => fs::remove_file(room.0.join(gone)).unwrap(),
            Some(folder) => fs::remove_dir_all(room.0.join(folder)).unwrap(),
        }
        let look = run.looks(&room, gone);
        assert!(run.looked(look, SOON));
        assert_eq!(run.search("report").1, left, "{gone}");
    }
    run.engine.as_ref().unwrap().look(99, vec![0x43]);
    assert!(run.looked(99, SOON), "told whatever the path is");
}

/// What is at the path of the folder now is not the folder the file was in.
#[test]
fn looks_above_a_folder_that_a_link_took_the_place_of() {
    for follow in ways(&Room::new("ways")) {
        let room = Room::new(&format!("replaced-{follow}"));
        room.write(r"docs\a\report one.txt");
        room.write(r"docs\b\other.txt");
        let mut run = Run::reading_again(&room, settings(Range::Personal), follow, Duration::from_secs(3600));
        run.finds(&room, "report", &[r"docs\a\report one.txt"]);
        run.current();
        fs::remove_dir_all(room.0.join(r"docs\a")).unwrap();
        link(&room, r"docs\a", r"docs\b");
        let look = run.looks(&room, r"docs\a\report one.txt");
        assert!(run.looked(look, SOON));
        assert_eq!(run.search("report").1, 0);
        assert_eq!(run.search("other").1, 1);
        fs::remove_dir(room.0.join(r"docs\a")).unwrap();
    }
}

#[test]
fn has_not_looked_before_the_folder_could_be_read() {
    let room = Room::new("look-busy");
    room.write(r"docs\busy\report one.txt");
    let mut run = Run::reading_again(&room, settings(Range::Personal), false, Duration::from_millis(200));
    run.finds(&room, "report", &[r"docs\busy\report one.txt"]);
    run.current();
    fs::remove_file(room.0.join(r"docs\busy\report one.txt")).unwrap();
    let busy = alone(&room, r"docs\busy");
    let look = run.looks(&room, r"docs\busy\report one.txt");
    assert!(!run.looked(look, Duration::from_secs(1)));
    drop(busy);
    assert!(run.looked(look, SOON));
    assert_eq!(run.search("report").1, 0);
}

/// Has a folder for this test alone, as another program may.
fn alone(room: &Room, folder: &str) -> fs::File {
    const LIST: u32 = 1;
    const PAUSE: Duration = Duration::from_millis(20);
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    let mut o = fs::OpenOptions::new();
    o.access_mode(LIST).share_mode(0).custom_flags(BACKUP_SEMANTICS);
    // The file search or a virus scanner may be reading it.
    let mut tries = (0..100).map(|_| o.open(room.0.join(folder)).inspect_err(|_| std::thread::sleep(PAUSE)));
    tries.find_map(Result::ok).expect("the folder for this test alone")
}

fn link(room: &Room, at: &str, to: &str) {
    let mut cmd = std::process::Command::new("cmd");
    let cmd = cmd.args(["/c", "mklink", "/J", &room.path(at), &room.path(to)]);
    assert!(cmd.stdout(std::process::Stdio::null()).status().unwrap().success());
}

#[test]
fn a_second_name_of_a_file_is_found_too() {
    let room = Room::new("names");
    room.write(r"more\first.txt");
    let mut run = Run::new(&room, settings(Range::Personal), followed(&room));
    run.current();
    fs::hard_link(room.0.join(r"more\first.txt"), room.0.join(r"docs\second.txt")).unwrap();
    run.finds(&room, "second", &[r"docs\second.txt"]);
    fs::remove_file(room.0.join(r"docs\second.txt")).unwrap();
    run.finds(&room, "second", &[]);
}

#[test]
fn starts_again_with_what_it_had_and_what_changed_since() {
    for follow in ways(&Room::new("ways 2")) {
        let room = Room::new(&format!("again-{follow}"));
        room.write(r"docs\report one.txt");
        room.write(r"docs\gone\report two.txt");
        let mut run = Run::new(&room, settings(Range::Personal), follow);
        run.finds(&room, "report", &[r"docs\report one.txt", r"docs\gone\report two.txt"]);
        run.current();
        run.quit();
        assert!(room.0.join(r"index\index").is_file());
        fs::remove_dir_all(room.0.join(r"docs\gone")).unwrap();
        room.write(r"docs\new\report three.txt");
        let mut s = settings(Range::Personal);
        s.excluded = vec![room.path(r"docs\gone")];
        let mut run = Run::new(&room, s, follow);
        assert_eq!(run.search("report two").1, 0, "nor does the first search of all");
        assert_eq!(run.search("report one").1, 1, "the index from before is there at once");
        run.finds(&room, "report", &[r"docs\report one.txt", r"docs\new\report three.txt"]);
        run.quit();
        for f in fs::read_dir(room.0.join("index")).unwrap() {
            let name = f.unwrap().file_name();
            assert!([wire::NAMES, wire::INDEX].iter().any(|n| name == *n), "{name:?}");
        }

        // Damaged, it is made anew.
        for file in ["index", "names"] {
            let path = room.0.join("index").join(file);
            let mut d = fs::read(&path).unwrap();
            let middle = d.len() / 2;
            d.iter_mut().skip(middle).take(4).for_each(|b| *b ^= 0x55);
            fs::write(&path, d).unwrap();
            let mut run = Run::new(&room, settings(Range::Personal), follow);
            run.finds(&room, "report", &[r"docs\report one.txt", r"docs\new\report three.txt"]);
            run.quit();
        }
    }
}

/// Another program has the folder for itself when it is to be read.
#[test]
fn a_folder_that_cannot_be_read_just_now() {
    let room = Room::new("busy");
    room.write(r"docs\busy\report one.txt");
    let mut run = Run::new(&room, settings(Range::Personal), followed(&room));
    run.finds(&room, "report", &[r"docs\busy\report one.txt"]);
    run.current();
    let busy = alone(&room, r"docs\busy");
    room.write(r"docs\busy\report two.txt");
    std::thread::sleep(Duration::from_secs(1));
    drop(busy);
    run.finds(&room, "report", &[r"docs\busy\report one.txt", r"docs\busy\report two.txt"]);

    // Nor is it forgotten when the program ends before that.
    let busy = alone(&room, r"docs\busy");
    room.write(r"docs\busy\report three.txt");
    std::thread::sleep(Duration::from_secs(1));
    run.quit();
    drop(busy);
    let mut run = Run::new(&room, settings(Range::Personal), followed(&room));
    run.finds(&room, "three", &[r"docs\busy\report three.txt"]);
}

#[test]
fn another_choice_is_in_force_at_once() {
    let room = Room::new("choice");
    room.write(r"docs\report one.txt");
    room.write(r"docs\private\report two.txt");
    room.write(r"more\report three.txt");
    room.write(r"more\report\x.txt");
    let mut s = settings(Range::Personal);
    let mut run = Run::new(&room, s.clone(), followed(&room));
    run.finds(&room, "report", &[r"docs\report one.txt", r"docs\private\report two.txt"]);
    s.added = vec![room.path("more") + "/"];
    run.set(s.clone());
    let all = [r"docs\report one.txt", r"docs\private\report two.txt", r"more\report three.txt", r"more\report"];
    run.finds(&room, "report", &all);
    // Current means that what was added is there.
    s.added.clear();
    run.set(s.clone());
    assert_eq!(run.search("report").1, 2);
    s.added = vec![room.path("more")];
    run.set(s.clone());
    run.search("report");
    run.status = None;
    assert_eq!(run.current().names, 6);
    s.excluded = vec![room.path(r"docs\private").to_uppercase(), room.path(r"more\report")];
    run.set(s.clone());
    assert_eq!(run.search("private").1, 0, "the first search after a choice does not find what is left out");
    run.finds(&room, "report", &[r"docs\report one.txt", r"more\report three.txt"]);
    for tier in Tier::ALL {
        s.tier = tier;
        run.set(s.clone());
        let choice = run.choices;
        run.waits_for(|s| s.choice == choice);
        run.finds(&room, "report", &[r"docs\report one.txt", r"more\report three.txt"]);
    }
    // Also when nothing else about it is new.
    run.set(s.clone());
    let choice = run.choices;
    run.waits_for(|s| s.choice == choice);
    s.excluded.clear();
    s.added.clear();
    run.set(s.clone());
    run.finds(&room, "report", &[r"docs\report one.txt", r"docs\private\report two.txt"]);
    // 重新建立索引
    let index = room.0.join(r"index\index");
    let saved = |run: &mut Run| {
        run.current();
        let end = Instant::now() + SOON;
        while !index.exists() {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(5));
        }
        fs::metadata(&index).unwrap().modified().unwrap()
    };
    // Also while another program has the index open.
    for open in [false, true] {
        saved(&mut run);
        // Some drives do not tell two times apart that are this close.
        let before = SystemTime::now() - Duration::from_secs(3600);
        fs::File::options().write(true).open(&index).unwrap().set_modified(before).unwrap();
        let held = open.then(|| fs::File::options().read(true).share_mode(1).open(&index).unwrap());
        run.engine.as_ref().unwrap().rebuild();
        if held.is_some() {
            // Longer than until it is saved the next time.
            let end = Instant::now() + Duration::from_secs(1);
            while let Ok(m) = run.from.recv_timeout(end.saturating_duration_since(Instant::now())) {
                assert!(!matches!(m, FromFiles::Rebuilding {}), "the one before is still there");
            }
        }
        drop(held);
        while !matches!(run.from.recv_timeout(SOON).expect("an answer"), FromFiles::Rebuilding {}) {}
        run.finds(&room, "report", &[r"docs\report one.txt", r"docs\private\report two.txt"]);
        assert!(saved(&mut run) > before + Duration::from_secs(1800), "the one before is not used any more");
    }
}

/// More than fits into the buffer the names are read into, and into one block.
#[test]
fn a_folder_with_many_files() {
    let room = Room::new("many");
    for n in 0..6_000 {
        fs::write(room.0.join(format!(r"docs\a long name so that a block is full before the end {n:05} 文件.txt")), "")
            .unwrap();
    }
    let mut run = Run::new(&room, settings(Range::Personal), followed(&room));
    let status = run.current();
    assert_eq!(status.names, 6_000);
    assert_eq!(run.search("before the end").1, 6_000);
    run.finds(&room, "05999", &[r"docs\a long name so that a block is full before the end 05999 文件.txt"]);
}

/// A link to a folder is found, and what it leads to is not read a second time.
#[test]
fn links_are_not_followed_but_the_folder_a_person_names_may_be_one() {
    let room = Room::new("links");
    room.write(r"more\report one.txt");
    link(&room, r"docs\round", "docs");
    link(&room, "other", "more");
    let mut s = settings(Range::Personal);
    s.added = vec![room.path("other")];
    let mut run = Run::new(&room, s.clone(), followed(&room));
    run.finds(&room, "round", &[r"docs\round"]);
    run.finds(&room, "report", &[r"more\report one.txt"]);
    // Without the link, but not without the folder it leads to.
    s.excluded = vec![room.path(r"docs\round"), room.path("other")];
    run.set(s);
    run.finds(&room, "round", &[]);
    run.finds(&room, "report", &[r"more\report one.txt"]);
    fs::remove_dir(room.0.join(r"docs\round")).unwrap();
    fs::remove_dir(room.0.join("other")).unwrap();
}

/// SAFE-1401: only what this user may see, and the number of folders that are not to be seen.
#[test]
fn a_folder_this_user_may_not_read() {
    let room = Room::new("denied");
    room.write(r"docs\secret\report one.txt");
    room.write(r"docs\report two.txt");
    let rights = |what: &[&str]| {
        let mut icacls = std::process::Command::new("icacls");
        let done = icacls.arg(room.path(r"docs\secret")).args(what).stdout(std::process::Stdio::null()).status();
        assert!(done.unwrap().success());
    };
    let me = std::env::var("USERNAME").unwrap();
    let deny = format!("{me}:(RD)");
    let mut run = Run::new(&room, settings(Range::Personal), followed(&room));
    run.finds(&room, "report", &[r"docs\secret\report one.txt", r"docs\report two.txt"]);
    rights(&["/deny", &deny]);
    if open_folder(&room.path(r"docs\secret").encode_utf16().collect::<Vec<_>>()).is_ok() {
        rights(&["/remove:d", &me]);
        eprintln!("this user may read everything: nothing to test");
        return;
    }
    if !followed(&room) {
        run.engine.as_ref().unwrap().rebuild();
    }
    run.finds(&room, "report", &[r"docs\report two.txt"]);
    run.waits_for(|s| s.denied == 1);
    rights(&["/remove:d", &me]);
    run.finds(&room, "report", &[r"docs\secret\report one.txt", r"docs\report two.txt"]);
    run.waits_for(|s| s.denied == 0);
}

#[test]
fn only_one_program_uses_the_folder() {
    let room = Room::new("one");
    let run = Run::new(&room, settings(Range::Personal), true);
    assert!(ft_files::win::Disk::open(Path::new(&room.0.join(r"index\names"))).is_err());
    run.quit();
}

/// REQ-1406 and REQ-1408: in less than a second, and from any Windows account.
#[test]
fn says_what_the_choices_need_to_know() {
    // A drive that sleeps is up after this.
    let first = ft_files::win::look().unwrap();
    let began = Instant::now();
    let c = ft_files::win::look().unwrap();
    assert!(began.elapsed() < Duration::from_secs(1), "{:?}", began.elapsed());
    assert!(c.memory >= 1 << 30, "{c:?}");
    assert_eq!(first.searched, c.searched);
    assert_eq!(c.searched, ft_files::win::fixed_drives());
    // A drive may not say it.
    assert!(c.names.is_none_or(|n| (n > 0) != c.searched.is_empty()), "{c:?}");
    assert!(c.left_out.iter().all(|(d, _)| !c.searched.contains(d)), "{c:?}");
}
