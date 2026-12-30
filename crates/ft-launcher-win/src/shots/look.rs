//! Finds the pictures and films in the places of 15's REQ-1503 and has the own records of files. It has a thread of its
//! own, because a drive may take long to answer.
//!
//! A folder is read when it is first seen; after that only the names Windows tells of are looked at. Records are there
//! also while nothing is searched (REQ-1501), when no folder is read.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ft_shots_core::class::{is_own_name, Facts, Folder};
use ft_shots_core::record::{Own, OwnFile};
use ft_shots_core::{FileId, Place, TextKey, Time};
use ft_ui::picture::Picture;

use super::disk::{self, fold, is_missing, join, split, Entry, Sha256};
use super::keep::Kept;
use super::watch::{Event, For, Watcher};
use crate::util::{guarded, log};

type Path16 = Vec<u16>;

/// What is searched.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Wanted {
    pub on: bool,
    /// 保存文件夹, 录屏文件夹 and the folders the person added.
    pub saved: Path16,
    pub films: Path16,
    pub added: Vec<Path16>,
}

pub enum Ask {
    /// With a number that comes back with everything found for it.
    Follow(Wanted, u64),
    /// FinalTools made this file.
    Made(Own, Path16),
    /// Is it still there?
    Look(Path16),
    /// The times of the pictures in the clipboard history, the oldest first.
    Clips(Vec<Time>),
    Recording(bool),
    /// The input window opened.
    Shown,
    Heard(Event),
    Reached(u64, bool),
    End,
}

pub enum Change {
    /// It is new or another now.
    Put(Box<Facts>),
    Gone(Path16),
}

pub enum Said {
    /// For the number of [`Ask::Follow`], in the order it happened.
    Files(u64, Vec<Change>),
    /// Everything was looked at once.
    Whole(u64),
    /// Whether this drive is there.
    Volume(u64, bool),
}

/// Where Windows puts its screenshots and recordings.
pub type Known = Box<dyn Fn() -> Vec<(Path16, Role)> + Send>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Shots = 1,
    Films = 2,
    Captures = 4,
    Saved = 8,
    SavedFilms = 16,
    Added = 32,
    /// Only for the files with a record in it.
    Own = 64,
}

fn has(roles: u8, r: Role) -> bool {
    roles & r as u8 != 0
}

pub struct Looker {
    asks: Sender<Ask>,
    thread: Option<JoinHandle<()>>,
}

impl Looker {
    /// `folder` is `<data>\shots`.
    pub fn new(folder: &Path, known: Known, tell: impl Fn(Said) + Send + 'static) -> io::Result<Looker> {
        Looker::with(folder, known, disk::is_removable, tell)
    }

    fn with(folder: &Path, known: Known, removable: fn(&std::fs::File) -> bool, tell: impl Fn(Said) + Send + 'static) -> io::Result<Looker> {
        let (asks, rx) = channel();
        let heard = asks.clone();
        let watcher = Watcher::new(move |e| drop(heard.send(Ask::Heard(e))))?;
        let (folder, again) = (folder.to_path_buf(), asks.clone());
        let thread = std::thread::Builder::new().name("shots-files".into()).spawn(move || {
            Looks::new(&folder, known, removable, Box::new(tell), again, watcher).run(&rx);
        })?;
        Ok(Looker { asks, thread: Some(thread) })
    }

    fn ask(&self, a: Ask) {
        let _ = self.asks.send(a);
    }

    pub fn asks(&self) -> Sender<Ask> {
        self.asks.clone()
    }

    /// Its thread, to be waited for after [`Ask::End`].
    pub fn into_thread(mut self) -> Option<JoinHandle<()>> {
        self.ask(Ask::End);
        self.thread.take()
    }
}

/// A folder of [`Wanted`] or of an own file.
struct Site {
    number: u64,
    path: Path16,
    fold: Path16,
    roles: u8,
    /// Also the folders in it.
    deep: bool,
    state: At,
    /// The number of its watch, never used for another one: something may still be told of an old one.
    watch: u64,
    volume: Option<u64>,
    /// How often in a row it could not be used for long.
    tries: u32,
    since: Instant,
    /// It answered; asked of folders of other computers.
    reached: bool,
}

#[derive(PartialEq, Eq)]
enum At {
    /// To be opened now.
    New,
    Watched,
    /// It is not there, and the nearest folder over it is watched for this name.
    Above(Path16),
    /// Tried again then.
    Later(Instant),
    /// Another computer is asked, on a thread of its own.
    Asked,
}

/// What is known of the files in a folder.
struct Dir {
    path: Path16,
    /// By their keys.
    files: Vec<File>,
}

struct File {
    /// Of the name, whatever its case.
    key: u64,
    name: Box<[u16]>,
    id: FileId,
    /// Of all that would make it another one.
    stamp: u64,
    size: u64,
    at: Time,
    film: bool,
    /// Its width and height were looked for.
    sized: bool,
}

/// Until all was looked at once.
#[derive(PartialEq, Eq)]
enum Start {
    Folders,
    Records,
    Done,
}

struct Due {
    at: Instant,
    /// Also when nothing of it seems to be another.
    force: bool,
    tries: u8,
}

/// A file whose content is to be summed up.
struct Job {
    path: Path16,
    id: FileId,
    size: u64,
    modified: Time,
    /// To see whether it is one of the lost ones; otherwise to know it once it is lost.
    is_lost: bool,
}

struct Looks {
    kept: Kept,
    /// When the records are to be written.
    save: Option<Instant>,
    tidy: Instant,
    known: Known,
    /// Whether an open folder is on a drive that may be taken out: nothing there stays open.
    removable: fn(&std::fs::File) -> bool,
    tell: Box<dyn Fn(Said) + Send>,
    asks: Sender<Ask>,
    watcher: Watcher,
    wanted: Wanted,
    of: u64,
    numbers: u64,
    sites: Vec<Site>,
    /// The folders of own files may be others.
    resite: bool,
    /// By their folded paths.
    dirs: BTreeMap<Path16, Dir>,
    /// Folders to be read, and whether everything in them is to be told again.
    todo: VecDeque<(Path16, bool)>,
    due: HashMap<Path16, Due>,
    makes: Vec<(Own, Path16, Instant, u8)>,
    /// Records whose files have to be found.
    checks: VecDeque<FileId>,
    start: Start,
    clips: Vec<Time>,
    recording: bool,
    jobs: VecDeque<Job>,
    hashing: Option<(Job, u64, Sha256)>,
    changes: Vec<Change>,
    /// Drives that are there, once what is on them was looked at: until then nothing of theirs counts as gone.
    came: Vec<u64>,
    buf: Vec<u64>,
}

/// So many of the folders of own files are watched, those of the newest first. The files in the others are looked at when
/// the program starts and when they are used.
const OWN_FOLDERS: usize = 64;
/// How long a name that was told of may still be changing.
const NAMED: Duration = Duration::from_millis(200);
/// How often a file that is being written is looked at.
const WRITTEN: Duration = Duration::from_secs(1);
/// A browser notes where a file came from only after it is there.
const MARKED: Duration = Duration::from_secs(3);
/// After somebody wanted the folder.
const YIELDS: Duration = Duration::from_secs(1);
/// How often a folder that is not watched is looked at, and one that is not there is tried. On a computer that cannot be
/// reached it becomes rarer.
const SELDOM: Duration = Duration::from_secs(60);
const RAREST: Duration = Duration::from_secs(600);
/// The records are written this long after a change nobody waits for.
const SAVED: Duration = Duration::from_secs(20);
/// Records that could not be read are missed in the results: they are tried again sooner, once.
const UNREAD: Duration = Duration::from_secs(2);
const DAY: Duration = Duration::from_secs(24 * 3600);
/// So much of a file is read at once: nothing else is done meanwhile.
const PART: u64 = 4 << 20;
/// How far from a copy the time of a file may be for its width and height to matter (REQ-1508 ⑤), and a little more.
const NEAR: Time = 15_000;

fn now() -> Time {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as Time)
}

/// Whether it is a film, for the kinds of REQ-1503.
fn media(name: &[u16]) -> Option<bool> {
    let dot = name.iter().rposition(|c| *c == u16::from(b'.'))?;
    let end = String::from_utf16_lossy(&name[dot + 1..]).to_ascii_lowercase();
    match end.as_str() {
        "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp" => Some(false),
        "mp4" | "mkv" | "mov" | "webm" => Some(true),
        _ => None,
    }
}

/// What it counts as; `None` when nothing here is searched for it.
fn folder_of(roles: u8, name: &str, film: bool, own: bool) -> Option<Folder> {
    use Role::*;
    let of_place = match film {
        true if has(roles, Films) => Some(Folder::WindowsFilms),
        false if has(roles, Shots) => Some(Folder::WindowsShots),
        _ if has(roles, Captures) => Some(Folder::Captures),
        true if has(roles, SavedFilms) && (own || is_own_name(name, true)) => Some(Folder::SavedFilms),
        false if has(roles, Saved) && (own || is_own_name(name, false)) => Some(Folder::Saved),
        _ if has(roles, Added) => Some(Folder::Added),
        _ => None,
    };
    of_place.or(own.then_some(Folder::Elsewhere))
}

pub(super) fn is_under(fold: &[u16], over: &[u16]) -> bool {
    let rest = fold.strip_prefix(over);
    rest.is_some_and(|r| r.first() == Some(&u16::from(b'\\')) || !r.is_empty() && over.last() == Some(&u16::from(b'\\')))
}

/// Deleted, but not for good.
fn in_bin(path: &[u16]) -> bool {
    String::from_utf16_lossy(path).to_ascii_lowercase().contains(r"\$recycle.bin\")
}

/// Folders of Windows itself on every drive.
fn is_entered(e: &Entry) -> bool {
    let name = String::from_utf16_lossy(&e.name);
    !e.link && !e.is_away() && !name.starts_with('$') && !name.eq_ignore_ascii_case("System Volume Information")
}

fn hash(what: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    what.hash(&mut h);
    h.finish()
}

fn key(name: &[u16]) -> u64 {
    hash(fold(name))
}

impl Looks {
    fn new(folder: &Path, known: Known, removable: fn(&std::fs::File) -> bool, tell: Box<dyn Fn(Said) + Send>, asks: Sender<Ask>, watcher: Watcher) -> Looks {
        Looks {
            kept: Kept::open(folder),
            save: None,
            tidy: Instant::now(),
            known,
            removable,
            tell,
            asks,
            watcher,
            wanted: Wanted::default(),
            of: 0,
            numbers: 0,
            sites: Vec::new(),
            resite: false,
            dirs: BTreeMap::new(),
            todo: VecDeque::new(),
            due: HashMap::new(),
            makes: Vec::new(),
            checks: VecDeque::new(),
            start: Start::Done,
            clips: Vec::new(),
            recording: false,
            jobs: VecDeque::new(),
            hashing: None,
            changes: Vec::new(),
            came: Vec::new(),
            buf: Vec::new(),
        }
    }

    fn run(&mut self, asks: &Receiver<Ask>) {
        loop {
            let ask = if self.is_busy() {
                asks.try_recv().map_err(|e| match e {
                    std::sync::mpsc::TryRecvError::Empty => RecvTimeoutError::Timeout,
                    std::sync::mpsc::TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
                })
            } else {
                asks.recv_timeout(self.next().saturating_duration_since(Instant::now()))
            };
            if matches!(ask, Ok(Ask::End) | Err(RecvTimeoutError::Disconnected)) {
                guarded("the end of the shots", || self.save());
                return;
            }
            guarded("the files of the shots", || {
                if let Ok(ask) = ask {
                    self.take(ask);
                }
                self.step(Instant::now());
            });
            self.flush();
        }
    }

    fn is_busy(&self) -> bool {
        let can_hash = !self.recording && (self.hashing.is_some() || !self.jobs.is_empty());
        self.start != Start::Done || self.resite || !self.todo.is_empty() || !self.checks.is_empty() || can_hash || !self.came.is_empty() || self.sites.iter().any(|s| s.state == At::New)
    }

    /// When there is something to do again.
    fn next(&self) -> Instant {
        let later = self.sites.iter().filter_map(|s| if let At::Later(at) = s.state { Some(at) } else { None });
        let due = self.due.values().map(|d| d.at).chain(self.makes.iter().map(|m| m.2));
        due.chain(later).chain(self.save).chain([self.tidy]).min().unwrap_or(self.tidy)
    }

    fn take(&mut self, ask: Ask) {
        match ask {
            Ask::Follow(wanted, of) => self.follow(wanted, of),
            Ask::Made(own, path) => self.made(own, disk::tidy(&path), 0),
            Ask::Look(path) if self.wanted.on => self.look_at(path, Instant::now(), true),
            Ask::Clips(times) if self.wanted.on => self.clips_are(times),
            Ask::Recording(on) => self.recording = on,
            Ask::Shown => {
                // Those that nothing is told of.
                let Some(from) = Instant::now().checked_sub(Duration::from_secs(5)) else { return };
                let of_use = |s: &Site| if s.volume.is_some() { s.since < from } else { !disk::is_remote(&s.path) };
                let unwatched = self.sites.iter_mut().filter(|s| matches!(s.state, At::Later(_)) && of_use(s));
                unwatched.for_each(|s| s.state = At::Later(from));
            }
            Ask::Heard(e) => self.heard(e),
            Ask::Reached(number, yes) => {
                if let Some(i) = self.sites.iter().position(|s| s.number == number && s.state == At::Asked) {
                    self.sites[i].reached = yes;
                    if yes {
                        self.sites[i].state = At::New;
                    } else {
                        self.is_not_there(i, false);
                    }
                }
            }
            Ask::Look(_) | Ask::Clips(_) | Ask::End => {}
        }
    }

    fn step(&mut self, t: Instant) {
        if self.tidy <= t {
            self.tidy = t + DAY;
            if self.kept.records.tidy(now()) || self.kept.unsaved {
                self.changed(t);
            }
            if self.kept.unread {
                self.save.get_or_insert(t + UNREAD);
            }
        }
        if self.save.is_some_and(|at| at <= t) {
            self.save();
        }
        let (makes, wait) = std::mem::take(&mut self.makes).into_iter().partition(|m| m.2 <= t);
        self.makes = wait;
        for (own, path, _, tries) in makes {
            self.made(own, path, tries);
        }
        if !self.wanted.on {
            self.start = Start::Done;
            self.resite = false;
            return;
        }
        let due: Vec<Path16> = self.due.iter().filter(|d| d.1.at <= t).map(|d| d.0.clone()).collect();
        for path in due {
            if let Some(d) = self.due.remove(&path) {
                self.look(path, d.force, d.tries);
            }
        }
        if std::mem::take(&mut self.resite) {
            self.own_folders();
        }
        for i in 0..self.sites.len() {
            match self.sites[i].state {
                At::New => self.arrive(i),
                At::Later(at) if at <= t => {
                    self.sites[i].reached = false;
                    self.arrive(i);
                }
                _ => {}
            }
        }
        if let Some((path, force)) = self.todo.pop_front() {
            self.list(&path, force);
        } else if let Some(id) = self.checks.pop_front() {
            self.check(id);
        } else if self.start != Start::Records && !self.came.is_empty() {
            self.flush();
            self.buf = Vec::new();
            for v in self.came.drain(..) {
                (self.tell)(Said::Volume(v, true));
            }
        } else if self.start == Start::Folders {
            self.start = Start::Records;
            self.check_all();
        } else if self.start == Start::Records {
            self.start = Start::Done;
            self.flush();
            (self.tell)(Said::Whole(self.of));
        } else if !self.recording {
            self.sum_up();
        }
    }

    fn flush(&mut self) {
        if !self.changes.is_empty() {
            (self.tell)(Said::Files(self.of, std::mem::take(&mut self.changes)));
        }
    }

    /// The records have to be written soon.
    fn changed(&mut self, t: Instant) {
        self.save.get_or_insert(t + SAVED);
    }

    fn save(&mut self) {
        self.save = None;
        let unread = self.kept.unread;
        if let Err(e) = self.kept.save() {
            log(&format!("shots: the records could not be {} ({:?}); tried again", if self.kept.unread { "read" } else { "saved" }, e.kind()));
            self.save = Some(Instant::now() + SAVED);
        }
        if unread && !self.kept.unread {
            // What was looked at without them is looked at again. Folders that are not watched are read soon anyway.
            self.tidy = Instant::now();
            self.todo.extend(self.sites.iter().filter(|s| s.state == At::Watched).map(|s| (s.path.clone(), false)));
            self.start = Start::Folders;
        }
    }

    // ---- which folders

    fn follow(&mut self, wanted: Wanted, of: u64) {
        if of != self.of || !wanted.on {
            // Whoever asks has forgotten everything.
            self.sites.drain(..).for_each(|s| self.watcher.leave(s.watch));
            self.dirs.clear();
            self.todo.clear();
            self.due.clear();
            self.checks.clear();
            self.jobs.clear();
            self.hashing = None;
            self.clips.clear();
            self.changes.clear();
            self.came.clear();
        }
        (self.wanted, self.of) = (wanted, of);
        if !self.wanted.on {
            return;
        }
        let mut all: Vec<(Path16, u8)> = (self.known)().into_iter().map(|(p, r)| (p, r as u8)).collect();
        all.push((self.wanted.saved.clone(), Role::Saved as u8));
        all.push((self.wanted.films.clone(), Role::SavedFilms as u8));
        all.extend(self.wanted.added.iter().map(|p| (p.clone(), Role::Added as u8)));
        let mut merged: Vec<(Path16, Path16, u8)> = Vec::new();
        // One that is no full path is nowhere.
        for (path, role) in all.into_iter().filter(|p| p.0.len() > 2).map(|p| (disk::tidy(&p.0), p.1)) {
            let folded = fold(&path);
            match merged.iter_mut().find(|m| m.1 == folded) {
                Some(m) => m.2 |= role,
                None => merged.push((path, folded, role)),
            }
        }
        let (stay, go): (Vec<Site>, _) = std::mem::take(&mut self.sites).into_iter().partition(|s| s.roles == Role::Own as u8 || merged.iter().any(|m| m.1 == s.fold));
        self.sites = stay;
        go.iter().for_each(|s| self.watcher.leave(s.watch));
        for (path, folded, roles) in merged {
            let deep = has(roles, Role::Added);
            match self.sites.iter_mut().find(|s| s.fold == folded) {
                Some(s) if (s.roles, s.deep) == (roles, deep) => {}
                Some(s) => {
                    (s.roles, s.deep, s.state) = (roles, deep, At::New);
                    self.watcher.leave(s.watch);
                    self.todo.push_back((path, true));
                }
                None => self.site(path, folded, roles),
            }
        }
        let left: Vec<Path16> = self.dirs.keys().filter(|d| self.roles_of(d) == 0).cloned().collect();
        left.iter().for_each(|d| self.leave(d, false));
        self.start = Start::Folders;
    }

    fn site(&mut self, path: Path16, folded: Path16, roles: u8) {
        self.numbers += 1;
        let deep = has(roles, Role::Added);
        self.sites.push(Site { number: self.numbers, path, fold: folded, roles, deep, state: At::New, watch: 0, volume: None, tries: 0, since: Instant::now(), reached: false });
    }

    fn roles_of(&self, dir: &[u16]) -> u8 {
        let one = |s: &Site| if s.fold == dir { s.roles } else { u8::from(s.deep && is_under(dir, &s.fold)) * Role::Added as u8 };
        self.sites.iter().fold(0, |all, s| all | one(s))
    }

    /// Watches the folders of own files that are in none of the places.
    fn own_folders(&mut self) {
        let own = Role::Own as u8;
        let mut folders: HashMap<Path16, (Time, Path16)> = HashMap::new();
        for (at, f) in self.kept.records.all().filter_map(|o| Some((o.at, o.file.as_ref()?))).filter(|o| o.1.gone.is_none()) {
            let folder = split(&f.path).0;
            let newest = folders.entry(fold(folder)).or_insert_with(|| (at, folder.to_vec()));
            newest.0 = newest.0.max(at);
        }
        folders.retain(|f, _| self.roles_of(f) & !own == 0);
        let mut folders: Vec<_> = folders.into_iter().collect();
        folders.sort_unstable_by_key(|f| std::cmp::Reverse(f.1 .0));
        folders.truncate(OWN_FOLDERS);
        let watcher = &self.watcher;
        self.sites.retain(|s| {
            let stays = s.roles != own || folders.iter().any(|f| f.0 == s.fold);
            if !stays {
                watcher.leave(s.watch);
            }
            stays
        });
        for (folded, (_, path)) in folders {
            if !self.sites.iter().any(|s| s.fold == folded) {
                self.site(path, folded, own);
            }
        }
    }

    /// Opens a folder and has it watched, first of all: nothing that happens while it is read is missed.
    fn arrive(&mut self, i: usize) {
        let (path, number) = (self.sites[i].path.clone(), self.sites[i].number);
        if !self.sites[i].reached && disk::is_remote(&path) {
            // One that is switched off is waited for half a minute.
            let (asks, asked) = (self.asks.clone(), path.clone());
            let asking = std::thread::Builder::new().name("shots-reach".into()).stack_size(128 << 10);
            let started = asking.spawn(move || drop(asks.send(Ask::Reached(number, disk::is_reachable(&asked)))));
            self.sites[i].state = if started.is_ok() { At::Asked } else { At::Later(Instant::now() + SELDOM) };
            return;
        }
        match disk::open_watched(&path) {
            Ok((folder, volume)) => {
                if let Some(old) = self.sites[i].volume.filter(|v| *v != volume.serial) {
                    // Another drive has its letter now. The texts of the first one stay.
                    if !self.sites.iter().enumerate().any(|(n, s)| n != i && s.volume == Some(old) && s.state == At::Watched) {
                        (self.tell)(Said::Volume(old, false));
                    }
                }
                self.numbers += 1;
                let what = For::Files { deep: self.sites[i].deep };
                let watched = !(self.removable)(&folder) && self.watcher.watch(self.numbers, folder, what);
                let s = &mut self.sites[i];
                (s.watch, s.since, s.volume) = (self.numbers, Instant::now(), Some(volume.serial));
                s.state = if watched { At::Watched } else { At::Later(Instant::now() + SELDOM) };
                s.tries = s.tries.min(1);
                self.came.push(volume.serial);
                if s.roles == Role::Own as u8 {
                    let folded = s.fold.clone();
                    self.check_in(&folded, false);
                } else {
                    self.todo.push_back((path, false));
                }
            }
            Err(e) => self.is_not_there(i, is_missing(&e)),
        }
    }

    /// `certain`: nothing has this name. Otherwise it cannot be used now.
    fn is_not_there(&mut self, i: usize, certain: bool) {
        let s = &mut self.sites[i];
        let (path, folded, deep) = (s.path.clone(), s.fold.clone(), s.deep);
        if let Some(v) = s.volume.take() {
            if !disk::is_there(&path, v) {
                // Before its files go: their texts stay.
                (self.tell)(Said::Volume(v, false));
            }
        }
        self.leave(&folded, deep);
        if certain && self.watch_above(i, &path) {
            return;
        }
        let rarer = !certain && disk::is_remote(&path);
        let s = &mut self.sites[i];
        s.state = At::Later(Instant::now() + if rarer { (SELDOM * (1 << s.tries.min(8))).min(RAREST) } else { SELDOM });
        s.tries += 1;
    }

    fn watch_above(&mut self, i: usize, path: &[u16]) -> bool {
        let mut at = path;
        loop {
            let (over, name) = split(at);
            if name.is_empty() || over.len() < 3 {
                return false;
            }
            if let Ok((folder, _)) = disk::open_watched(over) {
                if (self.removable)(&folder) {
                    return false;
                }
                self.numbers += 1;
                if !self.watcher.watch(self.numbers, folder, For::Folders) {
                    return false;
                }
                let s = &mut self.sites[i];
                s.watch = self.numbers;
                s.state = if disk::stat(at).is_err() {
                    At::Above(fold(name))
                } else {
                    // It came before it was watched for, or it is no folder, which may stay so.
                    self.watcher.leave(s.watch);
                    s.tries += 1;
                    At::Later(Instant::now() + (YIELDS * (1 << (s.tries - 1).min(9))).min(SELDOM))
                };
                return true;
            }
            at = over;
        }
    }

    fn heard(&mut self, e: Event) {
        let (watch, names) = match e {
            Event::Names(w, names) => (w, Some(names)),
            Event::Lost(w) => (w, None),
            Event::Ended(w) => {
                if let Some(s) = self.sites.iter_mut().find(|s| s.watch == w) {
                    s.tries = if s.since.elapsed() > SELDOM { 0 } else { s.tries + 1 };
                    s.state = At::Later(Instant::now() + (YIELDS * (1 << s.tries.min(9))).min(RAREST));
                }
                return;
            }
        };
        let Some(i) = self.sites.iter().position(|s| s.watch == watch) else { return };
        let (path, deep, own) = (self.sites[i].path.clone(), self.sites[i].deep, self.sites[i].roles == Role::Own as u8);
        if let At::Above(name) = &self.sites[i].state {
            if names.is_none_or(|n| n.iter().any(|n| fold(&n.0) == *name)) {
                self.watcher.leave(watch);
                // Windows may still be making it.
                self.sites[i].state = At::Later(Instant::now() + NAMED);
            }
            return;
        }
        let Some(names) = names.filter(|n| n.len() + self.due.len() < 1000) else {
            match own {
                true => self.check_in(&fold(&path), false),
                false => self.todo.push_back((path, false)),
            }
            return;
        };
        for (name, only_content) in names {
            // Without a known ending it may be a folder.
            if media(&name).is_some() || deep && !only_content {
                let wait = if only_content { WRITTEN } else { NAMED };
                self.look_at(join(&path, &name), Instant::now() + wait, false);
            }
        }
    }

    fn look_at(&mut self, path: Path16, at: Instant, force: bool) {
        let d = self.due.entry(path).or_insert(Due { at, force, tries: 0 });
        (d.at, d.force) = (d.at.min(at), d.force || force);
    }

    // ---- what is there

    /// Reads a folder. Those in it follow where they are searched too.
    fn list(&mut self, path: &[u16], force: bool) {
        let folded = fold(path);
        let roles = self.roles_of(&folded);
        if roles & !(Role::Own as u8) == 0 {
            return;
        }
        let mut entries = Vec::new();
        let read = disk::open_folder(path).and_then(|(f, volume)| {
            let of_use = |e: &Entry| e.is_folder() || media(&e.name).is_some();
            disk::list(&f, volume, path, &mut self.buf, |e| if of_use(&e) { entries.push(e) })?;
            Ok(volume.serial)
        });
        let volume = match read {
            Ok(v) => v,
            Err(e) if is_missing(&e) => return self.leave(&folded, true),
            // What is known of it stays until it can be read again.
            Err(_) => return,
        };
        let (mut here, mut folders) = (HashSet::new(), HashSet::new());
        for e in entries {
            if !e.is_folder() {
                here.insert(key(&e.name));
                let id = FileId { volume, file: e.id };
                self.saw(path, roles, e, id, force);
            } else if has(roles, Role::Added) && is_entered(&e) {
                let sub = join(path, &e.name);
                folders.insert(fold(&sub));
                self.todo.push_back((sub, force));
            }
        }
        let gone = self.dirs.get(&folded).map_or(Vec::new(), |d| d.files.iter().filter(|f| !here.contains(&f.key)).map(|f| join(path, &f.name)).collect());
        for path in gone {
            self.is_gone(&path);
        }
        // Only folders with a picture or film right in them are known, so the one in this folder may not be.
        let first = |d: &[u16]| {
            let from = folded.len() + usize::from(folded.last() != Some(&u16::from(b'\\')));
            d[from..].iter().position(|c| *c == u16::from(b'\\')).map_or(d.len(), |n| from + n)
        };
        // Another place may be in this one without being searched through it, as behind a link.
        let of_other = |d: &[u16]| self.sites.iter().any(|s| is_under(&s.fold, &folded) && (s.fold == d || s.deep && is_under(d, &s.fold)));
        let known = self.dirs.range(folded.clone()..).map(|d| d.0).take_while(|d| d.starts_with(&folded)).filter(|d| is_under(d, &folded));
        let left: Vec<Path16> = known.filter(|d| !folders.contains(&d[..first(d)]) && !of_other(d)).cloned().collect();
        for d in left {
            self.leave(&d, false);
        }
    }

    /// Something may have happened to what has this path.
    fn look(&mut self, path: Path16, force: bool, tries: u8) {
        let (dir, _) = split(&path);
        let roles = self.roles_of(&fold(dir));
        match disk::stat(&path) {
            Ok((e, _)) if e.is_folder() => {
                if has(roles, Role::Added) && is_entered(&e) {
                    self.todo.push_back((path, force));
                }
            }
            Ok((e, id)) => self.saw(dir, roles, e, id, force),
            Err(e) if is_missing(&e) && self.is_drive_out(&path) => {}
            Err(e) if is_missing(&e) => {
                self.is_gone(&path);
                let folded = fold(&path);
                let mut known = self.dirs.range(folded.clone()..).map(|d| d.0).take_while(|d| d.starts_with(&folded));
                let was_folder = known.any(|d| *d == folded || is_under(d, &folded));
                if was_folder {
                    self.leave(&folded, true);
                } else if path.contains(&u16::from(b'~')) {
                    // It may have been known by its long name.
                    self.todo.push_back((dir.to_vec(), false));
                }
            }
            // One that is just being deleted cannot be asked, for example.
            Err(_) if tries < 3 => {
                self.due.insert(path, Due { at: Instant::now() + WRITTEN, force, tries: tries + 1 });
            }
            Err(_) => self.is_gone(&path),
        }
    }

    /// Whether something is not there because its drive was taken out, where Windows did not tell of that: the places on it
    /// are looked at first, so that nothing of theirs counts as deleted.
    fn is_drive_out(&mut self, path: &[u16]) -> bool {
        let folded = fold(path);
        let mut out = false;
        for s in self.sites.iter_mut().filter(|s| matches!(s.state, At::Later(_)) && is_under(&folded, &s.fold)) {
            if s.volume.is_some_and(|v| !disk::is_there(&s.path, v)) {
                s.state = At::New;
                out = true;
            }
        }
        out
    }

    /// A file is there.
    fn saw(&mut self, dir: &[u16], roles: u8, e: Entry, id: FileId, force: bool) {
        let path = join(dir, &e.name);
        let Some(film) = media(&e.name).filter(|_| !e.is_folder() && !e.link) else { return self.forget(&path) };
        let own = self.own_of(&path, id, &e);
        let name = String::from_utf16_lossy(&e.name);
        let Some(folder) = folder_of(roles, &name, film, own.is_some()) else { return self.forget(&path) };
        let at = own.as_ref().map_or(e.created.min(e.modified), |o| o.at);
        let of_own = own.as_ref().map(|o| (o.class, o.at, &o.program));
        let (key, stamp) = (key(&e.name), hash((id, e.size, e.modified, e.is_away(), &e.name, of_own, folder)));
        let near = !film && !e.is_away() && matches!(folder, Folder::WindowsShots | Folder::Captures | Folder::Saved) && self.is_near(at);
        let folded = fold(dir);
        let was = self.known_at(&path);
        if was.is_some_and(|w| w.stamp == stamp && (w.sized || !near)) && !force {
            return;
        }
        let (is_new, other) = (was.is_none(), was.map(|w| w.id).filter(|w| *w != id));
        if let Some(other) = other {
            // It took the place of another one, which may be elsewhere now.
            self.checks.push_back(other);
        }
        let downloaded = !film && own.is_none() && !e.is_away() && disk::is_downloaded(&path);
        if is_new && !film && own.is_none() && !downloaded && now() - e.created < 10_000 {
            self.look_at(path.clone(), Instant::now() + MARKED, true);
        }
        let size = if near { disk::head(&path).ok().and_then(|h| Picture::sent_size(&h)) } else { None };
        let file = File { key, name: e.name.as_slice().into(), id, stamp, size: e.size, at, film, sized: near };
        let d = self.dirs.entry(folded).or_insert_with(|| Dir { path: dir.to_vec(), files: Vec::new() });
        match d.files.binary_search_by_key(&key, |f| f.key) {
            Ok(i) => {
                if d.files[i].name != file.name {
                    // Only its case is another.
                    self.changes.push(Change::Gone(join(&d.path, &d.files[i].name)));
                }
                d.files[i] = file;
            }
            Err(i) => {
                if d.files.len() == d.files.capacity() {
                    // They stay in memory (PERF-1504).
                    d.files.reserve_exact(d.files.len() / 16 + 4);
                }
                d.files.insert(i, file);
            }
        }
        self.changes.push(Change::Put(Box::new(Facts {
            place: Place::File(join(&d.path, &e.name)),
            folder,
            name,
            at,
            film,
            size,
            program: own.as_ref().and_then(|o| o.program.clone()),
            own: own.map(|o| Own { file: None, ..o }),
            writer: None,
            web: false,
            downloaded,
            online_only: e.is_away(),
            text: TextKey::File { id, size: e.size, modified: e.modified },
        })));
        self.go_on();
    }

    /// The file that was last seen with this path.
    fn known_at(&self, path: &[u16]) -> Option<&File> {
        let (dir, name) = split(path);
        let files = &self.dirs.get(&fold(dir))?.files;
        files.binary_search_by_key(&key(name), |f| f.key).ok().map(|i| &files[i])
    }

    /// A folder with many files is told in parts.
    fn go_on(&mut self) {
        if self.changes.len() >= 256 {
            self.flush();
        }
    }

    /// No result any more. The file may be there.
    fn forget(&mut self, path: &[u16]) {
        let (dir, name) = split(path);
        let folded = fold(dir);
        let Some(d) = self.dirs.get_mut(&folded) else { return };
        if let Ok(i) = d.files.binary_search_by_key(&key(name), |f| f.key) {
            let f = d.files.remove(i);
            self.changes.push(Change::Gone(join(&d.path, &f.name)));
            if d.files.is_empty() {
                self.dirs.remove(&folded);
            }
        }
    }

    /// Nothing has this path any more.
    fn is_gone(&mut self, path: &[u16]) {
        self.forget(path);
        let folded = fold(path);
        let own = self.kept.records.all().filter_map(|o| o.file.as_ref()).filter(|f| f.gone.is_none() && f.path.len() == path.len());
        let own: Vec<FileId> = own.filter(|f| fold(&f.path) == folded).map(|f| f.id).collect();
        self.checks.extend(own);
    }

    /// What was known of a folder, and with `deep` of those in it, holds no more.
    fn leave(&mut self, folded: &[u16], deep: bool) {
        let dirs: Vec<Path16> = self.dirs.range(folded.to_vec()..).map(|d| d.0).take_while(|d| d.starts_with(folded)).filter(|d| *d == folded || deep && is_under(d, folded)).cloned().collect();
        for d in dirs {
            if let Some(d) = self.dirs.remove(&d) {
                self.changes.extend(d.files.iter().map(|f| Change::Gone(join(&d.path, &f.name))));
            }
        }
        self.check_in(folded, deep);
    }

    fn is_near(&self, at: Time) -> bool {
        let next = self.clips.partition_point(|c| *c < at - NEAR);
        self.clips.get(next).is_some_and(|c| *c <= at + NEAR)
    }

    fn clips_are(&mut self, times: Vec<Time>) {
        let old = std::mem::replace(&mut self.clips, times);
        let new: Vec<Time> = self.clips.iter().filter(|t| old.binary_search(t).is_err()).copied().collect();
        let near = |at: Time| new.get(new.partition_point(|c| *c < at - NEAR)).is_some_and(|c| *c <= at + NEAR);
        let unsized_ones = self.dirs.values().flat_map(|d| d.files.iter().filter(|f| !f.film && !f.sized && near(f.at)).map(|f| join(&d.path, &f.name)));
        for path in unsized_ones.collect::<Vec<_>>() {
            // Not forced: only where its width and height matter is it told again.
            self.look_at(path, Instant::now(), false);
        }
    }

    // ---- the own records (REQ-1505 to REQ-1507)

    fn made(&mut self, own: Own, path: Path16, tries: u8) {
        let Ok((e, id)) = disk::stat(&path) else {
            if tries < 5 {
                self.makes.push((own, path, Instant::now() + Duration::from_millis(300), tries + 1));
            } else {
                log("shots: a new file could not be found again; it has no record");
            }
            return;
        };
        self.kept.put(Own { file: Some(OwnFile { id, path: path.clone(), size: e.size, modified: Some(e.modified), digest: None, gone: None }), ..own });
        self.save();
        if self.wanted.on {
            let dir = split(&path).0;
            self.saw(dir, self.roles_of(&fold(dir)), e, id, true);
            self.job(Job { path, id, size: 0, modified: 0, is_lost: false });
            self.resite = true;
        }
    }

    /// The record of a file that is there, brought up to date.
    fn own_of(&mut self, path: &[u16], id: FileId, e: &Entry) -> Option<Own> {
        let Some(own) = self.kept.records.of(id) else {
            if !e.is_away() && self.kept.records.lost(e.size).iter().any(|o| o.file.as_ref().is_some_and(|f| f.digest.is_some())) {
                self.job(Job { path: path.to_vec(), id, size: e.size, modified: e.modified, is_lost: true });
            }
            return None;
        };
        let own = own.clone();
        let file = own.file.as_ref()?;
        let elsewhere = fold(&file.path) != fold(path);
        // One file may have two paths, by a hard link for example. The first one stays, or they would take turns forever.
        let first = if elsewhere { disk::stat(&file.path).ok().filter(|(_, i)| *i == id) } else { None };
        let (path, e) = first.as_ref().map_or((path, e), |(e, _)| (&file.path[..], e));
        let is_same = (file.size, file.modified) == (e.size, Some(e.modified));
        let digest = file.digest.filter(|_| is_same);
        if digest.is_none() && !e.is_away() {
            // Also when it was only in the cloud as it changed, and is here now.
            self.job(Job { path: path.to_vec(), id, size: e.size, modified: e.modified, is_lost: false });
        }
        if file.path != path || !is_same || file.gone.is_some() {
            if elsewhere && first.is_none() {
                self.look_at(file.path.clone(), Instant::now(), false);
                self.resite = true;
            }
            let file = OwnFile { id, path: path.to_vec(), size: e.size, modified: Some(e.modified), digest, gone: None };
            self.kept.put(Own { file: Some(file), ..own.clone() });
            self.changed(Instant::now());
        }
        Some(own)
    }

    /// Finds the file of a record that is not where it was, or takes note that there is none.
    fn check(&mut self, id: FileId) {
        let file = self.kept.records.of(id).and_then(|o| o.file.clone()).filter(|f| f.gone.is_none());
        let Some(file) = file else { return };
        let there = match disk::stat(&file.path) {
            Ok((e, now)) if now == id => Some((file.path.clone(), e)),
            Err(e) if !is_missing(&e) => return,
            _ => None,
        };
        let found = there.map_or_else(|| disk::find(&file.path, id), Ok);
        match found {
            Ok((path, e)) if !in_bin(&path) => {
                let dir = split(&path).0;
                self.saw(dir, self.roles_of(&fold(dir)), e, id, false);
            }
            // Only the drive itself can say that it is gone.
            Err(e) if !is_missing(&e) => {}
            _ => {
                self.kept.records.gone(id, now());
                self.kept.unsaved = true;
                self.changed(Instant::now());
                self.resite = true;
                if self.known_at(&file.path).is_some_and(|f| f.id == id) {
                    // Otherwise another one has its place.
                    self.forget(&file.path);
                }
                if file.digest.is_some() {
                    // It may be on another drive already, where it came as a new file.
                    let same = self.dirs.values().flat_map(|d| d.files.iter().filter(|f| f.size == file.size).map(|f| join(&d.path, &f.name)));
                    for path in same.collect::<Vec<_>>() {
                        self.look_at(path, Instant::now(), true);
                    }
                }
            }
        }
    }

    fn check_in(&mut self, folded: &[u16], deep: bool) {
        let in_it = |path: &[u16]| {
            let dir = fold(split(path).0);
            dir == folded || deep && is_under(&dir, folded)
        };
        let own = self.kept.records.all().filter_map(|o| o.file.as_ref()).filter(|f| f.gone.is_none() && in_it(&f.path));
        let own: Vec<FileId> = own.map(|f| f.id).collect();
        self.checks.extend(own);
    }

    /// Once the places were read: the records whose files were not there, and those whose content is not known yet.
    fn check_all(&mut self) {
        let here = |f: &OwnFile| self.known_at(&f.path).is_some_and(|k| k.id == f.id);
        let files = || self.kept.records.all().filter_map(|o| o.file.as_ref()).filter(|f| f.gone.is_none());
        let away: Vec<FileId> = files().filter(|f| !here(f)).map(|f| f.id).collect();
        let jobs: Vec<Job> = files().filter(|f| f.digest.is_none()).map(|f| Job { path: f.path.clone(), id: f.id, size: f.size, modified: 0, is_lost: false }).collect();
        self.checks.extend(away);
        jobs.into_iter().for_each(|j| self.job(j));
        self.resite = true;
    }

    fn job(&mut self, job: Job) {
        let same = |j: &Job| (j.id, j.is_lost) == (job.id, job.is_lost);
        if !self.jobs.iter().any(same) && !self.hashing.as_ref().is_some_and(|h| same(&h.0)) {
            self.jobs.push_back(job);
        }
    }

    /// Reads one more part of a file, to know its content.
    fn sum_up(&mut self) {
        let Some((job, from, mut sha)) = self.hashing.take().or_else(|| {
            let mut job = self.jobs.pop_front()?;
            // As large as it is now. What was fetched for it, a cloud has to give (REQ-1524).
            let (e, _) = disk::stat(&job.path).ok().filter(|(e, id)| *id == job.id && !e.is_away())?;
            (job.size, job.modified) = (e.size, e.modified);
            Some((job, 0, Sha256::new().ok()?))
        }) else {
            return;
        };
        let mut part = Vec::new();
        let read = disk::part(&job.path, from, &mut part, PART).and_then(|()| sha.add(&part));
        if read.is_err() || part.is_empty() && from < job.size {
            // Locked, gone, or shorter now. The next start tries again.
            return;
        }
        let from = from + part.len() as u64;
        if from < job.size {
            self.hashing = Some((job, from, sha));
            return;
        }
        let Ok(digest) = sha.finish() else { return };
        let same = disk::stat(&job.path).is_ok_and(|(e, id)| (id, e.size, e.modified) == (job.id, from, job.modified));
        if !same {
            return;
        }
        let own = if job.is_lost {
            let lost = self.kept.records.lost(job.size);
            let own = lost.into_iter().find(|o| o.file.as_ref().is_some_and(|f| f.digest == Some(digest)));
            own.map(|o| Own { file: Some(OwnFile { id: job.id, path: job.path.clone(), size: job.size, modified: Some(job.modified), digest: Some(digest), gone: None }), ..o.clone() })
        } else {
            let own = self.kept.records.of(job.id).cloned();
            own.map(|mut o| {
                if let Some(f) = o.file.as_mut().filter(|f| f.size == job.size) {
                    (f.modified, f.digest) = (Some(job.modified), Some(digest));
                }
                o
            })
        };
        if let Some(own) = own {
            self.kept.put(own);
            self.changed(Instant::now());
            if job.is_lost {
                self.look_at(job.path, Instant::now(), true);
                self.resite = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::disk::tests::*;
    use super::*;
    use ft_shots_core::Class;
    use windows::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_OFFLINE};
    use std::path::PathBuf;

    const SOON: Duration = Duration::from_secs(30);

    /// A file that is just being asked for its size keeps the folder over it from being moved, for that moment. What stands in
    /// the way for longer is an error.
    fn retried(what: impl Fn() -> io::Result<()>) {
        let end = Instant::now() + Duration::from_secs(2);
        while let Err(e) = what() {
            assert!(Instant::now() < end, "{e}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn moves(from: PathBuf, to: PathBuf) {
        retried(|| std::fs::rename(&from, &to));
    }

    /// By their paths in the folder of the test.
    fn note(t: &Temp, found: &mut HashMap<String, Facts>, changes: Vec<Change>) {
        let short = |p: &[u16]| String::from_utf16_lossy(&p[w(&t.0).len() + 1..]);
        for c in changes {
            match c {
                Change::Put(f) => {
                    let Place::File(p) = &f.place else { panic!() };
                    found.insert(short(p), *f);
                }
                Change::Gone(p) => drop(found.remove(&short(&p))),
            }
        }
    }

    struct Bench {
        t: Temp,
        looker: Looker,
        said: Receiver<Said>,
        found: HashMap<String, Facts>,
        volumes: Vec<(u64, bool)>,
        whole: Option<u64>,
        of: u64,
    }

    impl Bench {
        /// With `shots`, `films`, `captures`, `saved` and `added` in a folder of its own, of which `without` are not there.
        fn new(name: &str, without: &[&str]) -> Bench {
            Bench::on(Bench::folders(name, without))
        }

        fn folders(name: &str, without: &[&str]) -> Temp {
            let t = Temp::new(name);
            for folder in ["shots", "films", "captures", "saved", "added", "elsewhere"].iter().filter(|f| !without.contains(f)) {
                std::fs::create_dir(t.at(folder)).unwrap();
            }
            t
        }

        fn on(t: Temp) -> Bench {
            Bench::with(t, |_| false)
        }

        fn with(t: Temp, removable: fn(&std::fs::File) -> bool) -> Bench {
            let (tell, said) = channel();
            let windows = vec![(w(&t.at("shots")), Role::Shots), (w(&t.at("films")), Role::Films), (w(&t.at("captures")), Role::Captures)];
            let looker = Looker::with(&t.at("data"), Box::new(move || windows.clone()), removable, move |s| drop(tell.send(s))).unwrap();
            let mut b = Bench { t, looker, said, found: HashMap::new(), volumes: vec![], whole: None, of: 0 };
            b.follow(true);
            b
        }

        fn follow(&mut self, on: bool) {
            self.of += 1;
            self.found.clear();
            let saved = w(&self.t.at("saved"));
            let wanted = Wanted { on, saved: saved.clone(), films: saved, added: vec![w(&self.t.at("added"))] };
            self.looker.ask(Ask::Follow(wanted, self.of));
        }

        fn again(self) -> Bench {
            let Bench { t, looker, .. } = self;
            looker.into_thread().unwrap().join().unwrap();
            Bench::on(t)
        }

        fn records(self) -> (Temp, Vec<Own>) {
            let Bench { t, looker, .. } = self;
            looker.into_thread().unwrap().join().unwrap();
            let all = Kept::open(&t.at("data")).records.all().cloned().collect();
            (t, all)
        }

        fn take(&mut self, s: Said) {
            match s {
                Said::Files(of, changes) if of == self.of => note(&self.t, &mut self.found, changes),
                Said::Files(..) => {}
                Said::Whole(of) => self.whole = Some(of),
                Said::Volume(v, there) => self.volumes.push((v, there)),
            }
        }

        fn until(&mut self, what: &str, is: impl Fn(&Bench) -> bool) {
            let end = Instant::now() + SOON;
            while !is(self) {
                match self.said.recv_timeout(end.saturating_duration_since(Instant::now())) {
                    Ok(s) => self.take(s),
                    Err(_) => {
                        let mut names: Vec<_> = self.found.keys().collect();
                        names.sort();
                        panic!("never: {what}; there are {names:?}")
                    }
                }
            }
        }

        fn has(&mut self, name: &str, folder: Folder) {
            self.until(name, |b| b.found.get(name).is_some_and(|f| f.folder == folder));
        }

        fn has_not(&mut self, name: &str) {
            self.until(&format!("without {name}"), |b| !b.found.contains_key(name));
        }

        fn settled(&mut self) {
            let of = self.of;
            self.until("everything looked at", |b| b.whole == Some(of));
        }

        fn write(&self, name: &str) -> PathBuf {
            let path = self.t.at(name);
            std::fs::write(&path, name).unwrap();
            path
        }

        fn made(&self, name: &str, class: Class) {
            let own = Own { class, at: 1_000, program: Some("Chrome".into()), length_ms: None, file: None };
            self.looker.ask(Ask::Made(own, w(&self.write(name))));
        }
    }

    /// Without the thread: one step after the other, as the test wants them. What the watched folders tell is left in `heard`.
    struct Steps {
        l: Looks,
        heard: Receiver<Ask>,
        said: Receiver<Said>,
        found: HashMap<String, Facts>,
    }

    impl Steps {
        fn new(t: &Temp, places: &[(&str, Role)]) -> Steps {
            let ((tell, said), (asks, heard)) = (channel(), channel());
            let places: Vec<_> = places.iter().map(|(p, r)| (w(&t.at(p)), *r)).collect();
            let hears = asks.clone();
            let watcher = Watcher::new(move |e| drop(hears.send(Ask::Heard(e)))).unwrap();
            let mut l = Looks::new(&t.at("data"), Box::new(move || places.clone()), |_| false, Box::new(move |s| drop(tell.send(s))), asks, watcher);
            l.follow(Wanted { on: true, ..Wanted::default() }, 1);
            let mut s = Steps { l, heard, said, found: HashMap::new() };
            s.rest(t);
            s
        }

        /// Until there is nothing to do now.
        fn rest(&mut self, t: &Temp) {
            let mut steps = 0;
            while self.l.is_busy() || self.l.due.values().any(|d| d.at <= Instant::now()) {
                self.l.step(Instant::now());
                steps += 1;
                assert!(steps < 1_000, "it never rests");
            }
            self.l.flush();
            for s in self.said.try_iter() {
                if let Said::Files(_, changes) = s {
                    note(t, &mut self.found, changes);
                }
            }
        }

        fn made(&mut self, t: &Temp, name: &str) {
            let own = Own { class: Class::Shot, at: 1_000, program: None, length_ms: None, file: None };
            self.l.take(Ask::Made(own, w(&t.at(name))));
            self.rest(t);
        }

        fn look(&mut self, t: &Temp, name: &str) {
            self.l.take(Ask::Look(w(&t.at(name))));
            self.rest(t);
        }

        fn own(&self, name: &str) -> bool {
            self.found[name].own.is_some()
        }

        /// The file of the only record.
        fn record(&self) -> OwnFile {
            let mut all = self.l.kept.records.all();
            let only = all.next().and_then(|o| o.file.clone()).unwrap();
            assert!(all.next().is_none());
            only
        }
    }

    const SHOT: &str = r"saved\截圖 20261219-153045.png";
    const FILM: &str = r"saved\錄屏 20261219-153045.mp4";

    #[test]
    fn places_have_what_they_are_for() {
        let mut b = Bench::new("places", &[]);
        b.settled();
        assert!(b.found.is_empty() && b.volumes.iter().all(|v| v.1) && !b.volumes.is_empty());
        std::fs::create_dir_all(b.t.at(r"added\deep\er")).unwrap();
        std::fs::create_dir(b.t.at(r"shots\sub")).unwrap();
        let wanted = [
            (r"shots\a.png", Folder::WindowsShots),
            (r"films\a.mp4", Folder::WindowsFilms),
            (r"captures\a.PNG", Folder::Captures),
            (r"captures\b.mp4", Folder::Captures),
            (SHOT, Folder::Saved),
            (FILM, Folder::SavedFilms),
            (r"added\a.webp", Folder::Added),
            (r"added\deep\er\b.jpg", Folder::Added),
        ];
        for name in [r"shots\a.txt", r"shots\b.mp4", r"shots\sub\c.png", r"films\b.png", r"saved\other.png", r"elsewhere\a.png"] {
            b.write(name);
        }
        for (name, folder) in wanted {
            b.write(name);
            b.has(name, folder);
        }
        assert_eq!(b.found.len(), wanted.len());
        // The same when it starts with them.
        let mut b = b.again();
        b.settled();
        assert_eq!(b.found.len(), wanted.len());
        assert!(wanted.iter().all(|(n, f)| b.found[*n].folder == *f));
    }

    #[test]
    fn changes_are_followed() {
        let mut b = Bench::new("follow", &["captures"]);
        b.write(r"shots\a.png");
        b.has(r"shots\a.png", Folder::WindowsShots);
        moves(b.t.at(r"shots\a.png"), b.t.at(r"shots\b.png"));
        b.has(r"shots\b.png", Folder::WindowsShots);
        b.has_not(r"shots\a.png");
        let id = b.found[r"shots\b.png"].text;
        moves(b.t.at(r"shots\b.png"), b.t.at(r"shots\B.png"));
        b.has(r"shots\B.png", Folder::WindowsShots);
        b.has_not(r"shots\b.png");
        assert_eq!(b.found[r"shots\B.png"].text, id);
        std::fs::write(b.t.at(r"shots\B.png"), b"other content").unwrap();
        b.until("other content", |b| b.found[r"shots\B.png"].text != id);
        std::fs::remove_file(b.t.at(r"shots\B.png")).unwrap();
        b.has_not(r"shots\B.png");
        // A folder that comes later, with something in it already.
        std::fs::create_dir(b.t.at("coming")).unwrap();
        b.write(r"coming\c.png");
        moves(b.t.at("coming"), b.t.at("captures"));
        b.has(r"captures\c.png", Folder::Captures);
        // It goes, and another one comes.
        retried(|| std::fs::remove_dir_all(b.t.at("captures")));
        b.has_not(r"captures\c.png");
        std::fs::create_dir(b.t.at("captures")).unwrap();
        b.write(r"captures\d.png");
        b.has(r"captures\d.png", Folder::Captures);
    }

    #[test]
    fn whole_folders_come_and_go_in_an_added_one() {
        let mut b = Bench::new("tree", &[]);
        b.settled();
        std::fs::create_dir_all(b.t.at(r"elsewhere\tree\sub")).unwrap();
        b.write(r"elsewhere\tree\a.png");
        b.write(r"elsewhere\tree\sub\b.png");
        moves(b.t.at(r"elsewhere\tree"), b.t.at(r"added\tree"));
        b.has(r"added\tree\a.png", Folder::Added);
        b.has(r"added\tree\sub\b.png", Folder::Added);
        moves(b.t.at(r"added\tree"), b.t.at(r"added\other"));
        b.has(r"added\other\sub\b.png", Folder::Added);
        b.has_not(r"added\tree\sub\b.png");
        retried(|| std::fs::remove_dir_all(b.t.at(r"added\other")));
        b.has_not(r"added\other\sub\b.png");
        // More than is told of one by one.
        std::fs::create_dir(b.t.at(r"added\many")).unwrap();
        for n in 0..1_200 {
            std::fs::write(b.t.at(&format!(r"added\many\a picture with a long name {n}.png")), b"x").unwrap();
        }
        b.until("all of them", |b| b.found.len() == 1_200);
        // The folder over all of them can be moved, and comes back.
        moves(b.t.at("added"), b.t.at("moved"));
        b.until("none of them", |b| b.found.is_empty());
        moves(b.t.at("moved"), b.t.at("added"));
        b.until("all of them again", |b| b.found.len() == 1_200);
    }

    #[test]
    fn an_own_file_is_known_wherever_it_goes() {
        let mut b = Bench::new("own-file", &[]);
        b.settled();
        b.made(SHOT, Class::Shot);
        b.until("the record", |b| b.found.get(SHOT).is_some_and(|f| f.own.is_some() && f.at == 1_000 && f.program.as_deref() == Some("Chrome")));
        moves(b.t.at(SHOT), b.t.at(r"saved\a.png"));
        b.has(r"saved\a.png", Folder::Saved);
        moves(b.t.at(r"saved\a.png"), b.t.at(r"elsewhere\a.png"));
        b.has(r"elsewhere\a.png", Folder::Elsewhere);
        b.has_not(r"saved\a.png");
        // That folder is watched now.
        moves(b.t.at(r"elsewhere\a.png"), b.t.at(r"elsewhere\b.png"));
        b.has(r"elsewhere\b.png", Folder::Elsewhere);
        assert_eq!(b.found[r"elsewhere\b.png"].at, 1_000);
        b.has_not(r"elsewhere\a.png");
        // Moved while nobody looks.
        let Bench { t, looker, .. } = b;
        looker.into_thread().unwrap().join().unwrap();
        std::fs::create_dir(t.at("new")).unwrap();
        moves(t.at(r"elsewhere\b.png"), t.at(r"new\c.png"));
        let mut b = Bench::on(t);
        b.settled();
        assert!(b.found[r"new\c.png"].own.is_some() && b.found.len() == 1);
        std::fs::remove_file(b.t.at(r"new\c.png")).unwrap();
        b.has_not(r"new\c.png");
        let (_t, records) = b.records();
        assert_eq!(records.len(), 1);
        assert!(records[0].file.as_ref().unwrap().gone.is_some(), "kept, for a while");
    }

    /// As when it is moved to another drive: a file with another number comes, and the first one goes.
    #[test]
    fn a_lost_file_is_known_by_its_content() {
        let mut b = Bench::new("lost-file", &[]);
        b.settled();
        b.looker.ask(Ask::Recording(true));
        b.made(SHOT, Class::LongShot);
        b.until("the record", |b| b.found.get(SHOT).is_some_and(|f| f.own.is_some()));
        std::thread::sleep(Duration::from_millis(500));
        let file = b.t.at(r"data\records");
        assert!(!std::fs::read_to_string(&file).unwrap().contains("digest"), "not read while a recording runs");
        b.looker.ask(Ask::Recording(false));
        std::thread::sleep(Duration::from_millis(500));
        std::fs::copy(b.t.at(SHOT), b.t.at(r"added\copy.png")).unwrap();
        std::fs::write(b.t.at(r"added\same size.png"), "x".repeat(SHOT.len())).unwrap();
        b.has(r"added\copy.png", Folder::Added);
        b.has(r"added\same size.png", Folder::Added);
        assert!(b.found[r"added\copy.png"].own.is_none());
        std::fs::remove_file(b.t.at(SHOT)).unwrap();
        b.until("the record", |b| b.found[r"added\copy.png"].own.is_some());
        assert_eq!(b.found[r"added\copy.png"].at, 1_000);
        assert!(b.found[r"added\same size.png"].own.is_none());
        let (_t, records) = b.records();
        assert!(records.len() == 1 && records[0].file.as_ref().unwrap().gone.is_none());
    }

    #[test]
    fn records_are_kept_while_nothing_is_searched() {
        let mut b = Bench::new("off", &[]);
        b.settled();
        b.follow(false);
        b.made(SHOT, Class::Shot);
        b.write(r"shots\a.png");
        std::thread::sleep(Duration::from_millis(700));
        while let Ok(s) = b.said.try_recv() {
            b.take(s);
        }
        assert!(b.found.is_empty());
        b.follow(true);
        b.settled();
        assert!(b.found[SHOT].own.is_some());
        assert_eq!(b.found.len(), 2);
    }

    #[test]
    fn sizes_and_marks_are_read_where_they_matter() {
        let mut b = Bench::new("sizes", &[]);
        b.settled();
        let mut png = Vec::new();
        // The start of one of 3 × 2.
        png.extend(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x03\0\0\0\x02\x08\x06\0\0\0");
        png.extend([0x9D, 0x74, 0x66, 0x1A]);
        png.extend(b"\0\0\0\0IDAT\x35\xAF\x06\x1E");
        for name in [r"shots\a.png", r"added\a.png", SHOT] {
            std::fs::write(b.t.at(name), &png).unwrap();
            b.until(name, |b| b.found.contains_key(name));
            assert!(b.found[name].size.is_none(), "no copy is near");
        }
        b.looker.ask(Ask::Clips(vec![1_000, now()]));
        b.until("sizes", |b| [r"shots\a.png", SHOT].iter().all(|n| b.found[*n].size == Some((3, 2))));
        assert!(b.found[r"added\a.png"].size.is_none());
        // The note comes after the file.
        assert!(!b.found[r"shots\a.png"].downloaded);
        b.write(r"shots\b.png");
        std::fs::write(format!("{}:Zone.Identifier", b.t.at(r"shots\b.png").display()), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        b.until("the mark", |b| b.found.get(r"shots\b.png").is_some_and(|f| f.downloaded));
    }

    #[test]
    fn a_drive_that_may_be_taken_out_is_read_when_the_window_opens() {
        let mut b = Bench::with(Bench::folders("removable", &["captures"]), |_| true);
        b.settled();
        b.write(r"shots\a.png");
        std::fs::create_dir(b.t.at("captures")).unwrap();
        b.write(r"captures\c.png");
        b.write(r"added\d.png");
        // Its own files are told of all the same.
        b.made(SHOT, Class::Shot);
        b.has(SHOT, Folder::Saved);
        std::thread::sleep(Duration::from_millis(5_200));
        while let Ok(s) = b.said.try_recv() {
            b.take(s);
        }
        assert_eq!(b.found.len(), 1, "nothing is watched");
        b.looker.ask(Ask::Shown);
        b.has(r"shots\a.png", Folder::WindowsShots);
        b.has(r"captures\c.png", Folder::Captures);
        b.has(r"added\d.png", Folder::Added);
    }

    /// SAFE-1502, for all folders at once.
    #[test]
    fn nothing_stands_in_the_way() {
        let mut b = Bench::new("way", &["captures"]);
        b.write(r"shots\a.png");
        b.made(r"elsewhere\own.png", Class::Shot);
        b.has(r"elsewhere\own.png", Folder::Elsewhere);
        b.settled();
        for n in 0..5 {
            b.write(&format!(r"shots\{n}.png"));
            for name in ["shots", "saved", "added", "elsewhere"] {
                moves(b.t.at(name), b.t.at("x"));
                moves(b.t.at("x"), b.t.at(name));
            }
        }
        b.until("all", |b| b.found.len() == 7);
        retried(|| std::fs::remove_dir_all(b.t.at("elsewhere")));
        b.has_not(r"elsewhere\own.png");
    }

    #[test]
    fn two_paths_of_one_file_take_no_turns() {
        let t = Bench::folders("two-paths", &[]);
        let mut s = Steps::new(&t, &[("saved", Role::Saved), ("added", Role::Added)]);
        std::fs::write(t.at(SHOT), "x").unwrap();
        s.look(&t, SHOT);
        // The folder is written in another case than that of the place.
        s.made(&t, &SHOT.replace("saved", "SAVED"));
        s.look(&t, SHOT);
        assert!(s.record().path == w(&t.at(SHOT)));
        std::fs::hard_link(t.at(SHOT), t.at(r"added\b.png")).unwrap();
        s.look(&t, r"added\b.png");
        assert!(s.own(SHOT) && s.own(r"added\b.png"));
        assert!(s.record().path == w(&t.at(SHOT)), "the first one stays");
        std::fs::remove_file(t.at(SHOT)).unwrap();
        s.look(&t, SHOT);
        assert!(s.record().path == w(&t.at(r"added\b.png")) && s.record().gone.is_none());
        assert!(s.found.len() == 1 && s.own(r"added\b.png"));
    }

    #[test]
    fn a_folder_without_a_picture_of_its_own_goes_with_those_in_it() {
        let t = Bench::folders("no-own-picture", &[]);
        for folder in [r"added\a\b", r"added\c\d", r"saved\in\e"] {
            std::fs::create_dir_all(t.at(folder)).unwrap();
            std::fs::write(t.at(folder).join("p.png"), "x").unwrap();
        }
        let mut s = Steps::new(&t, &[("added", Role::Added), ("saved", Role::Saved), (r"saved\in", Role::Added)]);
        assert_eq!(s.found.len(), 3);
        retried(|| std::fs::remove_dir_all(t.at(r"added\a")));
        // As after more changes than Windows could tell of.
        for folder in ["added", "saved"] {
            s.l.todo.push_back((w(&t.at(folder)), false));
        }
        s.rest(&t);
        let mut left: Vec<_> = s.found.keys().map(String::as_str).collect();
        left.sort_unstable();
        assert_eq!(left, [r"added\c\d\p.png", r"saved\in\e\p.png"]);
    }

    #[test]
    fn other_content_of_the_same_length_is_summed_up_again() {
        let t = Bench::folders("same-length", &[]);
        let mut s = Steps::new(&t, &[("saved", Role::Saved)]);
        std::fs::write(t.at(SHOT), "one").unwrap();
        s.made(&t, SHOT);
        let first = s.record();
        std::fs::write(t.at(SHOT), "two").unwrap();
        let later = std::time::SystemTime::now() + Duration::from_secs(5);
        std::fs::File::options().write(true).open(t.at(SHOT)).unwrap().set_modified(later).unwrap();
        s.look(&t, SHOT);
        let second = s.record();
        assert!(first.digest.is_some() && second.digest.is_some() && first.digest != second.digest);
        assert!(first.size == second.size && first.modified < second.modified);

        // It changes while it is only in the cloud, and comes back with nothing else about it changed.
        let mark = |attributes| {
            let path = t.at(SHOT).to_str().unwrap().encode_utf16().chain([0]).collect::<Vec<u16>>();
            // SAFETY: the path ends with a zero and lives through the call.
            unsafe { SetFileAttributesW(windows::core::PCWSTR(path.as_ptr()), attributes) }.unwrap();
        };
        std::fs::write(t.at(SHOT), "six").unwrap();
        std::fs::File::options().write(true).open(t.at(SHOT)).unwrap().set_modified(later + Duration::from_secs(5)).unwrap();
        mark(FILE_ATTRIBUTE_OFFLINE);
        s.look(&t, SHOT);
        assert_eq!(s.record().digest, None);
        mark(FILE_ATTRIBUTE_NORMAL);
        s.look(&t, SHOT);
        assert!(s.record().digest.is_some());
    }

    #[test]
    fn another_file_in_its_place_does_not_hide_where_it_went() {
        let t = Bench::folders("in-its-place", &[]);
        let places = [("saved", Role::Saved)];
        let mut s = Steps::new(&t, &places);
        std::fs::write(t.at(SHOT), "one").unwrap();
        s.made(&t, SHOT);
        s.l.save();
        drop(s);
        // While nobody looks.
        moves(t.at(SHOT), t.at(r"elsewhere\a.png"));
        std::fs::write(t.at(SHOT), "another").unwrap();
        let mut s = Steps::new(&t, &places);
        assert!(s.own(r"elsewhere\a.png") && !s.own(SHOT));
        // While somebody does, and the first one is gone for good.
        moves(t.at(r"elsewhere\a.png"), t.at(SHOT));
        s.look(&t, SHOT);
        assert!(s.own(SHOT) && s.record().path == w(&t.at(SHOT)));
        std::fs::write(t.at(r"elsewhere\new.png"), "a third").unwrap();
        moves(t.at(r"elsewhere\new.png"), t.at(SHOT));
        s.look(&t, SHOT);
        assert!(s.record().gone.is_some());
        assert!(s.found.len() == 1 && !s.own(SHOT), "the other one is still found");
    }

    #[test]
    fn records_that_were_locked_are_used_once_they_can_be_read() {
        use std::os::windows::fs::OpenOptionsExt;
        let t = Bench::folders("locked", &[]);
        let places = [("saved", Role::Saved)];
        let mut s = Steps::new(&t, &places);
        std::fs::write(t.at(SHOT), "one").unwrap();
        s.made(&t, SHOT);
        s.l.save();
        drop(s);
        let lock = std::fs::File::options().read(true).share_mode(0).open(t.at(r"data\records")).unwrap();
        let mut s = Steps::new(&t, &places);
        assert!(!s.own(SHOT));
        drop(lock);
        // Nothing else happens meanwhile.
        s.l.step(Instant::now() + UNREAD);
        s.rest(&t);
        assert!(s.own(SHOT));
    }

    /// Whatever has the name of a place and is no folder: the folder over it is not watched once more at each try.
    #[test]
    fn a_folder_over_a_place_is_let_go_of() {
        let t = Temp::new("let-go");
        std::fs::write(t.at("place"), "x").unwrap();
        let mut s = Steps::new(&t, &[("place", Role::Shots)]);
        assert!(matches!(s.l.sites[0].state, At::Later(_)));
        std::fs::create_dir(t.at("other")).unwrap();
        assert!(s.heard.recv_timeout(Duration::from_millis(500)).is_err(), "it is still watched");
        // It is tried again, and is a folder then.
        std::fs::remove_file(t.at("place")).unwrap();
        std::fs::create_dir(t.at("place")).unwrap();
        std::fs::write(t.at(r"place\a.png"), "x").unwrap();
        s.l.step(Instant::now() + SELDOM);
        s.rest(&t);
        assert!(s.found.contains_key(r"place\a.png"));
    }
}
