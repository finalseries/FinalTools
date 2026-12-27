//! The data folder: the four settings groups (01's `settings.json`, 02's `clipboard.json`, 03's `actions.json` and
//! 04's `preferences.json`) and the user data. A file that does not parse at start is set aside under another name,
//! never deleted, and its group starts from defaults; a file that exists but cannot be read is never replaced
//! either. Writes go through a temporary file and an atomic replace, on a writer thread that holds at most the
//! newest snapshot of each file and tries a failed write again.
//!
//! One store owns every settings file. It remembers what it last read or wrote in each (`Known`), so a change the
//! watch reports that decodes to that value, the store's own write or a reformat, is not a change from outside. The
//! check and the writer share one lock over the files: the writer holds it from taking a batch until the batch's
//! failures are queued again, so a check never runs between a save being taken and written. A value accepted from
//! outside goes to its group's link and drops that group's queued save; the store itself never queues a save.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ft_actions_core::settings::ActionSettings;
use ft_clip_core::settings::ClipSettings;
use ft_launcher_core::persist::{decode_user_data, encode_user_data, LoadError, USER_DATA_FILE};
#[cfg(test)]
use ft_launcher_core::persist::SETTINGS_FILE;
use ft_launcher_core::settings::Settings;
use ft_launcher_core::user::UserData;
use ft_prefs_core::groups::{self, Group, Holder, Refused, Value};
use ft_prefs_core::journal::{self, Committed, Entry, Intent, NotRun, Plan, Recovered};
use ft_prefs_core::prefs::Prefs;
use ft_win_common::files::write_replace;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::backup_disk::FolderDisk;
use crate::live::Links;
use crate::util::{guarded, log, take_co_string};

pub use ft_prefs_core::notice::Report;
pub use ft_win_common::files::set_aside;

/// `%LOCALAPPDATA%\FinalTools\launcher`.
pub fn default_data_dir() -> PathBuf {
    // SAFETY: the returned string is owned by us and freed by `take_co_string`.
    let base = unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None) }
        .map(|p| unsafe { take_co_string(p) })
        .unwrap_or_default();
    PathBuf::from(base).join("FinalTools").join("launcher")
}

/// A group save that passed the save boundary: the text to write, and the value that text decodes to.
#[derive(Clone)]
struct Checked {
    value: Value,
    text: String,
}

/// The newest contents not yet on disk, one per file, for the writer thread.
#[derive(Clone)]
enum Snapshot {
    Group(Checked),
    UserData(UserData),
}

impl Snapshot {
    fn encode(&self) -> String {
        match self {
            Snapshot::Group(c) => c.text.clone(),
            Snapshot::UserData(u) => encode_user_data(u),
        }
    }
}

#[derive(Default)]
struct Pending {
    /// At most one snapshot per file: a newer save replaces the one waiting.
    files: BTreeMap<&'static str, Snapshot>,
    /// `userdata.json` when it exists but could not be read or set aside at start: before the first write over it,
    /// it is set aside under another name, so data that could not be read is never replaced.
    protect: BTreeSet<&'static str>,
    stop: bool,
    /// The writer holds a batch it has not finished.
    busy: bool,
    /// A flush waits: a writer in back-off tries again now.
    hurry: bool,
    /// The writer stopped with a save it could not write: no flush succeeds after it.
    lost: bool,
    /// The files this run wrote since a flush last forced them to disk, each with the number of its last write.
    unsynced: BTreeMap<&'static str, u64>,
    /// Writes so far.
    writes: u64,
    /// Files the writer renamed and kept while running, not yet taken for the kept notice.
    kept: Vec<Kept>,
    /// Files the writer renamed and kept so far. Only grows, so a batch that renames a file announces it even when
    /// the window thread takes `kept` meanwhile.
    renamed: u64,
    /// The window and message a newly kept file is announced with.
    announce: Option<(isize, u32)>,
    /// An import or a restore passed its commit point and could not be finished (J2): no group file and no
    /// `userdata.json` is written in this run. Set and read under this lock, so no save is queued after it is set.
    frozen: bool,
}

impl Pending {
    /// Every save made so far is written, none is being written, and none was lost.
    fn written(&self) -> bool {
        self.files.is_empty() && !self.busy && !self.lost
    }

    /// A file renamed and kept, for the kept notice.
    fn keep(&mut self, k: Kept) {
        self.kept.push(k);
        self.renamed += 1;
    }

    /// `name` was written: the next flush forces it to disk.
    fn wrote(&mut self, name: &'static str) {
        self.writes += 1;
        self.unsynced.insert(name, self.writes);
    }
}

struct Shared {
    /// The data folder, whose files a flush puts on disk.
    dir: PathBuf,
    /// A helper forcing files to disk is alive; at most one is.
    syncing: AtomicBool,
    pending: Mutex<Pending>,
    wake: Condvar,
    /// Signalled whenever the writer finishes a batch, and when an accepted change drops a queued save.
    written: Condvar,
}

/// What the store last saw in a group's file.
#[derive(Clone, Debug, PartialEq)]
enum Known {
    /// The file was last read, or written by the store, to hold this value.
    Value(Value),
    /// No file, set aside, or never loaded: a save writes without reading.
    Missing,
    /// The last sight was content that is not a usable value: not UTF-8, or refused by the group's decoder.
    Unusable,
    /// The load could not read it, and no check has read it since.
    Unread,
}

/// A group's file at start, for the startup notice; moved on by each accepted change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Startup {
    Loaded,
    Missing,
    /// Set aside at load under this name; the group runs its defaults.
    Kept(String),
    /// Unusable or unread at load, left under its own name; the group runs its defaults.
    InPlace,
    /// Set aside at load under this name, then a replacement was accepted; the group runs it.
    Recovered(String),
    /// Not loaded: an import or a restore waits to be finished (J2); the group runs its defaults.
    Pending,
}

/// The import journal in this run (design section 12, J2, J3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Journal {
    /// Not looked at yet: it is, under the files lock, before the first load, save or replacement.
    Unchecked,
    Clear,
    /// A committed run could not be finished: no group file is loaded or written in this run.
    Pending,
}

struct GroupFile {
    known: Known,
    startup: Startup,
    /// The value the program starts on: the load's (the default when the file did not decode), then each accepted
    /// one's. Only the cutoff reads it.
    start: Value,
    /// Values accepted from outside since the start: the generation a save is checked against
    /// ([`Store::save_unless_accepted_since`]).
    accepted: u64,
}

/// What the files lock guards.
struct Files {
    /// In `Group::ALL` order.
    groups: [GroupFile; 4],
    /// `userdata.json` at start, for the startup notice.
    user: Startup,
    /// The groups' links, set by [`Store::connect`]; `None` when nothing in this process applies settings.
    links: Option<Links>,
    journal: Journal,
    /// The journal found at start set the startup entry to this, which was not applied (J5c): the start notice says so.
    startup_untold: Option<bool>,
    /// The files the journal finished at start moved to their keep names, as `(holder, keep name)`: the start notice
    /// says so, once.
    kept_at_start: Vec<(Holder, String)>,
    /// The journal found at start finished an import or a restore, or found one settled: its clipboard history limits
    /// are never applied by a start, and the start notice says so (04's integration with PR 9).
    limits_untold: bool,
    /// The journal is [`Journal::Pending`] because its manifest is not of this build's form: left byte for byte, so
    /// nothing says a later start finishes it (review 4, G3).
    manifest_refused: bool,
}

impl Files {
    fn new() -> Files {
        Files {
            // Never loaded: a save writes without reading, as before.
            groups: Group::ALL.map(|g| GroupFile { known: Known::Missing, startup: Startup::Missing, start: Value::default_for(g), accepted: 0 }),
            user: Startup::Missing,
            links: None,
            journal: Journal::Unchecked,
            startup_untold: None,
            kept_at_start: Vec::new(),
            limits_untold: false,
            manifest_refused: false,
        }
    }

    fn group(&mut self, g: Group) -> &mut GroupFile {
        &mut self.groups[slot(g)]
    }
}

fn slot(g: Group) -> usize {
    Group::ALL.iter().position(|x| *x == g).unwrap_or(0)
}

/// What the program starts on, and what the startup notice says of each holder: one reading under the files lock.
pub struct Start {
    pub settings: Settings,
    pub clip: ClipSettings,
    pub actions: ActionSettings,
    pub prefs: Prefs,
    /// In `Group::ALL` order, then `userdata.json`.
    pub report: Vec<(Holder, Report)>,
}

/// A file the writer renamed and kept while running, for the kept notice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub holder: Holder,
    /// The name it is kept under.
    pub name: String,
    /// It was set aside without being read: it could not be read since start.
    pub unread: bool,
    /// The write right after the rename succeeded.
    pub saved: bool,
}

/// One snapshot's result in a batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Written,
    /// The file was renamed and kept, then written.
    KeptThenWritten,
    /// The file held a usable value the store had not seen: it was accepted, and this save dropped.
    Superseded,
    /// Kept to try again.
    Retry,
    /// Like Retry, but a handle may be blocking the replacement of userdata.json.
    UserDataBlocked,
}

/// What the load found.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Loaded,
    Missing,
    /// Did not decode, and was set aside under this name.
    Kept(String),
    /// Did not decode, and could not be set aside.
    Unusable,
    /// Could not be read.
    Unread,
}

/// After a failed write, the writer tries again after this long, doubling up to `RETRY_MAX`.
const RETRY_FIRST: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(60);

pub struct Store {
    dir: PathBuf,
    shared: Arc<Shared>,
    files: Arc<Mutex<Files>>,
    thread: Option<JoinHandle<()>>,
}

impl Store {
    /// Opens the data folder. Nothing in it is changed here: the import journal is looked at before the first load,
    /// save or replacement, which only the process that owns the folder makes (J3).
    pub fn open(dir: &Path) -> io::Result<Store> {
        std::fs::create_dir_all(dir)?;
        let shared = Arc::new(Shared {
            dir: dir.to_path_buf(),
            syncing: AtomicBool::new(false),
            pending: Mutex::new(Pending::default()),
            wake: Condvar::new(),
            written: Condvar::new(),
        });
        let files = Arc::new(Mutex::new(Files::new()));
        let (inner, held) = (shared.clone(), files.clone());
        let folder = dir.to_path_buf();
        let thread = std::thread::Builder::new().name("writer".into()).spawn(move || writer(&folder, &inner, &held, std::thread::sleep))?;
        Ok(Store { dir: dir.to_path_buf(), shared, files, thread: Some(thread) })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// 01's settings, `settings.json`, with D5's ranges.
    pub fn load_settings(&self) -> Settings {
        self.journal_first();
        launcher_of(load_group(&self.dir, &self.files, Group::Launcher))
    }

    pub fn load_user_data(&self) -> UserData {
        {
            let mut f = lock(&self.files);
            if ensure(&self.dir, &mut f, &self.shared) == Journal::Pending {
                f.user = Startup::Pending;
                return UserData::default();
            }
        }
        let (value, outcome) = load(&self.dir.join(USER_DATA_FILE), |b| {
            let text = std::str::from_utf8(b).map_err(|_| Refused::Unreadable)?;
            decode_user_data(text).map_err(|e| match e {
                LoadError::Unreadable => Refused::Unreadable,
                LoadError::Version(v) => Refused::Version(v),
            })
        });
        if matches!(outcome, Outcome::Unusable | Outcome::Unread) {
            if let Ok(mut p) = self.shared.pending.lock() {
                p.protect.insert(USER_DATA_FILE);
            }
        }
        lock(&self.files).user = startup_of(outcome);
        value.unwrap_or_default()
    }

    /// The clipboard history's settings, `clipboard.json` (02's REQ-297), checked by 02's own decoder.
    pub fn load_clip_settings(&self) -> ClipSettings {
        self.journal_first();
        clip_of(load_group(&self.dir, &self.files, Group::Clipboard))
    }

    /// 03's settings, `actions.json` (spec 2.8), checked by 03's own decoder.
    pub fn load_action_settings(&self) -> ActionSettings {
        self.journal_first();
        actions_of(load_group(&self.dir, &self.files, Group::Actions))
    }

    /// 04's settings, `preferences.json` (spec 2.9).
    pub fn load_prefs(&self) -> Prefs {
        self.journal_first();
        prefs_of(load_group(&self.dir, &self.files, Group::Preferences))
    }

    /// Saves 01's settings through the save boundary; a value it refuses is logged and not saved.
    pub fn save_settings(&self, s: &Settings) {
        let _ = self.save(Value::Launcher(s.clone()));
    }

    pub fn save_user_data(&self, u: &UserData) {
        self.write(USER_DATA_FILE, Snapshot::UserData(u.clone()));
    }

    /// Saves a group. The save boundary: a value whose text the group's own decoder would refuse is not saved, the
    /// refusal is logged, and a save already queued for the group stays.
    pub fn save(&self, v: Value) -> Result<(), Refused> {
        queue_save(&self.shared, v)
    }

    /// How many values of group `g` were accepted from outside so far: the generation a save of a merged value is
    /// checked against.
    pub fn accepted(&self, g: Group) -> u64 {
        accepted_of(&self.files, g)
    }

    /// Saves `v` through the save boundary unless a value of its group was accepted since `seen` (04-preferences'
    /// REQ-406): the check and the queueing run under the files lock, the lock `accept` runs under, so an outside
    /// edit accepted between the caller's read and this save is never overwritten by it.
    pub fn save_unless_accepted_since(&self, v: Value, seen: u64) -> Result<(), SaveRefusal> {
        save_unless_accepted_since(&self.files, &self.shared, v, seen)
    }

    /// The links accepted changes are delivered to. Called before the watches start.
    pub fn connect(&self, links: Links) {
        lock(&self.files).links = Some(links);
    }

    /// The check the group watches run.
    pub fn checker(&self) -> Checker {
        Checker { dir: self.dir.clone(), files: self.files.clone(), shared: self.shared.clone() }
    }

    /// Once, at start, after the start checks: each group's start value and what the startup notice says of it, from
    /// one hold of the files lock. A value accepted before it is in the result, and is taken off its link so it is
    /// not applied a second time; a value accepted after it reaches the program through its link.
    pub fn cutoff(&self) -> Start {
        cutoff(&self.files)
    }

    /// From now on a newly kept file is announced to `hwnd` with `msg`; one kept already is announced at once.
    pub fn announce_to(&self, hwnd: HWND, msg: u32) {
        let waiting = match self.shared.pending.lock() {
            Ok(mut p) => {
                p.announce = Some((hwnd.0 as isize, msg));
                !p.kept.is_empty()
            }
            Err(_) => false,
        };
        if waiting {
            post(Some((hwnd.0 as isize, msg)));
        }
    }

    /// The files kept since the last call, in the order they were renamed.
    pub fn take_kept(&self) -> Vec<Kept> {
        self.shared.pending.lock().map(|mut p| std::mem::take(&mut p.kept)).unwrap_or_default()
    }

    /// Waits until every save made so far is on disk, at most `within`; see [`Flusher::flush`].
    pub fn flush(&self, within: Duration) -> bool {
        self.flusher().flush(within)
    }

    /// A handle that flushes this store from any thread.
    pub fn flusher(&self) -> Flusher {
        Flusher(self.shared.clone())
    }

    /// The import journal, looked at before a load (J2, J3): see [`ensure`].
    fn journal_first(&self) {
        ensure(&self.dir, &mut lock(&self.files), &self.shared);
    }

    /// Removes a finished journal once what became of its startup entry is told (J5): after the notice of an import
    /// or a restore whose [`Committed::autostart`] is `Some`, or of [`ReplaceError::Earlier`], and after the start
    /// notice. Only a manifest whose files are all in place goes ([`journal::close`]); none is no error. Whether
    /// nothing is left for a later close (PR 10's fix round 4, G2 A): `false` when the manifest could not be removed,
    /// and the caller tries again later. A frozen journal is not this close's: the replacement refuses by itself.
    pub fn close_journal(&self) -> bool {
        close_journal(&self.dir, &self.files)
    }

    /// PR 10's L1 (fix round 3): the run's journal closed only once everything saved so far is on disk, the clipboard
    /// limits its last step saved among it: the store's own flush, at most `within`, then [`Self::close_journal`].
    /// Whether the manifest is gone: the flush confirmed and the removal succeeded (G2 A). Not confirmed or not
    /// removed: the manifest stays, and the next start says that the limits may not have been applied
    /// (`Report::LimitsNotApplied`); a later call can close it once the bytes are there and the file is free.
    pub fn close_journal_on_disk(&self, within: Duration) -> bool {
        close_journal_on_disk(&self.dir, &self.files, &self.shared, within)
    }

    /// Replaces groups, and `userdata.json` when given, all or nothing (REQ-434, REQ-435, SAFE-405), through the
    /// journal, under the files lock so no batch or check runs meanwhile. `expect`: the generations the caller's values
    /// were taken at; a group accepted from outside since then refuses the replacement (`Stale`). Each value passes the
    /// save boundary first. A file that could not be used or read since start is kept under another name by the
    /// journal after its commit, as a save keeps it (J1). Once finished, each group is taken as a value from outside:
    /// the store knows it, the generation a settings page saves against moves on, the group's queued save is dropped,
    /// and the value goes to its link, the path a hand edit of the file takes. A queued save of `userdata.json` is
    /// dropped: `user` replaces it. Committed and not finished: nothing is saved in this run (J2).
    pub fn replace(&self, r: Replacement<'_>, set_autostart: &mut dyn FnMut(Intent) -> bool) -> Result<Committed, ReplaceError> {
        replace(&self.dir, &self.files, &self.shared, r, set_autostart)
    }

    pub fn replace_with_shot(&self, r: Replacement<'_>, text: String, set_autostart: &mut dyn FnMut(Intent) -> bool) -> Result<Committed, ReplaceError> {
        replace_files(&self.dir, &self.files, &self.shared, r, Some(text), set_autostart)
    }

    pub fn save_shot(&self, text: &str) -> io::Result<()> {
        let mut files = lock(&self.files);
        if ensure(&self.dir, &mut files, &self.shared) == Journal::Pending || self.shared.pending.lock().is_ok_and(|p| p.frozen) {
            return Err(io::Error::other("import pending"));
        }
        write_replace(&self.dir.join("screenshot.json"), text)
    }

    fn write(&self, name: &'static str, snapshot: Snapshot) {
        if let Ok(mut p) = self.shared.pending.lock() {
            if p.frozen {
                log(&format!("{name} not saved: an import waits to be finished at the next start"));
                return;
            }
            p.files.insert(name, snapshot);
            self.shared.wake.notify_one();
        }
    }
}

impl Drop for Store {
    /// Finishes every pending write, trying a failed one once more.
    fn drop(&mut self) {
        if let Ok(mut p) = self.shared.pending.lock() {
            p.stop = true;
            self.shared.wake.notify_one();
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// What a group watch runs when its file changes, and what each start check runs: compares the file with what the
/// store last read or wrote in it, under the files lock.
#[derive(Clone)]
pub struct Checker {
    dir: PathBuf,
    files: Arc<Mutex<Files>>,
    shared: Arc<Shared>,
}

impl Checker {
    /// Reads the group's file once. No file, or the value the store last read or wrote: nothing. Another value: it is
    /// accepted (delivered to the group's link, and the group's queued save dropped). Content that cannot be used is
    /// left where it is and remembered, so the next save keeps it under another name before writing; `Err` says why.
    /// A read error says nothing about the content and changes nothing.
    pub fn check(&self, g: Group) -> Result<(), String> {
        let mut f = lock(&self.files);
        check_locked(&self.dir, &mut f, &self.shared, g)
    }

    /// The check, unless it would have to wait for the files lock (`None`).
    #[cfg(test)]
    fn try_check(&self, g: Group) -> Option<Result<(), String>> {
        let mut f = match self.files.try_lock() {
            Ok(f) => f,
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return None,
        };
        Some(check_locked(&self.dir, &mut f, &self.shared, g))
    }
}

/// The files lock; a panic that poisoned it left the data it guards whole, since nothing it guards is changed
/// half-way.
fn lock(files: &Mutex<Files>) -> MutexGuard<'_, Files> {
    files.lock().unwrap_or_else(|p| p.into_inner())
}

enum Read {
    Missing,
    Failed(io::Error),
    Bytes(Vec<u8>),
}

fn read(path: &Path) -> Read {
    match std::fs::read(path) {
        Ok(b) => Read::Bytes(b),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Read::Missing,
        Err(e) => Read::Failed(e),
    }
}

fn check_locked(dir: &Path, f: &mut Files, shared: &Shared, g: Group) -> Result<(), String> {
    if f.journal == Journal::Pending {
        // The files may be half the old run's and half the new: none is taken in this run (J2).
        return Ok(());
    }
    match read(&dir.join(g.file())) {
        Read::Missing => Ok(()),
        Read::Failed(e) => Err(e.to_string()),
        Read::Bytes(b) => match groups::decode_bytes(g, &b) {
            Err(e) => {
                f.group(g).known = Known::Unusable;
                Err(format!("{e:?}"))
            }
            Ok(v) if f.group(g).known == Known::Value(v.clone()) => Ok(()),
            Ok(v) => {
                accept(f, shared, g, v);
                Ok(())
            }
        },
    }
}

/// A value from outside, under the files lock: the store now knows it, the group starts on it if start has not been
/// cut off yet, the group's queued save (asked before this, so older than the file) is dropped, and the value goes
/// to the group's link. Nothing is queued.
fn accept(f: &mut Files, shared: &Shared, g: Group, v: Value) {
    let gf = f.group(g);
    gf.known = Known::Value(v.clone());
    gf.start = v.clone();
    gf.accepted += 1;
    gf.startup = match std::mem::replace(&mut gf.startup, Startup::Loaded) {
        Startup::InPlace => Startup::Loaded,
        Startup::Kept(name) => Startup::Recovered(name),
        other => other,
    };
    if let Ok(mut p) = shared.pending.lock() {
        if p.files.remove(g.file()).is_some() {
            // A flush may wait for exactly that save: it looks again, and returns once nothing else waits.
            shared.written.notify_all();
        }
    }
    if let Some(links) = &f.links {
        links.deliver(v);
    }
}

/// What [`Store::replace`] writes.
pub struct Replacement<'a> {
    pub values: Vec<Value>,
    pub user: Option<&'a UserData>,
    pub autostart: Option<Intent>,
    pub expect: Vec<(Group, u64)>,
}

/// The journal looked at, once, under the files lock (J2, J3): a committed run is finished before anything is loaded
/// or written; one that cannot be finished freezes the store for this run.
fn ensure(dir: &Path, f: &mut Files, shared: &Shared) -> Journal {
    if f.journal != Journal::Unchecked {
        return f.journal;
    }
    let mut disk = FolderDisk::new(dir);
    f.journal = match journal::recover(&mut disk, &mut |n| log(&format!("import journal: {n}"))) {
        Ok(Recovered::Nothing) => Journal::Clear,
        Ok(Recovered::Refused(why)) => {
            // J2, J4: it may stand for a committed run this build cannot finish; nothing of it is touched, and nothing
            // is loaded or saved over the files it may name.
            log(&format!("import journal: a manifest that is not of this build's form is in the data folder ({why}); left as it is, nothing is loaded or saved in this run"));
            freeze(shared);
            f.manifest_refused = true;
            Journal::Pending
        }
        Ok(Recovered::Finished { files, kept, startup }) => {
            log(&format!("import journal: finished at start: {files:?}; kept {kept:?}; startup entry: {startup:?}"));
            // J5c: a start never applies the entry; the start notice tells, then the journal is closed.
            if let journal::Startup::NotApplied(on) = startup {
                f.startup_untold = Some(on);
            }
            // A start never applies the clipboard limits either, and cannot tell whether they differed.
            f.limits_untold = true;
            // In the start notice with the startup warning, not as a kept-file announcement: the first drain of the
            // mailboxes would place that alone, over the warning (review 3, G1 2).
            f.kept_at_start.extend(kept.into_iter().map(|(name, keep)| (holder_of(&name), keep)));
            Journal::Clear
        }
        Err(e) => {
            log(&format!("import journal: a committed import could not be finished ({e}); nothing is loaded or saved in this run, and the next start tries again"));
            freeze(shared);
            Journal::Pending
        }
    };
    f.journal
}

fn holder_of(name: &str) -> Holder {
    Group::ALL.into_iter().find(|g| g.file() == name).map(Holder::Group).unwrap_or(Holder::UserData)
}

/// No group file and no `userdata.json` is written in this run from now on (J2).
fn freeze(shared: &Shared) {
    if let Ok(mut p) = shared.pending.lock() {
        p.frozen = true;
        p.files.clear();
        p.protect.clear();
        shared.written.notify_all();
    }
}

/// A name `name` is kept under that no file has yet, as the store's keeping names them.
fn keep_name(dir: &Path, name: &str) -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let mut n = 0;
    loop {
        let k = journal::keep_name_for(name, secs, n);
        if !dir.join(&k).exists() {
            return k;
        }
        n += 1;
    }
}

/// [`Store::replace`].
fn close_journal(dir: &Path, files: &Mutex<Files>) -> bool {
    let f = lock(files);
    if f.journal == Journal::Pending {
        return true;
    }
    match journal::close(&mut FolderDisk::new(dir)) {
        Ok(()) => true,
        Err(e) => {
            log(&format!("import journal: the finished manifest is not removed ({e}); it is tried again at the next backup flow, and the next start tells about it again"));
            false
        }
    }
}

fn close_journal_on_disk(dir: &Path, files: &Mutex<Files>, shared: &Arc<Shared>, within: Duration) -> bool {
    if !Flusher(shared.clone()).flush(within) {
        log("import journal: what the run saved is not confirmed on disk yet; its manifest stays");
        return false;
    }
    close_journal(dir, files)
}

fn replace(dir: &Path, files_lock: &Mutex<Files>, shared: &Shared, r: Replacement<'_>, set_autostart: &mut dyn FnMut(Intent) -> bool) -> Result<Committed, ReplaceError> {
    replace_files(dir, files_lock, shared, r, None, set_autostart)
}

fn replace_files(dir: &Path, files_lock: &Mutex<Files>, shared: &Shared, r: Replacement<'_>, shot: Option<String>, set_autostart: &mut dyn FnMut(Intent) -> bool) -> Result<Committed, ReplaceError> {
    let mut f = lock(files_lock);
    if ensure(dir, &mut f, shared) == Journal::Pending {
        // A refused manifest stays as it is: the operation names it rather than promising a later start.
        return Err(if f.manifest_refused { ReplaceError::InTheWay(journal::MANIFEST.to_string()) } else { ReplaceError::Pending });
    }
    // A new run starts only when no journal is there. One that is there now has its files in place (it would have
    // frozen the store otherwise) and was not closed: what became of its startup entry is told first.
    if dir.join(journal::MANIFEST).exists() || dir.join(journal::STAGING).exists() {
        match journal::recover(&mut FolderDisk::new(dir), &mut |n| log(&format!("import journal: {n}"))) {
            Ok(Recovered::Nothing | Recovered::Finished { startup: journal::Startup::Untouched, .. }) => {}
            Ok(Recovered::Finished { startup: journal::Startup::NotApplied(on), .. }) => return Err(ReplaceError::Earlier(on)),
            Ok(Recovered::Refused(_)) => return Err(ReplaceError::InTheWay(journal::MANIFEST.to_string())),
            Err(e) => {
                log(&format!("import journal: a committed import could not be finished ({e}); nothing is saved in this run"));
                freeze(shared);
                f.journal = Journal::Pending;
                return Err(ReplaceError::Pending);
            }
        }
    }
    for (g, seen) in &r.expect {
        if f.group(*g).accepted != *seen {
            return Err(ReplaceError::Stale);
        }
    }
    let mut checked = Vec::new();
    for v in r.values {
        let text = v.encode();
        let value = groups::decode(v.group(), &text).map_err(ReplaceError::Refused)?;
        checked.push((value, text));
    }
    let mut unread = Vec::new();
    let mut files: Vec<Entry> = Vec::new();
    for (v, text) in &checked {
        let name = v.group().file();
        let keep = match f.group(v.group()).known {
            Known::Unusable => Some(keep_name(dir, name)),
            Known::Unread => {
                unread.push(name.to_string());
                Some(keep_name(dir, name))
            }
            Known::Value(_) | Known::Missing => None,
        };
        files.push(Entry { name: name.to_string(), text: text.clone(), keep });
    }
    if let Some(u) = r.user {
        let protected = shared.pending.lock().map(|p| p.protect.contains(USER_DATA_FILE)).unwrap_or(false);
        if protected {
            unread.push(USER_DATA_FILE.to_string());
        }
        files.push(Entry { name: USER_DATA_FILE.to_string(), text: encode_user_data(u), keep: protected.then(|| keep_name(dir, USER_DATA_FILE)) });
    }
    if let Some(text) = shot {
        files.push(Entry { name: "screenshot.json".into(), text, keep: None });
    }
    let committed = journal::run(&mut FolderDisk::new(dir), &Plan { files, autostart: r.autostart }, set_autostart).map_err(|e| {
        log(&format!("import not written: {e:?}; nothing changed"));
        match e {
            NotRun::InTheWay(name) => ReplaceError::InTheWay(name),
            NotRun::Failed(e) => ReplaceError::NotWritten(e),
        }
    })?;
    if !committed.finished {
        log("import committed but not finished; nothing is saved in this run, and the next start finishes it");
        freeze(shared);
        f.journal = Journal::Pending;
        return Err(ReplaceError::Unfinished);
    }
    let mut announce = None;
    if let Ok(mut p) = shared.pending.lock() {
        if r.user.is_some() {
            p.files.remove(USER_DATA_FILE);
            p.protect.remove(USER_DATA_FILE);
        }
        if !committed.kept.is_empty() {
            announce = p.announce;
        }
        for (name, keep) in &committed.kept {
            log(&format!("{name} kept as {keep} by the import"));
            p.keep(Kept { holder: holder_of(name), name: keep.clone(), unread: unread.contains(name), saved: true });
        }
        shared.written.notify_all();
    }
    for (v, _) in checked {
        accept(&mut f, shared, v.group(), v);
    }
    drop(f);
    post(announce);
    Ok(committed)
}

/// Why [`Store::replace`] changed nothing.
#[derive(Debug)]
pub enum ReplaceError {
    /// A value the save boundary refuses.
    Refused(Refused),
    /// The journal did not reach its commit point.
    NotWritten(io::Error),
    /// Something of a journal's is in the data folder: this name. Nothing was written.
    InTheWay(String),
    /// A group was accepted from outside after the caller took its values. Nothing was written.
    Stale,
    /// Committed and not finished: the next start finishes it, and nothing is saved in this run (J2).
    Unfinished,
    /// An earlier import waits to be finished: nothing is written in this run.
    Pending,
    /// An earlier import or restore is finished, and the startup entry it set (this state) may not have been applied
    /// (J5c): nothing was written. Tell it, then [`Store::close_journal`]; a new attempt then runs.
    Earlier(bool),
}

/// Why a generation-checked save was not queued.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveRefusal {
    /// The save boundary refused the value.
    Refused(Refused),
    /// A value of the group was accepted from outside after the generation the caller saw; `now` is the generation
    /// as it stands.
    Stale { now: u64 },
}

fn accepted_of(files: &Mutex<Files>, g: Group) -> u64 {
    lock(files).group(g).accepted
}

fn save_unless_accepted_since(files: &Mutex<Files>, shared: &Shared, v: Value, seen: u64) -> Result<(), SaveRefusal> {
    let mut f = lock(files);
    let now = f.group(v.group()).accepted;
    if now != seen {
        return Err(SaveRefusal::Stale { now });
    }
    queue_save(shared, v).map_err(SaveRefusal::Refused)
}

/// The save boundary: the value's text must decode under the group's own decoder to be queued.
fn queue_save(shared: &Shared, v: Value) -> Result<(), Refused> {
    let g = v.group();
    let text = v.encode();
    let value = match groups::decode(g, &text) {
        Ok(value) => value,
        Err(e) => {
            log(&format!("{} not saved ({e:?}); the value is outside what the file may hold", g.file()));
            return Err(e);
        }
    };
    if let Ok(mut p) = shared.pending.lock() {
        if p.frozen {
            log(&format!("{} not saved: an import waits to be finished at the next start", g.file()));
            return Ok(());
        }
        p.files.insert(g.file(), Snapshot::Group(Checked { value, text }));
        shared.wake.notify_one();
    }
    Ok(())
}

/// A group's load: its file through the group's decoder, recorded as what the store knows and how the group starts.
fn load_group(dir: &Path, files: &Mutex<Files>, g: Group) -> Value {
    let mut f = lock(files);
    if f.journal == Journal::Pending {
        let gf = f.group(g);
        gf.startup = Startup::Pending;
        gf.start = Value::default_for(g);
        return Value::default_for(g);
    }
    let (value, outcome) = load(&dir.join(g.file()), |b| {
        groups::decode_bytes(g, b).inspect_err(|e| match g {
            Group::Launcher => {}
            Group::Clipboard => log(&format!("clipboard settings: {e:?}")),
            Group::Actions => log(&format!("action settings: {e:?}")),
            Group::Preferences => log(&format!("preferences: {e:?}")),
        })
    });
    let value = value.unwrap_or_else(|| Value::default_for(g));
    let gf = f.group(g);
    gf.known = match &outcome {
        Outcome::Loaded => Known::Value(value.clone()),
        Outcome::Missing | Outcome::Kept(_) => Known::Missing,
        Outcome::Unusable => Known::Unusable,
        Outcome::Unread => Known::Unread,
    };
    gf.startup = startup_of(outcome);
    gf.start = value.clone();
    value
}

fn startup_of(outcome: Outcome) -> Startup {
    match outcome {
        Outcome::Loaded => Startup::Loaded,
        Outcome::Missing => Startup::Missing,
        Outcome::Kept(name) => Startup::Kept(name),
        Outcome::Unusable | Outcome::Unread => Startup::InPlace,
    }
}

fn cutoff(files: &Mutex<Files>) -> Start {
    let mut f = lock(files);
    #[cfg(test)]
    between();
    if let Some(l) = &f.links {
        // Accepted before the cutoff, so already in the start values.
        let _ = (l.settings.take(), l.clip.take(), l.actions.take(), l.prefs.take());
    }
    let mut report = Vec::new();
    let pending = if f.manifest_refused { Report::ImportRefused } else { Report::ImportPending };
    for (g, gf) in Group::ALL.iter().zip(&f.groups) {
        let r = match &gf.startup {
            Startup::Loaded | Startup::Missing => None,
            Startup::Kept(name) => Some(Report::Defaults(name.clone())),
            Startup::InPlace => Some(Report::Defaults(g.file().to_string())),
            Startup::Recovered(name) => Some(Report::Recovered(name.clone())),
            Startup::Pending => Some(pending.clone()),
        };
        report.extend(r.map(|r| (Holder::Group(*g), r)));
    }
    match &f.user {
        Startup::Kept(name) => report.push((Holder::UserData, Report::Defaults(name.clone()))),
        Startup::InPlace => report.push((Holder::UserData, Report::Defaults(USER_DATA_FILE.to_string()))),
        Startup::Pending => report.push((Holder::UserData, pending.clone())),
        _ => {}
    }
    if let Some(on) = f.startup_untold {
        report.push((Holder::Group(Group::Preferences), Report::StartupNotApplied(on)));
    }
    if f.limits_untold {
        report.push((Holder::Group(Group::Clipboard), Report::LimitsNotApplied));
    }
    report.extend(std::mem::take(&mut f.kept_at_start).into_iter().map(|(h, name)| (h, Report::KeptByImport(name))));
    let [l, c, a, p] = &f.groups;
    Start {
        settings: launcher_of(l.start.clone()),
        clip: clip_of(c.start.clone()),
        actions: actions_of(a.start.clone()),
        prefs: prefs_of(p.start.clone()),
        report,
    }
}

// Each group's slot only ever holds that group's value: it is set from the group's own decoder. The defaults stand
// in for a mismatch that cannot happen.
fn launcher_of(v: Value) -> Settings {
    match v {
        Value::Launcher(s) => s,
        _ => Settings::default(),
    }
}

fn clip_of(v: Value) -> ClipSettings {
    match v {
        Value::Clipboard(c) => c,
        _ => ClipSettings::default(),
    }
}

fn actions_of(v: Value) -> ActionSettings {
    match v {
        Value::Actions(a) => a,
        _ => ActionSettings::default(),
    }
}

fn prefs_of(v: Value) -> Prefs {
    match v {
        Value::Preferences(p) => p,
        _ => Prefs::default(),
    }
}

#[cfg(test)]
thread_local! {
    /// Tests only: run once on this thread while the files lock is held, by the next batch or last try after it took
    /// its snapshots, or by the next cutoff.
    static BETWEEN: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn between() {
    if let Some(hook) = BETWEEN.with(|b| b.borrow_mut().take()) {
        hook();
    }
}

#[cfg(test)]
thread_local! {
    /// Tests only: every announcement this thread's batches decided, whether or not a window was there to get it.
    static POSTED: std::cell::RefCell<Vec<(isize, u32)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Posts the kept-file announcement, when a window asked for it.
fn post(to: Option<(isize, u32)>) {
    #[cfg(test)]
    if let Some(to) = to {
        POSTED.with(|p| p.borrow_mut().push(to));
    }
    if let Some((hwnd, msg)) = to.filter(|(h, _)| *h != 0) {
        // SAFETY: posting to a window of this process.
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd as *mut _)), msg, WPARAM(0), LPARAM(0));
        }
    }
}

/// Flushes a store from another thread: an action that ends the Windows session waits for the data first (03).
#[derive(Clone)]
pub struct Flusher(Arc<Shared>);

impl Flusher {
    /// Waits until every save made so far is on disk, at most `within`; whether it is. A writer waiting to try a
    /// failed write again tries at once. Once nothing waits, the files this run wrote since they were last forced
    /// are forced to disk, out of the system's cache; with none, nothing is opened. An error forcing one of them, or
    /// the deadline (fixed at the start) passing before they are forced, is a failed flush. A save that a stopped
    /// writer could not write fails every flush after it.
    ///
    /// The folder is not forced: forcing the renamed file is what the operator's decision asked for, sign out,
    /// restart and shut down then go through Windows' orderly shutdown, and a folder cannot be forced on every file
    /// system and share. Nothing optional sits between the files' result and the answer.
    pub fn flush(&self, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        let shared = &self.0;
        let Ok(mut p) = shared.pending.lock() else { return false };
        if !p.written() {
            p.hurry = true;
            shared.wake.notify_one();
            let left = deadline.saturating_duration_since(Instant::now());
            match shared.written.wait_timeout_while(p, left, |p| !p.lost && (!p.files.is_empty() || p.busy)) {
                Ok((g, _)) if g.written() => p = g,
                _ => return false,
            }
        }
        let unsynced = p.unsynced.clone();
        drop(p);
        if unsynced.is_empty() {
            return Instant::now() <= deadline;
        }
        if !on_disk(shared, unsynced.keys().copied().collect(), deadline) {
            return false;
        }
        // Forced: what was not written again meanwhile is on disk.
        if let Ok(mut p) = shared.pending.lock() {
            p.unsynced.retain(|name, n| unsynced.get(name) != Some(n));
        }
        true
    }
}

/// Forces `names` to disk on a helper thread, so a slow disk costs the caller at most until `deadline`. At most one
/// helper is alive: while an earlier one is stuck in the file system, this fails at once instead of starting another.
fn on_disk(shared: &Arc<Shared>, names: Vec<&'static str>, deadline: Instant) -> bool {
    if shared.syncing.swap(true, Ordering::AcqRel) {
        log("data not forced to disk: an earlier attempt is still running");
        return false;
    }
    let (done, outcome) = mpsc::channel();
    let helper = shared.clone();
    let spawned = std::thread::Builder::new().name("sync".into()).spawn(move || {
        let forced = guarded("sync", || sync_files(&helper.dir, &names)).unwrap_or_else(|| Err(io::Error::other("the sync panicked")));
        let finished = Instant::now();
        helper.syncing.store(false, Ordering::Release);
        let _ = done.send((forced, finished));
    });
    if spawned.is_err() {
        shared.syncing.store(false, Ordering::Release);
        log("data not forced to disk: no thread for it");
        return false;
    }
    match outcome.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok((forced, finished)) => in_time(forced, finished, deadline),
        Err(_) => {
            log("data not forced to disk in time");
            false
        }
    }
}

/// Whether a force counts: it succeeded, and finished by the deadline.
fn in_time(forced: io::Result<()>, finished: Instant, deadline: Instant) -> bool {
    match forced {
        Ok(()) if finished <= deadline => true,
        Ok(()) => {
            log("data forced to disk after the deadline");
            false
        }
        Err(e) => {
            log(&format!("data not forced to disk: {:?}", e.kind()));
            false
        }
    }
}

/// Forces each of `names`, which this run wrote, to disk, and nothing else: an error on any is a failed force.
fn sync_files(dir: &Path, names: &[&'static str]) -> io::Result<()> {
    for name in names {
        std::fs::OpenOptions::new().write(true).open(dir.join(name))?.sync_all()?;
    }
    Ok(())
}

/// Writes one file; a protected file is set aside first. Also returns the name it was set aside under, even when the
/// write after the rename failed.
fn write_one(dir: &Path, name: &str, text: &str, protected: bool) -> (Option<String>, io::Result<()>) {
    let path = dir.join(name);
    let mut kept = None;
    if protected && path.exists() {
        let aside = set_aside(&path);
        if aside == path {
            return (None, Err(io::Error::other("the unreadable file could not be set aside")));
        }
        log(&format!("{} was set aside as {} before the first save", path.display(), aside.display()));
        kept = aside.file_name().map(|n| n.to_string_lossy().into_owned());
    }
    (kept, write_replace(&path, text))
}

/// Writes a group's snapshot over a file the store knows, or knows to be missing.
fn write_group(dir: &Path, f: &mut Files, g: Group, s: &Checked) -> Step {
    match write_replace(&dir.join(g.file()), &s.text) {
        Ok(()) => {
            f.group(g).known = Known::Value(s.value.clone());
            Step::Written
        }
        Err(e) => {
            log(&format!("write {} failed: {e}; kept to try again", g.file()));
            Step::Retry
        }
    }
}

/// Renames the group's file and keeps it, then writes the snapshot; the kept file is recorded for the notice, saying
/// whether that write succeeded.
fn keep_then_write(dir: &Path, f: &mut Files, shared: &Shared, g: Group, s: &Checked, unread: bool) -> Step {
    let path = dir.join(g.file());
    let aside = set_aside(&path);
    if aside == path {
        log(&format!("{} could not be set aside; the save waits", path.display()));
        return Step::Retry;
    }
    let why = if unread { "could not be read since start" } else { "could not be used" };
    log(&format!("{} {why}; kept as {} before the save", path.display(), aside.display()));
    f.group(g).known = Known::Missing;
    let wrote = write_group(dir, f, g, s);
    let name = aside.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if let Ok(mut p) = shared.pending.lock() {
        p.keep(Kept { holder: Holder::Group(g), name, unread, saved: wrote == Step::Written });
    }
    match wrote {
        Step::Written => Step::KeptThenWritten,
        other => other,
    }
}

/// One group snapshot, under the files lock. A file the store knows, or knows to be missing, is written without
/// being read. One whose last sight was not a usable value is read once: missing, it is written; usable, the file
/// wins and the save is dropped; unusable, it is kept under another name and then written; a read error waits for
/// the retry, except for a file that could not be read since start, which is set aside unread, as before.
fn step(dir: &Path, f: &mut Files, shared: &Shared, g: Group, s: &Checked) -> Step {
    let unread = match f.group(g).known {
        Known::Value(_) | Known::Missing => return write_group(dir, f, g, s),
        Known::Unusable => false,
        Known::Unread => true,
    };
    match read(&dir.join(g.file())) {
        Read::Missing => write_group(dir, f, g, s),
        Read::Bytes(b) => match groups::decode_bytes(g, &b) {
            Ok(v) => {
                log(&format!("{} holds usable settings again; they apply, and this save is dropped", g.file()));
                accept(f, shared, g, v);
                Step::Superseded
            }
            Err(_) => keep_then_write(dir, f, shared, g, s, false),
        },
        Read::Failed(_) if unread => keep_then_write(dir, f, shared, g, s, true),
        Read::Failed(e) => {
            log(&format!("read {} failed: {e}; the save waits", g.file()));
            Step::Retry
        }
    }
}

/// One snapshot through its path: a group through [`step`], `userdata.json` as before. One file is one job: a panic
/// while writing it counts as a failed write, kept to try again.
fn run_one(dir: &Path, f: &mut Files, shared: &Shared, name: &'static str, snapshot: &Snapshot, protected: bool) -> Step {
    let done = guarded("write", || match snapshot {
        Snapshot::Group(c) => step(dir, f, shared, c.value.group(), c),
        Snapshot::UserData(_) => {
            let (kept, wrote) = write_one(dir, name, &snapshot.encode(), protected);
            if let Some(name) = kept {
                if let Ok(mut p) = shared.pending.lock() {
                    p.keep(Kept { holder: Holder::UserData, name, unread: true, saved: wrote.is_ok() });
                }
            }
            match wrote {
                Ok(()) => Step::Written,
                Err(e) => {
                    log(&format!("write {name} failed: {e}; kept to try again"));
                    // Replacing a file opened without delete sharing can give ERROR_ACCESS_DENIED
                    // as well as ERROR_SHARING_VIOLATION or ERROR_LOCK_VIOLATION.
                    if matches!(e.raw_os_error(), Some(5 | 32 | 33)) {
                        Step::UserDataBlocked
                    } else {
                        Step::Retry
                    }
                }
            }
        }
    });
    done.unwrap_or(Step::Retry)
}

/// What one batch did.
struct Round {
    /// Each snapshot's result.
    steps: Vec<(&'static str, Step)>,
    failed: bool,
    stop: bool,
}

/// One batch. The files lock is held from taking the batch until its failures are queued again, so a check cannot
/// accept a change between a save being taken and written.
fn batch(dir: &Path, shared: &Shared, files: &Mutex<Files>) -> Round {
    let mut f = lock(files);
    let Ok(mut p) = shared.pending.lock() else { return Round { steps: Vec::new(), failed: false, stop: true } };
    p.busy = true;
    p.hurry = false;
    let (taken, protect, stop, renamed_before) = (std::mem::take(&mut p.files), p.protect.clone(), p.stop, p.renamed);
    drop(p);
    #[cfg(test)]
    between();
    // G1-1: no group file is written before the journal is looked at, nor while a committed one is unfinished (J2).
    // An empty batch (a store opened and dropped by a second start) looks at nothing (J3).
    let taken = if !taken.is_empty() && ensure(dir, &mut f, shared) == Journal::Pending { refuse_batch(taken) } else { taken };
    let mut steps = Vec::new();
    let mut failed = Vec::new();
    for (name, snapshot) in taken {
        let done = run_one(dir, &mut f, shared, name, &snapshot, protect.contains(name));
        match done {
            Step::Written | Step::KeptThenWritten => {
                if let Ok(mut p) = shared.pending.lock() {
                    p.protect.remove(name);
                    p.wrote(name);
                }
            }
            Step::Superseded => {}
            Step::Retry | Step::UserDataBlocked => failed.push((name, snapshot)),
        }
        steps.push((name, done));
    }
    let last_try = stop && !failed.is_empty();
    let mut announce = None;
    if let Ok(mut p) = shared.pending.lock() {
        for (name, snapshot) in failed.iter().cloned() {
            // A newer snapshot saved meanwhile wins.
            p.files.entry(name).or_insert(snapshot);
        }
        // At shutdown with a failed write, the writer is still busy: the last try comes next.
        if !last_try {
            p.busy = false;
            shared.written.notify_all();
        }
        if p.renamed > renamed_before {
            announce = p.announce;
        }
    }
    drop(f);
    post(announce);
    Round { steps, failed: !failed.is_empty(), stop }
}

/// A batch taken while the journal waits to be finished: dropped, as the freeze drops what was queued (J2).
fn refuse_batch(taken: BTreeMap<&'static str, Snapshot>) -> BTreeMap<&'static str, Snapshot> {
    for name in taken.keys() {
        log(&format!("{name} not saved: an import waits to be finished at the next start"));
    }
    BTreeMap::new()
}

/// At shutdown, after a batch with a failed write: one more try of whatever is still pending, still busy, so no flush
/// sees the writer idle. A save that fails now is lost.
fn last_try(dir: &Path, shared: &Shared, files: &Mutex<Files>) -> Vec<(&'static str, Step)> {
    let mut f = lock(files);
    let (last, protect, renamed_before) =
        shared.pending.lock().map(|mut p| (std::mem::take(&mut p.files), p.protect.clone(), p.renamed)).unwrap_or_default();
    #[cfg(test)]
    between();
    let last = if !last.is_empty() && ensure(dir, &mut f, shared) == Journal::Pending { refuse_batch(last) } else { last };
    let mut lost = false;
    let mut wrote = Vec::new();
    let mut steps = Vec::new();
    for (name, snapshot) in last {
        let done = run_one(dir, &mut f, shared, name, &snapshot, protect.contains(name));
        match done {
            Step::Written | Step::KeptThenWritten => wrote.push(name),
            Step::Superseded => {}
            Step::Retry | Step::UserDataBlocked => {
                log(&format!("write {name} failed at shutdown; the change is lost"));
                lost = true;
            }
        }
        steps.push((name, done));
    }
    let mut announce = None;
    if let Ok(mut p) = shared.pending.lock() {
        for name in wrote {
            p.wrote(name);
        }
        p.lost |= lost;
        p.busy = false;
        shared.written.notify_all();
        if p.renamed > renamed_before {
            announce = p.announce;
        }
    }
    drop(f);
    post(announce);
    steps
}

fn writer(dir: &Path, shared: &Shared, files: &Mutex<Files>, shutdown_wait: impl FnOnce(Duration)) {
    let mut retry: Option<Duration> = None;
    loop {
        {
            // Waits without the files lock: the lock order is files, then pending.
            let Ok(mut p) = shared.pending.lock() else { return };
            while p.files.is_empty() && !p.stop {
                p = match shared.wake.wait(p) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
        }
        let round = batch(dir, shared, files);
        if round.stop {
            if round.failed {
                // Give a short-lived handle time to close outside both locks. Never delay a group's last try.
                if round.steps.contains(&(USER_DATA_FILE, Step::UserDataBlocked)) && !round.steps.iter().any(|&(_, step)| step == Step::Retry) {
                    shutdown_wait(Duration::from_millis(50));
                }
                last_try(dir, shared, files);
            }
            return;
        }
        if !round.failed {
            retry = None;
        } else {
            let wait = retry.map_or(RETRY_FIRST, |r| (r * 2).min(RETRY_MAX));
            retry = Some(wait);
            if let Ok(p) = shared.pending.lock() {
                // Wakes early only to stop or for a flush; a save made meanwhile is written with the retry.
                let _ = shared.wake.wait_timeout_while(p, wait, |p| !p.stop && !p.hurry);
            }
        }
    }
}

/// The stored value when the file decodes, and what the load found. A file that does not decode is set aside under
/// another name when it can be; one that cannot be read is left as it is.
fn load<T>(path: &Path, decode: impl Fn(&[u8]) -> Result<T, Refused>) -> (Option<T>, Outcome) {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (None, Outcome::Missing),
        Err(e) => {
            log(&format!("read {} failed: {e}; starting from defaults; the file is kept", path.display()));
            return (None, Outcome::Unread);
        }
    };
    match decode(&bytes) {
        Ok(v) => (Some(v), Outcome::Loaded),
        Err(why) => {
            let aside = set_aside(path);
            if aside == path {
                log(&format!("{} could not be used ({why:?}) nor set aside yet; starting from defaults", path.display()));
                return (None, Outcome::Unusable);
            }
            log(&format!("{} could not be used ({why:?}); kept as {}; starting from defaults", path.display(), aside.display()));
            let name = aside.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            (None, Outcome::Kept(name))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(syncing: bool) -> Arc<Shared> {
        Arc::new(Shared {
            dir: std::env::temp_dir().join("ft-no-such-data-folder"),
            syncing: AtomicBool::new(syncing),
            pending: Mutex::new(Pending::default()),
            wake: Condvar::new(),
            written: Condvar::new(),
        })
    }

    /// Review B6: with nothing this run wrote, nothing is opened, not even a folder that does not exist.
    #[test]
    fn nothing_written_forces_nothing() {
        let dir = std::env::temp_dir().join("ft-no-such-data-folder");
        assert!(sync_files(&dir, &[]).is_ok());
        assert!(Flusher(store(false)).flush(Duration::from_secs(1)), "a clean store flushes at once");
    }

    /// Only the files named are forced, strictly: a written file forces; one that is gone fails the force. The folder
    /// is never opened: a folder that does not exist does not matter when no file is named in it.
    #[test]
    fn only_the_written_files_are_forced_strictly() {
        let dir = std::env::temp_dir().join(format!("ft-sync-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(USER_DATA_FILE), "{}").unwrap();
        assert!(sync_files(&dir, &[USER_DATA_FILE]).is_ok());
        assert!(sync_files(&dir, &[USER_DATA_FILE, SETTINGS_FILE]).is_err(), "a written file that is gone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review B5: a force that finished after the deadline fails, however it went.
    #[test]
    fn a_force_after_the_deadline_fails() {
        let deadline = Instant::now();
        assert!(in_time(Ok(()), deadline, deadline));
        assert!(!in_time(Ok(()), deadline + Duration::from_millis(1), deadline));
        assert!(!in_time(Err(io::Error::other("x")), deadline, deadline));
    }

    /// Review B5: while an earlier helper is alive, a flush with files to force fails at once and starts no other.
    #[test]
    fn one_sync_helper_at_a_time() {
        let shared = store(true);
        let start = Instant::now();
        assert!(!on_disk(&shared, vec![USER_DATA_FILE], start + Duration::from_secs(5)));
        assert!(start.elapsed() < Duration::from_secs(1), "at once");
        assert!(shared.syncing.load(Ordering::Acquire), "the earlier helper's flag is left to it");
        shared.pending.lock().unwrap().wrote(USER_DATA_FILE);
        assert!(!Flusher(shared).flush(Duration::from_secs(5)));
    }

    /// The store's protocol, driven by hand: `batch()` and the checks on real files in a temporary folder, with no
    /// window and no watch. The threaded tests assert what holds on every schedule; none waits to win a race.
    mod protocol {
        use super::super::*;
        use std::os::windows::fs::OpenOptionsExt;
        use std::sync::atomic::AtomicUsize;

        use ft_win_common::files::temps;

        use ft_actions_core::registry::{Builtin, CONTENT, NAMED};
        use ft_common::summon::Hotkeys;
        use ft_launcher_core::catalog::EntryKey;
        use ft_prefs_core::prefs::{CommandHotkey, CommandHotkeys, CommandTarget};

        const FILE_SHARE_READ: u32 = 1;
        const FILE_SHARE_DELETE: u32 = 4;

        /// One store's state without its writer thread: the tests run each batch themselves.
        struct Hand {
            dir: PathBuf,
            shared: Arc<Shared>,
            files: Arc<Mutex<Files>>,
            links: Links,
        }

        impl Hand {
            fn new(name: &str) -> Hand {
                static N: AtomicUsize = AtomicUsize::new(0);
                let dir = std::env::temp_dir().join(format!("ft-store-{name}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();
                let shared = Arc::new(Shared {
                    dir: dir.clone(),
                    syncing: AtomicBool::new(false),
                    pending: Mutex::new(Pending::default()),
                    wake: Condvar::new(),
                    written: Condvar::new(),
                });
                let links = Links::new();
                let mut files = Files::new();
                files.links = Some(links.clone());
                Hand { dir, shared, files: Arc::new(Mutex::new(files)), links }
            }

            /// A store whose file of group `v.group()` the program wrote: `v` on disk, loaded.
            fn started(name: &str, v: &Value) -> Hand {
                let h = Hand::new(name);
                std::fs::write(h.path(v.group()), v.encode()).unwrap();
                assert_eq!(h.load(v.group()), *v);
                h
            }

            fn path(&self, g: Group) -> PathBuf {
                self.dir.join(g.file())
            }

            fn text(&self, g: Group) -> String {
                std::fs::read_to_string(self.path(g)).unwrap()
            }

            fn on_disk(&self, g: Group) -> Value {
                groups::decode(g, &self.text(g)).unwrap()
            }

            fn load(&self, g: Group) -> Value {
                load_group(&self.dir, &self.files, g)
            }

            fn save(&self, v: &Value) -> Result<(), Refused> {
                queue_save(&self.shared, v.clone())
            }

            fn save_user_data(&self, u: &UserData) {
                let mut p = self.shared.pending.lock().unwrap();
                p.files.insert(USER_DATA_FILE, Snapshot::UserData(u.clone()));
                self.shared.wake.notify_one();
            }

            fn checker(&self) -> Checker {
                Checker { dir: self.dir.clone(), files: self.files.clone(), shared: self.shared.clone() }
            }

            fn check(&self, g: Group) -> Result<(), String> {
                self.checker().check(g)
            }

            /// One batch by hand.
            fn round(&self) -> Vec<Step> {
                batch(&self.dir, &self.shared, &self.files).steps.into_iter().map(|(_, s)| s).collect()
            }

            /// One batch by hand, `hook` run while it holds the files lock after taking its snapshots.
            fn round_with(&self, hook: impl FnOnce() + 'static) -> Vec<Step> {
                BETWEEN.with(|b| *b.borrow_mut() = Some(Box::new(hook)));
                self.round()
            }

            /// Batches until nothing waits, or one fails.
            fn flush(&self) -> Vec<Step> {
                let mut out = Vec::new();
                while !self.shared.pending.lock().unwrap().files.is_empty() {
                    let round = batch(&self.dir, &self.shared, &self.files);
                    out.extend(round.steps.into_iter().map(|(_, s)| s));
                    if round.failed {
                        break;
                    }
                }
                out
            }

            fn link(&self, g: Group) -> Option<Value> {
                match g {
                    Group::Launcher => self.links.settings.take().map(Value::Launcher),
                    Group::Clipboard => self.links.clip.take().map(Value::Clipboard),
                    Group::Actions => self.links.actions.take().map(Value::Actions),
                    Group::Preferences => self.links.prefs.take().map(Value::Preferences),
                }
            }

            fn pending(&self, g: Group) -> Option<Value> {
                match self.shared.pending.lock().unwrap().files.get(g.file()) {
                    Some(Snapshot::Group(c)) => Some(c.value.clone()),
                    _ => None,
                }
            }

            fn known(&self, g: Group) -> Known {
                lock(&self.files).group(g).known.clone()
            }

            fn startup(&self, g: Group) -> Startup {
                lock(&self.files).group(g).startup.clone()
            }

            fn take_kept(&self) -> Vec<Kept> {
                std::mem::take(&mut self.shared.pending.lock().unwrap().kept)
            }

            fn cutoff(&self) -> Start {
                cutoff(&self.files)
            }

            fn flusher(&self) -> Flusher {
                Flusher(self.shared.clone())
            }

            /// The real writer loop on its own thread.
            fn spawn_writer(&self) -> JoinHandle<()> {
                let (dir, shared, files) = (self.dir.clone(), self.shared.clone(), self.files.clone());
                std::thread::spawn(move || writer(&dir, &shared, &files, std::thread::sleep))
            }

            /// Asks the writer to stop, as dropping a store does.
            fn stop(&self) {
                let mut p = self.shared.pending.lock().unwrap();
                p.stop = true;
                self.shared.wake.notify_one();
            }

            fn aside(&self) -> Vec<String> {
                let mut v: Vec<String> = std::fs::read_dir(&self.dir)
                    .unwrap()
                    .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
                    .filter(|n| n.contains(".unreadable-"))
                    .collect();
                v.sort();
                v
            }
        }

        impl Drop for Hand {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.dir);
            }
        }

        fn locked(path: &Path, share: u32) -> std::fs::File {
            std::fs::OpenOptions::new().read(true).share_mode(share).open(path).unwrap()
        }

        fn pinned(n: u16) -> Value {
            Value::Launcher(Settings { pinned_limit: n, ..Settings::default() })
        }

        fn settings(v: &Value) -> Settings {
            launcher_of(v.clone())
        }

        /// A value of group `g` for each `n` in 1 to 50, different for different `n`.
        fn val(g: Group, n: u16) -> Value {
            match g {
                Group::Launcher => pinned(n),
                Group::Clipboard => Value::Clipboard(ClipSettings { max_items: u32::from(n), ..ClipSettings::default() }),
                Group::Actions => {
                    let ids = NAMED.iter().map(|r| r.id).chain(CONTENT.iter().map(|r| r.id));
                    let disabled = ids.enumerate().filter(|(i, _)| u32::from(n) & (1 << i) != 0).filter_map(|(_, id)| Builtin::from_id(id)).collect();
                    Value::Actions(ActionSettings { disabled, ..ActionSettings::default() })
                }
                Group::Preferences => {
                    let hk = ft_common::summon::Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: 0x4C };
                    let target = CommandTarget::new(EntryKey::new(format!("item|{n}"))).unwrap();
                    Value::Preferences(Prefs { command_hotkeys: CommandHotkeys::new(vec![CommandHotkey { hotkey: hk, target }]).unwrap(), ..Prefs::default() })
                }
            }
        }

        /// A hand edit: the value, plus a field the program does not know, in its own layout.
        fn hand_text(v: &Value) -> String {
            let c = v.compact();
            let body = c.strip_prefix('{').expect("a value's text is a JSON object");
            format!("{{\"note\":\"hand\",{body}\n")
        }

        /// 01's apply path for a value from its link (app.rs `apply_settings`, with session.rs's `SettingsChanged`):
        /// a hotkey equal to the history's is refused and the old one stays; a save is asked only when the result
        /// differs from the session's settings.
        struct LauncherUi {
            session: Settings,
            keys: Hotkeys,
        }

        impl LauncherUi {
            fn at(s0: &Value) -> LauncherUi {
                let s0 = settings(s0);
                LauncherUi { keys: Hotkeys::new(s0.hotkey, ClipSettings::HOTKEY), session: s0 }
            }

            fn apply(&mut self, h: &Hand, v: Value) -> bool {
                let mut s = settings(&v);
                if self.keys.set_launcher(s.hotkey).is_err() {
                    s.hotkey = self.keys.launcher();
                }
                if self.session == s {
                    return false;
                }
                self.session = s;
                h.save(&Value::Launcher(self.session.clone())).expect("a value from the link passes the save boundary");
                true
            }

            fn take_and_apply(&mut self, h: &Hand) -> bool {
                match h.link(Group::Launcher) {
                    Some(v) => self.apply(h, v),
                    None => false,
                }
            }
        }

        // ------------------------------------------------------------------------------------------ the cases

        #[test]
        fn case1_the_program_writes_s_and_the_watch_wakes() {
            for g in Group::ALL {
                let h = Hand::started("case1", &val(g, 10));
                h.save(&val(g, 11)).unwrap();
                assert_eq!(h.flush(), vec![Step::Written]);
                h.check(g).unwrap();
                assert_eq!(h.link(g), None, "{g:?}: our own write is not a change from outside");
                assert_eq!(h.pending(g), None);
                assert_eq!(h.on_disk(g), val(g, 11));
            }
        }

        #[test]
        fn case2a_s1_then_s2_and_one_late_wake() {
            for g in Group::ALL {
                let h = Hand::started("case2a", &val(g, 10));
                h.save(&val(g, 11)).unwrap();
                h.flush();
                h.save(&val(g, 12)).unwrap();
                h.flush();
                h.check(g).unwrap();
                assert_eq!(h.link(g), None, "{g:?}");
                assert_eq!(h.on_disk(g), val(g, 12));
            }
        }

        #[test]
        fn case2b_the_watch_reads_s1_while_s2_is_queued() {
            let g = Group::Launcher;
            let h = Hand::started("case2b", &pinned(10));
            h.save(&pinned(11)).unwrap();
            h.flush();
            h.save(&pinned(12)).unwrap();
            h.check(g).unwrap();
            assert_eq!(h.link(g), None, "S1 is what the store wrote last");
            assert_eq!(h.pending(g), Some(pinned(12)), "S2 stays queued");
            assert_eq!(h.flush(), vec![Step::Written]);
            h.check(g).unwrap();
            assert_eq!(h.link(g), None);
            assert_eq!(h.on_disk(g), pinned(12));
        }

        /// The writer holds the files lock from taking S2 until it is written: a check started meanwhile waits and
        /// runs after the write, on a real thread.
        #[test]
        fn case2c_the_watch_reads_s1_while_the_writer_holds_s2() {
            let g = Group::Launcher;
            let h = Hand::started("case2c", &pinned(10));
            h.save(&pinned(11)).unwrap();
            h.flush();
            h.save(&pinned(12)).unwrap();
            let (checker, probe) = (h.checker(), h.checker());
            let watch = Arc::new(Mutex::new(None));
            let slot = watch.clone();
            let w = h.round_with(move || {
                assert!(probe.try_check(g).is_none(), "a check started now waits for the writer");
                *slot.lock().unwrap() = Some(std::thread::spawn(move || checker.check(g)));
            });
            assert_eq!(w, vec![Step::Written]);
            let t = watch.lock().unwrap().take().unwrap();
            t.join().unwrap().unwrap();
            assert_eq!(h.link(g), None, "the check saw S2, our own write");
            assert_eq!(h.on_disk(g), pinned(12));
        }

        /// Accepting a hand edit writes nothing; 01's apply save, asked because the value differs from the session's,
        /// rewrites the file in the program's layout, as before.
        #[test]
        fn case3_a_hand_edit_alone_is_applied_and_the_launchers_apply_save_rewrites_it_as_today() {
            let g = Group::Launcher;
            let h = Hand::started("case3", &pinned(10));
            let mut ui = LauncherUi::at(&pinned(10));
            let edit = hand_text(&pinned(20));
            std::fs::write(h.path(g), &edit).unwrap();
            h.check(g).unwrap();
            assert_eq!(h.flush(), Vec::<Step>::new(), "accepting queues nothing");
            assert_eq!(h.text(g), edit, "the user's layout and unknown field stay until a save is asked");
            assert!(ui.take_and_apply(&h), "20 differs from the session's 10: 01 asks a save");
            assert_eq!(h.flush(), vec![Step::Written]);
            assert_eq!(h.text(g), pinned(20).encode(), "in the program's layout");
            // The other groups have no apply save: their files stay as the user wrote them.
            for g in [Group::Clipboard, Group::Actions, Group::Preferences] {
                std::fs::write(h.path(g), val(g, 1).encode()).unwrap();
                h.load(g);
                let edit = hand_text(&val(g, 2));
                std::fs::write(h.path(g), &edit).unwrap();
                h.check(g).unwrap();
                assert_eq!(h.link(g), Some(val(g, 2)), "{g:?}");
                assert_eq!(h.flush(), Vec::<Step>::new());
                assert_eq!(h.text(g), edit, "{g:?}");
            }
        }

        #[test]
        fn case3b_a_hotkey_only_clash_is_refused_by_01_and_nothing_is_saved() {
            let g = Group::Launcher;
            let s0 = Value::Launcher(Settings::default());
            let h = Hand::started("case3b", &s0);
            let mut ui = LauncherUi::at(&s0);
            let clash = Value::Launcher(Settings { hotkey: ClipSettings::HOTKEY, ..Settings::default() });
            let edit = hand_text(&clash);
            std::fs::write(h.path(g), &edit).unwrap();
            h.check(g).unwrap();
            assert!(!ui.take_and_apply(&h), "refused, and equal to the session: no save");
            assert_eq!(ui.session.hotkey, Settings::default().hotkey, "memory keeps the old hotkey");
            assert_eq!(h.flush(), Vec::<Step>::new());
            assert_eq!(h.text(g), edit, "the file keeps the clashing hotkey as written");
            h.check(g).unwrap();
            assert_eq!(h.link(g), None, "the store knows the file: not delivered again");
        }

        #[test]
        fn case4a_two_hand_edits_before_the_ui_takes_the_first() {
            for g in Group::ALL {
                let h = Hand::started("case4a", &val(g, 10));
                std::fs::write(h.path(g), hand_text(&val(g, 20))).unwrap();
                h.check(g).unwrap();
                let h2 = hand_text(&val(g, 30));
                std::fs::write(h.path(g), &h2).unwrap();
                h.check(g).unwrap();
                assert_eq!(h.flush(), Vec::<Step>::new());
                assert_eq!(h.text(g), h2, "{g:?}: H2 as the user wrote it");
                assert_eq!(h.link(g), Some(val(g, 30)), "{g:?}: the link holds only the newest");
            }
        }

        #[test]
        fn case4d_two_hand_edits_that_return_to_the_session_value_save_nothing() {
            let g = Group::Launcher;
            let h = Hand::started("case4d", &pinned(10));
            let mut ui = LauncherUi::at(&pinned(10));
            std::fs::write(h.path(g), hand_text(&pinned(19))).unwrap();
            h.check(g).unwrap();
            let back = hand_text(&pinned(10));
            std::fs::write(h.path(g), &back).unwrap();
            h.check(g).unwrap();
            assert!(!ui.take_and_apply(&h), "equal to the session: 01 asks no save");
            assert_eq!(h.flush(), Vec::<Step>::new());
            assert_eq!(h.text(g), back, "the layout and unknown field survive");
        }

        #[test]
        fn case4b_the_ui_saves_h1_after_h2_was_accepted() {
            let g = Group::Launcher;
            let h = Hand::started("case4b", &pinned(10));
            let mut ui = LauncherUi::at(&pinned(10));
            std::fs::write(h.path(g), hand_text(&pinned(20))).unwrap();
            h.check(g).unwrap();
            let h1 = h.link(g).unwrap();
            std::fs::write(h.path(g), hand_text(&pinned(30))).unwrap();
            h.check(g).unwrap();
            assert!(ui.apply(&h, h1), "20 differs from the session's 10");
            assert_eq!(h.flush(), vec![Step::Written], "asked after the accept: written");
            h.check(g).unwrap();
            assert!(ui.take_and_apply(&h), "H2 still waited in the link");
            assert_eq!(ui.session, settings(&pinned(30)));
            assert_eq!(h.flush(), vec![Step::Written]);
            assert_eq!(h.on_disk(g), pinned(30));
            h.check(g).unwrap();
            assert_eq!(h.link(g), None);
        }

        #[test]
        fn case4c_a_save_of_h1_asked_before_h2_was_accepted_is_dropped() {
            let g = Group::Launcher;
            let h = Hand::started("case4c", &pinned(10));
            let mut ui = LauncherUi::at(&pinned(10));
            std::fs::write(h.path(g), hand_text(&pinned(20))).unwrap();
            h.check(g).unwrap();
            assert!(ui.take_and_apply(&h));
            let h2 = hand_text(&pinned(30));
            std::fs::write(h.path(g), &h2).unwrap();
            h.check(g).unwrap();
            assert_eq!(h.flush(), Vec::<Step>::new());
            assert_eq!(h.text(g), h2);
            assert_eq!(h.link(g), Some(pinned(30)));
        }

        /// 04-preferences' REQ-406 for the general page: a save checked against the generation it was read at is
        /// refused once an outside edit was accepted in between, and the fresh generation's save is written.
        #[test]
        fn case4d_a_save_from_a_stale_generation_is_refused_and_a_fresh_one_passes() {
            let g = Group::Preferences;
            let h = Hand::started("case4d", &val(g, 1));
            assert_eq!(accepted_of(&h.files, g), 0, "nothing accepted at start");
            let seen = accepted_of(&h.files, g);
            std::fs::write(h.path(g), hand_text(&val(g, 2))).unwrap();
            h.check(g).unwrap();
            assert_eq!(h.link(g), Some(val(g, 2)), "the outside edit reached the link");
            assert_eq!(accepted_of(&h.files, g), 1);
            let refused = save_unless_accepted_since(&h.files, &h.shared, val(g, 3), seen);
            assert_eq!(refused, Err(SaveRefusal::Stale { now: 1 }));
            assert_eq!(h.pending(g), None, "nothing queued");
            assert_eq!(h.flush(), Vec::<Step>::new());
            assert_eq!(h.on_disk(g), val(g, 2), "the outside edit stands");
            assert_eq!(save_unless_accepted_since(&h.files, &h.shared, val(g, 3), 1), Ok(()));
            assert_eq!(h.flush(), vec![Step::Written]);
            assert_eq!(h.on_disk(g), val(g, 3));
            assert_eq!(accepted_of(&h.files, g), 1, "the store's own write is not an accept");
            h.check(g).unwrap();
            assert_eq!(h.link(g), None);
        }

        #[test]
        fn case5a_a_reformat_does_not_drop_a_queued_save() {
            for g in Group::ALL {
                let h = Hand::started("case5a", &val(g, 10));
                h.save(&val(g, 25)).unwrap();
                std::fs::write(h.path(g), format!("{}\n\n", val(g, 10).compact())).unwrap();
                h.check(g).unwrap();
                assert_eq!(h.link(g), None, "{g:?}: the same value");
                assert_eq!(h.pending(g), Some(val(g, 25)), "{g:?}: the queued save stays");
                assert_eq!(h.flush(), vec![Step::Written]);
                assert_eq!(h.on_disk(g), val(g, 25));
            }
        }

        #[test]
        fn case5b_a_reformat_alone_leaves_the_file_as_the_user_wrote_it() {
            for g in Group::ALL {
                let h = Hand::started("case5b", &val(g, 10));
                let reformatted = format!("{}\n", val(g, 10).compact());
                std::fs::write(h.path(g), &reformatted).unwrap();
                h.check(g).unwrap();
                assert_eq!(h.link(g), None);
                assert_eq!(h.flush(), Vec::<Step>::new());
                assert_eq!(h.text(g), reformatted, "{g:?}");
            }
        }

        #[test]
        fn a_save_asked_before_a_hand_edit_was_accepted_is_never_written_after_it() {
            for g in Group::ALL {
                let h = Hand::started("dropped", &val(g, 10));
                h.save(&val(g, 11)).unwrap();
                let edit = hand_text(&val(g, 20));
                std::fs::write(h.path(g), &edit).unwrap();
                h.check(g).unwrap();
                assert_eq!(h.pending(g), None, "{g:?}: the accept dropped it");
                assert_eq!(h.flush(), Vec::<Step>::new());
                assert_eq!(h.text(g), edit);
                assert_eq!(h.link(g), Some(val(g, 20)));
            }
        }

        // -------------------------------------------------------------------------------- the pieces kept

        /// Why the check reads under the lock: a read made earlier, compared after a later write, takes our own older
        /// write for a hand edit.
        #[test]
        fn without_the_lock_a_late_compare_takes_our_own_older_write_as_a_hand_edit() {
            let g = Group::Launcher;
            let h = Hand::started("nolock", &pinned(10));
            h.save(&pinned(11)).unwrap();
            h.flush();
            let early = std::fs::read(h.path(g)).unwrap();
            h.save(&pinned(12)).unwrap();
            h.flush();
            // The compare alone, under the lock, of bytes read before the lock was taken.
            let v = groups::decode_bytes(g, &early).unwrap();
            let mut f = lock(&h.files);
            if f.group(g).known != Known::Value(v.clone()) {
                accept(&mut f, &h.shared, g, v);
            }
            drop(f);
            assert_eq!(h.link(g), Some(pinned(11)), "the echo the lock prevents");
            assert_eq!(h.pending(g), None, "and nothing queued");
        }

        #[test]
        fn own_writes_never_echo_under_the_lock() {
            let g = Group::Launcher;
            let h = Hand::started("threads", &pinned(1));
            let stop = Arc::new(AtomicBool::new(false));
            let watcher = {
                let (checker, stop) = (h.checker(), stop.clone());
                std::thread::spawn(move || {
                    let mut checks = 0u64;
                    while !stop.load(Ordering::SeqCst) {
                        let _ = checker.check(g);
                        checks += 1;
                    }
                    checks
                })
            };
            for i in 0..300u16 {
                h.save(&pinned(i % 50 + 1)).unwrap();
                for w in h.round() {
                    assert_ne!(w, Step::Superseded);
                }
                assert_eq!(h.link(g), None, "round {i}: an echo");
            }
            stop.store(true, Ordering::SeqCst);
            let checks = watcher.join().unwrap();
            println!("300 saves, {checks} checks alongside, no echo");
        }

        /// Direction 1: the user saves after the writer took a save and before it wrote it. The check waits for the
        /// write; the save lands (the later write wins), and the check then reads the store's own write.
        #[test]
        fn d1_a_hand_edit_made_while_the_writer_holds_a_save_waits_for_the_write() {
            let g = Group::Launcher;
            let h = Hand::started("d1-window", &pinned(10));
            h.save(&pinned(11)).unwrap();
            let (probe, path, edit) = (h.checker(), h.path(g), hand_text(&pinned(20)));
            let w = h.round_with(move || {
                std::fs::write(&path, edit).unwrap();
                assert!(probe.try_check(g).is_none(), "a check in this window waits for the write");
            });
            assert_eq!(w, vec![Step::Written]);
            h.check(g).unwrap();
            assert_eq!(h.link(g), None);
            assert_eq!(h.on_disk(g), pinned(11));
        }

        /// Direction 1 as a property: hand edits and their checks on one thread, saves and batches on another. A save
        /// queued before a check that accepted a hand edit began, where that check ended before the batch began, is
        /// never written by that batch. The bound uses one counter both threads tick, so it holds on every schedule; the
        /// sleeps only vary the schedule.
        #[test]
        fn d1_no_save_asked_before_an_accept_is_written_after_it_on_any_schedule() {
            use std::sync::atomic::AtomicU64;
            let g = Group::Launcher;
            let h = Hand::started("d1", &pinned(10));
            let clock = Arc::new(AtomicU64::new(0));
            let stop = Arc::new(AtomicBool::new(false));
            // (tick before the check began, tick after it ended) of each check that accepted.
            let accepts = Arc::new(Mutex::new(Vec::<(u64, u64)>::new()));
            let editor = {
                let (checker, stop, path, accepts, links, clock) =
                    (h.checker(), stop.clone(), h.path(g), accepts.clone(), h.links.clone(), clock.clone());
                std::thread::spawn(move || {
                    let mut i = 0u16;
                    while !stop.load(Ordering::SeqCst) {
                        // Replaced whole through its own temporary file, so a check never reads half an edit.
                        let edit = path.with_extension("edit");
                        if std::fs::write(&edit, hand_text(&pinned(20 + i % 30))).is_ok() {
                            let _ = std::fs::rename(&edit, &path);
                        }
                        let began = clock.fetch_add(1, Ordering::SeqCst);
                        let _ = checker.check(g);
                        let ended = clock.fetch_add(1, Ordering::SeqCst);
                        if links.settings.take().is_some() {
                            accepts.lock().unwrap().push((began, ended));
                        }
                        i += 1;
                        std::thread::sleep(Duration::from_millis(2));
                    }
                })
            };
            let (mut writes, mut dropped) = (0, 0);
            for i in 0..300u16 {
                // Ticked once the save is in the queue: an accept whose check began before this tick may have come
                // before the save was queued, and then the save is newer than the file and rightly written.
                h.save(&pinned(1 + i % 19)).unwrap();
                let asked = clock.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_micros(500 + u64::from(i % 7) * 300));
                let began = clock.fetch_add(1, Ordering::SeqCst);
                let steps = h.round();
                assert!(!steps.contains(&Step::Superseded) && !steps.contains(&Step::KeptThenWritten), "round {i}: {steps:?}");
                if steps.contains(&Step::Written) {
                    writes += 1;
                    let between = accepts.lock().unwrap().iter().any(|&(b, e)| asked < b && e < began);
                    assert!(!between, "round {i}: a save asked before an accepted hand edit was written after it");
                } else {
                    dropped += 1;
                }
            }
            stop.store(true, Ordering::SeqCst);
            editor.join().unwrap();
            println!("{} accepts; of 300 saves, {writes} written and {dropped} dropped", accepts.lock().unwrap().len());
        }

        // -------------------------------------------------------------------------- unusable hand edits

        #[test]
        fn a_bad_hand_edit_met_by_a_save_is_kept_named_and_replaced() {
            for g in Group::ALL {
                let h = Hand::started("kept", &val(g, 10));
                std::fs::write(h.path(g), "{ not json").unwrap();
                assert!(h.check(g).is_err(), "{g:?}: logged as today, left alone");
                h.save(&val(g, 11)).unwrap();
                assert_eq!(h.flush(), vec![Step::KeptThenWritten]);
                let kept = h.aside();
                assert_eq!(std::fs::read_to_string(h.dir.join(&kept[0])).unwrap(), "{ not json");
                assert_eq!(h.take_kept(), vec![Kept { holder: Holder::Group(g), name: kept[0].clone(), unread: false, saved: true }]);
                assert_eq!(h.on_disk(g), val(g, 11));
            }
        }

        // ----------------------------------------------------------------------------------- the limits

        #[test]
        fn limit_a_hand_edit_replaced_before_any_check_is_gone() {
            let g = Group::Launcher;
            let h = Hand::started("later-wins", &pinned(10));
            std::fs::write(h.path(g), hand_text(&pinned(20))).unwrap();
            h.save(&pinned(11)).unwrap();
            assert_eq!(h.flush(), vec![Step::Written], "the writer does not read a file it knows");
            h.check(g).unwrap();
            assert_eq!(h.link(g), None);
            assert_eq!(h.on_disk(g), pinned(11));
        }

        #[test]
        fn limit_a_rename_over_a_file_an_editor_holds_open_succeeds() {
            use std::io::Write;
            let g = Group::Launcher;
            let h = Hand::started("open-editor", &pinned(10));
            let mut editor = std::fs::OpenOptions::new().write(true).truncate(true).open(h.path(g)).unwrap();
            editor.write_all(hand_text(&pinned(20)).as_bytes()).unwrap();
            h.save(&pinned(11)).unwrap();
            assert_eq!(h.flush(), vec![Step::Written]);
            drop(editor);
            assert_eq!(h.on_disk(g), pinned(11));
        }

        #[test]
        fn limit_a_half_written_edit_a_check_saw_and_a_save_met_is_kept_at_once() {
            let g = Group::Launcher;
            let h = Hand::started("half", &pinned(10));
            let edit = hand_text(&pinned(20));
            std::fs::write(h.path(g), &edit[..edit.len() / 2]).unwrap();
            assert!(h.check(g).is_err());
            h.save(&pinned(11)).unwrap();
            assert_eq!(h.flush(), vec![Step::KeptThenWritten]);
            let kept = h.aside();
            assert_eq!(std::fs::read_to_string(h.dir.join(&kept[0])).unwrap(), edit[..edit.len() / 2], "the half is in the named file");
            std::fs::write(h.path(g), &edit).unwrap();
            h.check(g).unwrap();
            assert_eq!(h.link(g), Some(pinned(20)), "the finished edit then applies as a hand edit");
        }

        #[test]
        fn limit_an_editor_mid_save_when_a_save_arrives_ends_in_the_kept_file() {
            use std::io::Write;
            let g = Group::Launcher;
            let h = Hand::started("paused", &pinned(10));
            let edit = hand_text(&pinned(20));
            let mut editor = std::fs::OpenOptions::new().write(true).truncate(true).open(h.path(g)).unwrap();
            editor.write_all(&edit.as_bytes()[..edit.len() / 2]).unwrap();
            editor.flush().unwrap();
            assert!(h.check(g).is_err());
            h.save(&pinned(11)).unwrap();
            assert_eq!(h.flush(), vec![Step::KeptThenWritten]);
            editor.write_all(&edit.as_bytes()[edit.len() / 2..]).unwrap();
            drop(editor);
            let kept = h.aside();
            assert_eq!(std::fs::read_to_string(h.dir.join(&kept[0])).unwrap(), edit, "the whole edit is in the named file");
            assert_eq!(h.on_disk(g), pinned(11));
        }

        #[test]
        fn a_save_during_a_hand_save_renames_nothing_and_says_nothing() {
            use std::io::Write;
            let g = Group::Launcher;
            let h = Hand::started("held", &pinned(10));
            let edit = hand_text(&pinned(20));
            let mut editor = std::fs::OpenOptions::new().write(true).truncate(true).open(h.path(g)).unwrap();
            editor.write_all(&edit.as_bytes()[..edit.len() / 2]).unwrap();
            h.save(&pinned(11)).unwrap();
            assert_eq!(h.flush(), vec![Step::Written]);
            editor.write_all(&edit.as_bytes()[edit.len() / 2..]).unwrap();
            drop(editor);
            assert!(h.aside().is_empty());
            assert!(h.take_kept().is_empty());
            h.check(g).unwrap();
            assert_eq!(h.link(g), None);
        }

        // --------------------------------------------------------------------------- unreadable at start

        #[test]
        fn unread_at_load_and_read_by_the_start_check_is_loaded() {
            for g in Group::ALL {
                let h = Hand::new("start-check");
                std::fs::write(h.path(g), val(g, 33).encode()).unwrap();
                let held = locked(&h.path(g), 0);
                assert_eq!(h.load(g), Value::default_for(g));
                assert_eq!(h.startup(g), Startup::InPlace);
                drop(held);
                h.check(g).unwrap();
                assert_eq!(h.startup(g), Startup::Loaded, "{g:?}: the startup notice leaves it out");
                assert_eq!(h.link(g), Some(val(g, 33)));
            }
        }

        #[test]
        fn unread_at_load_and_readable_at_the_first_save_is_taken_not_renamed() {
            let g = Group::Launcher;
            let h = Hand::new("unread-valid");
            let edit = hand_text(&pinned(33));
            std::fs::write(h.path(g), &edit).unwrap();
            let held = locked(&h.path(g), 0);
            h.load(g);
            drop(held);
            h.save(&pinned(11)).unwrap();
            assert_eq!(h.flush(), vec![Step::Superseded], "the file wins");
            assert_eq!(h.text(g), edit);
            assert!(h.aside().is_empty());
            assert_eq!(h.link(g), Some(pinned(33)));
        }

        #[test]
        fn unread_at_load_and_unusable_at_the_first_save_is_kept_at_once() {
            let g = Group::Launcher;
            let h = Hand::new("unread-bad");
            std::fs::write(h.path(g), "{ bad").unwrap();
            let held = locked(&h.path(g), 0);
            h.load(g);
            drop(held);
            h.save(&pinned(11)).unwrap();
            assert_eq!(h.flush(), vec![Step::KeptThenWritten]);
            assert_eq!(std::fs::read_to_string(h.dir.join(&h.aside()[0])).unwrap(), "{ bad");
            assert!(!h.take_kept()[0].unread, "it was read: its content could not be used");
        }

        #[test]
        fn unread_and_still_unreadable_at_the_save_is_kept_unread_as_today() {
            let g = Group::Launcher;
            let h = Hand::new("unread-still");
            let text = pinned(33).encode();
            std::fs::write(h.path(g), &text).unwrap();
            let held = locked(&h.path(g), FILE_SHARE_DELETE);
            h.load(g);
            h.save(&pinned(11)).unwrap();
            let w = h.flush();
            drop(held);
            assert_eq!(w, vec![Step::KeptThenWritten]);
            assert_eq!(std::fs::read_to_string(h.dir.join(&h.aside()[0])).unwrap(), text);
            let kept = h.take_kept();
            assert_eq!((kept.len(), kept[0].unread, kept[0].saved), (1, true, true));
            assert_eq!(h.on_disk(g), pinned(11));
        }

        #[test]
        fn unread_and_locked_at_the_save_waits() {
            let g = Group::Launcher;
            let h = Hand::new("unread-locked");
            std::fs::write(h.path(g), pinned(33).encode()).unwrap();
            let held = locked(&h.path(g), 0);
            h.load(g);
            h.save(&pinned(11)).unwrap();
            assert_eq!(h.flush(), vec![Step::Retry]);
            assert!(h.aside().is_empty());
            drop(held);
            assert_eq!(h.flush(), vec![Step::Superseded]);
            assert_eq!(h.link(g), Some(pinned(33)));
        }

        // ------------------------------------------------------------------------------------ the findings

        /// v2 finding 1: content that is not UTF-8 reaches the check, which remembers it; the next save keeps it and
        /// names it.
        #[test]
        fn f01_a_non_utf8_hand_edit_reaches_the_checker_and_is_kept_at_the_next_save() {
            for g in Group::ALL {
                let h = Hand::started("f01", &val(g, 10));
                std::fs::write(h.path(g), [0xFF, 0xFE]).unwrap();
                assert_eq!(h.check(g), Err("Unreadable".into()));
                assert_eq!(h.known(g), Known::Unusable);
                h.save(&val(g, 11)).unwrap();
                assert_eq!(h.flush(), vec![Step::KeptThenWritten]);
                let kept = h.aside();
                assert_eq!(std::fs::read(h.dir.join(&kept[0])).unwrap(), vec![0xFF, 0xFE], "{g:?}: the user's bytes are kept");
                assert_eq!(h.take_kept(), vec![Kept { holder: Holder::Group(g), name: kept[0].clone(), unread: false, saved: true }]);
                assert_eq!(h.on_disk(g), val(g, 11));
            }
        }

        /// A read error at a check leaves the last sight as it was, so the next save is written.
        #[test]
        fn f01_a_read_error_at_the_check_leaves_the_last_sight_as_it_was() {
            let g = Group::Launcher;
            let h = Hand::started("f01-read-error", &pinned(10));
            h.save(&pinned(11)).unwrap();
            assert_eq!(h.flush(), vec![Step::Written]);
            let held = locked(&h.path(g), 0);
            assert!(h.check(g).is_err(), "logged as today");
            drop(held);
            assert_eq!(h.known(g), Known::Value(pinned(11)));
            h.save(&pinned(12)).unwrap();
            assert_eq!(h.flush(), vec![Step::Written]);
            assert_eq!(h.link(g), None);
            assert_eq!(h.on_disk(g), pinned(12));
        }

        #[test]
        fn f03_two_hand_edits_write_nothing_and_the_link_holds_the_second() {
            let g = Group::Launcher;
            let h = Hand::started("f03", &pinned(10));
            let mut ui = LauncherUi::at(&pinned(10));
            std::fs::write(h.path(g), hand_text(&pinned(11))).unwrap();
            h.check(g).unwrap();
            assert_eq!(h.pending(g), None, "the first accept queued nothing");
            let h2 = hand_text(&pinned(12));
            std::fs::write(h.path(g), &h2).unwrap();
            h.check(g).unwrap();
            assert_eq!(h.round(), Vec::<Step>::new());
            assert_eq!(h.text(g), h2, "H2's bytes, the unknown field included");
            assert!(ui.take_and_apply(&h), "12 differs from the session's 10");
            assert_eq!(ui.session, settings(&pinned(12)), "the link held H2");
            assert_eq!(h.flush(), vec![Step::Written], "01's apply save, as before");
            assert!(!h.text(g).contains("hand"));
        }

        #[test]
        fn f04_an_accepted_hand_edit_manufactures_no_save() {
            for g in Group::ALL {
                let h = Hand::started("f04", &val(g, 10));
                std::fs::write(h.path(g), hand_text(&val(g, 11))).unwrap();
                h.check(g).unwrap();
                std::fs::write(h.path(g), "{").unwrap();
                assert!(h.check(g).is_err());
                assert_eq!(h.round(), Vec::<Step>::new());
                assert_eq!(h.text(g), "{", "{g:?}");
                assert!(h.aside().is_empty());
                assert!(h.take_kept().is_empty());
            }
        }

        #[test]
        fn f05_a_save_after_the_file_was_deleted_recreates_it() {
            for g in Group::ALL {
                let h = Hand::started("f05", &val(g, 14));
                std::fs::remove_file(h.path(g)).unwrap();
                h.check(g).unwrap();
                h.save(&val(g, 14)).unwrap();
                assert_eq!(h.flush(), vec![Step::Written]);
                assert_eq!(h.on_disk(g), val(g, 14), "{g:?}");
            }
        }

        /// The real writer loop: a save that meets an unusable file keeps it and writes at once; a flush waits for
        /// nothing more.
        #[test]
        fn f06_a_save_meeting_an_unusable_file_needs_no_wait() {
            let g = Group::Clipboard;
            let h = Hand::started("f06", &val(g, 10));
            std::fs::write(h.path(g), "{").unwrap();
            h.check(g).unwrap_err();
            let writer = h.spawn_writer();
            h.save(&val(g, 13)).unwrap();
            assert!(h.flusher().flush(Duration::from_millis(1500)));
            h.stop();
            writer.join().unwrap();
            let kept = h.aside();
            assert_eq!(kept.len(), 1);
            assert_eq!(std::fs::read_to_string(h.dir.join(&kept[0])).unwrap(), "{");
            assert!(h.take_kept()[0].saved);
            assert_eq!(h.on_disk(g), val(g, 13));
        }

        /// The real writer loop: the one wait left is the back-off, and a flush cuts it short. The first write fails
        /// after the rename, which leaves a trace (the kept file, not saved); the writer then backs off for a second.
        #[test]
        fn f06_a_flush_waits_only_for_todays_back_off() {
            let g = Group::Launcher;
            let h = Hand::started("f06-backoff", &pinned(10));
            std::fs::write(h.path(g), "{").unwrap();
            h.check(g).unwrap_err();
            let block = h.path(g);
            temps(&block).for_each(|t| std::fs::create_dir(t).unwrap());
            let writer = h.spawn_writer();
            h.save(&pinned(13)).unwrap();
            assert!(wait_for(Duration::from_secs(5), || {
                let p = h.shared.pending.lock().unwrap();
                p.kept.len() == 1 && !p.busy && !p.files.is_empty()
            }));
            assert!(!h.shared.pending.lock().unwrap().kept[0].saved);
            temps(&block).for_each(|t| std::fs::remove_dir(t).unwrap());
            let start = Instant::now();
            assert!(h.flusher().flush(Duration::from_millis(900)), "woken, not waiting out the back-off");
            assert!(start.elapsed() < Duration::from_millis(900));
            h.stop();
            writer.join().unwrap();
            assert_eq!(h.aside().len(), 1, "renamed once");
            assert_eq!(h.on_disk(g), pinned(13));
        }

        /// The real writer loop at stop: a write that keeps failing gets its last try, is lost, and every flush after
        /// it fails.
        #[test]
        fn a_stop_with_a_failing_write_loses_it_after_the_last_try() {
            let g = Group::Preferences;
            let h = Hand::started("stop-lost", &val(g, 10));
            let block = h.path(g);
            temps(&block).for_each(|t| std::fs::create_dir(t).unwrap());
            h.save(&val(g, 11)).unwrap();
            h.stop();
            h.spawn_writer().join().unwrap();
            let p = h.shared.pending.lock().unwrap();
            assert!(p.lost && !p.busy && p.files.is_empty());
            drop(p);
            assert!(!h.flusher().flush(Duration::from_millis(100)));
            temps(&block).for_each(|t| std::fs::remove_dir(t).unwrap());
            assert_eq!(h.on_disk(g), val(g, 10));
        }

        #[test]
        fn a_short_user_data_lock_can_clear_before_the_last_try() {
            let g = Group::Preferences;
            let h = Hand::started("stop-user", &val(g, 10));
            let path = h.dir.join(USER_DATA_FILE);
            std::fs::write(&path, encode_user_data(&UserData::default())).unwrap();
            let held = locked(&path, FILE_SHARE_READ);
            let mut user = UserData::default();
            user.add_user_item(r"C:\Tools\A.exe", false);
            h.save_user_data(&user);
            h.save(&val(g, 11)).unwrap();
            h.stop();

            // Release the handle in place of sleeping, independent of thread scheduling.
            writer(&h.dir, &h.shared, &h.files, |wait| {
                assert_eq!(wait, Duration::from_millis(50));
                assert!(h.shared.pending.try_lock().unwrap().busy);
                assert!(h.files.try_lock().is_ok());
                assert_eq!(h.on_disk(g), val(g, 11));
                std::fs::write(h.path(g), hand_text(&val(g, 12))).unwrap();
                h.check(g).unwrap();
                assert_eq!(h.link(g), Some(val(g, 12)));
                user.add_user_item(r"C:\Tools\B.exe", false);
                h.save_user_data(&user);
                drop(held);
            });
            assert_eq!(std::fs::read_to_string(path).unwrap(), encode_user_data(&user));
            assert_eq!(h.text(g), hand_text(&val(g, 12)));
            assert!(h.flusher().flush(Duration::from_secs(5)));
        }

        #[test]
        fn a_persistent_user_data_lock_still_loses_the_save() {
            let h = Hand::new("stop-user-lost");
            let path = h.dir.join(USER_DATA_FILE);
            let mut original = UserData::default();
            original.add_user_item(r"C:\Tools\A.exe", false);
            std::fs::write(&path, encode_user_data(&original)).unwrap();
            let _held = locked(&path, FILE_SHARE_READ);
            h.save_user_data(&UserData::default());
            h.stop();
            let mut waited = false;
            writer(&h.dir, &h.shared, &h.files, |_| waited = true);
            assert!(waited);
            assert_eq!(std::fs::read_to_string(path).unwrap(), encode_user_data(&original));
            let p = h.shared.pending.lock().unwrap();
            assert!(p.lost && !p.busy && p.files.is_empty());
        }

        #[test]
        fn shutdown_skips_the_wait_on_success_group_failures_and_exhausted_temp_names() {
            for (block_user, block_group, exhaust) in [(false, false, false), (false, true, false), (true, true, false), (false, false, true)] {
                let g = Group::Preferences;
                let h = Hand::started("stop-no-wait", &val(g, 10));
                let path = h.dir.join(USER_DATA_FILE);
                std::fs::write(&path, encode_user_data(&UserData::default())).unwrap();
                let _user = block_user.then(|| locked(&path, FILE_SHARE_READ));
                let _group = block_group.then(|| locked(&h.path(g), FILE_SHARE_READ));
                if exhaust {
                    temps(&path).for_each(|t| std::fs::create_dir(t).unwrap());
                }
                h.save_user_data(&UserData::default());
                h.save(&val(g, 11)).unwrap();
                h.stop();
                writer(&h.dir, &h.shared, &h.files, |_| panic!("unexpected shutdown wait"));
                assert_eq!(h.shared.pending.lock().unwrap().lost, block_user || block_group || exhaust);
            }
        }

        /// The real writer loop: saves made while it runs are all written, and a flush then succeeds.
        #[test]
        fn the_writer_writes_every_group_and_userdata_then_flushes() {
            let h = Hand::new("writer");
            let writer = h.spawn_writer();
            for n in 1..=5 {
                for g in Group::ALL {
                    h.save(&val(g, n)).unwrap();
                }
                h.save_user_data(&UserData::default());
            }
            assert!(h.flusher().flush(Duration::from_secs(5)));
            h.stop();
            writer.join().unwrap();
            for g in Group::ALL {
                assert_eq!(h.on_disk(g), val(g, 5), "{g:?}");
                h.check(g).unwrap();
                assert_eq!(h.link(g), None, "{g:?}: our own write");
            }
            assert!(h.dir.join(USER_DATA_FILE).exists());
        }

        #[test]
        fn f06_a_read_error_after_an_unusable_sight_is_a_retry() {
            let g = Group::Launcher;
            let h = Hand::started("f06-read-error", &pinned(10));
            std::fs::write(h.path(g), "{").unwrap();
            h.check(g).unwrap_err();
            let held = locked(&h.path(g), FILE_SHARE_DELETE);
            h.save(&pinned(13)).unwrap();
            assert_eq!(h.flush(), vec![Step::Retry]);
            assert!(h.aside().is_empty(), "not renamed unread");
            drop(held);
            assert_eq!(h.flush(), vec![Step::KeptThenWritten]);
        }

        /// The stop batch meets a valid hand edit where the store last saw unusable content: the file wins, the save
        /// is dropped, nothing is left queued, and a flush after the clean stop succeeds.
        #[test]
        fn f07_a_stop_batch_that_meets_a_valid_hand_edit_leaves_nothing_queued() {
            let g = Group::Launcher;
            let h = Hand::started("f07", &pinned(10));
            std::fs::write(h.path(g), "{").unwrap();
            h.check(g).unwrap_err();
            std::fs::write(h.path(g), pinned(22).encode()).unwrap();
            h.save(&pinned(13)).unwrap();
            h.stop();
            h.spawn_writer().join().unwrap();
            assert_eq!(h.pending(g), None);
            assert!(!h.shared.pending.lock().unwrap().lost);
            assert_eq!(h.link(g), Some(pinned(22)));
            assert!(h.flusher().flush(Duration::from_millis(100)));
            assert_eq!(h.on_disk(g), pinned(22));
        }

        #[test]
        fn f08_the_kept_notice_says_saved_only_after_the_write_succeeded() {
            let g = Group::Launcher;
            let h = Hand::started("f08", &pinned(10));
            let block = h.path(g);
            temps(&block).for_each(|t| std::fs::create_dir(t).unwrap());
            std::fs::write(h.path(g), "{").unwrap();
            h.check(g).unwrap_err();
            h.save(&pinned(11)).unwrap();
            assert_eq!(h.round(), vec![Step::Retry]);
            let kept = h.take_kept();
            assert_eq!(kept.len(), 1);
            assert!(!kept[0].saved);
            assert!(!h.path(g).exists());
            temps(&block).for_each(|t| std::fs::remove_dir(t).unwrap());
            assert_eq!(h.round(), vec![Step::Written], "the retry writes without reading: the file was moved");
            assert!(h.take_kept().is_empty(), "renamed once, announced once");
            assert_eq!(h.on_disk(g), pinned(11));
        }

        #[test]
        fn f09_bad_bytes_are_kept_at_once_with_the_latest_bytes() {
            let g = Group::Launcher;
            let h = Hand::started("f09", &pinned(10));
            std::fs::write(h.path(g), [0xFF]).unwrap();
            h.check(g).unwrap_err();
            std::fs::write(h.path(g), [0x80, 0x81]).unwrap();
            h.check(g).unwrap_err();
            h.save(&pinned(11)).unwrap();
            assert_eq!(h.flush(), vec![Step::KeptThenWritten]);
            assert_eq!(std::fs::read(h.dir.join(&h.aside()[0])).unwrap(), vec![0x80, 0x81]);
        }

        #[test]
        fn f10_a_save_the_decoder_would_refuse_is_refused_and_nothing_is_written() {
            let g = Group::Launcher;
            let h = Hand::started("f10", &pinned(10));
            assert_eq!(h.save(&pinned(51)), Err(Refused::Invalid(groups::Field::PinnedLimit)));
            assert_eq!(h.pending(g), None);
            assert_eq!(h.flush(), Vec::<Step>::new());
            assert_eq!(h.on_disk(g), pinned(10));
            h.save(&pinned(12)).unwrap();
            assert!(h.save(&Value::Launcher(Settings { recents_limit: 0, ..settings(&pinned(12)) })).is_err());
            assert_eq!(h.pending(g), Some(pinned(12)), "the refused save replaces nothing");
            assert_eq!(h.flush(), vec![Step::Written]);
            h.check(g).unwrap();
            assert_eq!(h.link(g), None, "the store reads its own write back as a usable value");
        }

        // ----------------------------------------------------------------------------- the v3 review

        /// v3 finding 1: one cutoff gives the start value and the report from one hold of the files lock. The file
        /// becomes readable while the cutoff holds it: the check waits, the group starts on its defaults and the
        /// report says so, and the value then reaches the link. Read before the cutoff, it is the start value and
        /// nothing is reported.
        #[test]
        fn r1_one_cutoff_gives_the_start_value_and_the_report_together() {
            let g = Group::Clipboard;
            let users = val(g, 40);
            let h = Hand::new("r1");
            std::fs::write(h.path(g), users.encode()).unwrap();
            let held = locked(&h.path(g), 0);
            assert_eq!(h.load(g), Value::default_for(g));
            assert!(h.check(g).is_err(), "the start check cannot read it either");
            drop(held);
            std::fs::write(h.path(g), format!("{}\n", users.encode())).unwrap();
            let probe = h.checker();
            let inside = Arc::new(Mutex::new(None));
            let slot = inside.clone();
            BETWEEN.with(|b| *b.borrow_mut() = Some(Box::new(move || *slot.lock().unwrap() = Some(probe.try_check(g)))));
            let start = h.cutoff();
            assert_eq!(Value::Clipboard(start.clip), Value::default_for(g), "the engine starts on defaults");
            assert_eq!(start.report, vec![(Holder::Group(g), Report::Defaults(g.file().into()))], "and the notice says so");
            assert_eq!(*inside.lock().unwrap(), Some(None), "a check during the cutoff waits for it");
            h.check(g).unwrap();
            assert_eq!(h.link(g), Some(users.clone()), "the value arrives through the link, as a hand edit");

            let h = Hand::new("r1-before");
            std::fs::write(h.path(g), users.encode()).unwrap();
            let held = locked(&h.path(g), 0);
            h.load(g);
            drop(held);
            h.check(g).unwrap();
            let start = h.cutoff();
            assert_eq!((Value::Clipboard(start.clip), start.report), (users, Vec::new()));
            assert_eq!(h.link(g), None, "the cutoff took it: not applied twice");
        }

        /// v3 finding 2: an accept that drops the save a flush waits for, with nothing else queued, releases it.
        #[test]
        fn r2_an_accept_that_empties_the_queue_releases_a_waiting_flush() {
            let g = Group::Launcher;
            let h = Hand::started("r2", &pinned(10));
            h.save(&pinned(11)).unwrap();
            let f = h.flusher();
            let waiter = std::thread::spawn(move || f.flush(Duration::from_secs(2)));
            // The flush sets `hurry` and waits in one hold of the pending lock: once it reads true, it waits.
            assert!(wait_for(Duration::from_secs(5), || h.shared.pending.lock().unwrap().hurry));
            std::fs::write(h.path(g), pinned(19).encode()).unwrap();
            let start = Instant::now();
            h.check(g).unwrap();
            assert_eq!(h.pending(g), None, "the accept dropped the save");
            assert!(waiter.join().unwrap(), "released by the accept, not left to its deadline");
            assert!(start.elapsed() < Duration::from_secs(1));
            assert_eq!(h.link(g), Some(pinned(19)));
        }

        /// The other half: while `userdata.json` waits, the same accept does not release the flush.
        #[test]
        fn r2_a_flush_keeps_waiting_while_userdata_json_is_queued() {
            let g = Group::Launcher;
            let h = Hand::started("r2-userdata", &pinned(10));
            h.save(&pinned(11)).unwrap();
            h.save_user_data(&UserData::default());
            let f = h.flusher();
            let waiter = std::thread::spawn(move || f.flush(Duration::from_millis(300)));
            assert!(wait_for(Duration::from_secs(5), || h.shared.pending.lock().unwrap().hurry));
            std::fs::write(h.path(g), pinned(19).encode()).unwrap();
            h.check(g).unwrap();
            assert_eq!(h.pending(g), None, "the group's save is dropped");
            assert!(!waiter.join().unwrap(), "userdata.json still waits");
            assert_eq!(h.round(), vec![Step::Written]);
            assert!(h.flusher().flush(Duration::from_secs(2)));
            assert_eq!(std::fs::read_to_string(h.dir.join(USER_DATA_FILE)).unwrap(), encode_user_data(&UserData::default()));
        }

        /// v3 finding 3: a file set aside at load and replaced before the cutoff is reported recovered, and the group
        /// runs the replacement.
        #[test]
        fn r3_a_file_replaced_before_the_cutoff_is_reported_recovered_not_defaults() {
            for g in Group::ALL {
                let h = Hand::new("r3");
                std::fs::write(h.path(g), "{").unwrap();
                assert_eq!(h.load(g), Value::default_for(g));
                let kept = h.aside()[0].clone();
                std::fs::write(h.path(g), val(g, 22).encode()).unwrap();
                h.check(g).unwrap();
                let start = h.cutoff();
                let running = match g {
                    Group::Launcher => Value::Launcher(start.settings),
                    Group::Clipboard => Value::Clipboard(start.clip),
                    Group::Actions => Value::Actions(start.actions),
                    Group::Preferences => Value::Preferences(start.prefs),
                };
                assert_eq!(running, val(g, 22), "{g:?}: the replacement runs");
                assert_eq!(start.report, vec![(Holder::Group(g), Report::Recovered(kept.clone()))]);
                assert_eq!(std::fs::read_to_string(h.dir.join(&kept)).unwrap(), "{", "the original bytes are kept");
            }
        }

        /// The five real file names in one pending map: removing the four group entries leaves `userdata.json`, which
        /// is written and forced to disk.
        #[test]
        fn mixed_batch_removing_the_group_entries_leaves_userdata_json() {
            let h = Hand::new("five");
            for g in Group::ALL {
                h.save(&val(g, 5)).unwrap();
            }
            h.save_user_data(&UserData::default());
            assert_eq!(h.shared.pending.lock().unwrap().files.len(), 5);
            for g in Group::ALL {
                std::fs::write(h.path(g), val(g, 6).encode()).unwrap();
                h.check(g).unwrap();
            }
            assert_eq!(h.shared.pending.lock().unwrap().files.keys().copied().collect::<Vec<_>>(), vec![USER_DATA_FILE]);
            assert_eq!(h.round(), vec![Step::Written]);
            assert!(h.flusher().flush(Duration::from_secs(2)), "written and forced");
            assert_eq!(std::fs::read_to_string(h.dir.join(USER_DATA_FILE)).unwrap(), encode_user_data(&UserData::default()));
            for g in Group::ALL {
                assert_eq!(h.on_disk(g), val(g, 6), "{g:?}: the hand edit stays");
            }
        }

        /// The owner's gap 3: one files lock serves the four groups and `userdata.json`. While a batch writes
        /// `userdata.json` alone, a check of any group waits for it.
        #[test]
        fn one_files_lock_serves_four_groups_and_userdata() {
            let h = Hand::new("one-lock");
            for g in Group::ALL {
                std::fs::write(h.path(g), val(g, 1).encode()).unwrap();
                h.load(g);
            }
            h.save_user_data(&UserData::default());
            let probe = h.checker();
            let waited = Arc::new(Mutex::new(Vec::new()));
            let seen = waited.clone();
            let steps = h.round_with(move || {
                for g in Group::ALL {
                    seen.lock().unwrap().push(probe.try_check(g).is_none());
                }
            });
            assert_eq!(steps, vec![Step::Written]);
            assert_eq!(*waited.lock().unwrap(), vec![true; 4], "every group's check waits for the userdata.json batch");
        }

        // ------------------------------------------------------------------------- the existing callers

        /// headless.rs saves settings.json with no load first: written as before, not read.
        #[test]
        fn a_group_never_loaded_is_written_without_a_read() {
            for g in Group::ALL {
                let h = Hand::new("never-loaded");
                std::fs::write(h.path(g), hand_text(&val(g, 33))).unwrap();
                h.save(&val(g, 4)).unwrap();
                assert_eq!(h.flush(), vec![Step::Written]);
                assert_eq!(h.on_disk(g), val(g, 4), "{g:?}");
            }
        }

        #[test]
        fn a_bad_file_at_load_is_set_aside_as_today() {
            for g in Group::ALL {
                let h = Hand::new("load-bad");
                std::fs::write(h.path(g), "garbage").unwrap();
                assert_eq!(h.load(g), Value::default_for(g));
                let kept = h.aside();
                assert_eq!(h.startup(g), Startup::Kept(kept[0].clone()));
                assert_eq!(h.known(g), Known::Missing);
                assert_eq!(std::fs::read_to_string(h.dir.join(&kept[0])).unwrap(), "garbage");
                let start = h.cutoff();
                assert_eq!(start.report, vec![(Holder::Group(g), Report::Defaults(kept[0].clone()))]);
            }
        }

        /// Codex 1 and fable 2: every batch that renames a file announces it, even when the window thread takes the
        /// kept files during the batch, so the list is no longer than before it.
        #[test]
        fn every_batch_that_renames_a_file_announces_it() {
            let g = Group::Launcher;
            let h = Hand::started("announce", &pinned(10));
            // A window handle of 0 lets the test see the announcement decided without posting to a window.
            h.shared.pending.lock().unwrap().announce = Some((0, 19));
            POSTED.with(|p| p.borrow_mut().clear());
            for i in 1..=2u16 {
                std::fs::write(h.path(g), "bad").unwrap();
                h.check(g).unwrap_err();
                h.save(&pinned(i)).unwrap();
                let shared = h.shared.clone();
                let steps = h.round_with(move || {
                    if i == 2 {
                        let taken = std::mem::take(&mut shared.pending.lock().unwrap().kept);
                        assert_eq!(taken.len(), 1, "the window thread takes the first kept file during the batch");
                    }
                });
                assert_eq!(steps, vec![Step::KeptThenWritten]);
            }
            assert_eq!(POSTED.with(|p| p.borrow().clone()), vec![(0, 19), (0, 19)], "each rename is announced");
            assert_eq!(h.take_kept().len(), 1, "the second kept file waits for its notice");
        }

        /// The same for the last try at stop.
        #[test]
        fn a_last_try_that_renames_a_file_announces_it() {
            let g = Group::Launcher;
            let h = Hand::started("announce-last", &pinned(10));
            h.shared.pending.lock().unwrap().announce = Some((0, 19));
            std::fs::write(h.path(g), "bad").unwrap();
            h.check(g).unwrap_err();
            h.save(&pinned(11)).unwrap();
            assert_eq!(h.round(), vec![Step::KeptThenWritten], "a kept file whose notice is not taken yet");
            POSTED.with(|p| p.borrow_mut().clear());
            // Unusable again, and held open for reading only, so it cannot be renamed: the stop batch fails.
            std::fs::write(h.path(g), "bad").unwrap();
            h.check(g).unwrap_err();
            let held = locked(&h.path(g), FILE_SHARE_READ);
            h.save(&pinned(12)).unwrap();
            h.shared.pending.lock().unwrap().stop = true;
            let round = batch(&h.dir, &h.shared, &h.files);
            assert!(round.failed && round.stop, "the last try comes next");
            assert!(POSTED.with(|p| p.borrow().is_empty()), "nothing renamed, nothing announced");
            drop(held);
            let shared = h.shared.clone();
            BETWEEN.with(|b| {
                *b.borrow_mut() = Some(Box::new(move || {
                    let taken = std::mem::take(&mut shared.pending.lock().unwrap().kept);
                    assert_eq!(taken.len(), 1, "the window thread takes the first kept file during the last try");
                }))
            });
            let steps: Vec<Step> = last_try(&h.dir, &h.shared, &h.files).into_iter().map(|(_, s)| s).collect();
            assert_eq!(steps, vec![Step::KeptThenWritten]);
            assert_eq!(POSTED.with(|p| p.borrow().clone()), vec![(0, 19)], "the rename is announced");
            assert_eq!(h.on_disk(g), pinned(12));
        }

        /// A batch that keeps a file posts the announcement once, and only to a window that asked for it; this test
        /// asks for none, so only the bookkeeping is seen.
        #[test]
        fn userdata_set_aside_before_its_first_save_is_kept_for_the_notice() {
            let h = Hand::new("userdata-kept");
            std::fs::write(h.dir.join(USER_DATA_FILE), "precious").unwrap();
            h.shared.pending.lock().unwrap().protect.insert(USER_DATA_FILE);
            h.save_user_data(&UserData::default());
            assert_eq!(h.round(), vec![Step::Written]);
            let kept = h.take_kept();
            assert_eq!(kept.len(), 1);
            assert_eq!((kept[0].holder, kept[0].unread, kept[0].saved), (Holder::UserData, true, true));
            assert_eq!(std::fs::read_to_string(h.dir.join(&kept[0].name)).unwrap(), "precious");
        }

        fn replace_all(h: &Hand, values: Vec<Value>, user: Option<&UserData>, autostart: Option<bool>) -> (Result<Committed, ReplaceError>, Vec<bool>) {
            let mut set = Vec::new();
            let autostart = autostart.map(|on| Intent { on });
            let r = replace(&h.dir, &h.files, &h.shared, Replacement { values, user, autostart, expect: Vec::new() }, &mut |i| {
                set.push(i.on);
                true
            });
            // The notice is placed, then the journal closed, as the app does.
            journal::close(&mut FolderDisk::new(&h.dir)).unwrap();
            (r, set)
        }

        fn new_values() -> Vec<Value> {
            let hk = ft_common::summon::Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: 0x4B };
            vec![
                Value::Launcher(Settings { hotkey: hk, pinned_limit: 9, ..Settings::default() }),
                Value::Clipboard(ClipSettings { max_items: 30, ..ClipSettings::default() }),
                Value::Actions(ActionSettings { engines: Vec::new(), ..ActionSettings::default() }),
                Value::Preferences(Prefs { theme: ft_prefs_core::prefs::ThemeMode::Dark, ..Prefs::default() }),
            ]
        }

        /// REQ-434, SAFE-405: every group and the user data replaced through the journal; each group then reaches its
        /// link as a value from outside, its queued save is dropped and the generation moves on; nothing of the
        /// journal's is left.
        #[test]
        fn replace_writes_everything_and_applies_through_the_links() {
            let h = Hand::started("replace", &Value::Launcher(Settings::default()));
            for g in [Group::Clipboard, Group::Actions, Group::Preferences] {
                h.load(g);
            }
            h.save(&Value::Launcher(Settings { pinned_limit: 3, ..Settings::default() })).unwrap();
            h.save_user_data(&UserData::default());
            let before = accepted_of(&h.files, Group::Launcher);
            let mut user = UserData::default();
            user.add_user_item(r"C:\Tools\A.exe", false);
            let (r, set) = replace_all(&h, new_values(), Some(&user), Some(true));
            assert_eq!(r.unwrap(), Committed { finished: true, autostart: Some(true), kept: Vec::new() });
            assert_eq!(set, vec![true]);
            for v in new_values() {
                assert_eq!(h.on_disk(v.group()), v, "{:?} on disk", v.group());
                assert_eq!(h.link(v.group()), Some(v.clone()), "{:?} delivered", v.group());
                assert_eq!(h.check(v.group()), Ok(()));
                assert_eq!(h.link(v.group()), None, "{:?}: the store knows it, so a check finds nothing new", v.group());
            }
            assert_eq!(accepted_of(&h.files, Group::Launcher), before + 1, "a page's save against the old generation is stale");
            assert!(h.shared.pending.lock().unwrap().files.is_empty(), "the older queued saves are dropped");
            assert_eq!(decode_user_data(&std::fs::read_to_string(h.dir.join(USER_DATA_FILE)).unwrap()).unwrap(), user);
            let mut names: Vec<String> = std::fs::read_dir(&h.dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            assert_eq!(names, vec!["actions.json", "clipboard.json", "preferences.json", "settings.json", "userdata.json"]);
        }

        /// A value the save boundary refuses changes nothing, and no journal starts.
        #[test]
        fn replace_refused_by_the_save_boundary_changes_nothing() {
            let h = Hand::started("replace-refused", &Value::Launcher(Settings::default()));
            let mut values = new_values();
            values[0] = Value::Launcher(Settings { pinned_limit: 0, ..Settings::default() });
            let (r, set) = replace_all(&h, values, None, Some(true));
            assert!(matches!(r, Err(ReplaceError::Refused(Refused::Invalid(groups::Field::PinnedLimit)))), "{r:?}");
            assert!(set.is_empty());
            assert_eq!(h.on_disk(Group::Launcher), Value::Launcher(Settings::default()));
            assert!(!h.path(Group::Clipboard).exists());
            assert_eq!(h.link(Group::Launcher), None);
        }

        /// A file that could not be used is kept under another name when it is replaced, as a save keeps it, and named
        /// for the kept notice; so is a protected `userdata.json`. Before the commit, neither is moved (J1).
        #[test]
        fn replace_keeps_an_unusable_file_first() {
            let h = Hand::new("replace-kept");
            std::fs::write(h.path(Group::Clipboard), "{ broken").unwrap();
            std::fs::write(h.dir.join(USER_DATA_FILE), "precious").unwrap();
            h.shared.pending.lock().unwrap().protect.insert(USER_DATA_FILE);
            // The load sets the broken file aside itself; make it unusable in place, as a hand edit after start does.
            h.load(Group::Clipboard);
            std::fs::write(h.path(Group::Clipboard), "{ broken again").unwrap();
            assert!(h.check(Group::Clipboard).is_err());
            let (r, _) = replace_all(&h, new_values(), Some(&UserData::default()), None);
            assert!(r.as_ref().is_ok_and(|c| c.finished && c.autostart.is_none() && c.kept.len() == 2), "{r:?}");
            let kept = h.take_kept();
            assert_eq!(kept.iter().map(|k| k.holder).collect::<Vec<_>>(), vec![Holder::Group(Group::Clipboard), Holder::UserData]);
            assert_eq!(std::fs::read_to_string(h.dir.join(&kept[0].name)).unwrap(), "{ broken again");
            assert_eq!(std::fs::read_to_string(h.dir.join(&kept[1].name)).unwrap(), "precious");
            assert!(!h.shared.pending.lock().unwrap().protect.contains(USER_DATA_FILE));
        }

        /// A generation that moved since the caller took its values refuses the replacement; nothing is written.
        #[test]
        fn replace_refuses_values_taken_before_an_outside_change() {
            let h = Hand::started("replace-stale", &Value::Preferences(Prefs::default()));
            let seen = accepted_of(&h.files, Group::Preferences);
            std::fs::write(h.path(Group::Preferences), Value::Preferences(Prefs { tray: false, ..Prefs::default() }).encode()).unwrap();
            assert_eq!(h.check(Group::Preferences), Ok(()));
            let r = replace(&h.dir, &h.files, &h.shared, Replacement { values: new_values(), user: None, autostart: None, expect: vec![(Group::Preferences, seen)] }, &mut |_| true);
            assert!(matches!(r, Err(ReplaceError::Stale)), "{r:?}");
            assert!(!h.path(Group::Launcher).exists(), "nothing written");
        }

        /// Fix round 4, M1: the clipboard file under the generation the run read it at; a value accepted from outside
        /// since (200 between the drain and the files lock) refuses the replacement, and 200 stays.
        #[test]
        fn replace_refuses_a_clipboard_value_taken_before_an_outside_change() {
            let h = Hand::started("replace-stale-clip", &Value::Clipboard(ClipSettings { max_items: 100, ..ClipSettings::default() }));
            let seen = accepted_of(&h.files, Group::Clipboard);
            let outside = Value::Clipboard(ClipSettings { max_items: 200, ..ClipSettings::default() });
            std::fs::write(h.path(Group::Clipboard), outside.encode()).unwrap();
            assert_eq!(h.check(Group::Clipboard), Ok(()));
            let r = replace(&h.dir, &h.files, &h.shared, Replacement { values: new_values(), user: None, autostart: None, expect: vec![(Group::Clipboard, seen)] }, &mut |_| true);
            assert!(matches!(r, Err(ReplaceError::Stale)), "{r:?}");
            assert_eq!(h.on_disk(Group::Clipboard), outside, "200 stays");
            assert!(!h.path(Group::Launcher).exists() && !h.dir.join(journal::MANIFEST).exists(), "nothing written");
        }

        fn folder(tag: &str) -> PathBuf {
            static N: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!("ft-store-j-{tag}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            dir
        }

        /// The folder's files and their bytes; `None` for one held open with no sharing.
        fn listing(dir: &Path) -> Vec<(String, Option<Vec<u8>>)> {
            let mut v: Vec<(String, Option<Vec<u8>>)> =
                std::fs::read_dir(dir).unwrap().map(|e| e.unwrap()).map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read(e.path()).ok())).collect();
            v.sort();
            v
        }

        fn load_all(store: &Store) {
            let _ = store.load_settings();
            let _ = store.load_user_data();
            let _ = store.load_clip_settings();
            let _ = store.load_action_settings();
            let _ = store.load_prefs();
        }

        /// Where a paused run waits (G2-2): the folder it pauses in, and whether it paused and may go on.
        struct Gate {
            dir: Option<PathBuf>,
            paused: bool,
            resumed: bool,
        }

        static GATE: (Mutex<Gate>, Condvar) = (Mutex::new(Gate { dir: None, paused: false, resumed: false }), Condvar::new());

        /// [`crate::backup_disk::AFTER_CREATE`]: a run in the gate's folder pauses after its first temporary file.
        fn pause_after_one_temp(dir: &Path, name: &str) {
            let (m, cv) = &GATE;
            let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
            if g.dir.as_deref() != Some(dir) || g.paused || !name.ends_with(journal::TMP_SUFFIX) {
                return;
            }
            g.paused = true;
            cv.notify_all();
            // Bounded: a test that never resumes it fails on its own deadline, and this run then goes on.
            let end = Instant::now() + Duration::from_secs(60);
            while !g.resumed && Instant::now() < end {
                g = cv.wait_timeout(g, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
            }
        }

        /// Resumes a paused run and takes the hook away on every way out of the test, a failed assertion included.
        struct Release;

        impl Drop for Release {
            fn drop(&mut self) {
                let (m, cv) = &GATE;
                let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
                g.resumed = true;
                g.dir = None;
                cv.notify_all();
                drop(g);
                *crate::backup_disk::AFTER_CREATE.lock().unwrap_or_else(|e| e.into_inner()) = None;
            }
        }

        /// The journal's files and the data files, by name: what J3 says a second start leaves alone. The log is not
        /// among them.
        fn journal_and_data(dir: &Path) -> Vec<(String, Option<Vec<u8>>)> {
            listing(dir).into_iter().filter(|(n, _)| !n.ends_with(".log")).collect()
        }

        /// J3 with a real first owner: the owner's replacement pauses after its first temporary file; a second start
        /// opens the store, goes through the ownership decision (it hands over) and drops the store: the journal and
        /// the data files are as the paused owner left them. The owner then goes on and the whole new set is in place,
        /// with nothing of the journal's left.
        #[test]
        fn j3_a_second_start_changes_nothing_while_the_owner_runs() {
            use crate::instance::{acquire, Acquired, Handover};
            let dir = start_folder("second");
            let Acquired::First(owner_instance) = acquire(&dir, Handover::Silent) else { panic!("the first start owns the folder") };
            let owner = Store::open(&dir).unwrap();
            load_all(&owner);
            {
                let mut g = GATE.0.lock().unwrap();
                *g = Gate { dir: Some(dir.clone()), paused: false, resumed: false };
            }
            *crate::backup_disk::AFTER_CREATE.lock().unwrap() = Some(pause_after_one_temp);
            std::thread::scope(|scope| {
                // Dropped before the scope joins the run, whichever way this closure ends.
                let release = Release;
                let run = scope.spawn(|| owner.replace(Replacement { values: new_values(), user: Some(&UserData::default()), autostart: None, expect: Vec::new() }, &mut |_| true));
                {
                    let (m, cv) = &GATE;
                    let end = Instant::now() + Duration::from_secs(30);
                    let mut g = m.lock().unwrap();
                    while !g.paused {
                        assert!(!run.is_finished(), "the run ended without pausing");
                        assert!(Instant::now() < end, "the run did not pause in time");
                        g = cv.wait_timeout(g, Duration::from_millis(50)).unwrap().0;
                    }
                }
                let paused = journal_and_data(&dir);
                assert!(paused.iter().any(|(n, _)| n == journal::STAGING), "paused inside the run: {paused:?}");
                let second = Store::open(&dir).unwrap();
                assert!(matches!(acquire(&dir, Handover::Silent), Acquired::HandedOver), "the second start hands over");
                drop(second);
                assert_eq!(journal_and_data(&dir), paused, "J3: the second start changed nothing");
                drop(release);
                let c = run.join().unwrap();
                assert!(c.as_ref().is_ok_and(|c| c.finished), "{c:?}");
            });
            for v in new_values() {
                assert_eq!(groups::decode(v.group(), &std::fs::read_to_string(dir.join(v.group().file())).unwrap()).unwrap(), v, "the whole new set");
            }
            assert_eq!(std::fs::read_to_string(dir.join(USER_DATA_FILE)).unwrap(), encode_user_data(&UserData::default()));
            let names: Vec<String> = journal_and_data(&dir).into_iter().map(|(n, _)| n).collect();
            assert_eq!(names, vec!["actions.json", "clipboard.json", "preferences.json", "settings.json", "userdata.json"], "nothing of the journal's left");
            drop(owner);
            drop(owner_instance);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Holds `path` open with no sharing, so a rename over it fails while held.
        fn hold(path: &Path) -> std::fs::File {
            use std::os::windows::fs::OpenOptionsExt;
            std::fs::OpenOptions::new().read(true).share_mode(0).open(path).unwrap()
        }

        fn launcher_9() -> Settings {
            Settings { pinned_limit: 9, ..Settings::default() }
        }

        fn start_folder(tag: &str) -> PathBuf {
            let dir = folder(tag);
            for g in Group::ALL {
                std::fs::write(dir.join(g.file()), Value::default_for(g).encode()).unwrap();
            }
            dir
        }

        fn new_launcher_and_clip() -> Vec<Value> {
            vec![Value::Launcher(launcher_9()), Value::Clipboard(ClipSettings { max_items: 30, ..ClipSettings::default() })]
        }

        /// J2, a one-off failure: a rename after the commit fails; the replacement says unfinished, no file is written
        /// in this run (a save afterwards included), and the next start finishes the import before it loads.
        #[test]
        fn j2_a_rename_that_fails_once_is_finished_at_the_next_start() {
            let dir = start_folder("once");
            let store = Store::open(&dir).unwrap();
            load_all(&store);
            let held = hold(&dir.join("clipboard.json"));
            let r = store.replace(Replacement { values: new_launcher_and_clip(), user: None, autostart: None, expect: Vec::new() }, &mut |_| true);
            assert!(matches!(r, Err(ReplaceError::Unfinished)), "{r:?}");
            drop(held);
            let on_disk = listing(&dir);
            store.save_settings(&Settings { pinned_limit: 4, ..Settings::default() });
            store.save_user_data(&UserData::default());
            assert!(store.flush(Duration::from_secs(5)));
            assert_eq!(listing(&dir), on_disk, "J2: nothing is written in this run");
            drop(store);
            let next = Store::open(&dir).unwrap();
            assert_eq!(next.load_settings(), launcher_9());
            assert_eq!(next.load_clip_settings().max_items, 30, "J1: the rest of the import, not the old file");
            let start = next.cutoff();
            // A start never applies clipboard limits, and says so (04's integration with PR 9).
            assert_eq!(start.report, vec![(Holder::Group(Group::Clipboard), Report::LimitsNotApplied)]);
            drop(next);
            assert!(!dir.join(journal::MANIFEST).exists());
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// J2, a failure that persists: the next start cannot finish either; nothing is loaded (defaults), the start
        /// notice says an import waits, and nothing is written; a later start that can finishes it.
        #[test]
        fn j2_a_rename_that_keeps_failing_freezes_the_next_start_too() {
            let dir = start_folder("persist");
            let store = Store::open(&dir).unwrap();
            load_all(&store);
            let held = hold(&dir.join("clipboard.json"));
            assert!(matches!(store.replace(Replacement { values: new_launcher_and_clip(), user: None, autostart: None, expect: Vec::new() }, &mut |_| true), Err(ReplaceError::Unfinished)));
            drop(store);
            let next = Store::open(&dir).unwrap();
            assert_eq!(next.load_settings(), Settings::default(), "J2: not loaded while the journal waits");
            assert_eq!(next.load_user_data(), UserData::default());
            let start = next.cutoff();
            assert!(start.report.iter().any(|(_, r)| *r == Report::ImportPending), "{:?}", start.report);
            assert!(ft_prefs_core::notice::report_notice(&start.report).unwrap().contains("还没有完成"));
            let on_disk = listing(&dir);
            next.save_settings(&Settings { pinned_limit: 4, ..Settings::default() });
            assert!(matches!(next.replace(Replacement { values: new_values(), user: None, autostart: None, expect: Vec::new() }, &mut |_| true), Err(ReplaceError::Pending)));
            assert!(next.flush(Duration::from_secs(5)));
            assert_eq!(listing(&dir), on_disk, "J2: nothing written");
            drop(next);
            drop(held);
            let last = Store::open(&dir).unwrap();
            assert_eq!(last.load_settings(), launcher_9());
            assert_eq!(last.load_clip_settings().max_items, 30);
            drop(last);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// J5a, J5b: the run applies the startup entry once after its files; refused, the result is the run's to tell,
        /// the journal stays only until it is told, and nothing is tried again at the next start.
        #[test]
        fn j5_the_run_applies_the_startup_entry_once() {
            let dir = start_folder("intent");
            let store = Store::open(&dir).unwrap();
            load_all(&store);
            let mut calls = 0;
            let c = store
                .replace(Replacement { values: new_launcher_and_clip(), user: None, autostart: Some(Intent { on: true }), expect: Vec::new() }, &mut |_| {
                    calls += 1;
                    false
                })
                .unwrap();
            assert_eq!((c.autostart, calls), (Some(false), 1));
            assert!(dir.join(journal::MANIFEST).exists(), "kept until the result is told");
            assert!(store.close_journal());
            assert!(!dir.join(journal::MANIFEST).exists(), "J5a: no intent outlives the run");
            drop(store);
            let next = Store::open(&dir).unwrap();
            assert_eq!(next.load_settings(), launcher_9());
            assert!(next.cutoff().report.is_empty(), "J5b: nothing is told or tried again");
            drop(next);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// J5c: a start that finds a journal with a startup entry, its files left to finish or all in place, finishes
        /// the files, applies nothing, and its start notice tells; the record goes once closed. A replacement while
        /// such a record is still there tells about it first and changes nothing.
        #[test]
        fn j5_a_start_never_applies_the_startup_entry() {
            for left in [true, false] {
                let dir = start_folder(if left { "j5c-left" } else { "j5c-settled" });
                let manifest = r#"{"v":1,"files":[{"name":"settings.json","keep":null}],"autostart":{"on":true}}"#;
                std::fs::write(dir.join(journal::MANIFEST), manifest).unwrap();
                let new = Value::Launcher(launcher_9()).encode();
                if left {
                    std::fs::write(dir.join(journal::tmp("settings.json")), &new).unwrap();
                } else {
                    std::fs::write(dir.join("settings.json"), &new).unwrap();
                }
                let store = Store::open(&dir).unwrap();
                load_all(&store);
                assert_eq!(store.load_settings(), launcher_9());
                let start = store.cutoff();
                assert_eq!(start.report, vec![(Holder::Group(Group::Preferences), Report::StartupNotApplied(true)), (Holder::Group(Group::Clipboard), Report::LimitsNotApplied)]);
                assert!(ft_prefs_core::notice::report_notice(&start.report).unwrap().contains("可能没有应用"));
                assert!(dir.join(journal::MANIFEST).exists(), "kept until the start notice is placed");
                let r = store.replace(Replacement { values: new_values(), user: None, autostart: None, expect: Vec::new() }, &mut |_| panic!("J5c"));
                assert!(matches!(r, Err(ReplaceError::Earlier(true))), "{r:?}");
                assert_eq!(store.load_settings(), launcher_9(), "nothing changed");
                store.close_journal();
                assert!(!dir.join(journal::MANIFEST).exists());
                assert!(store.replace(Replacement { values: new_values(), user: None, autostart: None, expect: Vec::new() }, &mut |_| panic!("J5c")).is_ok());
                drop(store);
                let _ = std::fs::remove_dir_all(&dir);
            }
        }

        /// Review 3, G1 2: a start that finishes a journal with a file to keep and a startup choice reports both in
        /// the one start notice; nothing waits in the kept-file queue for the first drain of the mailboxes to place
        /// over it, and the report is taken once.
        #[test]
        fn a_keep_at_start_is_in_the_start_notice_with_the_startup_warning() {
            let dir = start_folder("keep-at-start");
            let keep = journal::keep_name_for("clipboard.json", 7, 0);
            std::fs::write(dir.join("clipboard.json"), "{ unusable").unwrap();
            std::fs::write(dir.join(journal::tmp("clipboard.json")), Value::Clipboard(ClipSettings { max_items: 30, ..ClipSettings::default() }).encode()).unwrap();
            std::fs::write(dir.join(journal::MANIFEST), format!(r#"{{"v":1,"files":[{{"name":"clipboard.json","keep":"{keep}"}}],"autostart":{{"on":true}}}}"#)).unwrap();
            let store = Store::open(&dir).unwrap();
            load_all(&store);
            assert_eq!(store.load_clip_settings().max_items, 30);
            assert!(store.take_kept().is_empty(), "nothing for the first drain to place");
            let start = store.cutoff();
            assert_eq!(
                start.report,
                vec![
                    (Holder::Group(Group::Preferences), Report::StartupNotApplied(true)),
                    (Holder::Group(Group::Clipboard), Report::LimitsNotApplied),
                    (Holder::Group(Group::Clipboard), Report::KeptByImport(keep.clone()))
                ]
            );
            let text = ft_prefs_core::notice::report_notice(&start.report).unwrap();
            assert!(text.contains("可能没有应用") && text.contains("剪贴板历史的最大条数") && text.contains(&keep), "{text}");
            // The first drain holds the notices and releases them with nothing new: the start notice stays.
            assert_eq!(ft_prefs_core::notice::Held::new().release(&text, None), None);
            assert!(store.cutoff().report.iter().all(|(_, r)| !matches!(r, Report::KeptByImport(_))), "taken once");
            assert_eq!(std::fs::read_to_string(dir.join(&keep)).unwrap(), "{ unusable");
            drop(store);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Review 4, G2: a start that stopped, or failed once, after it moved a file to its keep name and before or
        /// after it installed the temporary file: the next start finishes the journal and still names the kept file in
        /// its notice, once, and the disk holds the new file and the old one under its keep name.
        #[test]
        fn a_keep_made_by_an_interrupted_start_is_still_named() {
            for replaced in [false, true] {
                let dir = start_folder(if replaced { "keep-then-replaced" } else { "keep-then-stop" });
                let keep = journal::keep_name_for("clipboard.json", 7, 0);
                let new = Value::Clipboard(ClipSettings { max_items: 30, ..ClipSettings::default() }).encode();
                // The original is already under its keep name; the temporary file is still there or already installed.
                std::fs::remove_file(dir.join("clipboard.json")).ok();
                std::fs::write(dir.join(&keep), "{ unusable").unwrap();
                std::fs::write(dir.join(if replaced { "clipboard.json".to_string() } else { journal::tmp("clipboard.json") }), &new).unwrap();
                std::fs::write(dir.join(journal::MANIFEST), format!(r#"{{"v":1,"files":[{{"name":"clipboard.json","keep":"{keep}"}}],"autostart":null}}"#)).unwrap();
                let store = Store::open(&dir).unwrap();
                load_all(&store);
                assert_eq!(store.load_clip_settings().max_items, 30, "replaced {replaced}");
                let start = store.cutoff();
                assert_eq!(
                    start.report,
                    vec![(Holder::Group(Group::Clipboard), Report::LimitsNotApplied), (Holder::Group(Group::Clipboard), Report::KeptByImport(keep.clone()))],
                    "replaced {replaced}"
                );
                let text = ft_prefs_core::notice::report_notice(&start.report).unwrap();
                assert!(text.contains(&keep) && text.contains("剪贴板历史"), "{text}");
                assert!(store.cutoff().report.iter().all(|(_, r)| !matches!(r, Report::KeptByImport(_))), "taken once");
                assert_eq!(std::fs::read_to_string(dir.join(&keep)).unwrap(), "{ unusable");
                assert_eq!(std::fs::read_to_string(dir.join("clipboard.json")).unwrap(), new);
                assert!(!dir.join(journal::tmp("clipboard.json")).exists() && !dir.join(journal::MANIFEST).exists());
                drop(store);
                let _ = std::fs::remove_dir_all(&dir);
            }
        }

        /// PR 10's L1 (fix round 3): a store whose four group files hold their defaults, loaded, and a run of the
        /// journal through it as an import's (its startup entry asked for, so the record stays until it is closed).
        /// The clipboard limits the journal wrote; the limits step then saves `lowered` through the store, as PR 9's
        /// save does: queued, not yet written.
        fn l1_run(tag: &str) -> (Hand, ClipSettings, ClipSettings) {
            let h = Hand::new(tag);
            for g in Group::ALL {
                std::fs::write(h.path(g), Value::default_for(g).encode()).unwrap();
                let _ = h.load(g);
            }
            let wrote = ClipSettings::default();
            let r = replace(&h.dir, &h.files, &h.shared, Replacement { values: vec![Value::Clipboard(wrote)], user: None, autostart: Some(Intent { on: false }), expect: Vec::new() }, &mut |_| true);
            assert!(r.is_ok(), "{r:?}");
            assert!(h.dir.join(journal::MANIFEST).exists(), "the record stays until the run closes it");
            let lowered = ClipSettings { max_items: 30, ..wrote };
            h.save(&Value::Clipboard(lowered)).unwrap();
            (h, wrote, lowered)
        }

        /// The next start on the folder: whether it says the limits may not have been applied, and the clipboard file.
        fn l1_start(h: &Hand) -> (bool, Value) {
            let store = Store::open(&h.dir).unwrap();
            load_all(&store);
            let told = store.cutoff().report.iter().any(|(_, r)| *r == Report::LimitsNotApplied);
            drop(store);
            (told, h.on_disk(Group::Clipboard))
        }

        /// L1 (a): the writer is held back (no batch runs) when the run reports its result and asks to close: the flush
        /// does not confirm and the record stays. A stop there: the next start says the fixed sentence, and the file
        /// has the limits the journal wrote.
        #[test]
        fn l1_a_a_delayed_writer_leaves_the_record_and_the_start_tells() {
            let (h, wrote, _) = l1_run("l1-a");
            assert!(!close_journal_on_disk(&h.dir, &h.files, &h.shared, Duration::from_millis(200)));
            assert!(h.dir.join(journal::MANIFEST).exists(), "not confirmed: the record stays");
            assert_eq!(l1_start(&h), (true, Value::Clipboard(wrote)));
        }

        /// L1 (b): the first write of `clipboard.json` is refused (folders where its temporary file goes) under the
        /// real writer loop: the record stays open while the save is unconfirmed, the old file stays; once the retry
        /// can write, the next flow's call closes it and the file holds the limits the run reported.
        #[test]
        fn l1_b_a_refused_write_keeps_the_record_until_the_retry_wrote() {
            let (h, wrote, lowered) = l1_run("l1-b");
            let blocker = h.path(Group::Clipboard);
            temps(&blocker).for_each(|t| std::fs::create_dir(t).unwrap());
            let writer = h.spawn_writer();
            assert!(!close_journal_on_disk(&h.dir, &h.files, &h.shared, Duration::from_millis(300)));
            assert!(h.dir.join(journal::MANIFEST).exists(), "unconfirmed: the record stays");
            assert_eq!(h.on_disk(Group::Clipboard), Value::Clipboard(wrote), "the old file");
            temps(&blocker).for_each(|t| std::fs::remove_dir(t).unwrap());
            assert!(close_journal_on_disk(&h.dir, &h.files, &h.shared, Duration::from_secs(5)), "the next flow's call, once the retry wrote");
            assert!(!h.dir.join(journal::MANIFEST).exists());
            assert_eq!(h.on_disk(Group::Clipboard), Value::Clipboard(lowered));
            h.stop();
            writer.join().unwrap();
        }

        /// L1 (c): a stop before the flush confirms, after it and before the close, and after the close. The next start
        /// tells exactly when the record is there; when it is gone, the file has the limits the run reported. Never a
        /// missing record with the old limits.
        #[test]
        fn l1_c_at_every_stop_the_start_tells_or_the_limits_are_on_disk() {
            for stop in 0..3 {
                let (h, _, lowered) = l1_run("l1-c");
                if stop >= 1 {
                    assert!(h.flush().iter().all(|s| *s == Step::Written), "stop {stop}");
                }
                if stop >= 2 {
                    assert!(close_journal_on_disk(&h.dir, &h.files, &h.shared, Duration::from_secs(1)), "stop {stop}");
                }
                let record = h.dir.join(journal::MANIFEST).exists();
                let (told, file) = l1_start(&h);
                assert_eq!(told, record, "stop {stop}: told exactly when the record is there");
                assert!(told || file == Value::Clipboard(lowered), "stop {stop}: record {record}, file {file:?}");
                assert_eq!(record, stop < 2, "stop {stop}");
            }
        }

        /// Fix round 4, G2 A: the flush confirms but the manifest cannot be removed (held open with no sharing): the
        /// close answers that it is not gone, so the caller keeps trying; once the file is free the next call closes it.
        #[test]
        fn g2_a_a_close_that_could_not_remove_the_record_says_so() {
            use std::os::windows::fs::OpenOptionsExt;
            let (h, _, lowered) = l1_run("g2-a");
            assert!(h.flush().iter().all(|s| *s == Step::Written));
            let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(h.dir.join(journal::MANIFEST)).unwrap();
            assert!(!close_journal_on_disk(&h.dir, &h.files, &h.shared, Duration::from_secs(1)), "on disk, but the record is not gone");
            assert!(!close_journal(&h.dir, &h.files), "the plain close says the same");
            drop(held);
            assert!(h.dir.join(journal::MANIFEST).exists(), "the record stays while it is held");
            assert!(close_journal_on_disk(&h.dir, &h.files, &h.shared, Duration::from_secs(1)), "the file free: closed");
            assert!(!h.dir.join(journal::MANIFEST).exists());
            assert_eq!(h.on_disk(Group::Clipboard), Value::Clipboard(lowered));
        }

        /// J2, J4: a manifest not of this build's form (review 3's record, a file without its `keep`) is left byte for
        /// byte, with the temporary file it would install; nothing is loaded or saved in this run. The notice names
        /// `import.pending` and promises no later start (review 4, G3), and an import is refused by that name.
        #[test]
        fn a_refused_manifest_freezes_and_changes_nothing() {
            let dir = start_folder("refused");
            std::fs::write(dir.join(journal::MANIFEST), r#"{"v":1,"files":[{"name":"settings.json"}],"autostart":null}"#).unwrap();
            std::fs::write(dir.join(journal::tmp("settings.json")), Value::Launcher(launcher_9()).encode()).unwrap();
            let on_disk = listing(&dir);
            let store = Store::open(&dir).unwrap();
            assert_eq!(store.load_settings(), Settings::default(), "not loaded over what it may name");
            load_all(&store);
            let start = store.cutoff();
            assert!(start.report.iter().any(|(_, r)| *r == Report::ImportRefused), "{:?}", start.report);
            assert!(start.report.iter().all(|(_, r)| *r != Report::ImportPending), "not described as temporary");
            let text = ft_prefs_core::notice::report_notice(&start.report).unwrap();
            assert!(text.contains(journal::MANIFEST) && text.contains("默认设置") && text.contains("不保存任何更改"), "{text}");
            assert!(!text.contains("下次启动时会再完成"), "{text}");
            store.save_settings(&Settings { pinned_limit: 4, ..Settings::default() });
            let r = store.replace(Replacement { values: new_values(), user: None, autostart: None, expect: Vec::new() }, &mut |_| panic!("not committed"));
            assert!(matches!(&r, Err(ReplaceError::InTheWay(name)) if name == journal::MANIFEST), "{r:?}");
            assert!(store.flush(Duration::from_secs(5)));
            assert_eq!(listing(&dir), on_disk, "no byte changed");
            drop(store);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// G1-1, save first: a committed journal waits (its launcher file already renamed, its clipboard rename
        /// blocked), and a save is made and flushed before any load. The writer looks at the journal before the batch,
        /// cannot finish it, freezes the store and drops the save: the committed launcher file is not overwritten.
        #[test]
        fn g1_1_a_save_before_the_first_load_waits_for_the_journal() {
            let dir = start_folder("save-first");
            std::fs::write(dir.join(journal::MANIFEST), r#"{"v":1,"files":[{"name":"settings.json","keep":null},{"name":"clipboard.json","keep":null}],"autostart":null}"#).unwrap();
            std::fs::write(dir.join("settings.json"), Value::Launcher(launcher_9()).encode()).unwrap();
            std::fs::write(dir.join(journal::tmp("clipboard.json")), Value::Clipboard(ClipSettings { max_items: 30, ..ClipSettings::default() }).encode()).unwrap();
            let held = hold(&dir.join("clipboard.json"));
            let on_disk = listing(&dir);
            let store = Store::open(&dir).unwrap();
            store.save_settings(&Settings { pinned_limit: 4, ..Settings::default() });
            store.save_user_data(&UserData::default());
            assert!(store.flush(Duration::from_secs(5)));
            assert_eq!(listing(&dir), on_disk, "J2: nothing written before or after the journal was looked at");
            assert_eq!(store.load_settings(), Settings::default(), "frozen: not loaded");
            store.save_settings(&Settings { pinned_limit: 5, ..Settings::default() });
            assert!(store.flush(Duration::from_secs(5)));
            assert_eq!(listing(&dir), on_disk);
            drop(store);
            drop(held);
            let next = Store::open(&dir).unwrap();
            assert_eq!(next.load_settings(), launcher_9());
            assert_eq!(next.load_clip_settings().max_items, 30);
            drop(next);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// G1-1, the barrier across the freeze: saves race a replacement that commits and cannot finish. Whatever the
        /// order, no save is queued after the freeze and none is written after the replacement.
        #[test]
        fn g1_1_no_save_crosses_the_freeze() {
            for round in 0..5 {
                let dir = start_folder(&format!("barrier-{round}"));
                let store = Arc::new(Store::open(&dir).unwrap());
                load_all(&store);
                let held = hold(&dir.join("clipboard.json"));
                let barrier = Arc::new(std::sync::Barrier::new(2));
                let saver = {
                    let (store, barrier) = (store.clone(), barrier.clone());
                    std::thread::spawn(move || {
                        barrier.wait();
                        for n in 0..40 {
                            store.save_settings(&Settings { pinned_limit: 1 + n % 8, ..Settings::default() });
                        }
                    })
                };
                barrier.wait();
                let r = store.replace(Replacement { values: new_launcher_and_clip(), user: None, autostart: None, expect: Vec::new() }, &mut |_| true);
                assert!(matches!(r, Err(ReplaceError::Unfinished)), "{r:?}");
                saver.join().unwrap();
                assert!(store.shared.pending.lock().unwrap().files.is_empty(), "no save queued after the freeze");
                let on_disk = listing(&dir);
                assert!(store.flush(Duration::from_secs(5)));
                assert_eq!(listing(&dir), on_disk, "nothing written after the freeze");
                drop(held);
                drop(Arc::try_unwrap(store).ok().unwrap());
                let next = Store::open(&dir).unwrap();
                assert_eq!(next.load_settings(), launcher_9(), "the committed import, not a racing save");
                drop(next);
                let _ = std::fs::remove_dir_all(&dir);
            }
        }

        fn wait_for(within: Duration, mut f: impl FnMut() -> bool) -> bool {
            let end = Instant::now() + within;
            while Instant::now() < end {
                if f() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            f()
        }
    }
}
