//! The roll-forward journal that makes an import, or a restore, all or nothing (SAFE-405): after a failure, a power
//! cut or the program being ended, the settings and command data are wholly the old or wholly the new.
//!
//! What must hold (design section 10, J1 to J5):
//! - **J1, all old or all new.** Before the commit point no original file is moved, renamed or changed. A file that
//!   must be kept under another name is moved by a step the manifest records, after the commit.
//! - **J2, committed means finished first.** A committed manifest is rolled forward before anything is loaded; a
//!   roll-forward that cannot finish leaves the journal in place (the store then writes no group file in this run).
//! - **J3, one owner.** The journal runs only in the process that owns the data folder (the store's first load).
//! - **J4, only its own files.** Every pass acts only on [`FILES`], their temporary names, their keep names, the
//!   manifest and the staging record. A manifest or staging record naming anything else, or of a form this build does
//!   not know, is refused and left in place; nothing is deleted on its account. Temporary files are created
//!   exclusively, and only those a staging record names are ever removed.
//! - **J5, the startup entry.** It cannot be atomic with the files: the committed intent stays in the manifest until
//!   the entry is set, and is dropped when the entry was changed since the commit.
//!
//! One run, over a [`Disk`] (the data folder):
//! 1. Nothing of the journal's may be in the way: no staging record, no temporary or keep name, and no manifest
//!    unless one whose files are all in place (only a startup entry waits), which is removed first.
//! 2. `import.staging` names the temporary files the run will create; it is created exclusively and forced to disk.
//! 3. Each file's new text goes to `<file>.import-tmp`, created exclusively and forced to disk.
//! 4. The manifest goes to `import.pending.tmp`, then is renamed to `import.pending`. **This is the commit point.**
//! 5. The staging record is removed; each file is moved to its keep name if the manifest says so, then each
//!    temporary file is renamed over its file, every rename forced to disk before the next.
//! 6. The startup entry is set; the manifest is removed once it is.

use std::collections::BTreeSet;
use std::io;

use serde::{Deserialize, Serialize};

/// The files a run may replace: the four group files and `userdata.json`.
pub const FILES: [&str; 5] = ["settings.json", "clipboard.json", "actions.json", "preferences.json", "userdata.json"];
/// The manifest, in the data folder.
pub const MANIFEST: &str = "import.pending";
/// The manifest's own temporary name.
pub const MANIFEST_TMP: &str = "import.pending.tmp";
/// The record of the temporary files a run creates, so a later pass removes only those.
pub const STAGING: &str = "import.staging";
/// Appended to a file's name for its new text.
pub const TMP_SUFFIX: &str = ".import-tmp";
/// A manifest or staging record larger than this was not written by this program.
pub const RECORD_CAP: usize = 64 * 1024;
const VERSION: u32 = 1;

/// The data folder, as the journal uses it. Names are plain file names in the folder.
pub trait Disk {
    /// Creates `name`, which must not exist (an existing one is never truncated: `AlreadyExists`), writes it whole and
    /// forces it to disk before returning.
    fn create_synced(&mut self, name: &str, bytes: &[u8]) -> io::Result<()>;
    /// Renames `from` over `to` in one step, replacing `to`, and returns once the rename is on disk.
    fn replace(&mut self, from: &str, to: &str) -> io::Result<()>;
    /// Renames `from` to `to`, which must not exist, and returns once the rename is on disk.
    fn rename_new(&mut self, from: &str, to: &str) -> io::Result<()>;
    fn exists(&self, name: &str) -> io::Result<bool>;
    /// The file's bytes, at most [`RECORD_CAP`] and one more; `None` when it does not exist.
    fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>>;
    /// Removes `name`; a missing file is not an error.
    fn remove(&mut self, name: &str) -> io::Result<()>;
}

/// One file a run replaces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// One of [`FILES`].
    pub name: String,
    pub text: String,
    /// The file is moved to this name after the commit, before its replacement (a file that could not be used or read
    /// is kept, as a save keeps it). From [`keep_name_for`].
    pub keep: Option<String>,
}

/// The startup entry a run sets: `on`, and the state it had when the run began, if known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Intent {
    pub on: bool,
    pub from: Option<bool>,
}

/// What one run writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub files: Vec<Entry>,
    /// The startup entry's new state; `None` leaves it alone.
    pub autostart: Option<Intent>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestFile {
    name: String,
    keep: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    v: u32,
    files: Vec<ManifestFile>,
    autostart: Option<Intent>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Staging {
    v: u32,
    temps: Vec<String>,
}

/// The temporary name of one of [`FILES`].
pub fn tmp(name: &str) -> String {
    format!("{name}{TMP_SUFFIX}")
}

/// A keep name as the store's own keeping makes them: `<file>.unreadable-<seconds>[-<n>]`.
pub fn keep_name_for(name: &str, secs: u64, n: u32) -> String {
    if n == 0 {
        format!("{name}.unreadable-{secs}")
    } else {
        format!("{name}.unreadable-{secs}-{n}")
    }
}

fn is_keep_name(name: &str, keep: &str) -> bool {
    let Some(rest) = keep.strip_prefix(name).and_then(|r| r.strip_prefix(".unreadable-")) else { return false };
    let mut parts = rest.split('-');
    let digits = |p: Option<&str>| p.is_some_and(|p| !p.is_empty() && p.len() <= 20 && p.bytes().all(|b| b.is_ascii_digit()));
    let secs = parts.next();
    let n = parts.next();
    digits(secs) && (n.is_none() || digits(n)) && parts.next().is_none()
}

fn temps_allowed() -> BTreeSet<String> {
    FILES.iter().map(|n| tmp(n)).chain([MANIFEST_TMP.to_string()]).collect()
}

fn check_files(files: &[ManifestFile]) -> Result<(), String> {
    if files.is_empty() {
        return Err("no files".into());
    }
    let mut seen = BTreeSet::new();
    for f in files {
        if !FILES.contains(&f.name.as_str()) {
            return Err(format!("names {:?}, not a file of the journal's", f.name));
        }
        if !seen.insert(f.name.as_str()) {
            return Err(format!("names {} twice", f.name));
        }
        if let Some(k) = &f.keep {
            if !is_keep_name(&f.name, k) {
                return Err(format!("keeps {} as {k:?}, not a keep name", f.name));
            }
        }
    }
    Ok(())
}

fn parse_manifest(bytes: &[u8]) -> Result<Manifest, String> {
    if bytes.len() > RECORD_CAP {
        return Err("too large".into());
    }
    let m: Manifest = serde_json::from_slice(bytes).map_err(|e| format!("not a manifest ({e})"))?;
    if m.v != VERSION {
        return Err(format!("version {}", m.v));
    }
    check_files(&m.files)?;
    Ok(m)
}

/// Why a staging record is not taken. `torn`: it is not whole JSON text, which only a stop while it was being created
/// leaves; no temporary file existed yet then, so the record alone is removed.
struct StagingRefused {
    torn: bool,
    why: String,
}

fn parse_staging(bytes: &[u8]) -> Result<Staging, StagingRefused> {
    let refused = |why: String| StagingRefused { torn: false, why };
    if bytes.len() > RECORD_CAP {
        return Err(refused("too large".into()));
    }
    let s: Staging = serde_json::from_slice(bytes).map_err(|e| StagingRefused {
        torn: matches!(e.classify(), serde_json::error::Category::Eof | serde_json::error::Category::Syntax),
        why: format!("not a staging record ({e})"),
    })?;
    if s.v != VERSION {
        return Err(refused(format!("version {}", s.v)));
    }
    let allowed = temps_allowed();
    let mut seen = BTreeSet::new();
    for t in &s.temps {
        if !allowed.contains(t) {
            return Err(refused(format!("names {t:?}, not a temporary file of the journal's")));
        }
        if !seen.insert(t.as_str()) {
            return Err(refused(format!("names {t} twice")));
        }
    }
    Ok(s)
}

fn json<T: Serialize>(v: &T) -> Vec<u8> {
    serde_json::to_vec(v).expect("plain data serializes")
}

/// Every file of the manifest is in place: no temporary file of it is left.
fn settled(disk: &dyn Disk, m: &Manifest) -> io::Result<bool> {
    for f in &m.files {
        if disk.exists(&tmp(&f.name))? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Why a run did not reach its commit point. Either way nothing changed.
#[derive(Debug)]
pub enum NotRun {
    /// Something of a journal's is in the data folder: this name.
    InTheWay(String),
    /// A step before the commit failed. The temporary files this run created were removed as far as possible.
    Failed(io::Error),
}

impl From<io::Error> for NotRun {
    fn from(e: io::Error) -> NotRun {
        NotRun::Failed(e)
    }
}

/// What a committed run did after the commit point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Committed {
    /// Every file is in place. When not, the manifest stays and the next start finishes the renames (J2).
    pub finished: bool,
    /// `Some(set)` when the plan sets the startup entry and the files are in place. When the entry was not set, the
    /// manifest stays, so the next start tries again (J5).
    pub autostart: Option<bool>,
    /// The files moved to their keep names, as `(file, keep name)`.
    pub kept: Vec<(String, String)>,
}

/// Runs `plan`. `set_autostart` sets the startup entry and says whether it succeeded.
pub fn run(disk: &mut dyn Disk, plan: &Plan, set_autostart: &mut dyn FnMut(Intent) -> bool) -> Result<Committed, NotRun> {
    let files: Vec<ManifestFile> = plan.files.iter().map(|e| ManifestFile { name: e.name.clone(), keep: e.keep.clone() }).collect();
    check_files(&files).map_err(|e| NotRun::Failed(io::Error::other(format!("the plan {e}"))))?;
    // 1. Nothing in the way. A settled manifest only keeps a startup intent, which this run supersedes.
    let mut superseded = false;
    if let Some(b) = disk.read(MANIFEST)? {
        match parse_manifest(&b) {
            Ok(m) if settled(disk, &m)? => superseded = true,
            _ => return Err(NotRun::InTheWay(MANIFEST.into())),
        }
    }
    let temps: Vec<String> = files.iter().map(|f| tmp(&f.name)).chain([MANIFEST_TMP.to_string()]).collect();
    let keeps = files.iter().filter_map(|f| f.keep.clone());
    for name in [STAGING.to_string()].into_iter().chain(temps.iter().cloned()).chain(keeps) {
        if disk.exists(&name)? {
            return Err(NotRun::InTheWay(name));
        }
    }
    if superseded {
        disk.remove(MANIFEST)?;
    }
    // 2. The staging record, before any temporary file exists.
    match disk.create_synced(STAGING, &json(&Staging { v: VERSION, temps: temps.clone() })) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(NotRun::InTheWay(STAGING.into())),
        Err(e) => {
            let _ = disk.remove(STAGING);
            return Err(NotRun::Failed(e));
        }
    }
    // 3, 4. The temporary files, then the commit.
    let mut made: Vec<String> = Vec::new();
    let manifest = Manifest { v: VERSION, files: files.clone(), autostart: plan.autostart };
    let mut prepare = || -> Result<(), NotRun> {
        for (e, t) in plan.files.iter().zip(&temps) {
            create(disk, t, e.text.as_bytes(), &mut made)?;
        }
        create(disk, MANIFEST_TMP, &json(&manifest), &mut made)?;
        disk.replace(MANIFEST_TMP, MANIFEST)?;
        Ok(())
    };
    if let Err(e) = prepare() {
        let mut clean = true;
        for t in made.iter().rev() {
            clean &= disk.remove(t).is_ok();
        }
        if clean {
            // Left in place otherwise: the next start removes what it names.
            let _ = disk.remove(STAGING);
        }
        return Err(e);
    }
    // 5. Committed: from here on the new state is the one a restart finishes.
    let _ = disk.remove(STAGING);
    let Ok(kept) = roll(disk, &files) else { return Ok(Committed { finished: false, autostart: None, kept: Vec::new() }) };
    // 6.
    let autostart = plan.autostart.map(&mut *set_autostart);
    if autostart != Some(false) {
        let _ = disk.remove(MANIFEST);
    }
    Ok(Committed { finished: true, autostart, kept })
}

/// Creates a temporary file, noting it as this run's unless it was there already.
fn create(disk: &mut dyn Disk, name: &str, bytes: &[u8], made: &mut Vec<String>) -> Result<(), NotRun> {
    match disk.create_synced(name, bytes) {
        Ok(()) => {
            made.push(name.to_string());
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(NotRun::InTheWay(name.to_string())),
        Err(e) => {
            made.push(name.to_string());
            Err(NotRun::Failed(e))
        }
    }
}

/// Step 5 for every file whose temporary file is still there; returns the files moved to their keep names.
fn roll(disk: &mut dyn Disk, files: &[ManifestFile]) -> io::Result<Vec<(String, String)>> {
    let mut kept = Vec::new();
    for f in files {
        let t = tmp(&f.name);
        if !disk.exists(&t)? {
            continue;
        }
        if let Some(k) = &f.keep {
            if disk.exists(&f.name)? && !disk.exists(k)? {
                disk.rename_new(&f.name, k)?;
                kept.push((f.name.clone(), k.clone()));
            }
        }
        disk.replace(&t, &f.name)?;
    }
    Ok(kept)
}

/// What [`recover`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recovered {
    /// No manifest.
    Nothing,
    /// A committed run is finished: these files hold its texts. `waits`: the startup entry still to be set by
    /// [`finish`]; the manifest stays until then.
    Finished { files: Vec<String>, kept: Vec<(String, String)>, waits: Option<Intent> },
    /// A manifest this build does not take, left in place (J4): why. The files are left as they are.
    Refused(String),
}

/// At the first load, in the process that owns the data folder (J3). `Err`: a committed run could not be finished;
/// the manifest stays (J2). Clean-up problems are only noted: they leave the files whole.
pub fn recover(disk: &mut dyn Disk, note: &mut dyn FnMut(String)) -> io::Result<Recovered> {
    let outcome = match disk.read(MANIFEST)? {
        None => Recovered::Nothing,
        Some(b) => match parse_manifest(&b) {
            Err(why) => {
                note(format!("{MANIFEST} refused, left in place: {why}"));
                return Ok(Recovered::Refused(why));
            }
            Ok(m) => {
                let kept = roll(disk, &m.files)?;
                if m.autostart.is_none() {
                    if let Err(e) = disk.remove(MANIFEST) {
                        note(format!("{MANIFEST} not removed ({e}); its files are in place"));
                    }
                }
                Recovered::Finished { files: m.files.into_iter().map(|f| f.name).collect(), kept, waits: m.autostart }
            }
        },
    };
    clean(disk, note);
    Ok(outcome)
}

/// Removes the temporary files a staging record names, then the record.
fn clean(disk: &mut dyn Disk, note: &mut dyn FnMut(String)) {
    let s = match disk.read(STAGING) {
        Ok(None) => return,
        Err(e) => return note(format!("{STAGING} not read ({e})")),
        Ok(Some(b)) => match parse_staging(&b) {
            Ok(s) => s,
            Err(StagingRefused { torn: true, why }) => {
                note(format!("{STAGING} cut short, removed alone: {why}"));
                if let Err(e) = disk.remove(STAGING) {
                    note(format!("{STAGING} not removed ({e})"));
                }
                return;
            }
            Err(StagingRefused { why, .. }) => return note(format!("{STAGING} refused, left in place: {why}")),
        },
    };
    let mut all = true;
    for t in &s.temps {
        if let Err(e) = disk.remove(t) {
            note(format!("{t} not removed ({e})"));
            all = false;
        }
    }
    if all {
        if let Err(e) = disk.remove(STAGING) {
            note(format!("{STAGING} not removed ({e})"));
        }
    }
}

/// What became of a startup entry a manifest kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waited {
    /// Set to this state; the manifest is gone.
    Set(bool),
    /// Still not set to this state; the manifest stays for the next start.
    Failed(bool),
    /// The entry was changed since the commit: the intent is dropped with the manifest.
    Dropped,
}

/// Sets the startup entry a settled manifest keeps. `set` answers `Some(set)`, or `None` when the entry was changed
/// since the commit. `None` when nothing waited.
pub fn finish(disk: &mut dyn Disk, set: &mut dyn FnMut(Intent) -> Option<bool>) -> io::Result<Option<Waited>> {
    let Some(b) = disk.read(MANIFEST)? else { return Ok(None) };
    let Ok(m) = parse_manifest(&b) else { return Ok(None) };
    if !settled(disk, &m)? {
        return Ok(None);
    }
    let Some(i) = m.autostart else {
        disk.remove(MANIFEST)?;
        return Ok(None);
    };
    let waited = match set(i) {
        Some(true) => Waited::Set(i.on),
        Some(false) => return Ok(Some(Waited::Failed(i.on))),
        None => Waited::Dropped,
    };
    disk.remove(MANIFEST)?;
    Ok(Some(waited))
}

/// The user changed the startup entry: a kept intent must never be replayed over it (J5). True when one was dropped.
pub fn drop_intent(disk: &mut dyn Disk) -> io::Result<bool> {
    let Some(b) = disk.read(MANIFEST)? else { return Ok(false) };
    let Ok(m) = parse_manifest(&b) else { return Ok(false) };
    if m.autostart.is_none() {
        return Ok(false);
    }
    if settled(disk, &m)? {
        disk.remove(MANIFEST)?;
    } else {
        // The files still wait: the manifest is written again without the intent.
        let mut made = Vec::new();
        create(disk, MANIFEST_TMP, &json(&Manifest { autostart: None, ..m }), &mut made).map_err(|e| match e {
            NotRun::Failed(e) => e,
            NotRun::InTheWay(n) => io::Error::other(format!("{n} is in the way")),
        })?;
        if let Err(e) = disk.replace(MANIFEST_TMP, MANIFEST) {
            let _ = disk.remove(MANIFEST_TMP);
            return Err(e);
        }
    }
    Ok(true)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::Cell;
    use std::collections::BTreeMap;
    use std::rc::Rc;

    /// How the in-memory disk fails.
    #[derive(Clone, Copy, Debug)]
    enum Fault {
        None,
        /// The power goes after this many steps: every later step and read fails. With `tear`, a write cut by it, or
        /// a file written but not yet forced to disk, keeps half its bytes.
        Cut { after: usize, tear: bool },
        /// This step fails once, changing nothing; the disk works before and after.
        Once(usize),
        /// Every step from this one fails, changing nothing; reads still work.
        From(usize),
    }

    /// A data folder in memory. Each creation is three steps (create, write, force to disk); each rename and removal
    /// is one.
    #[derive(Clone)]
    pub(crate) struct MemDisk {
        pub(crate) files: BTreeMap<String, Vec<u8>>,
        fault: Fault,
        taken: Rc<Cell<usize>>,
    }

    #[derive(PartialEq)]
    enum Go {
        Ok,
        Fail,
        /// The step that used the last of the power.
        Cut,
    }

    impl MemDisk {
        fn new(files: BTreeMap<String, Vec<u8>>, fault: Fault) -> MemDisk {
            MemDisk { files, fault, taken: Rc::new(Cell::new(0)) }
        }

        fn working(files: BTreeMap<String, Vec<u8>>) -> MemDisk {
            MemDisk::new(files, Fault::None)
        }

        fn step(&self) -> Go {
            let n = self.taken.get();
            self.taken.set(n + 1);
            match self.fault {
                Fault::None => Go::Ok,
                Fault::Cut { after, .. } if n + 1 == after => Go::Cut,
                Fault::Cut { after, .. } if n >= after => Go::Fail,
                Fault::Once(k) if n == k => Go::Fail,
                Fault::From(k) if n >= k => Go::Fail,
                _ => Go::Ok,
            }
        }

        fn dark(&self) -> bool {
            matches!(self.fault, Fault::Cut { after, .. } if self.taken.get() >= after)
        }

        fn tear(&self) -> bool {
            matches!(self.fault, Fault::Cut { tear: true, .. })
        }
    }

    fn failed() -> io::Error {
        io::Error::other("the disk failed")
    }

    impl Disk for MemDisk {
        fn create_synced(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
            if self.dark() {
                return Err(failed());
            }
            if self.files.contains_key(name) {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            // Create.
            match self.step() {
                Go::Ok => {}
                _ => return Err(failed()),
            }
            self.files.insert(name.to_string(), Vec::new());
            // Write.
            match self.step() {
                Go::Ok => {}
                Go::Cut if self.tear() => {
                    self.files.insert(name.to_string(), bytes[..bytes.len() / 2].to_vec());
                    return Err(failed());
                }
                _ => return Err(failed()),
            }
            self.files.insert(name.to_string(), bytes.to_vec());
            // Force to disk: a cut here may still lose what is not on disk yet.
            match self.step() {
                Go::Ok => Ok(()),
                Go::Cut if self.tear() => {
                    self.files.insert(name.to_string(), bytes[..bytes.len() / 2].to_vec());
                    Err(failed())
                }
                _ => Err(failed()),
            }
        }

        fn replace(&mut self, from: &str, to: &str) -> io::Result<()> {
            if self.dark() || self.step() != Go::Ok {
                return Err(failed());
            }
            let b = self.files.remove(from).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
            self.files.insert(to.to_string(), b);
            Ok(())
        }

        fn rename_new(&mut self, from: &str, to: &str) -> io::Result<()> {
            if self.dark() || self.step() != Go::Ok {
                return Err(failed());
            }
            if self.files.contains_key(to) {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            let b = self.files.remove(from).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
            self.files.insert(to.to_string(), b);
            Ok(())
        }

        fn exists(&self, name: &str) -> io::Result<bool> {
            if self.dark() {
                return Err(failed());
            }
            Ok(self.files.contains_key(name))
        }

        fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
            if self.dark() {
                return Err(failed());
            }
            Ok(self.files.get(name).cloned())
        }

        fn remove(&mut self, name: &str) -> io::Result<()> {
            if self.dark() || self.step() != Go::Ok {
                return Err(failed());
            }
            self.files.remove(name);
            Ok(())
        }
    }

    const KEEP: &str = "clipboard.json.unreadable-7";

    /// Which files a run replaces, and whether one is kept under another name first.
    #[derive(Clone, Copy, Debug)]
    struct Case {
        /// An import replaces all five files; a restore the four group files, `userdata.json` the sentinel.
        import: bool,
        keep: bool,
        autostart: Option<Intent>,
    }

    impl Case {
        fn names(self) -> &'static [&'static str] {
            if self.import {
                &FILES
            } else {
                &FILES[..4]
            }
        }

        fn plan(self) -> Plan {
            let files = self
                .names()
                .iter()
                .map(|n| Entry { name: n.to_string(), text: format!("new {n}"), keep: (self.keep && *n == "clipboard.json").then(|| KEEP.to_string()) })
                .collect();
            Plan { files, autostart: self.autostart }
        }

        /// The folder before: every file old, and one unrelated file.
        fn before(self) -> BTreeMap<String, Vec<u8>> {
            let mut f: BTreeMap<String, Vec<u8>> = FILES.iter().map(|n| (n.to_string(), format!("old {n}").into_bytes())).collect();
            f.insert("history.db".into(), b"not touched".to_vec());
            f
        }

        /// The folder after: the run's files new, the rest as before, the kept file under its keep name.
        fn after(self) -> BTreeMap<String, Vec<u8>> {
            let mut f = self.before();
            for n in self.names() {
                f.insert(n.to_string(), format!("new {n}").into_bytes());
            }
            if self.keep {
                f.insert(KEEP.into(), b"old clipboard.json".to_vec());
            }
            f
        }

        /// J1: wholly the old or wholly the new, and nothing of the journal's left.
        fn j1_whole(self, files: &BTreeMap<String, Vec<u8>>, what: &str) -> &'static str {
            if *files == self.before() {
                "old"
            } else if *files == self.after() {
                "new"
            } else {
                panic!("J1 broken ({what}, {self:?}): {:?}", files.iter().map(|(k, v)| (k, String::from_utf8_lossy(v))).collect::<Vec<_>>())
            }
        }
    }

    fn cases() -> Vec<Case> {
        let on = Some(Intent { on: true, from: Some(false) });
        let off = Some(Intent { on: false, from: Some(true) });
        let mut v = Vec::new();
        for import in [true, false] {
            for keep in [false, true] {
                for autostart in [None, on, off] {
                    v.push(Case { import, keep, autostart });
                }
            }
        }
        v
    }

    /// The startup entry, in the same power as the disk: setting it is a step of its own, so a stop falls just before
    /// or just after it.
    struct Entry0 {
        state: bool,
    }

    /// The next start: recovery, then the startup entry once the app has its seam. The entry is changed only when it
    /// still holds the state the run began from.
    fn restart(disk: &mut MemDisk, entry: &mut Entry0) {
        let r = recover(disk, &mut |_| {}).expect("recovery on a working disk");
        assert!(!matches!(r, Recovered::Refused(_)), "J4: our own manifest is never refused: {r:?}");
        finish(disk, &mut |i| {
            if i.from.is_some_and(|f| f != entry.state) {
                return None;
            }
            entry.state = i.on;
            Some(true)
        })
        .expect("finish on a working disk");
    }

    /// J1 and J5: a run stopped after each of its steps (creation, write and forcing to disk each a step, the startup
    /// entry one too), with half writes or not, then the next start: the files are wholly old or wholly new, nothing of
    /// the journal's is left, and the entry holds the new state exactly when the files are new. A second start
    /// changes nothing.
    #[test]
    fn j1_j5_stopped_after_each_step_then_reopened() {
        for case in cases() {
            let mut seen = BTreeMap::new();
            for tear in [false, true] {
                for after in 1..40 {
                    let before = case.autostart.and_then(|i| i.from).unwrap_or(false);
                    let mut disk = MemDisk::new(case.before(), Fault::Cut { after, tear });
                    let mut entry = Entry0 { state: before };
                    let probe = disk.clone();
                    let _ = run(&mut disk, &case.plan(), &mut |i| {
                        if probe.dark() || probe.step() != Go::Ok {
                            return false;
                        }
                        entry.state = i.on;
                        true
                    });
                    let mut after_disk = MemDisk::working(disk.files.clone());
                    restart(&mut after_disk, &mut entry);
                    let state = case.j1_whole(&after_disk.files, &format!("cut after {after}, tear {tear}"));
                    if let Some(i) = case.autostart {
                        assert_eq!(entry.state == i.on, state == "new", "J5 ({case:?}, cut after {after}): the entry follows the files");
                    }
                    *seen.entry(state).or_insert(0) += 1;
                    let files = after_disk.files.clone();
                    restart(&mut after_disk, &mut entry);
                    assert_eq!(after_disk.files, files, "a second start changes nothing ({case:?}, {after})");
                }
            }
            assert!(seen.contains_key("old") && seen.contains_key("new"), "{case:?}: {seen:?}");
        }
    }

    /// J1: the recovery itself stopped after each of its steps, then run again: still all or nothing.
    #[test]
    fn j1_recovery_stopped_after_each_step() {
        for case in cases() {
            for after in 1..30 {
                let mut disk = MemDisk::new(case.before(), Fault::Cut { after, tear: true });
                let _ = run(&mut disk, &case.plan(), &mut |_| true);
                for again in 1..15 {
                    let mut second = MemDisk::new(disk.files.clone(), Fault::Cut { after: again, tear: false });
                    let _ = recover(&mut second, &mut |_| {});
                    let mut last = MemDisk::working(second.files.clone());
                    let mut entry = Entry0 { state: case.autostart.and_then(|i| i.from).unwrap_or(false) };
                    restart(&mut last, &mut entry);
                    case.j1_whole(&last.files, &format!("run cut after {after}, recovery after {again}"));
                }
            }
        }
    }

    /// J1: a failure before the commit, once or from then on, leaves every original file as it was and nothing of
    /// the run's once the next start has cleaned; a one-off failure leaves nothing even before that.
    #[test]
    fn j1_a_failure_before_the_commit_changes_nothing() {
        for case in cases() {
            // Staging (3 steps), each temporary file (3 each), the manifest's (3): the commit is the next step.
            let commit = 3 + case.names().len() * 3 + 3;
            for k in 0..commit + 1 {
                let mut disk = MemDisk::new(case.before(), Fault::Once(k));
                let r = run(&mut disk, &case.plan(), &mut |_| panic!("J1: not committed, nothing set"));
                assert!(matches!(r, Err(NotRun::Failed(_))), "{case:?}, step {k}: {r:?}");
                assert_eq!(disk.files, case.before(), "J1 ({case:?}): a one-off failure at step {k} leaves the folder as it was");
                let mut disk = MemDisk::new(case.before(), Fault::From(k));
                assert!(run(&mut disk, &case.plan(), &mut |_| panic!("not committed")).is_err());
                for n in case.names() {
                    assert_eq!(disk.files.get(*n), case.before().get(*n), "J1: no original file moved or changed before the commit");
                }
                let mut next = MemDisk::working(disk.files.clone());
                assert_eq!(recover(&mut next, &mut |_| {}).unwrap(), Recovered::Nothing);
                assert_eq!(next.files, case.before(), "J1 ({case:?}): the next start removes what the run left (step {k})");
            }
        }
    }

    /// J2: a rename after the commit fails once: the run says unfinished and the manifest stays; the next start
    /// finishes it. It fails from then on: the next start cannot finish either and says so, the journal stays, and
    /// a later start that can finishes it.
    #[test]
    fn j2_a_failure_after_the_commit_is_finished_first() {
        for case in cases() {
            let commit = 3 + case.names().len() * 3 + 3;
            for k in [commit + 1, commit + 2, commit + 3] {
                let mut disk = MemDisk::new(case.before(), Fault::Once(k));
                let c = run(&mut disk, &case.plan(), &mut |_| true).unwrap_or_else(|e| panic!("{case:?} {k}: {e:?}"));
                if !c.finished {
                    assert!(disk.files.contains_key(MANIFEST), "J2: an unfinished run keeps its manifest");
                }
                let mut next = MemDisk::working(disk.files.clone());
                let mut entry = Entry0 { state: case.autostart.and_then(|i| i.from).unwrap_or(false) };
                restart(&mut next, &mut entry);
                assert_eq!(case.j1_whole(&next.files, "after a one-off failure"), "new", "J2 ({case:?}, {k})");
            }
            let mut disk = MemDisk::new(case.before(), Fault::From(commit + 1));
            let c = run(&mut disk, &case.plan(), &mut |_| true).unwrap();
            assert!(!c.finished && disk.files.contains_key(MANIFEST), "J2: {c:?}");
            let mut broken = MemDisk::new(disk.files.clone(), Fault::From(0));
            assert!(recover(&mut broken, &mut |_| {}).is_err(), "J2: a recovery that cannot finish says so");
            assert!(broken.files.contains_key(MANIFEST), "J2: and keeps the journal");
            let mut entry = Entry0 { state: case.autostart.and_then(|i| i.from).unwrap_or(false) };
            let mut next = MemDisk::working(broken.files.clone());
            restart(&mut next, &mut entry);
            assert_eq!(case.j1_whole(&next.files, "after a persistent failure"), "new");
        }
    }

    /// J4: unrelated files, a temporary name that exists already, and manifests or staging records this build does
    /// not take: nothing of them is changed or removed, and the manifest is left in place as evidence.
    #[test]
    fn j4_only_its_own_files() {
        let case = Case { import: true, keep: false, autostart: None };
        // A temporary name that is there already: the run refuses before creating anything, and nothing removes it.
        for stray in [tmp("settings.json"), MANIFEST_TMP.to_string(), STAGING.to_string()] {
            let mut files = case.before();
            files.insert(stray.clone(), b"someone else's".to_vec());
            let mut disk = MemDisk::working(files.clone());
            assert!(matches!(run(&mut disk, &case.plan(), &mut |_| true), Err(NotRun::InTheWay(n)) if n == stray), "{stray}");
            assert_eq!(disk.files, files, "J4: a refused run changes nothing");
            if stray != STAGING {
                assert_eq!(recover(&mut disk, &mut |_| {}).unwrap(), Recovered::Nothing);
                assert_eq!(disk.files, files, "J4: a temporary file no staging record names is never removed ({stray})");
            }
        }
        let bad = [
            "garbage".to_string(),
            r#"{"v":1,"files":[{"name":"history.db","keep":null}],"autostart":null}"#.into(),
            r#"{"v":1,"files":[{"name":"..\\settings.json","keep":null}],"autostart":null}"#.into(),
            r#"{"v":1,"files":[{"name":"C:\\x\\settings.json","keep":null}],"autostart":null}"#.into(),
            r#"{"v":1,"files":[{"name":"settings.json","keep":null},{"name":"settings.json","keep":null}],"autostart":null}"#.into(),
            r#"{"v":1,"files":[{"name":"settings.json","keep":"history.db"}],"autostart":null}"#.into(),
            r#"{"v":2,"files":[{"name":"settings.json","keep":null}],"autostart":null}"#.into(),
            r#"{"v":1,"files":[{"name":"settings.json","keep":null}],"autostart":null,"more":1}"#.into(),
            r#"{"v":1,"v":1,"files":[{"name":"settings.json","keep":null}],"autostart":null}"#.into(),
            r#"{"v":1,"files":[],"autostart":null}"#.into(),
        ];
        for m in bad {
            let mut files = case.before();
            files.insert(MANIFEST.into(), m.clone().into_bytes());
            files.insert(tmp("settings.json"), b"new".to_vec());
            files.insert("history.db.import-tmp".into(), b"x".to_vec());
            let mut disk = MemDisk::working(files.clone());
            let mut notes = Vec::new();
            assert!(matches!(recover(&mut disk, &mut |n| notes.push(n)).unwrap(), Recovered::Refused(_)), "{m}");
            assert_eq!(disk.files, files, "J4: a refused manifest is left in place and nothing changes ({m})");
            assert!(notes.iter().any(|n| n.contains("refused")), "J4: and logged ({m})");
            assert!(matches!(run(&mut disk, &case.plan(), &mut |_| true), Err(NotRun::InTheWay(_))), "no run over it");
            assert_eq!(finish(&mut disk, &mut |_| Some(true)).unwrap(), None);
            assert!(!drop_intent(&mut disk).unwrap());
            assert_eq!(disk.files, files, "J4 ({m})");
        }
        for s in [r#"{"v":1,"temps":["history.db"]}"#, r#"{"v":1,"temps":["..\\settings.json.import-tmp"]}"#, r#"{"v":1,"temps":[],"x":0}"#] {
            let mut files = case.before();
            files.insert(STAGING.into(), s.as_bytes().to_vec());
            files.insert(tmp("settings.json"), b"new".to_vec());
            let mut disk = MemDisk::working(files.clone());
            assert_eq!(recover(&mut disk, &mut |_| {}).unwrap(), Recovered::Nothing);
            assert_eq!(disk.files, files, "J4: a staging record naming another file is left, and removes nothing ({s})");
        }
        // A record cut short is removed alone: nothing it would name exists yet, and nothing else goes with it.
        let mut files = case.before();
        files.insert(STAGING.into(), br#"{"v":1,"temps":["settings.js"#.to_vec());
        files.insert(tmp("settings.json"), b"someone else's".to_vec());
        let mut disk = MemDisk::working(files.clone());
        assert_eq!(recover(&mut disk, &mut |_| {}).unwrap(), Recovered::Nothing);
        files.remove(STAGING);
        assert_eq!(disk.files, files, "J4: only the torn record goes");
        // The names the journal may replace are exactly the stores' files.
        let mut store: Vec<&str> = crate::groups::Group::ALL.iter().map(|g| g.file()).collect();
        store.push("userdata.json");
        assert_eq!(store, FILES.to_vec());
        assert!(is_keep_name("settings.json", "settings.json.unreadable-17") && is_keep_name("settings.json", &keep_name_for("settings.json", 17, 2)));
        assert!(!is_keep_name("settings.json", "settings.json.unreadable-") && !is_keep_name("settings.json", "settings.json.unreadable-1\\..\\x"));
    }

    /// J5: a refused startup entry keeps the intent in the journal; the next start tries again and then lets it go.
    /// An entry changed since the commit, or the user's change, drops it, so an old choice is never replayed. A new
    /// run supersedes a waiting intent.
    #[test]
    fn j5_the_startup_intent() {
        let case = Case { import: false, keep: false, autostart: Some(Intent { on: false, from: Some(true) }) };
        let mut disk = MemDisk::working(case.before());
        let c = run(&mut disk, &case.plan(), &mut |_| false).unwrap();
        assert_eq!(c, Committed { finished: true, autostart: Some(false), kept: Vec::new() });
        assert_eq!(case.j1_whole(&{ let mut f = disk.files.clone(); f.remove(MANIFEST); f }, "files"), "new");
        assert!(disk.files.contains_key(MANIFEST), "J5: kept until the entry is set");
        assert_eq!(recover(&mut disk, &mut |_| {}).unwrap(), Recovered::Finished { files: case.names().iter().map(|n| n.to_string()).collect(), kept: Vec::new(), waits: case.autostart });
        assert_eq!(finish(&mut disk, &mut |_| Some(false)).unwrap(), Some(Waited::Failed(false)));
        assert!(disk.files.contains_key(MANIFEST), "J5: a second refusal keeps it again");
        assert_eq!(finish(&mut disk, &mut |_| Some(true)).unwrap(), Some(Waited::Set(false)));
        assert_eq!(disk.files, case.after(), "J5: set, then the journal goes");
        // Changed since the commit: dropped.
        let mut disk = MemDisk::working(case.before());
        run(&mut disk, &case.plan(), &mut |_| false).unwrap();
        assert_eq!(finish(&mut disk, &mut |_| None).unwrap(), Some(Waited::Dropped));
        assert_eq!(disk.files, case.after());
        // The user's change drops it at once.
        let mut disk = MemDisk::working(case.before());
        run(&mut disk, &case.plan(), &mut |_| false).unwrap();
        assert!(drop_intent(&mut disk).unwrap());
        assert_eq!(disk.files, case.after(), "J5: the user's change leaves no intent");
        assert!(!drop_intent(&mut disk).unwrap());
        assert_eq!(finish(&mut disk, &mut |_| panic!("J5: nothing replayed")).unwrap(), None);
        // A new run supersedes a waiting intent.
        let mut disk = MemDisk::working(case.before());
        run(&mut disk, &case.plan(), &mut |_| false).unwrap();
        let other = Case { import: true, keep: false, autostart: None };
        let c = run(&mut disk, &other.plan(), &mut |_| panic!("J5: the old intent is not replayed")).unwrap();
        assert!(c.finished);
        assert!(!disk.files.contains_key(MANIFEST));
    }

    /// The clean-up fails: the staging record stays with what it names, and the next clean-up removes them.
    #[test]
    fn a_clean_up_that_fails_is_done_later() {
        let case = Case { import: true, keep: false, autostart: None };
        // The run fails at the last temporary file, and the removal of the first after it fails too.
        let k = 3 + 4 * 3;
        let mut disk = MemDisk::new(case.before(), Fault::From(k));
        assert!(run(&mut disk, &case.plan(), &mut |_| true).is_err());
        assert!(disk.files.contains_key(STAGING), "kept with what it names");
        let mut broken = MemDisk::new(disk.files.clone(), Fault::From(0));
        let mut notes = Vec::new();
        assert_eq!(recover(&mut broken, &mut |n| notes.push(n)).unwrap(), Recovered::Nothing);
        assert!(!notes.is_empty() && broken.files.contains_key(STAGING));
        let mut next = MemDisk::working(broken.files.clone());
        assert_eq!(recover(&mut next, &mut |_| {}).unwrap(), Recovered::Nothing);
        assert_eq!(next.files, case.before());
    }
}
