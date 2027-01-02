//! 运行状态 (04-preferences' REQ-461 to REQ-466): what the program, the programs that come with it and the plug-ins use, whether
//! that is as it should be, and the 异常记录.
//!
//! Nothing here has a clock of its own. The main program is measured as one of its windows comes up after all of them were away
//! for a minute, the file search when it says how it stands, the plug-ins on their own threads ([`plugins::watch`]), and all of
//! them while the page shows. The records are in one file in the data folder; one that cannot be written changes nothing else.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ft_common::health::{self, Climb, Climbed, Course, Did, Event, Has, Job, Kept, Moment, Name, Part, Process, Record, Search, State, Step, Trouble, Who, MB};
use ft_common::lang::{self, Lang};
use ft_files_core::wire::State as Index;
use ft_plugin_core::manifest::is_id;
use ft_plugin_core::process::without_last_word;
use ft_ui::picture::Picture;
use ft_win_common::usage::{self, Member, Reading};
use serde_json::value::RawValue;

use super::plugins::watch::{each_of, made_of, now, sample, sum_of, words_in, Each, Facts, News, Of, Seen, Standing, SAID};
use super::*;
use crate::centre::running::{Acted, PartNow, Place, RunningAct, RunningHooks, RunningNow, Used};
use crate::files::{Health, Why};

const FOLDER: &str = "health";
const FILE: &str = "records.json";
const FORMAT: u32 = 1;
/// More than this in the file is not read.
const READS: u64 = 4 * 1024 * 1024;
/// The most the main program and the screenshot program may have in memory together, with every window away (01's PERF-07).
const MAIN: u64 = 50 * MB;
/// What a look into a program's memory found waits in [`FOUND`].
pub(super) const WM_HEALTH: u32 = WM_APP + 0x44;

mod text {
    use ft_common::health::{bytes, Climbed, Job};
    use ft_common::{tr, trf};

    pub fn main() -> &'static str {
        tr!("主程序", "FinalTools")
    }

    pub fn screenshot() -> &'static str {
        tr!("截图程序", "Screenshot program")
    }

    pub fn files() -> &'static str {
        tr!("文件搜索程序", "File search program")
    }

    pub fn starts() -> &'static str {
        tr!("刚启动，休息满 1 分钟后再判断", "It just started. It is judged after resting for a minute")
    }

    pub fn soon() -> &'static str {
        tr!("刚用完，休息满 1 分钟后再判断", "It was just in use. It is judged after resting for a minute")
    }

    pub fn panel() -> &'static str {
        tr!("面板开着，关闭后再判断", "Its panel is open. It is judged once that is closed")
    }

    pub fn window() -> &'static str {
        tr!("窗口开着，关闭后再判断", "Its window is open. It is judged once that is closed")
    }

    pub fn works(job: Job) -> String {
        trf!("正在处理{}", "Working on {}", job.name())
    }

    pub fn too_much(used: u64, limit: u64, twice: bool) -> String {
        let (used, limit) = (bytes(used), bytes(limit));
        if twice {
            trf!("实际占用 {used} 内存，超过上限 {limit} 的两倍", "{used} of memory in use, more than twice the limit of {limit}")
        } else {
            trf!("实际占用 {used} 内存，超过上限 {limit}", "{used} of memory in use, more than the limit of {limit}")
        }
    }

    pub fn climbs(c: &Climbed) -> String {
        trf!("申请的内存一直在涨，从 {} 涨到 {}，涨了 {} 次", "Its reserved memory keeps rising, from {} to {} in {} steps", bytes(c.from), bytes(c.to), c.times)
    }

    /// The same of the screenshot program, on the main program's row.
    pub fn screenshot_climbs(c: &Climbed) -> String {
        trf!("截图程序申请的内存一直在涨，从 {} 涨到 {}，涨了 {} 次", "The screenshot program’s reserved memory keeps rising, from {} to {} in {} steps", bytes(c.from), bytes(c.to), c.times)
    }

    pub fn busy(share: &str) -> String {
        trf!("休息时用了一个处理器核心的 {share}", "It used {share} of one processor core at rest")
    }

    pub fn again() -> &'static str {
        tr!("，马上会再启动", ", and will be started again in a moment")
    }

    pub fn went(short: &str, ago: &str) -> String {
        trf!("{ago}{short}", "{short}, {ago}")
    }

    pub fn main_waits() -> &'static str {
        tr!("等所有窗口都收起满 1 分钟后再判断，打开这一页本身也要用内存", "It is judged after all its windows were closed for a minute, as this page uses memory too")
    }

    pub fn main_was(ago: &str) -> String {
        trf!("{ago}，窗口都收起时读到的，和截图程序合在一起算", "Read {ago} with all windows closed, together with the screenshot program")
    }

    pub fn main_was_well(ago: &str, used: u64) -> String {
        trf!("{ago}，窗口都收起时实际占用 {}，和截图程序合在一起算", "{} in use with all windows closed, together with the screenshot program, read {ago}", bytes(used))
    }

    pub fn with_main() -> &'static str {
        tr!("和主程序合在一起判断", "Judged together with FinalTools itself")
    }

    pub fn building() -> &'static str {
        tr!("正在建立索引", "It is building the index")
    }

    pub fn catching_up() -> &'static str {
        tr!("正在补上变动", "It is catching up with changes")
    }

    pub fn stopped() -> &'static str {
        tr!("已经停止，稍后会再试", "It stopped, and is tried again later")
    }

    pub fn not_started() -> &'static str {
        tr!("没有启动成功，稍后会再试", "It could not start, and is tried again later")
    }

    pub fn unread() -> &'static str {
        tr!("读不到它的占用", "What it uses can’t be read")
    }

    pub fn no_folder() -> &'static str {
        tr!("存放索引的文件夹不能使用", "The folder for its index can’t be used")
    }

    pub fn by_author() -> &'static str {
        tr!("作者写的", "set by its author")
    }

    pub fn common() -> &'static str {
        tr!("作者没有写，所以用通用的", "the common one, as its author set none")
    }

    pub fn of_main() -> &'static str {
        tr!("本程序的规定，截图程序算在内", "set for FinalTools, with the screenshot program")
    }

    pub fn of_files(names: u64) -> String {
        trf!("按 {names} 个文件和文件夹算出来的", "worked out from {names} files and folders")
    }
}

/// A plug-in that ended, for what, and when: also by the clock, which may be set back.
#[derive(Clone)]
struct Ended {
    id: String,
    /// What is there by now may be another version, which did not.
    version: String,
    trouble: Trouble,
    at: Instant,
    when: u64,
}

/// How what a process has goes from one reading to the next. Another process is another.
#[derive(Clone, Copy, Debug, Default)]
struct Climbs {
    /// Which process that is: its number, and when it began.
    of: (u32, u64),
    climb: Climb,
}

impl Climbs {
    /// It is read so, when that says something: how it rose, where that is too much for one that may have `limit`.
    fn read(&mut self, r: &Reading, at: Instant, limit: u64) -> Option<Climbed> {
        if self.of != (r.pid, r.began) {
            *self = Climbs { of: (r.pid, r.began), ..Climbs::default() };
        }
        self.climb.read(r.claimed, at);
        self.climb.is_over(limit)
    }
}

/// What this program and the screenshot program had together as they were judged last, and how each of them rose where that is too much.
#[derive(Clone, Copy, Debug)]
struct Quiet {
    used: u64,
    at: u64,
    main: Option<Climbed>,
    shot: Option<Climbed>,
}

struct Hub {
    file: PathBuf,
    data_dir: PathBuf,
    version: String,
    kept: Kept,
    /// The file is of a later version, or could not be read: nothing is written over it.
    unread: bool,
    /// The most some had at rest is not in the file yet: it is written with the next record, or as the program ends.
    dirty: bool,
    /// What happened, for a record of this program; what of it a plug-in's says too; and for one of the file search.
    main: Course,
    around: Course,
    search: Course,
    /// What went wrong with plug-ins that ended, for a while.
    ended: Vec<Ended>,
    /// Since when no window of this program shows.
    away: Option<Instant>,
    /// What this program had then, and when that was read.
    quiet: Option<Quiet>,
    /// How what it, the screenshot program and the file search have goes on.
    main_climbs: Climbs,
    shot_climbs: Climbs,
    files_climbs: Climbs,
    /// Since when it and the file search have more than twice what they should.
    main_since: Option<u64>,
    files_since: Option<u64>,
    /// How the file search stood last, and what was wrong with that.
    stood: (Option<Search>, Option<Trouble>),
    /// When the person cleared all this: what was found before is not written down after.
    cleared: Option<Instant>,
    /// The same of single records, and of what a plug-in that was removed had at rest.
    deleted: Vec<((Part, String, Trouble), Instant)>,
    removed: HashMap<String, Instant>,
}

thread_local! {
    static HUB: RefCell<Option<Hub>> = const { RefCell::new(None) };
}

/// What was found in a program's memory, for the window's thread, with the record as it was when that was looked for.
struct Found {
    record: Record,
    /// When it was looked for.
    at: Instant,
}

impl Found {
    fn note(self) {
        on(|h| {
            if !h.is_over(self.at) {
                h.note(self.record);
            }
        });
    }
}

static FOUND: Mutex<Vec<Found>> = Mutex::new(Vec::new());
/// The looks under way, each of which ends with its own, and the record without what it finds. What one found is put in by its moment,
/// whichever ends first.
static LOOKS: Mutex<Vec<(mpsc::Receiver<()>, Found)>> = Mutex::new(Vec::new());
/// How long the program's end waits for them, which take some tens of milliseconds.
const LOOKS_WAIT: Duration = Duration::from_millis(500);
/// The screenshot program is at something that takes memory for a while.
static SHOT_WORKS: AtomicBool = AtomicBool::new(false);
static FILES_PID: AtomicU32 = AtomicU32::new(0);

/// Told by the screenshot program's keeper.
pub(crate) fn shot_works(on: bool) {
    SHOT_WORKS.store(on, Ordering::Release);
}

/// The number of the file search's process while it runs, 0 otherwise.
pub(crate) fn files_run(pid: u32) {
    FILES_PID.store(pid, Ordering::Release);
}

/// The process `pid` of the file search is over.
pub(crate) fn files_over(pid: u32) {
    let _ = FILES_PID.compare_exchange(pid, 0, Ordering::AcqRel, Ordering::Acquire);
}

fn on<R>(f: impl FnOnce(&mut Hub) -> R) -> Option<R> {
    HUB.with(|h| h.borrow_mut().as_mut().map(f))
}

pub(super) fn start(data_dir: &Path, version: &str) {
    let mut hub = Hub::open(data_dir, version, now());
    hub.keep();
    log(&format!("health: {} record(s) kept", hub.kept.records.len()));
    HUB.with(|h| *h.borrow_mut() = Some(hub));
    crate::centre::running::install(RunningHooks { current, act, windows: centre, said, copy: pr9::copy });
    did(Did::Started);
}

/// The program ends, its plug-ins still known: what is being looked into is waited for, and what is not in the file yet is written.
pub(super) fn end() {
    ends(LOOKS_WAIT);
}

fn ends(limit: Duration) {
    let until = Instant::now() + limit;
    take_all(with(|a| a.plugins.last_news(limit)).unwrap_or_default());
    for (look, plain) in std::mem::take(&mut *LOOKS.lock().unwrap_or_else(PoisonError::into_inner)) {
        // Nothing is ever sent: it ends with the look. One that takes longer is written down without: should it end yet, it is the same
        // event.
        if look.recv_timeout(until.saturating_duration_since(Instant::now())) == Err(mpsc::RecvTimeoutError::Timeout) {
            log("health: a look was not over in time");
            plain.note();
        }
    }
    arrived();
    on(|h| {
        h.tidy();
        h.keep();
    });
}

impl Hub {
    fn open(data_dir: &Path, version: &str, at: u64) -> Hub {
        let file = data_dir.join(FOLDER).join(FILE);
        let (kept, unread, dirty) = match read(&file) {
            Ok(held) => {
                let mut kept = held.clone();
                // An id names a folder. What is none takes no place among those that are kept.
                kept.records.retain(|r| !matches!(&r.part, Part::Plugin(id) if !is_id(id)));
                kept.highs.retain(|id, _| is_id(id));
                let kept = kept.checked(at, |id| plugins::program_of(data_dir, id));
                let dirty = kept != held;
                (kept, false, dirty)
            }
            Err(e) => {
                log(&format!("health: the records could not be read ({:?})", e.kind()));
                (Kept::default(), true, false)
            }
        };
        Hub {
            file,
            data_dir: data_dir.to_path_buf(),
            version: version.to_string(),
            kept,
            unread,
            dirty,
            main: Course::default(),
            around: Course::default(),
            search: Course::default(),
            ended: Vec::new(),
            away: Some(Instant::now()),
            quiet: None,
            main_climbs: Climbs::default(),
            shot_climbs: Climbs::default(),
            files_climbs: Climbs::default(),
            main_since: None,
            files_since: None,
            stood: (None, None),
            cleared: None,
            deleted: Vec::new(),
            removed: HashMap::new(),
        }
    }

    /// Whether what was found at `at` is of before the last clearing.
    fn is_over(&self, at: Instant) -> bool {
        self.cleared.is_some_and(|cleared| at <= cleared)
    }

    fn save(&mut self) -> bool {
        if self.unread {
            return false;
        }
        let done = if self.kept.records.is_empty() && self.kept.highs.is_empty() {
            match std::fs::remove_file(&self.file) {
                Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }
        } else {
            let text = serde_json::json!({ "v": FORMAT, "records": self.kept.records, "highs": self.kept.last_two() }).to_string();
            // One that would not be read again is not put in the place of one that is.
            let fits = if text.len() as u64 <= READS { Ok(()) } else { Err(ErrorKind::FileTooLarge.into()) };
            fits.and_then(|()| std::fs::create_dir_all(self.file.parent().unwrap_or(&self.file))).and_then(|()| ft_win_common::files::write_replace(&self.file, &text))
        };
        if let Err(e) = &done {
            log(&format!("health: the records could not be written ({:?})", e.kind()));
        }
        self.dirty = done.is_err();
        done.is_ok()
    }

    /// The file search stands so, with this wrong; whether that is newly so. It may fail for one reason after another, and is no more
    /// wrong as it stops for the same one.
    fn search_stands(&mut self, stood: Option<Search>, bad: Option<Trouble>, has: Option<Has>) -> bool {
        let before = std::mem::replace(&mut self.stood, (stood, bad));
        if let Some(s) = stood.filter(|_| before.0 != stood) {
            let step = Step::new(now(), None, Did::Files(s), has);
            self.main.push(Step { has: None, ..step.clone() });
            self.search.push(step);
        }
        if stood != Some(Search::Current) {
            self.files_since = None;
        }
        if stood == Some(Search::Building) {
            // It has more for another index than it had for the one before.
            self.files_climbs = Climbs::default();
        }
        bad.is_some() && before.1 != bad
    }

    fn keep(&mut self) {
        if self.dirty {
            self.save();
        }
    }

    /// What grew too old while the program ran leaves the file too.
    fn tidy(&mut self) {
        if self.kept.tidy(now()) {
            self.save();
        }
    }

    /// Plug-in `of` had `most` at rest, which was so at `at`.
    fn rested(&mut self, of: &Of, most: u64, at: Instant) {
        if self.is_over(at) || self.was_removed(&of.id, at) {
            return;
        }
        self.dirty |= self.kept.rested(&of.id, &of.version, most, at.into());
    }

    /// Whether plug-in `id` was removed after `at`.
    fn was_removed(&self, id: &str, at: Instant) -> bool {
        self.removed.get(id).is_some_and(|removed| at <= *removed)
    }

    fn note(&mut self, record: Record) {
        // The person deleted the one it is of while this was looked into.
        if self.deleted.iter().any(|((part, version, trouble), at)| (part, version) == (&record.part, &record.version) && trouble.same(&record.trouble) && record.moment.is_until(*at)) {
            return;
        }
        log(&format!("health: a record about {}", match &record.part {
            Part::Main => "the main program",
            Part::Screenshot => "the screenshot program",
            Part::Files => "the file search",
            Part::Plugin(id) => id,
        }));
        self.kept.take(record, now());
        self.save();
    }

    /// A record about `part` with what is the same in all of them.
    fn record(&self, part: Part, name: Name, version: String, trouble: Trouble) -> Record {
        Record {
            part,
            name,
            version,
            app: self.version.clone(),
            windows: pr9::windows_version(),
            installed: usage::installed().unwrap_or(0),
            at: now(),
            times: 1,
            trouble,
            alike: 1,
            clue: None,
            highs: Vec::new(),
            made: None,
            first: None,
            processes: Vec::new(),
            course: Vec::new(),
            wrote: None,
            event: Event::new(),
            moment: Moment::now(),
            ways: health::Ways::default(),
        }
    }

    fn take(&mut self, f: Facts) {
        // What was found while all was being cleared knows of what was before, which is in no record any more.
        let f = match self.cleared {
            Some(then) if f.since.is_none_or(|since| since < then) => Facts { course: f.course.since(then), highest: f.highest.since(then), growth: f.growth.since(then), ..f },
            _ => f,
        };
        let of = &f.of;
        // One that was looked into for longer may be older.
        if f.trouble.is_end() && !self.was_removed(&of.id, f.at) && !self.ended.iter().any(|e| e.id == of.id && e.at > f.at) {
            self.ended.retain(|e| e.id != of.id);
            self.ended.push(Ended { id: of.id.clone(), version: of.version.clone(), trouble: f.trouble, at: f.at, when: f.when });
        }
        if self.is_over(f.at) {
            return;
        }
        // The record says what the most was, this time included.
        if let Some((most, _)) = f.highest.get() {
            self.rested(of, most, f.at);
        }
        // What happened around it until then, and not what did before this was heard of.
        let around = self.around.until(f.at);
        let record = self.record(Part::Plugin(of.id.clone()), of.name.clone(), of.version.clone(), f.trouble);
        let highs = self.kept.both(&of.id, &of.version, f.at.into());
        let record = Record { highs, clue: f.growth.clue(), made: f.made, first: f.first, processes: processes(f.processes, Some(&of.program)), course: f.course.with(&around), wrote: f.wrote, event: f.event, at: f.when, moment: f.at.into(), ..record };
        self.note(record);
    }

    /// Deletes `record`, as the person saw it `then`: what happens while the file is written is of after that.
    fn delete(&mut self, record: &Record, then: Instant) -> Acted {
        let is_it = |r: &Record| r.same(record);
        // Newer ones may have taken its place while it was looked at.
        let over = !self.kept.records.iter().any(is_it);
        let all = if over { &mut self.kept.over } else { &mut self.kept.records };
        let Some(at) = all.iter().position(is_it) else {
            // It is deleted already, or too old: also in the file, if that is as it should be.
            return if self.dirty && !self.save() { Acted::Failed } else { Acted::Done };
        };
        if all[at] != *record {
            return Acted::Newer(Box::new(all[at].clone()));
        }
        let was = all.remove(at);
        if (!over || self.dirty) && !self.save() {
            let all = if over { &mut self.kept.over } else { &mut self.kept.records };
            all.insert(at, was);
            return Acted::Failed;
        }
        // Nothing of it until then comes back.
        self.deleted.retain(|((part, version, trouble), _)| (part, version) != (&was.part, &was.version) || !trouble.same(&was.trouble));
        self.deleted.push(((was.part, was.version, was.trouble), then));
        Acted::Done
    }

    /// Where plug-in `id` writes its own text as it fails.
    fn said_in(&self, id: &str) -> PathBuf {
        plugins::folder_of(&self.data_dir, id).join(SAID)
    }

    /// What went wrong with plug-ins not long ago, one of each.
    fn recent(&mut self) -> &[Ended] {
        self.ended.retain(|e| e.at.elapsed() < Duration::from_secs(health::TOLD));
        &self.ended
    }
}

/// What the file holds; none there is nothing kept. One that a later version wrote, or that is larger than any of this one's, is
/// an error; one that is damaged is as none.
fn read(file: &Path) -> std::io::Result<Kept> {
    let mut bytes = Vec::new();
    match std::fs::File::open(file) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Kept::default()),
        Err(e) => return Err(e),
        Ok(f) => f.take(READS + 1).read_to_end(&mut bytes)?,
    };
    if bytes.len() as u64 > READS {
        return Err(ErrorKind::InvalidData.into());
    }
    // As they are written: what a later version put there need not be anything this one can read.
    let Ok(all) = serde_json::from_slice::<HashMap<String, Box<RawValue>>>(&bytes) else {
        return if serde_json::from_slice::<Box<RawValue>>(&bytes).is_ok() { Err(ErrorKind::Unsupported.into()) } else { Ok(Kept::default()) };
    };
    let part = |name: &str| all.get(name).map_or("null", |v| v.get());
    if part("v").parse::<u32>().ok().is_none_or(|v| v > FORMAT) {
        return Err(ErrorKind::Unsupported.into());
    }
    // One by one: a broken one takes none of the others along.
    let records: Vec<Box<RawValue>> = serde_json::from_str(part("records")).unwrap_or_default();
    let highs: HashMap<String, Box<RawValue>> = serde_json::from_str(part("highs")).unwrap_or_default();
    let records = records.iter().filter_map(|r| serde_json::from_str(r.get()).ok()).collect();
    let highs = highs.into_iter().filter_map(|(id, h)| Some((id, serde_json::from_str(h.get()).ok()?))).collect();
    Ok(Kept { records, highs, ..Kept::default() })
}

fn processes(all: Vec<(Option<String>, Reading)>, own: Option<&str>) -> Vec<Process> {
    all.into_iter().map(|(name, r)| Process::new(name.as_deref().unwrap_or_default(), own, r.claimed, r.used)).collect()
}

// ---- what happened

/// What this program and the screenshot program have for themselves.
pub(super) fn main_has() -> Option<Has> {
    usage::total(&[std::process::id(), shot::pid()].map(Member::of), Member::has)
}

/// This program did this.
pub(super) fn did(did: Did) {
    let has = main_has();
    on(|h| {
        let is_around = matches!(did, Did::Summoned | Did::CentreOpened | Did::CentreLeft | Did::Woke);
        let step = Step { at: now(), who: None, did, has, moment: if is_around { Moment::around() } else { Moment::now() } };
        if is_around {
            h.around.push(Step { has: None, ..step.clone() });
        }
        h.main.push(step);
    });
}

/// The person called the input window.
pub(super) fn called() {
    did(Did::Summoned);
    with(|a| a.plugins.judge());
    take_news();
}

/// What the plug-ins' processes did and came to since the last time.
pub(super) fn take_news() {
    if HUB.with(|h| h.borrow().is_none()) {
        return;
    }
    take_all(with(|a| a.plugins.take_news()).unwrap_or_default());
    #[cfg(test)]
    take_all(tests::PENDING.take());
}

fn take_all(news: Vec<News>) {
    for n in news {
        match n {
            News::Did(of, step) => {
                let who = Some(if of.listed { Who::Listed(of.name.clone()) } else { Who::Other });
                on(|h| {
                    if !h.cleared.is_some_and(|cleared| step.moment.is_until(cleared)) {
                        h.main.push(Step { who, ..step });
                    }
                });
            }
            News::Trouble(facts) => drop(on(|h| h.take(*facts))),
            News::Rested(of, most, at) => drop(on(|h| h.rested(&of, most, at))),
        }
    }
}

/// The management centre comes up (`true`), or has just gone.
fn centre(up: bool) {
    windows(up);
    did(if up { Did::CentreOpened } else { Did::CentreLeft });
}

/// A window of this program comes up (`true`), or has just gone.
pub(crate) fn windows(up: bool) {
    let away = || {
        let h = handles();
        // SAFETY: plain queries of our own windows.
        let shows = |w: HWND| !w.is_invalid() && unsafe { IsWindowVisible(w) }.as_bool();
        !shows(h.input) && !shows(h.history) && !notes::is_open() && settings::open_window().is_none()
    };
    if !up {
        on(|h| {
            if h.away.is_none() && away() {
                h.away = Some(Instant::now());
            }
        });
        return;
    }
    let long = on(|h| h.away.take().is_some_and(|since| since.elapsed() >= health::RESTS)).unwrap_or(false);
    if long && !SHOT_WORKS.load(Ordering::Acquire) {
        // The screenshot program may not run: then it is as one that ended.
        if let Some((each, all)) = sample(&[std::process::id(), shot::pid()].map(Member::of)) {
            main_read(each, all.used);
        }
    }
}

/// This program and the screenshot program, `each` as it was read, have `used` in memory with every window away.
fn main_read(each: Each, used: u64) {
    let new = on(|h| {
        let at = Instant::now();
        let mut quiet = Quiet { used, at: now(), main: None, shot: None };
        for (_, r) in &each {
            if r.pid == std::process::id() {
                quiet.main = h.main_climbs.read(r, at, MAIN);
            } else {
                quiet.shot = h.shot_climbs.read(r, at, MAIN);
            }
        }
        h.quiet = Some(quiet);
        newly(&mut h.main_since, health::of_memory(used, MAIN) == State::Unwell)
    });
    if let Some(since) = new.flatten() {
        look_into(Part::Main, Trouble::Memory { used, limit: MAIN, since }, each);
    }
}

/// Keeps since when it is `bad`; that moment when it was not before.
fn newly(since: &mut Option<u64>, bad: bool) -> Option<u64> {
    let before = std::mem::replace(since, if bad { since.or_else(|| Some(now())) } else { None });
    if before.is_none() { *since } else { None }
}

/// Looks into the memory of these processes, by which the trouble was found, beside the window, for a record.
fn look_into(part: Part, trouble: Trouble, each: Each) {
    let (hwnd, at, when) = (handles().hwnd.0 as isize, Instant::now(), now());
    // What the plug-ins did before is part of it, and nothing that happens from here on.
    take_news();
    let record = on(|h| {
        let (name, course) = match part {
            Part::Files => (both(text::files), &h.search),
            _ => (both(text::main), &h.main),
        };
        let course = course.until(at).with(&Course::default());
        Record { course, processes: processes(each.clone(), None), at: when, moment: at.into(), ..h.record(part, name, h.version.clone(), trouble) }
    });
    let Some(record) = record else { return };
    let plain = Found { record: record.clone(), at };
    let (looks, looked) = mpsc::channel::<()>();
    let thread = std::thread::Builder::new().name("health-look".into()).spawn(move || {
        let found = Found { record: Record { made: made_of(&each), ..record }, at };
        FOUND.lock().unwrap_or_else(PoisonError::into_inner).push(found);
        drop(looks);
        post_to(hwnd, WM_HEALTH);
    });
    if thread.is_err() {
        log("health: a program could not be looked into");
        plain.note();
        return;
    }
    let mut all = LOOKS.lock().unwrap_or_else(PoisonError::into_inner);
    all.retain(|(look, _)| look.try_recv() == Err(mpsc::TryRecvError::Empty));
    all.push((looked, plain));
}

/// [`WM_HEALTH`]
pub(super) fn arrived() {
    for f in std::mem::take(&mut *FOUND.lock().unwrap_or_else(PoisonError::into_inner)) {
        f.note();
    }
}

fn both(text: fn() -> &'static str) -> Name {
    Name { zh: lang::with(Lang::Zh, text).to_string(), en: lang::with(Lang::En, text).to_string() }
}

/// How the file search stands changed.
pub(super) fn files_stand() {
    let Some(now_is) = files::current() else { return };
    let (stood, bad) = match &now_is.health {
        Health::Off | Health::Starting => (None, None),
        Health::Running(s) => match s.state {
            Index::Building => (Some(Search::Building), None),
            Index::CatchingUp => (Some(Search::CatchingUp), None),
            Index::Current => (Some(Search::Current), None),
            Index::NoFolder => (Some(Search::NoFolder), Some(Trouble::NoFolder)),
        },
        // That it ended by itself is a crash record, if it is any (REQ-464 ①).
        Health::Stopped(Why::Ended) => (Some(Search::Stopped), None),
        Health::Stopped(Why::NoFolder) => (Some(Search::Stopped), Some(Trouble::NoFolder)),
        Health::Stopped(_) => (Some(Search::Stopped), Some(Trouble::NotStarted { code: None, row: 1 })),
    };
    let has = Member::of(FILES_PID.load(Ordering::Acquire)).has();
    let new = on(|h| h.search_stands(stood, bad, has));
    if let Some(trouble) = bad.filter(|_| new == Some(true)) {
        // It may run all the same.
        look_into(Part::Files, trouble, each_of(&[Member::of(FILES_PID.load(Ordering::Acquire))]));
    }
    files_read(&now_is);
}

/// What the file search may have at most, for so many names.
fn files_limit(now: &settings::FilesNow, names: u64) -> Option<u64> {
    Some(now.choice.wanted()?.tier.most(names))
}

/// Judges the file search as it stands, if it is up to date, by what it has now.
fn files_read(now_is: &settings::FilesNow) {
    let pid = FILES_PID.load(Ordering::Acquire);
    let Health::Running(s) = &now_is.health else { return };
    let Some(limit) = files_limit(now_is, s.names).filter(|_| s.state == Index::Current) else { return };
    let Some((each, all)) = sample(&[Member::of(pid)]) else { return };
    files_judge(each, all, limit);
}

/// The file search is up to date and was read so: how that is, and why. A record is made where it has newly too much in memory.
fn files_judge(each: Each, r: Reading, limit: u64) -> (State, Vec<String>) {
    let state = health::of_memory(r.used, limit);
    let found = on(|h| (newly(&mut h.files_since, state == State::Unwell), h.files_climbs.read(&r, Instant::now(), limit)));
    let (new, climbed) = found.unwrap_or_default();
    if let Some(since) = new {
        look_into(Part::Files, Trouble::Memory { used: r.used, limit, since }, each);
    }
    memory_why(state, r.used, limit, climbed.as_ref().map(text::climbs))
}

// ---- the page

fn used(r: Reading) -> Used {
    Used { memory: r.used, cpu: Some(r.cpu), at: r.at, began: r.began }
}

/// A process's row: its name as it may be shown here, and what it has in memory.
fn rows(all: &[(Option<String>, Reading)]) -> Vec<(String, u64)> {
    all.iter().map(|(name, r)| (name.clone().unwrap_or_else(|| tr!("读不到名称", "Name not available").into()), r.used)).collect()
}

/// How one is that has `used` in memory, which is `state`, and has more and more for itself as `climbs` say; and why.
fn memory_why(state: State, used: u64, limit: u64, climbs: impl IntoIterator<Item = String>) -> (State, Vec<String>) {
    let mut why: Vec<String> = (state > State::Well).then(|| text::too_much(used, limit, state == State::Unwell)).into_iter().collect();
    let before = why.len();
    why.extend(climbs);
    (if why.len() > before { state.max(State::High) } else { state }, why)
}

fn main_now() -> Vec<PartNow> {
    let quiet = on(|h| h.quiet).flatten();
    let mut all = Vec::new();
    let one = |part, name: fn() -> &'static str, pid: u32| {
        let all = each_of(&[Member::of(pid)]);
        let r = all.first().map(|(_, r)| *r);
        PartNow { part, name: name().into(), names: Some(both(name)), runs: pid != 0, used: r.map(used), claimed: r.map(|r| r.claimed), processes: rows(&all), ..PartNow::default() }
    };
    let main = one(Part::Main, text::main, std::process::id());
    let (state, why, place) = match quiet {
        None => (State::Unjudged, vec![text::main_waits().to_string()], None),
        Some(Quiet { used, at, main, shot }) => {
            let memory = health::of_memory(used, MAIN);
            let climbs = main.as_ref().map(text::climbs).into_iter().chain(shot.as_ref().map(text::screenshot_climbs));
            let (state, mut why) = memory_why(memory, used, MAIN, climbs);
            let ago = health::ago(now(), at);
            why.push(if memory > State::Well { text::main_was(&ago) } else { text::main_was_well(&ago, used) });
            (state, why, Some(used))
        }
    };
    all.push(PartNow { state, why, place: Some(Place { used: place, limit: MAIN, from: text::of_main().into() }), ..main });
    let pid = shot::pid();
    if pid != 0 {
        all.push(PartNow { why: vec![text::with_main().into()], ..one(Part::Screenshot, text::screenshot, pid) });
    }
    all
}

fn files_now() -> Option<PartNow> {
    let now_is = files::current()?;
    let pid = FILES_PID.load(Ordering::Acquire);
    let all = if pid == 0 { Vec::new() } else { each_of(&[Member::of(pid)]) };
    let r = all.first().map(|(_, r)| *r);
    let none = |state, why: &str| (state, vec![why.to_string()], None);
    let (state, why, place) = match &now_is.health {
        Health::Off => return None,
        Health::Starting => none(State::Unjudged, tr!("刚启动", "It just started")),
        Health::Stopped(Why::Ended) => none(State::Unwell, text::stopped()),
        Health::Stopped(Why::NoFolder) => none(State::Unwell, text::no_folder()),
        Health::Stopped(Why::NotStarted | Why::Version) => none(State::Unwell, text::not_started()),
        Health::Running(s) => {
            let place = |used| files_limit(&now_is, s.names).map(|limit| Place { used, limit, from: text::of_files(s.names) });
            match (s.state, r, place(r.map(|r| r.used))) {
                (Index::NoFolder, ..) => none(State::Unwell, text::no_folder()),
                (Index::Building, ..) => (State::Unjudged, vec![text::building().into()], place(None)),
                (Index::CatchingUp, ..) => (State::Unjudged, vec![text::catching_up().into()], place(None)),
                (Index::Current, Some(r), Some(place)) => {
                    // What the page says of it is what is written down.
                    let (state, why) = files_judge(all.clone(), r, place.limit);
                    (state, why, Some(place))
                }
                (Index::Current, _, place) => (State::Unjudged, vec![text::unread().to_string()], place),
            }
        }
    };
    Some(PartNow { part: Part::Files, name: text::files().into(), names: Some(both(text::files)), state, why, runs: pid != 0, used: r.map(used), claimed: r.map(|r| r.claimed), place, processes: rows(&all), ..PartNow::default() })
}

/// How a plug-in that runs is, and why, or why that is not said.
fn plugin_state(seen: &Seen, limit: u64) -> (State, Vec<String>) {
    let Some(j) = seen.judged.filter(|_| seen.rests) else {
        let why = match seen.doing {
            Some(Job::Starting) => text::starts().to_string(),
            Some(job) => text::works(job),
            None if seen.panel => text::panel().into(),
            None if seen.window => text::window().into(),
            None if seen.unread => text::unread().into(),
            None => text::soon().into(),
        };
        return (State::Unjudged, vec![why]);
    };
    let busy = (j.processor.0 > State::Well).then(|| text::busy(&health::percent(j.processor.1)));
    let unread = seen.unread.then(|| text::unread().into());
    let (_, why) = memory_why(j.memory, j.has.used, limit, j.climbed.as_ref().map(text::climbs));
    (j.state(), why.into_iter().chain(busy).chain(unread).collect())
}

fn plugin_part(of: &Of, icons: &HashMap<String, Picture>) -> PartNow {
    PartNow { part: Part::Plugin(of.id.clone()), name: of.name.here().to_string(), names: Some(of.name.clone()), version: of.version.clone(), picture: icons.get(&of.id).cloned(), compared: on(|h| h.kept.both(&of.id, &of.version, Moment::now())).and_then(|h| if let [a, b] = &h[..] { Some(health::compared(a, b)) } else { None }), ..PartNow::default() }
}

/// Where a plug-in stands that had `used` in memory as it was judged.
fn place_of(of: &Of, used: Option<u64>) -> Option<Place> {
    let from = if of.memory.is_some() { text::by_author() } else { text::common() };
    Some(Place { used, limit: of.limit(), from: from.into() })
}

fn plugins_now() -> Vec<PartNow> {
    let Some((stands, icons)) = with(|a| (a.plugins.standing(), a.plugins.icons())) else { return Vec::new() };
    let at = now();
    let ended = on(|h| h.recent().to_vec()).unwrap_or_default();
    let of_id: HashMap<&str, &Ended> = ended.iter().map(|e| (e.id.as_str(), e)).collect();
    let stand: HashSet<String> = stands.iter().map(|s| s.of.id.clone()).collect();
    let mut all = Vec::new();
    for s in stands {
        let base = PartNow { ends: true, asks: s.asks, ..plugin_part(&s.of, &icons) };
        all.push(match s.stage {
            Standing::Runs { number, seen, members, cpu } => {
                let each = each_of(&members);
                let r = sum_of(&members, &each);
                let (state, mut why) = plugin_state(&seen, s.of.limit());
                why.extend(of_id.get(s.of.id.as_str()).filter(|e| e.version == s.of.version).map(|e| text::went(&e.trouble.short(), &health::ago(at, e.when))));
                let claimed = r.map(|r| r.claimed);
                PartNow { state, why, runs: true, process: Some(number), used: r.map(|r| Used { cpu: cpu.map(|c| c.0), at: cpu.map(|c| c.1), ..used(r) }), claimed, place: place_of(&s.of, seen.judged.filter(|_| !seen.unread).map(|j| j.has.used)), processes: rows(&each), ..base }
            }
            Standing::Failed { trouble, at: when, waits } => {
                let why = format!("{}{}", text::went(&trouble.short(), &health::ago(at, when)), if waits { text::again() } else { "" });
                PartNow { state: State::Unwell, why: vec![why], ends: waits, place: place_of(&s.of, None), ..base }
            }
        });
    }
    // One that is not kept running and went wrong is told of for a while (REQ-462 ⑥).
    for Ended { id, version, trouble, when, .. } in ended.iter().filter(|e| !stand.contains(&e.id)) {
        let Some(of) = plugins::installed_as(id).filter(|of| of.version == *version) else { continue };
        all.push(PartNow { state: State::Unwell, why: vec![text::went(&trouble.short(), &health::ago(at, *when))], place: place_of(&of, None), ..plugin_part(&of, &icons) });
    }
    all
}

/// Everything the page shows, read now.
fn current() -> RunningNow {
    with(|a| a.plugins.judge());
    take_news();
    let plugins = plugins_now();
    let there: HashSet<&str> = plugins.iter().filter_map(|p| if let Part::Plugin(id) = &p.part { Some(id.as_str()) } else { None }).collect();
    let idle = plugins::installed_ids().iter().filter(|id| !there.contains(id.as_str())).count();
    let parts = main_now().into_iter().chain(files_now()).chain(plugins).collect();
    let records = on(|h| {
        h.tidy();
        h.kept.records.clone()
    });
    RunningNow { parts, idle, installed: usage::installed().unwrap_or(0), processors: usage::processors(), records: records.unwrap_or_default() }
}

/// The error text the plug-in wrote itself as it failed the way `record` tells, if it did and that is still there (REQ-465 ④).
fn said(record: &Record) -> Option<String> {
    let Part::Plugin(id) = &record.part else { return None };
    let wrote = record.wrote?;
    let (_, bytes) = words_in(&on(|h| h.said_in(id))?).ok().filter(|(now, _)| *now == wrote)?;
    let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
    let text = without_last_word(&text);
    let text: String = text.chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).collect();
    Some(text.trim().to_string()).filter(|t| !t.is_empty())
}

pub(super) fn act(act: RunningAct) -> Acted {
    match act {
        RunningAct::End(id) => {
            unwell(&id);
            gui::end_plugin(&id);
            on(|h| h.ended.retain(|e| e.id != id));
            take_news();
            Acted::Done
        }
        RunningAct::Restart(id) => {
            unwell(&id);
            gui::end_plugin(&id);
            let started = with(|a| a.plugins.keeps(&id).then(|| a.plugins.start_kept(&id))).flatten();
            take_news();
            match started {
                Some(true) => Acted::Done,
                Some(false) => Acted::Failed,
                None => Acted::Opens,
            }
        }
        RunningAct::Delete(record) => {
            let pressed = Instant::now();
            take_news();
            on(|h| h.delete(&record, pressed)).unwrap_or(Acted::Failed)
        }
    }
}

/// What is wrong with plug-in `id` is written down as it is now, before it is ended.
fn unwell(id: &str) {
    with(|a| a.plugins.note_unwell(id));
    take_news();
}

// ---- the 数据 page

/// How many records there are, and the space they take.
pub(super) fn count() -> (usize, u64) {
    on(|h| {
        h.tidy();
        (h.kept.records.len(), std::fs::metadata(&h.file).map_or(0, |m| m.len()))
    })
    .unwrap_or_default()
}

/// 清空日志 takes them too (REQ-432), with what the plug-ins had at rest (REQ-466): what was until `then`, a [`Moment::border`], and not
/// what happens while the files are deleted.
pub(super) fn clear(then: Instant) -> bool {
    let is_gone = on(|h| {
        match std::fs::remove_file(&h.file) {
            Err(e) if e.kind() != ErrorKind::NotFound => return false,
            _ => {}
        }
        (h.kept, h.unread, h.dirty, h.cleared) = (Kept::default(), false, false, Some(then));
        (h.main, h.around, h.search) = (h.main.since(then), h.around.since(then), h.search.since(then));
        h.deleted.clear();
        true
    });
    if is_gone == Some(false) {
        return false;
    }
    with(|a| a.plugins.forget_done(then));
    // What was found already, or is being looked into, is not written down when it comes; only what is of after that.
    take_news();
    true
}

/// Plug-in `id` was removed: what it had at rest is forgotten; its records stay (REQ-464 ④).
pub(super) fn removed(id: &str) {
    on(|h| {
        h.ended.retain(|e| e.id != id);
        h.removed.insert(id.to_string(), Instant::now());
        if h.kept.highs.remove(id).is_some() {
            h.save();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_common::health::{Clue, Growth, Most};
    use ft_plugin_core::process::last_word;
    use std::sync::Arc;

    thread_local! {
        /// What the plug-ins did and nobody asked about yet.
        pub(super) static PENDING: RefCell<Vec<News>> = const { RefCell::new(Vec::new()) };
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let dir = std::env::temp_dir().join(format!("ft-health-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Folder(dir)
        }

        fn hub(&self) -> Hub {
            Hub::open(&self.0, "0.22.0", now())
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn facts(id: &str, trouble: Trouble) -> Facts {
        let of = Of { id: id.into(), name: Name { zh: id.into(), en: id.into() }, version: "1.0.0".into(), program: "echo.exe".into(), memory: None, listed: false };
        let each = |name: &str| (Some(name.to_string()), Reading { claimed: 30 * MB, used: 20 * MB, ..Reading::default() });
        Facts { of: Arc::new(of), trouble, event: Event::new(), highest: Most::default(), growth: Growth::default(), made: None, first: None, processes: vec![each("echo.exe"), each("秘密.exe")], course: Course::default(), since: Some(Instant::now()), at: Instant::now(), when: now(), wrote: None }
    }

    fn most(claimed: u64) -> Most {
        let mut most = Most::default();
        most.read(claimed, Moment::now());
        most
    }

    fn clear() -> bool {
        super::clear(Moment::border())
    }

    fn ended(hub: &mut Hub, id: &str) -> Option<Trouble> {
        hub.recent().iter().find(|e| e.id == id).map(|e| e.trouble)
    }

    const QUIT: Trouble = Trouble::Quit { code: Some(7), ran: 60, row: 1, sent: false };

    /// REQ-464 ④: the records are there again at the next start, the same trouble as one with its count; and nobody reads the name of
    /// another program in them (REQ-465 ③).
    #[test]
    fn records_outlive_the_program() {
        let folder = Folder::new("outlive");
        // The name of its own program is the one its folder says.
        let of = folder.0.join("plugins").join("echo");
        std::fs::create_dir_all(&of).unwrap();
        std::fs::write(of.join("plugin.json"), r#"{"api":2,"id":"echo","name":"Echo","version":"1.0.0","author":"t","keywords":["echo"],"entry":"echo.exe"}"#).unwrap();
        std::fs::write(of.join("echo.exe"), b"MZ").unwrap();
        let mut hub = folder.hub();
        hub.take(facts("echo", QUIT));
        hub.take(facts("echo", QUIT));
        hub.take(facts("echo", Trouble::Hung { job: None, ms: 10_000 }));
        assert!(ended(&mut hub, "echo").is_some() && ended(&mut hub, "other").is_none());
        let again = folder.hub();
        // Which one it was in this run says nothing to the next.
        hub.kept.records.iter_mut().for_each(|r| r.event = Event::default());
        assert_eq!((again.kept.records, again.kept.highs), (hub.kept.records, hub.kept.highs));
        let again = folder.hub();
        assert_eq!(again.kept.records.iter().map(|r| r.times).collect::<Vec<_>>().iter().sum::<u32>(), 3);
        let text = again.kept.records[0].text(now());
        assert!(text.contains("echo.exe") && !text.contains("秘密"), "{text}");
        assert!(!text.contains(&*folder.0.to_string_lossy()));
        std::fs::remove_dir_all(&of).unwrap();
        let text = folder.hub().kept.records[0].text(now());
        assert!(text.contains("它自己的程序：") && !text.contains("echo.exe"), "it was removed: {text}");
    }

    /// REQ-464 ①: the file search may fail for one reason after another, and each is a trouble of its own.
    #[test]
    fn each_way_the_file_search_fails_is_new() {
        let folder = Folder::new("search");
        let mut hub = folder.hub();
        let failed = Trouble::NotStarted { code: None, row: 1 };
        let stopped = Some(Search::Stopped);
        let gone = Some(Trouble::NoFolder);
        for (stood, bad, new) in [(Some(Search::Current), None, false), (stopped, None, false), (stopped, Some(failed), true), (stopped, Some(failed), false), (stopped, gone, true), (None, None, false), (Some(Search::NoFolder), gone, true), (stopped, gone, false)] {
            assert_eq!(hub.search_stands(stood, bad, None), new, "{stood:?} {bad:?}");
        }
        let steps: Vec<Did> = hub.search.with(&Course::default()).iter().map(|s| s.did).collect();
        assert_eq!(steps.len(), 4, "that it stopped is done once each time: {steps:?}");
    }

    /// A record names no folder but a plug-in's own, whatever was written into the file.
    #[test]
    fn a_record_leads_nowhere_else() {
        let folder = Folder::new("elsewhere");
        let mut hub = folder.hub();
        for n in 0..health::KEPT {
            hub.kept.records.push(hub.record(Part::Plugin("echo".into()), Name::default(), format!("1.{n}.0"), QUIT));
        }
        let sound = hub.kept.records.clone();
        hub.kept.rested("echo", "1.0.0", MB, Moment::now());
        for id in ["..", "../echo", "C:/echo", "//there/echo", "a.b", ""] {
            hub.kept.records.insert(0, hub.record(Part::Plugin(id.into()), Name::default(), "1.0.0".into(), QUIT));
            hub.kept.rested(id, "1.0.0", MB, Moment::now());
        }
        hub.save();
        let again = folder.hub();
        assert!(again.dirty && again.kept.highs.keys().eq(["echo"]));
        assert_eq!(again.kept.records.iter().map(|r| &r.version).collect::<Vec<_>>(), sound.iter().map(|r| &r.version).collect::<Vec<_>>(), "they take no place");
        // What one had at rest is damaged: that of the others stays.
        let text = std::fs::read_to_string(&again.file).unwrap().replace("\"highs\":{", "\"highs\":{\"bad\":null,");
        std::fs::write(&again.file, text).unwrap();
        assert!(folder.hub().kept.highs.keys().eq(["echo"]));
    }

    /// A file that is damaged is as none; one of a later version stays as it is.
    #[test]
    fn a_file_of_a_later_version_is_not_written_over() {
        let folder = Folder::new("later");
        let file = folder.hub().file;
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "{ not").unwrap();
        folder.hub().take(facts("echo", QUIT));
        assert_eq!(folder.hub().kept.records.len(), 1);
        // Whatever that holds: also what goes deeper than this one reads.
        let (deep, end) = ("[".repeat(1000), "]".repeat(1000));
        for later in [format!("{{\"new\":{deep}{end},\"v\":{},\"records\":[1e400]}}", FORMAT + 1), "{\"v\":1e400}".into(), "[2]".into()] {
            std::fs::write(&file, &later).unwrap();
            folder.hub().take(facts("echo", QUIT));
            assert_eq!(std::fs::read_to_string(&file).unwrap(), later);
        }
        let later = format!("{{\"v\":{},\"records\":[]}}", FORMAT + 1);
        std::fs::write(&file, &later).unwrap();
        folder.hub().take(facts("echo", QUIT));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), later);
        // Nor is one that is too large to be read.
        std::fs::File::create(&file).unwrap().set_len(READS + 1).unwrap();
        folder.hub().take(facts("echo", QUIT));
        assert_eq!(std::fs::metadata(&file).unwrap().len(), READS + 1);
    }

    /// REQ-464 ④: one that grew too old while the program did not run leaves the file as it starts.
    #[test]
    fn what_is_too_old_leaves_the_file() {
        let folder = Folder::new("old");
        folder.hub().take(facts("echo", QUIT));
        let mut later = Hub::open(&folder.0, "0.22.0", now() + 31 * 86_400);
        assert!(later.kept.records.is_empty() && later.file.is_file());
        later.keep();
        assert!(!later.file.exists());
        assert!(!folder.hub().dirty);
    }

    /// K-497: a plug-in that is removed leaves its records, and only what it had at rest goes; clearing takes all of it.
    #[test]
    fn a_removal_keeps_the_records_and_clearing_takes_them() {
        let folder = Folder::new("clear");
        let mut hub = folder.hub();
        hub.take(facts("echo", QUIT));
        hub.kept.rested("echo", "1.0.0", 5 * MB, Moment::now());
        hub.save();
        HUB.with(|h| *h.borrow_mut() = Some(hub));
        removed("echo");
        let now_kept = folder.hub().kept;
        assert!(now_kept.highs.is_empty() && now_kept.records.len() == 1);
        assert!(count().0 == 1 && count().1 > 0);
        let before = facts("echo", QUIT);
        // Where the file cannot be deleted all stays as it was.
        let (file, steps) = on(|h| (h.file.clone(), h.main.with(&Course::default()))).unwrap();
        let (bytes, counted) = (std::fs::read(&file).unwrap(), count());
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert!(!clear());
        std::fs::remove_dir(&file).unwrap();
        std::fs::write(&file, &bytes).unwrap();
        assert!(count() == counted && on(|h| h.main.with(&Course::default())) == Some(steps));
        // What was found and not taken in yet goes too.
        PENDING.set(vec![News::Trouble(Box::new(before.clone()))]);
        assert!(clear() && clear(), "twice is fine");
        assert_eq!((count(), folder.hub().kept), ((0, 0), Kept::default()));
        // What was being looked into then does not come back; what happens after is written again.
        on(|h| h.take(before));
        assert_eq!(count().0, 0);
        std::thread::sleep(std::time::Duration::from_millis(2));
        on(|h| h.take(facts("echo", QUIT)));
        assert_eq!(count().0, 1);
        // One that was found while the files were being deleted tells only of what was after the button.
        let (mut course, mut highest, mut growth) = (Course::default(), most(90 * MB), Growth::default());
        for mb in [20, 40, 60, 5] {
            growth.did(health::Over::Panel, Some(mb * MB), Moment::now());
        }
        growth.did(health::Over::Window, Some(MB), Moment::now());
        for mb in [20, 40] {
            growth.did(health::Over::Window, Some(mb * MB), Moment::now());
        }
        course.push(Step::new(now(), None, Did::PanelOpened, None));
        let then = Moment::border();
        std::thread::sleep(Duration::from_millis(2));
        course.push(Step::new(now(), None, Did::PanelClosed, None));
        highest.read(20 * MB, Moment::now());
        for mb in [5, 10, 15] {
            growth.did(health::Over::Panel, Some(mb * MB), Moment::now());
        }
        let found = Facts { course, highest, growth, since: None, ..facts("echo", QUIT) };
        assert!(super::clear(then));
        on(|h| {
            h.take(found);
            let [r] = &h.kept.records[..] else { panic!("{:?}", h.kept) };
            assert!(r.course.iter().map(|s| s.did).eq([Did::PanelClosed]) && r.clue == Some(Clue::Grows { what: health::Over::Panel, times: 2, each: 5 * MB }), "{r:?}");
            assert_eq!(h.kept.highs["echo"][0].claimed, 20 * MB);
        });
        HUB.with(|h| h.borrow_mut().take());
    }

    /// A record is of the moment it was found at, and the program's end waits for it.
    #[test]
    fn what_is_being_looked_into_is_written_as_the_program_ends() {
        let folder = Folder::new("ends");
        HUB.with(|h| *h.borrow_mut() = Some(folder.hub()));
        did(Did::Woke);
        // That is not heard of yet as the trouble is found.
        PENDING.set(vec![News::Did(facts("echo", QUIT).of, Step::new(now(), None, Did::PanelClosed, None))]);
        std::thread::sleep(Duration::from_millis(2));
        let trouble = Trouble::Memory { used: 110 * MB, limit: MAIN, since: now() };
        look_into(Part::Main, trouble, each_of(&[Member::of(std::process::id())]));
        did(Did::Summoned);
        ends(Duration::from_secs(20));
        let kept = folder.hub().kept;
        let [r] = &kept.records[..] else { panic!("{kept:?}") };
        assert!(r.part == Part::Main && r.trouble == trouble && r.made.is_some() && r.processes.len() == 1, "{r:?}");
        assert_eq!(r.course.iter().map(|s| s.did).collect::<Vec<_>>(), [Did::Woke, Did::PanelClosed]);
        // One that is not over in time is written down without what it would have found, and counts once.
        let (looks, looked) = mpsc::channel::<()>();
        let plain = Record { event: Event::new(), moment: Moment::now(), ..r.clone() };
        let found = || Found { record: plain.clone(), at: Instant::now() };
        LOOKS.lock().unwrap().push((looked, Found { record: Record { made: None, ..plain.clone() }, at: Instant::now() }));
        ends(Duration::from_millis(20));
        let times = || folder.hub().kept.records.iter().map(|r| (r.times, r.made.is_some())).collect::<Vec<_>>();
        assert_eq!(times(), [(2, false)]);
        drop(looks);
        found().note();
        assert_eq!(times(), [(2, true)]);
        // Nor does it take that away again, where it was heard of before the look was known to be over.
        Found { record: Record { made: None, ..plain.clone() }, at: Instant::now() }.note();
        assert_eq!(times(), [(2, true)]);
        // The same seen again later says how it is by then.
        Found { record: Record { made: None, moment: Moment::now(), ..plain.clone() }, at: Instant::now() }.note();
        assert_eq!(times(), [(2, false)]);
        // A plug-in's is of its moment too, though it is heard of later.
        std::thread::sleep(Duration::from_millis(2));
        let found = Facts { when: now() - 9, ..facts("echo", QUIT) };
        std::thread::sleep(Duration::from_millis(2));
        did(Did::CentreOpened);
        let of_last = || on(|h| (h.kept.records.iter().find(|r| r.part != Part::Main).unwrap().clone(), h.kept.records.len())).unwrap();
        on(|h| h.take(found));
        let (r, _) = of_last();
        assert!(r.at <= now() - 9 && r.course.iter().map(|s| s.did).eq([Did::Woke, Did::Summoned]), "{r:?}");
        // What happened before all was cleared is in no record after it.
        assert!(clear());
        std::thread::sleep(Duration::from_millis(2));
        did(Did::CentreLeft);
        on(|h| h.take(facts("echo", QUIT)));
        let (r, all) = of_last();
        assert!(all == 1 && r.course.iter().map(|s| s.did).eq([Did::CentreLeft]), "{r:?}");
        HUB.with(|h| h.borrow_mut().take());
    }

    /// What a plug-in did is of the moment it did it, with what this program had then, however late it is heard of.
    #[test]
    fn what_a_plugin_did_is_of_its_moment() {
        let folder = Folder::new("did");
        HUB.with(|h| *h.borrow_mut() = Some(folder.hub()));
        let of = facts("echo", QUIT).of;
        let step = |did| Step::new(now() - 9, None, did, Some(Has { claimed: 7 * MB, used: 3 * MB }));
        let (early, opened) = (step(Did::Started), step(Did::PanelOpened));
        std::thread::sleep(Duration::from_millis(2));
        did(Did::Woke);
        take_all(vec![News::Did(of.clone(), opened), News::Did(of.clone(), early.clone())]);
        let steps = || on(|h| h.main.with(&Course::default())).unwrap();
        let all = steps();
        assert!(all.iter().map(|s| s.did).eq([Did::Started, Did::PanelOpened, Did::Woke]), "{all:?}");
        assert!(all[..2].iter().all(|s| s.has == Some(Has { claimed: 7 * MB, used: 3 * MB }) && s.at <= now() - 9 && s.who == Some(Who::Other)), "{all:?}");
        // Its name is told where its own installation was from the store, whatever is there under its id by now.
        let listed = Arc::new(Of { listed: true, ..(*of).clone() });
        take_all(vec![News::Did(listed, step(Did::PanelClosed))]);
        assert!(steps().iter().any(|s| s.did == Did::PanelClosed && s.who == Some(Who::Listed(of.name.clone()))), "{:?}", steps());
        // Cleared since: it is in no record any more.
        assert!(clear());
        take_all(vec![News::Did(of, early)]);
        assert!(steps().is_empty());
        HUB.with(|h| h.borrow_mut().take());
    }

    /// One that ended before another and is heard of after it is counted, and the page tells of the later one. What a plug-in had at
    /// most is known to the record about it.
    #[test]
    fn one_heard_of_late_is_not_the_last() {
        let folder = Folder::new("late");
        let mut hub = folder.hub();
        let early = facts("echo", QUIT);
        std::thread::sleep(Duration::from_millis(2));
        hub.take(facts("echo", Trouble::Hung { job: None, ms: 10_000 }));
        hub.take(early);
        assert!(hub.kept.records.len() == 2 && matches!(ended(&mut hub, "echo"), Some(Trouble::Hung { .. })));
        hub.kept.rested("echo", "0.9.0", 5 * MB, Moment::now());
        hub.take(Facts { highest: most(30 * MB), ..facts("echo", Trouble::Memory { used: 30 * MB, limit: 10 * MB, since: now() }) });
        let highs: Vec<u64> = hub.kept.records[0].highs.iter().map(|h| h.claimed / MB).collect();
        assert_eq!(highs, [5, 30]);
        // What it came to only after that is no part of it.
        let before = Facts { highest: most(30 * MB), ..facts("echo", Trouble::Memory { used: 30 * MB, limit: 10 * MB, since: now() }) };
        std::thread::sleep(Duration::from_millis(2));
        hub.rested(&before.of, 80 * MB, Instant::now());
        hub.take(before);
        let highs: Vec<u64> = hub.kept.records[0].highs.iter().map(|h| h.claimed / MB).collect();
        assert_eq!((highs, hub.kept.highs["echo"][1].claimed), (vec![5, 30], 80 * MB));
        // Nor does what is heard of after it bring back what was deleted, or what one that was removed had.
        let late = facts("echo", QUIT);
        let seen = hub.kept.records.iter().find(|r| matches!(r.trouble, Trouble::Quit { .. })).unwrap().clone();
        assert!(hub.delete(&Record { times: 9, ..seen.clone() }, Instant::now()) == Acted::Newer(Box::new(seen.clone())) && hub.kept.records.len() == 3);
        assert!(hub.delete(&seen, Instant::now()) == Acted::Done && hub.delete(&seen, Instant::now()) == Acted::Done);
        // Nor is one that had to go for newer ones while it was looked at counted on. What nobody saw of it stays.
        let gone = Record { version: "0.1.0".into(), ..seen };
        hub.kept.over.push(Record { times: 2, ..gone.clone() });
        let Acted::Newer(gone) = hub.delete(&gone, Instant::now()) else { panic!("{:?}", hub.kept.over) };
        assert!(gone.times == 2 && hub.delete(&gone, Instant::now()) == Acted::Done && hub.kept.over.is_empty());
        // It may be in the file yet, where that could not be written as it went.
        hub.kept.records.push(*gone.clone());
        assert!(hub.save());
        hub.kept.over.extend(hub.kept.records.pop());
        let (file, text) = (hub.file.clone(), std::fs::read_to_string(&hub.file).unwrap());
        assert!(text.contains("0.1.0"));
        hub.file = folder.0.clone();
        assert!(!hub.save() && hub.delete(&gone, Instant::now()) == Acted::Failed && hub.kept.over.len() == 1);
        hub.file = file;
        assert!(hub.delete(&gone, Instant::now()) == Acted::Done && hub.kept.over.is_empty());
        assert!(!std::fs::read_to_string(&hub.file).unwrap().contains("0.1.0"));
        // With the last of all that is kept the file goes.
        let other = Folder::new("bare");
        let mut bare = other.hub();
        bare.take(facts("echo", QUIT));
        let only = bare.kept.records[0].clone();
        let pressed = Instant::now();
        std::thread::sleep(Duration::from_millis(2));
        let meanwhile = facts("echo", QUIT);
        assert!(bare.file.exists() && bare.delete(&only, pressed) == Acted::Done && !bare.file.exists());
        // What happened while the file was written is another, which nobody saw yet.
        bare.take(meanwhile);
        assert_eq!(bare.kept.records.len(), 1);
        hub.take(late);
        assert_eq!(hub.kept.records.len(), 2);
        let late = Facts { highest: most(40 * MB), ..facts("echo", QUIT) };
        HUB.with(|h| *h.borrow_mut() = Some(hub));
        removed("echo");
        on(|h| h.take(late));
        on(|h| assert!(h.kept.highs.is_empty() && h.kept.records.len() == 3 && ended(h, "echo").is_none()));
        on(|h| h.take(Facts { highest: most(40 * MB), ..facts("echo", QUIT) }));
        on(|h| assert_eq!(h.kept.highs["echo"][0].claimed, 40 * MB));
        HUB.with(|h| h.borrow_mut().take());
    }

    /// REQ-465 ④: what a plug-in wrote as it failed is offered with the record of that failure, not with a later one.
    #[test]
    fn its_own_words_belong_to_the_failure_they_were_written_at() {
        let folder = Folder::new("said");
        HUB.with(|h| *h.borrow_mut() = Some(folder.hub()));
        let of = plugins::folder_of(&folder.0, "echo");
        std::fs::create_dir_all(&of).unwrap();
        // It runs, as process 9, and wrote this much of a text as it failed.
        let failed = |text: Option<&str>| {
            let words = super::super::plugins::watch::Words::before(&of);
            if let Some(text) = text {
                std::thread::sleep(Duration::from_millis(20));
                std::fs::write(of.join(SAID), format!("{text}\n{}", last_word(9))).unwrap();
            }
            on(|h| {
                h.take(Facts { wrote: words.wrote(9), ..facts("echo", QUIT) });
                h.kept.records[0].clone()
            })
            .unwrap()
        };
        assert_eq!(said(&failed(None)), None, "it wrote nothing");
        let first = failed(Some("called `unwrap`\u{1b}[0m\r\nsecret-原文"));
        assert_eq!(said(&first).as_deref(), Some("called `unwrap`[0m\nsecret-原文"));
        let writes = std::fs::File::options().append(true).open(of.join(SAID)).unwrap();
        assert_eq!(said(&first), None, "somebody is writing to it");
        drop(writes);
        // One after it that wrote nothing has not the text of the one before, also where the clock was set back meanwhile.
        for ahead in [0, 3600] {
            let file = std::fs::File::options().write(true).open(of.join(SAID)).unwrap();
            file.set_modified(std::time::SystemTime::now() + Duration::from_secs(ahead)).unwrap();
            drop(file);
            assert_eq!(said(&failed(None)), None, "{ahead}");
        }
        let again = failed(Some("again"));
        assert_eq!(said(&again).as_deref(), Some("again"));
        assert_eq!(said(&first), None, "another text");
        // Another one of the same moment, as far as that is told.
        let then = std::fs::metadata(of.join(SAID)).unwrap().modified().unwrap();
        std::fs::write(of.join(SAID), "later").unwrap();
        std::fs::File::options().write(true).open(of.join(SAID)).unwrap().set_modified(then).unwrap();
        assert_eq!(said(&again), None);
        // What was there as it started could not be read: whose the text is, is not known.
        let writes = std::fs::File::options().append(true).open(of.join(SAID)).unwrap();
        let words = super::super::plugins::watch::Words::before(&of);
        drop(writes);
        assert!(words.wrote(9).is_none());
        // One that went on after it did not end for that, nor did another process.
        let words = super::super::plugins::watch::Words::before(&folder.0);
        for (text, its) in [("once\n".to_string(), false), (format!("once\n{}", last_word(9)), true), (format!("once\n{}", last_word(19)), false), (format!("{}once\n", last_word(9)), false)] {
            std::fs::write(folder.0.join(SAID), &text).unwrap();
            assert_eq!(words.wrote(9).is_some(), its, "{text}");
        }
        HUB.with(|h| h.borrow_mut().take());
    }

    /// K-500 and K-501 of the program itself: by what it has in memory, whatever it reserved; the screenshot program rises for itself, and
    /// begins anew as another process. The file search does as it builds another index.
    #[test]
    fn the_program_is_judged_by_what_it_has_in_memory() {
        let folder = Folder::new("used");
        HUB.with(|h| *h.borrow_mut() = Some(folder.hub()));
        let main = || main_now().remove(0);
        assert_eq!((main().state, main().place.unwrap().used), (State::Unjudged, None));
        let own = std::process::id();
        let of = |pid: u32, began: u64, claimed: u64| (None, Reading { claimed: claimed * MB, used: 20 * MB, pid, began, ..Reading::default() });
        main_read(vec![of(own, 1, 165), of(own + 1, 1, 30)], 40 * MB);
        let well = main();
        assert_eq!((well.state, well.place.unwrap().used), (State::Well, Some(40 * MB)));
        assert!(matches!(&well.why[..], [why] if why.contains("实际占用 40 MB")), "{:?}", well.why);
        main_read(vec![of(own, 1, 165)], 60 * MB);
        assert!(matches!((main().state, &main().why[..]), (State::High, [why, _]) if why == "实际占用 60 MB 内存，超过上限 50 MB"), "{:?}", main().why);
        // What rises is each for itself, however much both have together.
        let rises = |h: &mut Climbs, began: u64| (0..6).filter_map(|n| h.read(&of(7, began, 100 + 11 * n).1, Instant::now() + n as u32 * health::RESTS, MAIN)).last();
        let climbed = rises(&mut Climbs::default(), 1).expect("by more than its limit");
        assert_eq!((climbed.from, climbed.to, climbed.times), (100 * MB, 155 * MB, 5));
        let mut climbs = Climbs::default();
        rises(&mut climbs, 1);
        assert_eq!(climbs.read(&of(7, 2, 400).1, Instant::now() + 9 * health::RESTS, MAIN), None, "another process");
        on(|h| {
            rises(&mut h.shot_climbs, 1);
            h.shot_climbs.of = (own + 1, 1);
            rises(&mut h.files_climbs, 1);
        });
        main_read(vec![of(own, 1, 165), of(own + 1, 1, 155)], 40 * MB);
        assert!(matches!((main().state, &main().why[..]), (State::High, [why, _]) if why == "截图程序申请的内存一直在涨，从 100 MB 涨到 155 MB，涨了 5 次"), "{:?}", main().why);
        // In the language there is by now.
        lang::with(Lang::En, || assert!(main().why.iter().all(|why| why.is_ascii() || why.starts_with("The screenshot program’s reserved memory")), "{:?}", main().why));
        // It is not there any more.
        main_read(vec![of(own, 1, 165)], 40 * MB);
        assert_eq!(main().state, State::Well);
        on(|h| {
            h.search_stands(Some(Search::CatchingUp), None, None);
            assert!(h.files_climbs.climb.is_over(MAIN).is_some());
            h.search_stands(Some(Search::Building), None, None);
            assert!(h.files_climbs.climb.is_over(MAIN).is_none());
        });
        assert_eq!(count().0, 0, "nothing of this is for a record");
        HUB.with(|h| h.borrow_mut().take());
    }

    /// A state is new only as it begins (REQ-464 ①).
    #[test]
    fn a_state_is_new_once() {
        let mut since = None;
        assert!(newly(&mut since, true).is_some());
        assert_eq!(newly(&mut since, true), None);
        assert_eq!((newly(&mut since, false), since), (None, None));
        assert!(newly(&mut since, true).is_some());
    }
}
