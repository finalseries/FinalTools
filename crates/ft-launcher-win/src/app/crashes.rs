//! 崩溃记录 (04-preferences' REQ-455, REQ-456): the records in the data folder, the line in the input window after the
//! program quit unexpectedly, and what the 关于 page does with them.
//!
//! The notes are written by the programs that fail (`ft_win_common::crash`). They are taken into the records at the start,
//! and whenever somebody looks. The records are in one file beside the notes; one that cannot be written changes nothing
//! else, and what is known then is known until this program ends.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashSet};
use std::ffi::OsStr;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ft_common::crash::{self, Outcome, Program, Record};
use ft_common::lang::Text;
use ft_ui::footer::Renewal;
use ft_win_common::crash as notes;

use crate::centre::more::{CrashAct, CrashNow, CrashesNow, Went};

use super::*;

const FILE: &str = "records.json";
const FORMAT: u32 = 1;
/// More than this in the file is not read.
const READS: u64 = 4 * 1024 * 1024;
/// The most notes that are in the records and still there. Twenty records and these stay well below [`READS`].
const TAKEN: usize = 500;
/// What a press on the line brings back (`Footer::asks`).
pub(super) const ASKS: u64 = u64::MAX;
/// The line was drawn: that it was told is kept.
pub(super) const WM_CRASH_TOLD: u32 = WM_APP + 0x43;

mod text {
    use super::Text;

    pub const QUIT: Text = Text::new("上次意外退出了", "FinalTools quit unexpectedly");
    pub const VIEW: Text = Text::new("查看", "View");
    pub const COPIED: Text = Text::new("已复制报告。", "Report copied.");
    pub const COPY_FAILED: Text = Text::new("报告没能复制，请重试。", "The report couldn’t be copied. Try again.");
    pub const OPENED: Text = Text::new("已在浏览器里打开。", "Opened in your browser.");
    pub const OPEN_FAILED: Text = Text::new("无法打开浏览器，仍然可以复制报告。", "The browser couldn’t be opened. You can still copy the report.");
    pub const NOT_DELETED: Text = Text::new("没能删除，请稍后重试。", "It couldn’t be deleted. Try again later.");
}

struct Kept {
    folder: PathBuf,
    records: Vec<Record>,
    /// The notes that are in the records and still there as files. They go once the records are written, and the list is
    /// written with these: a note counts once, whatever could not be written or removed.
    taken: Vec<String>,
    /// The file says something else: the next look tries again.
    unsaved: bool,
    /// The file is there and could not be read, so what it holds is not known: it is not written, and no note is taken,
    /// until it could be.
    unread: bool,
}

/// The line in the input window: it stands for one showing of the window.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Line {
    None,
    /// For the first frame that has room for it.
    Waits,
    Drawn,
}

thread_local! {
    static KEPT: RefCell<Option<Kept>> = const { RefCell::new(None) };
    static LINE: Cell<Line> = const { Cell::new(Line::None) };
    /// What the line is about.
    static ABOUT: RefCell<Option<crash::Crash>> = const { RefCell::new(None) };
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// This program's failures are noted from here on, and what the last run left is taken in. Once, when no other copy runs
/// on this data folder.
pub(super) fn start(data_dir: &Path, version: &str) {
    let kept = Kept::open(data_dir, now());
    notes::install(data_dir, version, pr9::windows_version(), Program::Main);
    let quit = kept.untold().is_some();
    log(&format!("crashes: {} record(s) kept{}", kept.records.len(), if quit { ", the last run quit unexpectedly" } else { "" }));
    KEPT.with(|k| *k.borrow_mut() = Some(kept));
}

/// The program ends as it should.
pub(super) fn end() {
    notes::ends_well();
}

impl Kept {
    fn open(data_dir: &Path, now: u64) -> Kept {
        let mut kept = Kept { folder: data_dir.join(notes::FOLDER), records: Vec::new(), taken: Vec::new(), unsaved: false, unread: true };
        if let Ok((records, taken, more)) = notes::patiently(|| read(&kept.folder.join(FILE), now)) {
            (kept.records, kept.taken, kept.unsaved, kept.unread) = (records, taken, more, false);
        }
        notes::tidy(data_dir);
        if !kept.unread {
            kept.take(notes::collect(data_dir), now);
        }
        kept
    }

    /// Nothing once the file was read, else why it cannot be.
    fn known(&mut self, now: u64) -> std::io::Result<()> {
        if self.unread {
            (self.records, self.taken, self.unsaved) = read(&self.folder.join(FILE), now)?;
            self.unread = false;
        }
        Ok(())
    }

    /// Takes `new` in and drops what is too old by now, in the file too.
    fn take(&mut self, new: Vec<notes::Note>, now: u64) {
        if self.known(now).is_err() {
            return;
        }
        let before = self.records.clone();
        crash::tidy(&mut self.records, now);
        let mut more = false;
        // Asked before any of them goes: it is not in the list any more then.
        let taken: HashSet<_> = self.taken.iter().collect();
        let new: Vec<_> = new.into_iter().filter(|n| !taken.contains(&n.name)).collect();
        for n in new {
            // Those before it may go first. When most cannot, the rest wait as files, in the order they came in: to write
            // all of it again for a few each time would take too long.
            if self.taken.len() >= TAKEN && !(self.save() && self.taken.len() <= TAKEN / 2) {
                return;
            }
            crash::take(&mut self.records, n.crash, n.turn, now);
            self.taken.push(n.name);
            more = true;
        }
        if self.unsaved || more || self.records != before {
            self.save();
        } else {
            self.forget();
        }
    }

    /// The records are in the file, so the notes in them are not needed any more.
    fn forget(&mut self) {
        let before = self.taken.len();
        if let Some(data_dir) = self.folder.parent() {
            self.taken.retain(|name| !notes::forget(data_dir, name));
        }
        if self.taken.len() != before {
            self.unsaved = !self.write();
        }
    }

    fn save(&mut self) -> bool {
        let done = !self.unread && self.write();
        self.unsaved = !done;
        if done {
            self.forget();
        }
        done
    }

    fn write(&self) -> bool {
        let file = self.folder.join(FILE);
        let done = if self.records.is_empty() && self.taken.is_empty() {
            match std::fs::remove_file(&file) {
                Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }
        } else {
            let text = serde_json::json!({ "v": FORMAT, "records": self.records, "taken": self.taken }).to_string();
            std::fs::create_dir_all(&self.folder).and_then(|()| ft_win_common::files::write_replace(&file, &text))
        };
        if let Err(e) = &done {
            log(&format!("crashes: the records could not be written ({:?})", e.kind()));
        }
        done.is_ok()
    }

    /// The last one the person was not told of.
    fn untold(&self) -> Option<&crash::Crash> {
        self.records.iter().find(|r| !r.told && r.crash.program == Program::Main && r.crash.outcome == Outcome::Ended).map(|r| &r.crash)
    }

    fn clear(&mut self) -> bool {
        if let Err(e) = self.known(now()) {
            // Those of a later version, or too many to read, are nothing this one knows, but they are to go as well.
            if !matches!(e.kind(), ErrorKind::Unsupported | ErrorKind::FileTooLarge) {
                return false;
            }
        }
        // Nothing is written first: the disk may be full, and this makes room.
        if notes::patiently(|| std::fs::remove_file(self.folder.join(FILE))).is_err_and(|e| e.kind() != ErrorKind::NotFound) {
            return false;
        }
        (self.records, self.unread, self.unsaved) = (Vec::new(), false, false);
        let Some(data_dir) = self.folder.parent() else { return true };
        let all = notes::clear(data_dir);
        // One that is held was in a record that is gone: it does not come back as a new one.
        self.taken.retain(|name| !notes::forget(data_dir, name));
        if !self.taken.is_empty() {
            self.save();
        }
        all
    }

    /// `gone` of the records go, unless the file cannot be written, or a note that may be of one is still there: then
    /// nothing changes.
    fn drop_if(&mut self, gone: impl Fn(&Record) -> bool) -> bool {
        if self.known(now()).is_err() || !self.taken.is_empty() && !(self.save() && self.taken.is_empty()) {
            return false;
        }
        let before = self.records.clone();
        self.records.retain(|r| !gone(r));
        let saved = self.save();
        if !saved {
            self.records = before;
        }
        saved
    }
}

/// The records and the notes in them, and whether the file has more than that, which is to go. No file, or one with something else in it, holds none; one that cannot be read now
/// or is longer than this program writes it, is an error, and one of a later version is `Unsupported`: it stays for that one.
fn read(file: &Path, now: u64) -> std::io::Result<(Vec<Record>, Vec<String>, bool)> {
    let mut bytes = Vec::new();
    match std::fs::metadata(file).and_then(|m| if m.is_file() { std::fs::File::open(file)?.take(READS + 1).read_to_end(&mut bytes) } else { Ok(0) }) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
        _ if bytes.len() as u64 > READS => return Err(ErrorKind::FileTooLarge.into()),
        _ => {}
    }
    let all = match serde_json::from_slice::<serde_json::Value>(&bytes) {
        // One that says its version, and none that this program knows, is not for it.
        Ok(all) if all.get("v").is_some_and(|v| v.as_u64().is_none_or(|v| v > FORMAT.into())) => return Err(ErrorKind::Unsupported.into()),
        Ok(all) => all,
        // Nor is one that is whole and still more than can be read.
        Err(_) if serde_json::from_slice::<crash::Versioned>(&bytes).is_ok() => return Err(ErrorKind::Unsupported.into()),
        Err(_) => return Ok(Default::default()),
    };
    let list = |name: &str| all[name].as_array().cloned().unwrap_or_default();
    let records = list("records");
    let taken = list("taken");
    let there = (records.len(), taken.len());
    let records: Vec<Record> = records.into_iter().filter_map(|r| serde_json::from_value(r).ok()).filter(Record::is_sound).collect();
    // What a broken one said may still stand in a note. Nobody knows in which, so all that are there count again.
    let taken = if records.len() == there.0 { taken } else { Vec::new() };
    let records = crash::checked(records, now);
    let mut taken: BTreeSet<String> = taken.into_iter().filter_map(|t| t.as_str().map(str::to_string)).collect();
    if taken.len() > TAKEN {
        // This program never wrote so many. Only those still there say anything, and one look tells which.
        let there: HashSet<_> = std::fs::read_dir(file.parent().unwrap_or(file))?.map(|e| Ok(e?.file_name())).collect::<std::io::Result<_>>()?;
        taken.retain(|name| there.contains(OsStr::new(name)));
    }
    let taken: Vec<_> = taken.into_iter().collect();
    let more = there != (records.len(), taken.len());
    Ok((records, taken, more))
}

fn with_kept<R>(f: impl FnOnce(&mut Kept) -> R) -> Option<R> {
    KEPT.with(|k| k.borrow_mut().as_mut().map(f))
}

/// What was noted since: failures this program went on after, and those of the programs that come with it.
fn look() {
    let _ = with_kept(|k| {
        let Some(data_dir) = k.folder.parent() else { return };
        let new = notes::collect_for_retry(data_dir, &k.taken);
        k.take(new, now());
    });
    keep_line();
}

/// The line goes with the record it is about, or it would have nothing to open.
fn keep_line() {
    let gone = ABOUT.with_borrow(|a| a.as_ref().is_some_and(|a| !with_kept(|k| k.records.iter().any(|r| r.crash.same(a))).unwrap_or(false)));
    if gone {
        ABOUT.set(None);
        LINE.set(Line::None);
    }
}

/// How many there are, for the 数据 page, and the space they take.
pub(super) fn count() -> (usize, u64) {
    look();
    // The notes that could not be removed yet, or are in no record yet, take space too.
    with_kept(|k| (k.records.len(), std::fs::metadata(k.folder.join(FILE)).map_or(0, |m| m.len()) + k.folder.parent().map_or(0, notes::size))).unwrap_or_default()
}

/// 清空日志 takes them too (REQ-432), with the notes that are in no record yet.
pub(super) fn clear() -> bool {
    let cleared = with_kept(Kept::clear).unwrap_or(true);
    keep_line();
    cleared
}

// ---- the line in the input window

/// The person called the input window: the line shows in the first one after the program quit unexpectedly, and in no other.
pub(super) fn called() {
    if LINE.replace(Line::None) == Line::Drawn {
        return;
    }
    // What could not be read at the start may be there now, and a record may be too old by now.
    look();
    let Some(quit) = with_kept(|k| k.untold().cloned()).flatten() else { return };
    if with(|a| a.prefs.crash_notice).unwrap_or(false) {
        ABOUT.set(Some(quit));
        LINE.set(Line::Waits);
    } else {
        // Switched on later, it says nothing of one that is over.
        told();
    }
}

/// Beside what the bar has of an update: one under way, just in or failed goes first, as the person may wait for it.
fn has_room(renewal: Option<&Renewal>) -> bool {
    matches!(renewal, None | Some(Renewal::Offer { .. }))
}

/// The line's part of a frame.
pub(super) fn draw(a: &App, scene: &mut ft_ui::input_window::Scene) {
    let free = a.surface.shown() == Some(Mode::Launcher) && !a.plugins.is_open() && a.session.confirm().is_none();
    if !free || !has_room(scene.footer.renewal.as_ref()) || LINE.get() == Line::None {
        return;
    }
    if LINE.replace(Line::Drawn) == Line::Waits {
        // SAFETY: posting a number to our own window.
        let sent = unsafe { PostMessageW(Some(handles().hwnd), WM_CRASH_TOLD, WPARAM(0), LPARAM(0)) };
        if sent.is_err() {
            // This frame takes longer then, but there may be no other.
            told();
        }
    }
    scene.footer.renewal = Some(Renewal::Tells { says: text::QUIT.to_string(), verb: text::VIEW.to_string() });
    scene.footer.asks = ASKS;
}

/// Kept, so that no later window says it again.
pub(super) fn told() {
    let _ = with_kept(|k| {
        k.records.iter_mut().for_each(|r| r.told = true);
        k.save();
    });
}

/// The line was pressed: the 关于 page opens, on the record it is about.
pub(super) fn pressed() {
    LINE.set(Line::None);
    // Before the page looks for what is new, by which it may go: then the page says so.
    let about = ABOUT.take();
    open_settings_at(|h| settings::Entry::Notice { launcher: h }, Some(settings::PageId::About));
    if let Some(about) = about {
        settings::show_crash(&about);
    }
}

// ---- the 关于 page

pub(super) fn current() -> CrashesNow {
    look();
    let crashes = with_kept(|k| k.records.iter().map(|r| CrashNow { record: r.clone(), when: local(r.crash.at) }).collect());
    CrashesNow { notice: with(|a| a.prefs.crash_notice).unwrap_or(true), crashes: crashes.unwrap_or_default() }
}

/// `record` is as the page shows it, so what is handed over is what the person read.
pub(super) fn act(act: CrashAct, record: &Record) -> Went {
    match act {
        CrashAct::Copy => {
            if pr9::copy(&record.report()) {
                Ok(text::COPIED.to_string())
            } else {
                Err(text::COPY_FAILED.to_string())
            }
        }
        CrashAct::Report => {
            // The address holds the report, so the log does not name it.
            let opened = with(|a| a.system.clone()).is_some_and(|s| s.open_address(&crash::address(&record.report())) == ActionOutcome::Done);
            log(&format!("crashes: 报告 {}", if opened { "opened" } else { "failed" }));
            if opened {
                Ok(text::OPENED.to_string())
            } else {
                Err(text::OPEN_FAILED.to_string())
            }
        }
        CrashAct::Delete => {
            // One that came again since is not what the person wants gone.
            let gone = with_kept(|k| k.records.iter().any(|r| r.says_the_same(record)) && k.drop_if(|r| r.says_the_same(record))).unwrap_or(false);
            keep_line();
            if gone {
                Ok(String::new())
            } else {
                Err(text::NOT_DELETED.to_string())
            }
        }
    }
}

/// Seconds since 1970 as the clock on the wall had it.
fn local(at: u64) -> String {
    let Some(here) = files::local_time(at.saturating_add(files::TO_1970)) else { return String::new() };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", here.wYear, here.wMonth, here.wDay, here.wHour, here.wMinute)
}

/// Test builds only: `crash\t<told, waits or none>\t<records>`.
#[cfg(feature = "desktop-tests")]
pub(super) fn test_line() -> String {
    let line = match LINE.get() {
        Line::None => "none",
        Line::Waits => "waits",
        Line::Drawn => "drawn",
    };
    format!("crash\t{line}\t{}\n", with_kept(|k| k.records.len()).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_common::crash::{Crash, Fault, Place};

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ft-crashes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(notes::FOLDER)).unwrap();
        dir
    }

    fn crash(program: Program, outcome: Outcome, line: u32, at: u64) -> Crash {
        Crash { version: "0.19.0".into(), program, windows: [10, 0, 26100, 1], at, outcome, fault: Fault::Panic, place: Place::line("finaltools.exe", "app.rs", line), calls: vec![] }
    }

    fn note(dir: &Path, name: &str, c: &Crash) {
        std::fs::write(dir.join(notes::FOLDER).join(name), c.encode()).unwrap();
    }

    const NOW: u64 = 1_900_000_000;

    #[test]
    fn a_quit_is_to_be_told_once_and_the_records_outlive_the_program() {
        let dir = folder("told");
        note(&dir, "1-1-0-0-0.txt", &crash(Program::Main, Outcome::Ended, 1, NOW - 10));
        note(&dir, "2-1-0-0-0.txt", &crash(Program::Screenshot, Outcome::Ended, 2, NOW - 9));
        let mut kept = Kept::open(&dir, NOW);
        assert!(kept.untold().is_some() && kept.records.len() == 2);
        // A start whose window never came up: the next one still has it to tell.
        assert!(Kept::open(&dir, NOW).untold().is_some());
        kept.records.iter_mut().for_each(|r| r.told = true);
        assert!(kept.save());
        let again = Kept::open(&dir, NOW);
        assert!(again.untold().is_none() && again.records == kept.records);
        // Too old by the next start: no record, so nothing to tell of (K-476).
        note(&dir, "3-1-0-0-0.txt", &crash(Program::Main, Outcome::Ended, 1, NOW));
        assert!(Kept::open(&dir, NOW).untold().is_some());
        let late = Kept::open(&dir, NOW + 31 * 24 * 60 * 60);
        assert!(late.records.is_empty() && late.untold().is_none());
        assert!(!dir.join(notes::FOLDER).join(FILE).exists());
    }

    #[test]
    fn an_update_under_way_or_failed_goes_before_the_line() {
        let offer = Renewal::Offer { verb: String::new(), what: String::new(), restarts: true };
        assert!(has_room(None) && has_room(Some(&offer)));
        let says = String::new;
        for first in [Renewal::Under { says: says(), part: None }, Renewal::Done { says: says(), at: 0.0 }, Renewal::Failed { says: says(), verb: None, why: says() }] {
            assert!(!has_room(Some(&first)), "{first:?}");
        }
    }

    #[test]
    fn what_others_noted_or_was_caught_has_no_line() {
        let dir = folder("others");
        note(&dir, "1-1-0-0-0.txt", &crash(Program::Main, Outcome::Ended, 1, NOW));
        std::fs::write(dir.join(notes::FOLDER).join("1-1.run"), "ft-crash run 1\n0\n").unwrap();
        note(&dir, "2-1-0-0-0.txt", &crash(Program::Files, Outcome::Ended, 2, NOW));
        let mut kept = Kept::open(&dir, NOW);
        assert!(kept.records.len() == 2 && kept.untold().is_none());
        // Whatever the file says of them.
        kept.records.iter_mut().for_each(|r| r.told = false);
        assert!(kept.untold().is_none());
    }

    #[test]
    fn a_file_that_is_no_list_of_records_is_none_and_one_bad_record_takes_no_other_along() {
        let dir = folder("bad");
        let file = dir.join(notes::FOLDER).join(FILE);
        for text in ["", "{", "[]", r#"{"records":1}"#, r#"{"v":1}"#, r#"{"v":1,"records":[1,{}]}"#] {
            std::fs::write(&file, text).unwrap();
            assert!(read(&file, NOW).unwrap().0.is_empty(), "{text}");
        }
        let good = serde_json::to_value(Record { crash: crash(Program::Main, Outcome::Ended, 1, NOW), times: 3, told: true, turn: (0, 0) }).unwrap();
        std::fs::write(&file, serde_json::json!({ "v": 1, "records": [7, good] }).to_string()).unwrap();
        assert_eq!(read(&file, NOW).unwrap().0.len(), 1);
    }

    #[test]
    fn what_a_later_version_wrote_stays_until_all_is_cleared() {
        let dir = folder("later");
        let (file, later) = (dir.join(notes::FOLDER).join(FILE), r#"{"v":2,"kept":[]}"#);
        std::fs::write(&file, later).unwrap();
        note(&dir, "1-1-0-0-0.txt", &crash(Program::Main, Outcome::Ended, 1, NOW));
        let mut kept = Kept::open(&dir, NOW);
        kept.take(notes::collect(&dir), NOW);
        assert!(kept.records.is_empty() && !kept.save() && !kept.drop_if(|_| true) && notes::collect(&dir).len() == 1);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), later);
        // It can be read, and not removed: no later look tries again by itself.
        let held = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 1).open(&file).unwrap();
        assert!(!kept.clear());
        drop(held);
        kept.take(notes::collect(&dir), NOW);
        assert!(kept.unread && std::fs::read_to_string(&file).unwrap() == later);
        assert!(kept.clear() && !file.exists() && notes::collect(&dir).is_empty());
        // One that this version cannot even read stays too.
        let deep = |v: &str| format!(r#"{{"records":[{}{}],"v":{v}}}"#, "[".repeat(500), "]".repeat(500));
        for deep in [deep("1"), deep("2"), deep("2.0"), r#"{"v":2.0,"kept":[1]}"#.to_string(), r#"{"v":"new"}"#.to_string()] {
            std::fs::write(&file, &deep).unwrap();
            note(&dir, "3-1-0-0-0.txt", &crash(Program::Main, Outcome::Ended, 1, NOW));
            let mut kept = Kept::open(&dir, NOW);
            assert!(kept.unread && std::fs::read_to_string(&file).unwrap() == deep && kept.clear());
        }
        // So does what is too long to be read, and then there is room for the next one.
        std::fs::write(&file, vec![b' '; READS as usize + 1]).unwrap();
        let mut kept = Kept::open(&dir, NOW);
        assert!(kept.unread && kept.clear() && !file.exists());
        note(&dir, "2-1-0-0-0.txt", &crash(Program::Main, Outcome::Ended, 1, NOW));
        kept.take(notes::collect(&dir), NOW);
        assert_eq!(kept.records.len(), 1);
    }

    #[test]
    fn a_list_of_far_too_many_notes_is_read_at_once_and_still_known() {
        let dir = folder("many names");
        note(&dir, "1-1-0-0-0.txt", &crash(Program::Main, Outcome::Ended, 1, NOW));
        let mut names: Vec<_> = (0..100_000).map(|n| format!("2-1-0-{n}-0.txt")).collect();
        names.extend(["1-1-0-0-0.txt".to_string(), "1-1-0-0-0.txt".to_string()]);
        let file = dir.join(notes::FOLDER).join(FILE);
        std::fs::write(&file, serde_json::json!({ "v": FORMAT, "records": [], "taken": names }).to_string()).unwrap();
        assert_eq!(read(&file, NOW).unwrap(), (Vec::new(), vec!["1-1-0-0-0.txt".to_string()], true));
        assert!(Kept::open(&dir, NOW).records.is_empty(), "it was in the records once");
        // None of them is there: the list leaves the file as well.
        std::fs::write(&file, serde_json::json!({ "v": FORMAT, "records": [], "taken": names[..TAKEN + 1] }).to_string()).unwrap();
        assert!(Kept::open(&dir, NOW).taken.is_empty() && !file.exists());
    }

    #[test]
    fn a_record_that_cannot_be_removed_from_the_file_stays() {
        let dir = folder("locked");
        note(&dir, "1-1-0-0-0.txt", &crash(Program::Main, Outcome::Ended, 1, NOW));
        let mut kept = Kept::open(&dir, NOW);
        // A folder in the file's place can be neither replaced nor removed as a file.
        let file = dir.join(notes::FOLDER).join(FILE);
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert!(!kept.drop_if(|_| true) && kept.records.len() == 1);
        std::fs::remove_dir(&file).unwrap();
        assert!(kept.drop_if(|_| true) && kept.records.is_empty());
    }

    #[test]
    fn a_note_whose_record_is_broken_is_taken_again() {
        let dir = folder("broken record");
        let (file, first) = (dir.join(notes::FOLDER).join(FILE), dir.join(notes::FOLDER).join("1-1-0-0-0.txt"));
        note(&dir, "1-1-0-0-0.txt", &crash(Program::Main, Outcome::Ended, 1, NOW));
        let held = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 1).open(&first).unwrap();
        assert_eq!(Kept::open(&dir, NOW).taken, ["1-1-0-0-0.txt"]);
        drop(held);
        let broken = std::fs::read_to_string(&file).unwrap().replace("\"0.19.0\"", "\"0.19 0\"");
        std::fs::write(&file, broken).unwrap();
        let kept = Kept::open(&dir, NOW);
        assert!(kept.records.len() == 1 && kept.records[0].crash.version == "0.19.0" && !first.exists());
    }

    #[test]
    fn clearing_needs_no_room_on_the_disk() {
        let dir = folder("full");
        note(&dir, "1-1-0-0-0.txt", &crash(Program::Main, Outcome::Ended, 1, NOW));
        let mut kept = Kept::open(&dir, NOW);
        note(&dir, "2-1-0-0-0.txt", &crash(Program::Main, Outcome::Ended, 2, NOW));
        // Nothing can be written: the names for it are all taken.
        let file = dir.join(notes::FOLDER).join(FILE);
        ft_win_common::files::temps(&file).for_each(|t| std::fs::write(t, "").unwrap());
        kept.take(notes::collect(&dir), NOW);
        assert!(kept.unsaved && kept.taken.len() == 1);
        assert!(kept.clear() && kept.taken.is_empty() && !file.exists() && notes::collect(&dir).is_empty());
    }

    #[test]
    fn clearing_takes_the_notes_along_and_says_when_one_stays() {
        let dir = folder("clear");
        note(&dir, "1-1-0-0-0.txt", &crash(Program::Main, Outcome::Ended, 1, NOW));
        let mut kept = Kept::open(&dir, NOW);
        // Its thread has not said yet how it went.
        note(&dir, "2-1-0-0-0.txt", &crash(Program::Main, Outcome::Ended, 2, NOW));
        assert!(kept.clear() && kept.records.is_empty());
        assert_eq!(std::fs::read_dir(dir.join(notes::FOLDER)).unwrap().count(), 0);
        note(&dir, "3-1-0-0-0.txt", &crash(Program::Main, Outcome::Ended, 3, NOW));
        let path = dir.join(notes::FOLDER).join("3-1-0-0-0.txt");
        let held = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 1).open(&path).unwrap();
        kept.take(notes::collect(&dir), NOW);
        assert!(!kept.clear() && path.exists() && kept.records.is_empty());
        // It was cleared, though its file could not go yet.
        assert!(Kept::open(&dir, NOW).records.is_empty());
        drop(held);
        assert!(kept.clear() && !path.exists());
    }

    #[test]
    fn a_look_retries_the_write_even_when_every_note_was_counted() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = folder("retry");
        let folder = dir.join(notes::FOLDER);
        let file = folder.join(FILE);
        let name = "1-1-0-0-0.txt";
        let at = now();
        note(&dir, name, &crash(Program::Main, Outcome::WentOn, 1, at));
        std::fs::write(folder.join("1-1.run"), "ft-crash run 1\n0\n").unwrap();
        std::fs::write(&file, r#"{"v":1,"records":[],"taken":[]}"#).unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&file).unwrap();
        KEPT.set(Some(Kept::open(&dir, at)));
        look();
        assert!(with_kept(|k| k.unsaved && k.taken == [name] && k.records[0].times == 1).unwrap());
        assert!(folder.join(name).exists());
        drop(held);
        look();
        let kept = KEPT.take().unwrap();
        assert!(!kept.unsaved && kept.taken.is_empty() && !folder.join(name).exists());
        assert_eq!(Kept::open(&dir, at).records[0].times, 1);
    }

    #[test]
    fn a_note_goes_once_the_records_are_written_and_counts_once() {
        let dir = folder("once");
        let (file, first) = (dir.join(notes::FOLDER).join(FILE), dir.join(notes::FOLDER).join("1-1-0-0-0.txt"));
        let again = || notes::collect(&dir);
        note(&dir, "1-1-0-0-0.txt", &crash(Program::Main, Outcome::Ended, 1, NOW));
        std::fs::create_dir(&file).unwrap();
        let mut kept = Kept::open(&dir, NOW);
        assert!(kept.unsaved && first.exists());
        kept.take(again(), NOW);
        assert_eq!(kept.records[0].times, 1);
        // The program ended before it could write: the next one finds the note.
        std::fs::remove_dir(&file).unwrap();
        // It can write, and not remove.
        let held = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 1).open(&first).unwrap();
        let mut kept = Kept::open(&dir, NOW);
        assert!(!kept.unsaved && first.exists());
        kept.take(again(), NOW);
        assert_eq!(Kept::open(&dir, NOW).records[0].times, 1);
        // It still holds what is to be deleted, so nothing was.
        assert!(!kept.drop_if(|_| true) && kept.records.len() == 1);
        drop(held);
        assert!(kept.drop_if(|_| true) && kept.records.is_empty() && !first.exists());
        assert!(!file.exists() && Kept::open(&dir, NOW).taken.is_empty());
        // More than can be kept in mind wait their turn as files.
        let many = |n: usize| -> Vec<_> { (0..n).map(|i| notes::Note { name: format!("1-1-0-{i}-0.txt"), crash: crash(Program::Main, Outcome::Ended, 1, NOW), turn: (1, i as u64) }).collect() };
        std::fs::create_dir(&file).unwrap();
        kept.take(many(TAKEN + 1), NOW);
        assert!(kept.taken.len() == TAKEN && kept.records[0].times == TAKEN as u32);
        std::fs::remove_dir(&file).unwrap();
        // Once they can go, any number is taken at once.
        kept.take(many(3 * TAKEN), NOW);
        assert!(kept.taken.is_empty() && !kept.unsaved && kept.records[0].times == 3 * TAKEN as u32);
        // With all but one of them held, one look does no more than fill the list again.
        kept.taken = (0..TAKEN - 1).map(|i| format!("9-1-0-{i}-0.txt")).collect();
        kept.taken.iter().for_each(|name| note(&dir, name, &crash(Program::Main, Outcome::Ended, 1, NOW)));
        let held: Vec<_> = kept.taken.iter().map(|name| std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 1).open(dir.join(notes::FOLDER).join(name)).unwrap()).collect();
        kept.take(many(3 * TAKEN), NOW);
        assert!(kept.taken.len() == TAKEN - 1 && kept.records[0].times == 3 * TAKEN as u32 + 1, "{}", kept.records[0].times);
        drop(held);
        assert!(kept.save() && kept.taken.is_empty());
        kept.records[0].times -= 1;
        // One that is in the records already is among the last of them.
        kept.taken.push(format!("1-1-0-{TAKEN}-0.txt"));
        kept.take(many(TAKEN + 1), NOW);
        assert_eq!(kept.records[0].times, 4 * TAKEN as u32);
        // The longest list there can be is one that is read again.
        std::fs::write(&file, vec![b' '; READS as usize + 1]).unwrap();
        assert!(Kept::open(&dir, NOW).unread && std::fs::metadata(&file).unwrap().len() > READS);
    }

    #[test]
    fn a_file_that_cannot_be_read_yet_loses_nothing() {
        let dir = folder("unread");
        let file = dir.join(notes::FOLDER).join(FILE);
        note(&dir, "1-1-0-0-0.txt", &crash(Program::Files, Outcome::Ended, 1, NOW));
        Kept::open(&dir, NOW);
        note(&dir, "2-1-0-0-0.txt", &crash(Program::Main, Outcome::Ended, 2, NOW));
        let held = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 0).open(&file).unwrap();
        let mut kept = Kept::open(&dir, NOW);
        assert!(kept.unread && kept.records.is_empty() && !kept.save() && !kept.drop_if(|_| true));
        drop(held);
        kept.take(notes::collect(&dir), NOW);
        assert!(kept.records.len() == 2 && kept.untold().is_some());
        assert_eq!(Kept::open(&dir, NOW).records, kept.records);
    }

    #[test]
    fn what_became_too_old_while_it_ran_leaves_the_file_too() {
        let dir = folder("old");
        let file = dir.join(notes::FOLDER).join(FILE);
        note(&dir, "1-1-0-0-0.txt", &crash(Program::Main, Outcome::WentOn, 1, NOW));
        let mut kept = Kept::open(&dir, NOW);
        assert!(file.exists());
        // It cannot go now, and goes at the next look.
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        kept.take(Vec::new(), NOW + 31 * 24 * 60 * 60);
        assert!(kept.records.is_empty() && kept.unsaved);
        std::fs::remove_dir(&file).unwrap();
        std::fs::write(&file, "x").unwrap();
        kept.take(Vec::new(), NOW + 31 * 24 * 60 * 60);
        assert!(!file.exists() && !kept.unsaved);
    }

    #[test]
    fn a_time_is_said_as_the_clock_had_it() {
        let said = local(NOW);
        assert!(said.len() == 16 && said.starts_with("2030-03-1"), "{said}");
    }
}
