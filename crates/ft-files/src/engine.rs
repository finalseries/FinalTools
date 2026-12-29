//! Keeps the index: reads the folders, follows the changes, saves, answers searches.
//!
//! One thread, the keeper, decides what is to be done. The workers read folders and pack blocks, all but one of them
//! giving way to every other program. One more thread answers searches. Where two locks are held at the same time,
//! `work` is taken before `index`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ft_files_core::block::{Listing, Trouble};
use ft_files_core::index::{Drive, Index, Root, ToRead};
use ft_files_core::name::{to_text, to_wide};
use ft_files_core::query::{marks, Query};
use ft_files_core::rules::{secondary, Choice, Range, Rules};
use ft_files_core::search::{Found, Stopped};
use ft_files_core::wire::{self, FromFiles, Settings, State, Status};

use crate::win::{self, Disk, GivingWay, Journal, Numbers};

/// What the computer has. The tests have something else.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Places {
    pub drives: Vec<String>,
    pub personal: Vec<String>,
    pub windows: String,
}

impl Places {
    pub fn of_this_computer() -> Places {
        Places {
            drives: win::fixed_drives(),
            personal: win::personal_folders(),
            windows: std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()),
        }
    }
}

/// How often things are done.
#[derive(Clone, Copy)]
pub struct Times {
    /// The journals are looked at.
    pub look: Duration,
    /// The drives and the personal folders are looked for.
    pub places: Duration,
    /// A drive that cannot be followed is read again, that long after the last time.
    pub again: Duration,
    /// The index is saved when something changed.
    pub save: Duration,
}

impl Default for Times {
    fn default() -> Times {
        let minutes = |n: u64| Duration::from_secs(60 * n);
        Times { look: Duration::from_secs(1), places: Duration::from_secs(30), again: minutes(30), save: minutes(30) }
    }
}

pub struct Setup {
    /// Where the index is kept. Nothing else is in this folder.
    pub folder: PathBuf,
    pub settings: Settings,
    pub places: Box<dyn Fn() -> Places + Send>,
    pub times: Times,
    /// `false`: as if no drive had a journal and numbers of its own.
    pub follow: bool,
    /// Called from the threads of the engine, one at a time.
    pub tell: Box<dyn Fn(FromFiles) + Send>,
}

enum Order {
    Settings(Settings),
    Rebuild,
    /// Kept names are damaged.
    Damaged,
    /// Everything that was to be read has been.
    Idle,
    Quit,
}

#[derive(Default)]
struct Work {
    /// Folders that changed.
    soon: Vec<u32>,
    /// Folders that are read because the drive is.
    walk: Vec<u32>,
    reading: HashSet<u32>,
    /// Folders that changed while they were read.
    once_more: HashSet<u32>,
    /// There may be blocks to pack.
    pack: bool,
    packing: usize,
    settled: bool,
    /// The threads have to end.
    over: bool,
}

impl Work {
    fn nothing_to_read(&self) -> bool {
        self.soon.is_empty() && self.walk.is_empty() && self.reading.is_empty()
    }
}

#[derive(Default)]
struct Asked {
    search: Option<(u64, String, usize)>,
    over: bool,
}

struct Shared {
    index: RwLock<Index>,
    store: Disk,
    work: Mutex<Work>,
    wake: Condvar,
    asked: Mutex<Asked>,
    asks: Condvar,
    /// Another search was typed.
    stop: AtomicBool,
    /// A bit for each drive whose folders have the numbers NTFS gives them.
    own_numbers: AtomicU32,
    orders: Mutex<Sender<Order>>,
    tell: Mutex<Box<dyn Fn(FromFiles) + Send>>,
    last_search: Mutex<Option<Instant>>,
    /// How many times a folder was read.
    reads: AtomicU64,
}

/// No thread leaves a lock behind that another cannot take: a panic ends the program.
macro_rules! take {
    ($lock:expr) => {
        $lock.unwrap_or_else(|e| e.into_inner())
    };
}

impl Shared {
    fn read(&self) -> RwLockReadGuard<'_, Index> {
        take!(self.index.read())
    }
    fn write(&self) -> RwLockWriteGuard<'_, Index> {
        take!(self.index.write())
    }
    fn work(&self) -> MutexGuard<'_, Work> {
        take!(self.work.lock())
    }
    fn order(&self, o: Order) {
        // The keeper is there as long as the program is.
        let _ = take!(self.orders.lock()).send(o);
    }
    fn tell(&self, m: FromFiles) {
        take!(self.tell.lock())(m);
    }
    fn numbers(&self, drive: u8) -> bool {
        self.own_numbers.load(Relaxed) >> drive & 1 == 1
    }
}

/// The running file search. When it is dropped, it saves what there is unless that takes long, and ends.
pub struct Engine {
    shared: Arc<Shared>,
    keeper: Option<JoinHandle<()>>,
    others: Vec<JoinHandle<()>>,
}

impl Engine {
    /// An error means that the folder cannot be used.
    pub fn start(setup: Setup) -> io::Result<Engine> {
        std::fs::create_dir_all(&setup.folder)?;
        let store = Disk::open(&setup.folder.join("names"))?;
        let rules = || Rules::new(&choice(&setup.settings, &Places::default(), setup.settings.range));
        let loaded = File::open(setup.folder.join("index"))
            .and_then(|f| Index::load(io::BufReader::with_capacity(1 << 20, f), rules(), setup.settings.tier));
        let fresh = loaded.is_err();
        if fresh {
            store.0.set_len(0)?;
        }
        let index = loaded.unwrap_or_else(|_| Index::new(rules(), setup.settings.tier));
        let (orders, rx) = channel();
        let shared = Arc::new(Shared {
            index: RwLock::new(index),
            store,
            work: Mutex::new(Work { settled: true, ..Default::default() }),
            wake: Condvar::new(),
            asked: Mutex::default(),
            asks: Condvar::new(),
            stop: AtomicBool::new(false),
            own_numbers: AtomicU32::new(0),
            orders: Mutex::new(orders),
            tell: Mutex::new(setup.tell),
            last_search: Mutex::new(None),
            reads: AtomicU64::new(0),
        });
        let mut engine = Engine { shared: shared.clone(), keeper: None, others: Vec::new() };
        let run = |name: &str, f: Box<dyn FnOnce() + Send>| std::thread::Builder::new().name(name.into()).spawn(f);
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        for n in 0..=(cores / 2).clamp(2, 8) {
            let s = shared.clone();
            engine.others.push(run("read", Box::new(move || work(&s, n == 0)))?);
        }
        let s = shared.clone();
        engine.others.push(run("search", Box::new(move || answer(&s, cores.min(8))))?);
        let keeper = Keeper {
            shared: shared.clone(),
            folder: setup.folder,
            settings: setup.settings,
            places: setup.places,
            times: setup.times,
            follow: setup.follow,
            placed: None,
            personal_first: fresh,
            building: fresh,
            catching_up: !fresh,
            changed: fresh,
            saved_at: Instant::now(),
            save_now: fresh,
            behind: false,
            drives: Vec::new(),
            not_followed: HashMap::new(),
            failed: HashMap::new(),
            paces: HashMap::new(),
            later: HashMap::new(),
            told: None,
        };
        engine.keeper = Some(run("keep", Box::new(move || keeper.run(rx)))?);
        Ok(engine)
    }

    pub fn settings(&self, settings: Settings) {
        self.shared.order(Order::Settings(settings));
    }

    pub fn rebuild(&self) {
        self.shared.order(Order::Rebuild);
    }

    /// Answered with [`FromFiles::Found`], unless another search comes first.
    pub fn search(&self, id: u64, text: String, limit: usize) {
        let mut asked = take!(self.shared.asked.lock());
        asked.search = Some((id, text, limit));
        self.shared.stop.store(true, Relaxed);
        self.shared.asks.notify_one();
    }

    /// Saves what there is, unless that takes long. Then the program can end: the other threads may take a while to
    /// come to an end, as they give way to every other program.
    pub fn save_and_stop(&mut self) {
        if let Some(keeper) = self.keeper.take() {
            self.shared.order(Order::Quit);
            let _ = keeper.join();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.save_and_stop();
        self.shared.work().over = true;
        self.shared.wake.notify_all();
        self.shared.stop.store(true, Relaxed);
        take!(self.shared.asked.lock()).over = true;
        self.shared.asks.notify_all();
        self.others.drain(..).for_each(|t| drop(t.join()));
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// The path Windows has for a folder on one of `drives`: short names and links on the way are gone, and with `follow`
/// it is where the folder itself leads to, if it is a link. What is not there stays as it is.
fn real(path: &str, drives: &[String], follow: bool) -> String {
    let path = path.replace('/', r"\");
    let path = path.trim().trim_end_matches('\\');
    let here = drives.iter().any(|d| path.get(..2).is_some_and(|p| p.eq_ignore_ascii_case(d)));
    let found = here.then(|| win::open_folder(&wide(path), follow).ok()).flatten().and_then(|f| win::final_path(&f));
    found.and_then(|p| String::from_utf16(&p).ok()).unwrap_or_else(|| path.to_owned())
}

fn choice(s: &Settings, places: &Places, range: Range) -> Choice {
    let all = |p: &[String], follow| p.iter().map(|p| real(p, &places.drives, follow)).collect();
    Choice {
        range,
        drives: places.drives.clone(),
        personal: all(&places.personal, true),
        added: all(&s.added, true),
        // What an excluded link leads to is another folder, which may be searched.
        excluded: all(&s.excluded, false),
        secondary: all(&s.secondary.clone().unwrap_or_else(|| secondary(&places.windows)), false),
    }
}

// ---- workers

/// The drive a worker read from last: opening a folder by its number needs one that is open. Let go when there is
/// nothing to do, so that a drive can be taken off.
type Last = Option<(u8, File)>;

fn work(s: &Shared, quick: bool) {
    let mut buf = win::buffer();
    let mut last: Last = None;
    let mut turn = 0u32;
    loop {
        turn = turn.wrapping_add(1);
        let mut w = s.work();
        // Blocks are packed now and then while a drive is read, or its names would all be in memory as they are.
        let (id, soon, pack) = loop {
            if w.over {
                return;
            }
            let pack = !quick && w.pack && (turn.is_multiple_of(64) || (w.soon.is_empty() && w.walk.is_empty()));
            if pack {
                break (0, false, true);
            }
            let next = w.soon.pop().map(|id| (id, true));
            match next.or_else(|| if quick { None } else { w.walk.pop().map(|id| (id, false)) }) {
                Some((id, _)) if w.reading.contains(&id) => {
                    w.once_more.insert(id);
                }
                Some((id, soon)) => {
                    w.reading.insert(id);
                    w.settled = false;
                    break (id, soon, false);
                }
                None => {
                    last = None;
                    w = take!(s.wake.wait(w));
                }
            }
        };
        if pack {
            w.packing += 1;
            drop(w);
            pack_one(s);
            continue;
        }
        drop(w);
        let listing = read_folder(s, id, soon, quick, &mut buf, &mut last);
        let to_read = match listing {
            Some((key, l)) => {
                s.reads.fetch_add(1, Relaxed);
                s.write().replace(id, key, &l)
            }
            None => ToRead::default(),
        };
        let mut w = s.work();
        w.reading.remove(&id);
        if w.once_more.remove(&id) {
            w.soon.push(id);
        }
        // A new folder with many others in it is like a drive.
        if soon && to_read.0.len() < 64 {
            w.soon.extend(to_read.0);
        } else {
            w.walk.extend(to_read.0);
        }
        w.pack = true;
        if w.nothing_to_read() {
            settle(s, &mut w);
        }
        drop(w);
        s.wake.notify_all();
    }
}

fn settle(s: &Shared, w: &mut Work) {
    s.write().settle();
    w.settled = true;
    w.walk.shrink_to_fit();
    w.reading.shrink_to_fit();
    s.order(Order::Idle);
}

/// Work on one block. The caller has counted it in `Work::packing`.
fn pack_one(s: &Shared) {
    let job = s.write().job();
    let more = job.is_some();
    let done = job.map(|job| {
        let quiet = GivingWay::begin();
        let done = job.run(&s.store);
        drop(quiet);
        s.write().finish(done)
    });
    let mut w = s.work();
    w.packing -= 1;
    if !more {
        w.pack = false;
    }
    drop(w);
    s.wake.notify_all();
    if let Some(Err(Trouble)) = done {
        s.order(Order::Damaged);
    }
}

/// What a folder has now, with the folder's number at the time. `None` when it is not there any more or cannot be
/// opened just now: then the names stay as they are, and go when the folder over it does not have it any more.
fn read_folder(
    s: &Shared,
    id: u32,
    changed: bool,
    quick: bool,
    buf: &mut win::Buffer,
    last: &mut Last,
) -> Option<((u8, u64), Listing)> {
    let ix = s.read();
    let key = ix.file(id)?;
    let own = s.numbers(key.0);
    let letter = wide(&ix.drives.get(usize::from(key.0))?.letter);
    // Opening by the path takes two thirds of the time. But the path is right only as long as nothing moves.
    let path = if changed && own { None } else { ix.path(id) };
    drop(ix);
    let _quiet = (!quick).then(GivingWay::begin);
    let is_it = |f: &File| !own || win::number(f).is_ok_and(|n| n == key.1);
    let folder = match path.map(|p| win::open_folder(&p, false)) {
        Some(Ok(f)) if is_it(&f) => Ok(f),
        Some(Err(e)) if !own => Err(e),
        _ if own => {
            if last.as_ref().is_none_or(|l| l.0 != key.0) {
                *last = Some((key.0, win::open_folder(&letter, false).ok()?));
            }
            win::open_numbered(&last.as_ref()?.1, key.1)
        }
        _ => return None,
    };
    let numbers = if own { Numbers::Own } else { Numbers::Path(key.1) };
    match folder.and_then(|f| win::list(&f, buf, numbers)) {
        Ok(l) => Some((key, l)),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            Some((key, Listing { denied: true, ..Default::default() }))
        }
        Err(_) => None,
    }
}

// ---- searches

fn answer(s: &Shared, threads: usize) {
    loop {
        let mut asked = take!(s.asked.lock());
        let (id, text, limit) = loop {
            if asked.over {
                return;
            }
            match asked.search.take() {
                Some(a) => break a,
                None => asked = take!(s.asks.wait(asked)),
            }
        };
        s.stop.store(false, Relaxed);
        drop(asked);
        let ix = s.read();
        let found = match Query::parse(&text) {
            Some(q) => ix.search(&q, limit, threads, &s.store, &s.stop),
            None => Ok(Found::default()),
        };
        let found = match found {
            Ok(found) => found,
            Err(Stopped::Asked) => continue,
            Err(Stopped::Damaged) => {
                s.order(Order::Damaged);
                Found::default()
            }
        };
        let hits = found.hits.iter().filter_map(|h| file(&ix, &h.name, h.folder, h.is_folder, &text)).collect();
        drop(ix);
        s.tell(FromFiles::Found { id, total: found.total, hits });
        *take!(s.last_search.lock()) = Some(Instant::now());
    }
}

fn file(ix: &Index, name: &[u8], folder: u32, is_folder: bool, typed: &str) -> Option<wire::File> {
    let (over, wide_name) = (ix.path(folder)?, to_wide(name));
    let (name, folder) = (to_text(name), ix.shown_path(folder)?);
    let same = wide(&name) == wide_name && wide(&folder) == over;
    let exact = (!same).then(|| [over, vec![u16::from(b'\\')], wide_name].concat());
    Some(wire::File { marks: marks(&name, typed), name, folder, is_folder, exact })
}

// ---- the keeper

/// How often a folder that changes all the time is read.
struct Pace {
    read: Instant,
    wait: Duration,
    /// How many times it was read again right after its wait.
    row: u32,
}

const LONGEST_WAIT: Duration = Duration::from_secs(30);

impl Pace {
    /// The pace after a folder with so many names is read at `now`: one that changes now and then is read at once,
    /// one that changes all the time less and less often, and a large one before a small one.
    fn next(before: Option<&Pace>, now: Instant, names: u32) -> Pace {
        let close = before.filter(|p| now - p.read < p.wait * 2 + Duration::from_secs(5));
        let row = close.map_or(0, |p| p.row.saturating_add(1));
        let wait = Duration::from_millis(u64::from(names) * 5 + u64::from(row) * 100).min(LONGEST_WAIT);
        Pace { read: now, wait, row }
    }
}

struct Keeper {
    shared: Arc<Shared>,
    folder: PathBuf,
    settings: Settings,
    places: Box<dyn Fn() -> Places + Send>,
    times: Times,
    follow: bool,
    /// The places and the roots that were found at the last choice.
    placed: Option<(Places, Vec<TopKey>)>,
    /// REQ-1402: the personal folders are read before the others.
    personal_first: bool,
    building: bool,
    catching_up: bool,
    changed: bool,
    saved_at: Instant,
    save_now: bool,
    /// Not all changes there are have been looked at.
    behind: bool,
    /// The drives the roots are on.
    drives: Vec<u8>,
    /// Drives without a journal, with the time they are to be read again.
    not_followed: HashMap<u8, Instant>,
    /// Drives whose journal did not go back far enough or could not be read, with the time of that.
    failed: HashMap<u8, Instant>,
    paces: HashMap<(u8, u64), Pace>,
    /// Folders that changed but were read a moment ago, with the time they are to be read again.
    later: HashMap<(u8, u64), Instant>,
    /// What was told last, and [`Shared::reads`] at that time.
    told: Option<(Status, u64)>,
}

/// Tells one [`Top`] from another: the drive's serial number, the path, the folder's number.
type TopKey = (u64, String, u64);

/// A folder to begin at, as it is on the drive now.
struct Top {
    letter: String,
    serial: u64,
    own: bool,
    number: u64,
    path: Vec<u16>,
}

impl Keeper {
    fn run(mut self, orders: Receiver<Order>) {
        self.choose((self.places)());
        let mut look = Instant::now();
        let mut places = Instant::now();
        loop {
            let now = Instant::now();
            if now >= look {
                self.look();
                look = Instant::now() + if self.behind { Duration::ZERO } else { self.times.look };
            }
            if now >= places + self.times.places {
                self.look_for_places();
                places = Instant::now();
            }
            self.save_if_due();
            self.tell();
            match orders.recv_timeout(look.saturating_duration_since(Instant::now())) {
                Ok(Order::Settings(s)) => {
                    self.shared.write().set_tier(s.tier);
                    let same = Settings { tier: self.settings.tier, ..s.clone() } == self.settings;
                    self.settings = s;
                    self.shared.work().pack = true;
                    self.shared.wake.notify_all();
                    if !same {
                        self.choose((self.places)());
                    }
                    (self.changed, self.save_now) = (true, true);
                }
                Ok(Order::Rebuild) => {
                    self.drives.clone().into_iter().for_each(|d| self.read_drive(d));
                }
                Ok(Order::Damaged) => self.begin_again(),
                Ok(Order::Idle) => self.idle(),
                Ok(Order::Quit) => return self.last_save(),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    // ---- what is searched

    fn choose(&mut self, places: Places) {
        let range = if self.personal_first { Range::Personal } else { self.settings.range };
        let rules = Rules::new(&choice(&self.settings, &places, range));
        let found = self.find_roots(&rules);
        self.placed = Some((places, found.iter().map(key_of).collect()));
        let mut roots = Vec::new();
        for f in found {
            if let Some(drive) = self.drive(&f) {
                roots.push(Root { drive, file: f.number, path: f.path });
            }
        }
        self.drives = roots.iter().map(|r| r.drive).collect::<BTreeSet<_>>().into_iter().collect();
        self.not_followed.retain(|d, _| self.drives.contains(d));
        let mut w = self.shared.work();
        let to_read = self.shared.write().set_rules(rules, &roots);
        w.walk.extend(to_read.0);
        if w.nothing_to_read() {
            settle(&self.shared, &mut w);
        }
        w.pack = true;
        drop(w);
        self.shared.wake.notify_all();
        self.changed = true;
    }

    fn find_roots(&self, rules: &Rules) -> Vec<Top> {
        let find = |path: &str| {
            let f = win::open_folder(&wide(path), true).ok()?;
            let path = win::final_path(&f)?;
            let letter = String::from_utf16(path.get(..2)?).ok()?;
            let (serial, ntfs) = win::volume(&f).ok()?;
            let own = ntfs && self.follow;
            let number = if own {
                win::number(&f).ok()?
            } else {
                path.split(|c| *c == u16::from(b'\\')).fold(0, win::number_by_path)
            };
            Some(Top { letter, serial, own, number, path })
        };
        rules.roots().iter().filter_map(|(path, _)| find(path)).collect()
    }

    /// The drive's place in the index, a new one if it is not known.
    fn drive(&mut self, f: &Top) -> Option<u8> {
        let mut ix = self.shared.write();
        let at = ix.drives.iter().position(|d| d.letter == f.letter && d.serial == f.serial);
        let at = at.unwrap_or(ix.drives.len());
        if at >= 32 {
            // As many as the index can tell apart: drives that are gone take the places.
            drop(ix);
            self.shared.order(Order::Damaged);
            return None;
        }
        if at == ix.drives.len() {
            // Where the journal is now, before anything is read.
            let now = f.own.then(|| Journal::open(&f.letter).ok()).flatten().map(|j| j.1);
            let (journal, next) = now.map_or((0, 0), |n| (n.id, n.next));
            ix.drives.push(Drive { letter: f.letter.clone(), serial: f.serial, journal, next });
        }
        let bit = 1 << at;
        if f.own {
            self.shared.own_numbers.fetch_or(bit, Relaxed);
        } else {
            self.shared.own_numbers.fetch_and(!bit, Relaxed);
        }
        Some(at as u8)
    }

    /// A drive that came or went, or another folder for the documents.
    fn look_for_places(&mut self) {
        let places = (self.places)();
        let range = if self.personal_first { Range::Personal } else { self.settings.range };
        let found = self.find_roots(&Rules::new(&choice(&self.settings, &places, range)));
        let now = (places, found.iter().map(key_of).collect());
        if self.placed.as_ref() != Some(&now) {
            self.choose(now.0);
        }
        if self.shared.read().unwritten() {
            // Perhaps there is room again.
            self.shared.write().write_again();
            self.shared.work().pack = true;
            self.shared.wake.notify_all();
        }
    }

    /// Every folder of a drive is read again. What was found before can be searched meanwhile.
    fn read_drive(&mut self, drive: u8) {
        let letter = self.shared.read().drives[usize::from(drive)].letter.clone();
        let now = self.shared.numbers(drive).then(|| Journal::open(&letter).ok()).flatten().map(|j| j.1);
        let mut w = self.shared.work();
        let mut ix = self.shared.write();
        let d = &mut ix.drives[usize::from(drive)];
        (d.journal, d.next) = now.map_or((0, 0), |n| (n.id, n.next));
        w.walk.extend(ix.folders(drive));
        w.settled &= w.nothing_to_read();
        drop((ix, w));
        self.shared.wake.notify_all();
        (self.catching_up, self.changed) = (true, true);
    }

    /// The index is damaged or worn: it is made anew.
    fn begin_again(&mut self) {
        let mut w = self.shared.work();
        // Nobody may write into the store for the old one any more.
        loop {
            (w.soon, w.walk, w.pack) = (Vec::new(), Vec::new(), false);
            w.once_more.clear();
            if w.reading.is_empty() && w.packing == 0 {
                break;
            }
            w = take!(self.shared.wake.wait(w));
        }
        let mut ix = self.shared.write();
        let _ = std::fs::remove_file(self.folder.join("index"));
        let _ = self.shared.store.0.set_len(0);
        *ix = Index::new(Rules::new(&choice(&self.settings, &Places::default(), self.settings.range)), ix.tier());
        w.settled = true;
        drop((ix, w));
        self.later.clear();
        self.not_followed.clear();
        self.failed.clear();
        (self.personal_first, self.building, self.catching_up, self.save_now) = (true, true, false, true);
        self.choose((self.places)());
    }

    fn idle(&mut self) {
        let w = self.shared.work();
        if !w.nothing_to_read() || !w.settled {
            return;
        }
        drop(w);
        if std::mem::take(&mut self.personal_first) && self.settings.range != Range::Personal {
            return self.choose((self.places)());
        }
        (self.building, self.catching_up) = (false, false);
    }

    // ---- changes

    fn look(&mut self) {
        if self.shared.read().worn() {
            return self.begin_again();
        }
        self.behind = false;
        for d in self.drives.clone() {
            // One that failed twice in a row is read now and then, as if it had no journal, and tried again later.
            let failed = self.failed.get(&d).is_some_and(|t| t.elapsed() < self.times.again);
            let own = self.shared.numbers(d) && !(failed && self.not_followed.contains_key(&d));
            let Drive { letter, journal, next, .. } = self.shared.read().drives[usize::from(d)].clone();
            let open = if own { Journal::open(&letter).ok() } else { None };
            let Some((j, now)) = open else {
                // The first time the drive was read just now, unless the index is one from before.
                let first = if self.catching_up { Instant::now() } else { Instant::now() + self.times.again };
                let due = *self.not_followed.entry(d).or_insert(first);
                if Instant::now() >= due && self.shared.work().nothing_to_read() {
                    self.read_drive(d);
                    self.not_followed.insert(d, Instant::now() + self.times.again);
                }
                continue;
            };
            self.not_followed.remove(&d);
            let known = journal == now.id && (now.first..=now.next).contains(&next);
            if !known || self.follow_drive(d, &j, now.id).is_err() {
                if failed {
                    self.not_followed.insert(d, Instant::now() + self.times.again);
                }
                self.failed.insert(d, Instant::now());
                self.read_drive(d);
            }
        }
        let now = Instant::now();
        let due: Vec<(u8, u64)> = self.later.extract_if(|_, at| *at <= now).map(|(f, _)| f).collect();
        self.read_soon(due, now);
        self.paces.retain(|_, p| now - p.read < LONGEST_WAIT * 4);
    }

    fn follow_drive(&mut self, d: u8, journal: &Journal, id: u64) -> io::Result<()> {
        let mut buf = win::buffer();
        let began = Instant::now();
        loop {
            let from = self.shared.read().drives[usize::from(d)].next;
            let (mut changed, mut gone) = (HashSet::new(), Vec::new());
            let next = journal.changes(id, from, &mut buf, |c| {
                if c.names {
                    changed.insert((d, c.over));
                }
                if c.rights && c.is_folder && !c.deleted {
                    changed.insert((d, c.number));
                }
                if c.deleted && c.is_folder {
                    gone.push(c.number);
                }
            })?;
            let now = Instant::now();
            let mut w = self.shared.work();
            let mut ix = self.shared.write();
            ix.drives[usize::from(d)].next = next;
            changed.retain(|(d, f)| ix.folder(*d, *f).is_some());
            gone.retain(|f| ix.folder(d, *f).is_some());
            if !changed.is_empty() || !gone.is_empty() {
                (self.changed, w.settled) = (true, false);
                // The folders they were in are read in any case: no one settles before that.
                gone.iter().for_each(|f| ix.deleted(d, *f));
            }
            drop((ix, w));
            let (wait, read): (Vec<_>, Vec<_>) =
                changed.into_iter().partition(|f| self.paces.get(f).is_some_and(|p| p.read + p.wait > now));
            for f in wait {
                let at = self.paces[&f].read + self.paces[&f].wait;
                self.later.entry(f).or_insert(at);
            }
            self.read_soon(read, now);
            if next == from {
                return Ok(());
            }
            if began.elapsed() > Duration::from_secs(1) {
                self.behind = true;
                return Ok(());
            }
        }
    }

    fn read_soon(&mut self, folders: Vec<(u8, u64)>, now: Instant) {
        let mut w = self.shared.work();
        let ix = self.shared.read();
        for f in folders {
            self.later.remove(&f);
            if let Some(id) = ix.folder(f.0, f.1) {
                let pace = Pace::next(self.paces.get(&f), now, ix.entries(id));
                self.paces.insert(f, pace);
                w.soon.push(id);
            }
        }
        drop(ix);
        if w.nothing_to_read() && !w.settled {
            settle(&self.shared, &mut w);
        }
        drop(w);
        self.shared.wake.notify_all();
    }

    // ---- saving

    fn save_if_due(&mut self) {
        let due = self.changed && (self.save_now || self.saved_at.elapsed() >= self.times.save);
        if !due || self.building || self.catching_up {
            return;
        }
        // Not under somebody's hands.
        if take!(self.shared.last_search.lock()).is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
            return;
        }
        let all: Vec<_> = self.later.keys().copied().collect();
        self.read_soon(all, Instant::now());
        let w = self.shared.work();
        let ready = w.nothing_to_read() && w.settled && !w.pack && w.packing == 0;
        drop(w);
        if ready && self.shared.read().is_loose() {
            // Saved the next time, when its blocks are packed.
            let mut w = self.shared.work();
            let done = self.shared.write().tighten(&self.shared.store);
            w.pack = true;
            drop(w);
            self.shared.wake.notify_all();
            if done.is_err() {
                self.begin_again();
            }
            return;
        }
        if ready && self.save().is_ok() {
            (self.changed, self.save_now) = (false, false);
        }
        if ready {
            self.saved_at = Instant::now();
        }
    }

    fn save(&self) -> io::Result<()> {
        let (new, old) = (self.folder.join("index.new"), self.folder.join("index"));
        let write = |new: &Path| {
            let mut f = io::BufWriter::with_capacity(1 << 20, File::create(new)?);
            // Nothing is taken in between this check and the end of the save: only this thread hands out folders.
            self.shared.write().save(&mut f)?;
            let f = f.into_inner().map_err(|e| e.into_error())?;
            self.shared.store.0.sync_data()?;
            f.sync_data()
        };
        write(&new).and_then(|()| win::put_in_place(&new, &old)).inspect_err(|_| drop(std::fs::remove_file(&new)))?;
        self.shared.write().saved();
        Ok(())
    }

    /// The program ends: what changed since the last save is saved if that takes no time. Otherwise the journal still
    /// has it the next time.
    fn last_save(&mut self) {
        if !self.changed || self.building || self.catching_up {
            return;
        }
        let all: Vec<_> = self.later.keys().copied().collect();
        self.read_soon(all, Instant::now());
        let end = Instant::now() + Duration::from_secs(1);
        let mut w = self.shared.work();
        while !w.nothing_to_read() || !w.settled {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            w = take!(self.shared.wake.wait_timeout(w, left)).0;
        }
        drop(w);
        let _ = self.save();
    }

    // ---- state

    fn tell(&mut self) {
        let state = match (self.building, self.catching_up || self.behind) {
            (true, _) => State::Building,
            (_, true) => State::CatchingUp,
            _ => State::Current,
        };
        let reads = self.shared.reads.load(Relaxed);
        let ix = self.shared.read();
        let denied = match &self.told {
            // Counting them takes longer than everything else here.
            Some((t, then)) if *then == reads && t.names == ix.names() => t.denied,
            _ => ix.denied(),
        };
        let letter = |d: &u8| ix.drives[usize::from(*d)].letter.clone();
        let mut not_followed: Vec<String> = self.not_followed.keys().map(letter).collect();
        not_followed.sort();
        let table = std::fs::metadata(self.folder.join("index")).map_or(0, |m| m.len());
        let status = Status {
            state,
            names: ix.names(),
            memory: win::memory(),
            disk: ix.stored() + table,
            denied,
            not_followed,
            full: ix.unwritten(),
        };
        drop(ix);
        // The memory goes up and down by itself.
        let near = |a: u64, b: u64| a.abs_diff(b) < 1 << 20;
        let same =
            |t: &Status| near(t.memory, status.memory) && Status { memory: status.memory, ..t.clone() } == status;
        let status = match self.told.take() {
            Some((told, _)) if same(&told) => told,
            _ => {
                self.shared.tell(FromFiles::Status(status.clone()));
                status
            }
        };
        self.told = Some((status, reads));
    }
}

fn key_of(f: &Top) -> TopKey {
    (f.serial, String::from_utf16_lossy(&f.path), f.number)
}
