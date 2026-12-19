//! The roll-forward journal that makes an import, or a restore, all or nothing (SAFE-405): after a failure, a power
//! cut or the program being ended, the settings and command data are wholly the old or wholly the new.
//!
//! What must hold (design section 12, J1 to J5), within the fault model of section 12.1:
//! - **J1, all old or all new.** Before the commit point no original file is moved, renamed or changed. A file that
//!   must be kept under another name is moved by a step the manifest records, after the commit.
//! - **J2, committed means finished first.** A committed manifest is rolled forward before anything is loaded; a
//!   roll-forward that cannot finish leaves the journal in place (the store then writes no group file in this run).
//! - **J3, one owner.** The journal runs only in the process that owns the data folder (the store's first load).
//! - **J4, only its own files.** Every pass acts only on [`IMPORT_FILES`], their temporary names, their keep names, the
//!   manifest and the staging record. A manifest or staging record naming anything else, or not of the form this
//!   build writes, is refused and left in place; nothing is deleted on its account. Temporary files are created
//!   exclusively, and only those a staging record names are ever removed.
//! - **J5, the startup entry.** It cannot be atomic with the files, and it never outlives them. It is applied only by
//!   the run that finished its own files, once (J5a); in every other case it is not applied and the person is told
//!   (J5b, J5c). A start never applies it. The manifest is removed ([`close`]) once what became of the entry is told,
//!   so a stop before that is told at the next start.
//!
//! One run, over a [`Disk`] (the data folder):
//! 1. Nothing of the journal's may be in the way: no manifest (the store finishes one first), no staging record, no
//!    temporary or keep name.
//! 2. `import.staging` names the temporary files the run will create; it is created exclusively and forced to disk.
//! 3. Each file's new text goes to `<file>.import-tmp`, created exclusively and forced to disk.
//! 4. The manifest goes to `import.pending.tmp`, then is renamed to `import.pending`. **This is the commit point.**
//! 5. The staging record is removed; each file is moved to its keep name if the manifest says so, then each
//!    temporary file is renamed over its file, every rename forced to disk before the next.
//! 6. The startup entry is applied once. Without one the manifest is removed at once; with one, by [`close`] once
//!    the notice that tells its result is placed, so a stop before that tells at the next start.

use std::collections::BTreeSet;
use std::io;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The files a run may replace: the four group files and `userdata.json`.
pub const FILES: [&str; 5] = ["settings.json", "clipboard.json", "actions.json", "preferences.json", "userdata.json"];
/// Old backups still replace only FILES. A screenshot section adds one
/// entry to the same commit, never to a restore-defaults transaction.
pub const IMPORT_FILES: [&str; 6] = [FILES[0], FILES[1], FILES[2], FILES[3], FILES[4], "screenshot.json"];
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
    /// One of [`IMPORT_FILES`].
    pub name: String,
    pub text: String,
    /// The file is moved to this name after the commit, before its replacement (a file that could not be used or read
    /// is kept, as a save keeps it). From [`keep_name_for`].
    pub keep: Option<String>,
}

/// The startup entry a run sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Intent {
    pub on: bool,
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

/// The temporary name of one of [`IMPORT_FILES`].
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

/// The temporary files a run over `names` creates, in the order its staging record lists them: the files' in the
/// order of [`IMPORT_FILES`], then the manifest's.
fn temps_for(names: &BTreeSet<&str>) -> Vec<String> {
    IMPORT_FILES.iter().filter(|n| names.contains(*n)).map(|n| tmp(n)).chain([MANIFEST_TMP.to_string()]).collect()
}

fn check_files(files: &[ManifestFile]) -> Result<(), String> {
    if files.is_empty() {
        return Err("no files".into());
    }
    let mut seen = BTreeSet::new();
    for f in files {
        if !IMPORT_FILES.contains(&f.name.as_str()) {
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

/// The form this build writes, before the typed reading (which alone would also take a positional array for a
/// record, or a missing optional member): the record an object with exactly its members; each file an object with
/// exactly `name` (a string) and `keep` (a string or `null`, never left out); the intent `null` or an object with
/// exactly `on` (true or false); the list of temporary files an array of strings.
fn written_form(bytes: &[u8], manifest: bool) -> Result<(), String> {
    let v: Value = serde_json::from_slice(bytes).map_err(|e| format!("not JSON text ({e})"))?;
    let Value::Object(o) = &v else { return Err("not an object".into()) };
    let exactly = |o: &serde_json::Map<String, Value>, keys: &[&str]| o.len() == keys.len() && keys.iter().all(|k| o.contains_key(*k));
    let file = |f: &Value| {
        matches!(f, Value::Object(f) if exactly(f, &["name", "keep"]) && f["name"].is_string() && matches!(f["keep"], Value::Null | Value::String(_)))
    };
    let ok = if manifest {
        exactly(o, &["v", "files", "autostart"])
            && matches!(&o["files"], Value::Array(a) if a.iter().all(file))
            && match &o["autostart"] {
                Value::Null => true,
                Value::Object(i) => exactly(i, &["on"]) && i["on"].is_boolean(),
                _ => false,
            }
    } else {
        exactly(o, &["v", "temps"]) && matches!(&o["temps"], Value::Array(a) if a.iter().all(Value::is_string))
    };
    if ok {
        Ok(())
    } else {
        Err("not of the written form".into())
    }
}

fn parse_manifest(bytes: &[u8]) -> Result<Manifest, String> {
    if bytes.len() > RECORD_CAP {
        return Err("too large".into());
    }
    written_form(bytes, true)?;
    let m: Manifest = serde_json::from_slice(bytes).map_err(|e| format!("not a manifest ({e})"))?;
    if m.v != VERSION {
        return Err(format!("version {}", m.v));
    }
    check_files(&m.files)?;
    Ok(m)
}

/// Why a staging record is not taken. `torn`: it is a strict beginning of a record this build writes, which only a
/// stop while it was being created leaves; no temporary file existed yet then, so the record alone is removed.
struct StagingRefused {
    torn: bool,
    why: String,
}

/// The files of [`IMPORT_FILES`] whose bits are set in `set`.
fn files_of(set: u32) -> BTreeSet<&'static str> {
    IMPORT_FILES.iter().enumerate().filter(|(i, _)| set & (1 << i) != 0).map(|(_, n)| *n).collect()
}

/// `bytes` is a strict beginning of a staging record this build writes, for some set of files.
fn torn_staging(bytes: &[u8]) -> bool {
    (1u32..1 << IMPORT_FILES.len()).any(|set| {
        let whole = json(&Staging { v: VERSION, temps: temps_for(&files_of(set)) });
        bytes.len() < whole.len() && whole.starts_with(bytes)
    })
}

fn parse_staging(bytes: &[u8]) -> Result<Staging, StagingRefused> {
    let refused = |why: String| StagingRefused { torn: false, why };
    if torn_staging(bytes) {
        return Err(StagingRefused { torn: true, why: format!("cut short after {} bytes", bytes.len()) });
    }
    if bytes.len() > RECORD_CAP {
        return Err(refused("too large".into()));
    }
    written_form(bytes, false).map_err(refused)?;
    let s: Staging = serde_json::from_slice(bytes).map_err(|e| refused(format!("not a staging record ({e})")))?;
    if s.v != VERSION {
        return Err(refused(format!("version {}", s.v)));
    }
    // Complete as the writer makes it: the temporary files of a nonempty set of the journal's files, in its order,
    // then the manifest's.
    if !(1u32..1 << IMPORT_FILES.len()).any(|set| s.temps == temps_for(&files_of(set))) {
        return Err(refused(format!("names {:?}, not the temporary files of a run of this build's", s.temps)));
    }
    Ok(s)
}

fn json<T: Serialize>(v: &T) -> Vec<u8> {
    serde_json::to_vec(v).expect("plain data serializes")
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
    /// Every file is in place. When not, the manifest stays: the next start finishes the renames (J2) and tells that
    /// the startup entry was not applied (J5c).
    pub finished: bool,
    /// `Some(applied)` when the plan sets the startup entry and the files are finished: it was applied once, and
    /// `applied` says whether the requested state was read back (J5a). Tell it, then [`close`].
    pub autostart: Option<bool>,
    /// The files moved to their keep names, as `(file, keep name)`.
    pub kept: Vec<(String, String)>,
}

/// Runs `plan`. `set_autostart` applies the startup entry once and says whether the requested state was read back.
pub fn run(disk: &mut dyn Disk, plan: &Plan, set_autostart: &mut dyn FnMut(Intent) -> bool) -> Result<Committed, NotRun> {
    let files: Vec<ManifestFile> = plan.files.iter().map(|e| ManifestFile { name: e.name.clone(), keep: e.keep.clone() }).collect();
    check_files(&files).map_err(|e| NotRun::Failed(io::Error::other(format!("the plan {e}"))))?;
    // 1. Nothing in the way.
    let temps = temps_for(&files.iter().map(|f| f.name.as_str()).collect());
    let keeps = files.iter().filter_map(|f| f.keep.clone());
    for name in [MANIFEST.to_string(), STAGING.to_string()].into_iter().chain(temps.iter().cloned()).chain(keeps) {
        if disk.exists(&name)? {
            return Err(NotRun::InTheWay(name));
        }
    }
    // 2. The staging record, before any temporary file exists.
    match disk.create_synced(STAGING, &json(&Staging { v: VERSION, temps })) {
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
        for e in &plan.files {
            create(disk, &tmp(&e.name), e.text.as_bytes(), &mut made)?;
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
    // 6. Once, whatever the result (J5a). The manifest is settled now: a start finds nothing to finish in it and
    // applies nothing (J5c).
    let autostart = plan.autostart.map(&mut *set_autostart);
    if autostart.is_none() {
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

/// The startup entry of a manifest found at a start (J5c).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Startup {
    /// The manifest sets none; it is removed.
    Untouched,
    /// The manifest sets the entry to `on`. A start never applies it, whether this start finished files or the run
    /// stopped after its last rename: tell the person that the startup setting from the backup may not have been
    /// applied and where to set it, then [`close`].
    NotApplied(bool),
}

/// What [`recover`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recovered {
    /// No manifest.
    Nothing,
    /// A committed run is finished: these files hold its texts, and `kept` names every original it moved to its keep
    /// name, in this start or in an interrupted one before it.
    Finished { files: Vec<String>, kept: Vec<(String, String)>, startup: Startup },
    /// A manifest this build does not take, left in place (J4): why. The files are left as they are.
    Refused(String),
}

/// At the first load, in the process that owns the data folder (J3), and before a new run when a manifest is there.
/// `Err`: a committed run could not be finished; the manifest stays (J2). Clean-up problems are only noted: they leave
/// the files whole.
pub fn recover(disk: &mut dyn Disk, note: &mut dyn FnMut(String)) -> io::Result<Recovered> {
    let outcome = match disk.read(MANIFEST)? {
        None => Recovered::Nothing,
        Some(b) => match parse_manifest(&b) {
            Err(why) => {
                note(format!("{MANIFEST} refused, left in place: {why}"));
                return Ok(Recovered::Refused(why));
            }
            Ok(m) => {
                let rolled = roll(disk, &m.files)?;
                // The keeps told: those this pass made, and those an earlier, interrupted pass of the same manifest
                // made before it stopped (a run starts only when no keep name exists, so one there now is the
                // journal's). One per file, in the manifest's order; a probe that fails leaves the manifest (J2).
                let mut kept = Vec::new();
                for f in &m.files {
                    let Some(k) = &f.keep else { continue };
                    if rolled.iter().any(|(name, _)| *name == f.name) || disk.exists(k)? {
                        kept.push((f.name.clone(), k.clone()));
                    }
                }
                let startup = m.autostart.map_or(Startup::Untouched, |i| Startup::NotApplied(i.on));
                if startup == Startup::Untouched {
                    if let Err(e) = disk.remove(MANIFEST) {
                        note(format!("{MANIFEST} not removed ({e}); its files are in place"));
                    }
                }
                Recovered::Finished { files: m.files.into_iter().map(|f| f.name).collect(), kept, startup }
            }
        },
    };
    clean(disk, note);
    Ok(outcome)
}

/// Removes a settled manifest once what became of its startup entry is told (J5a, J5c): after a run whose
/// [`Committed::autostart`] is `Some`, or a start whose [`Startup`] is `NotApplied`. Removed or not, nothing is applied
/// from it: its files are in place.
pub fn close(disk: &mut dyn Disk) -> io::Result<()> {
    let Some(b) = disk.read(MANIFEST)? else { return Ok(()) };
    let m = parse_manifest(&b).map_err(|why| io::Error::other(format!("{MANIFEST} refused, left in place: {why}")))?;
    for f in &m.files {
        if disk.exists(&tmp(&f.name))? {
            return Err(io::Error::other(format!("{MANIFEST} still has {} to finish", f.name)));
        }
    }
    disk.remove(MANIFEST)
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
        /// This read or existence probe fails once; reads are counted apart from the steps.
        ReadOnce(usize),
        /// Every read and probe from this one fails; the steps still work.
        ReadFrom(usize),
    }

    /// A data folder in memory. Each creation is three steps (create, write, force to disk); each rename and removal
    /// is one.
    #[derive(Clone)]
    pub(crate) struct MemDisk {
        pub(crate) files: BTreeMap<String, Vec<u8>>,
        fault: Fault,
        taken: Rc<Cell<usize>>,
        reads: Rc<Cell<usize>>,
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
            MemDisk { files, fault, taken: Rc::new(Cell::new(0)), reads: Rc::new(Cell::new(0)) }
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

        /// One read or probe: whether it fails.
        fn read_fails(&self) -> bool {
            let n = self.reads.get();
            self.reads.set(n + 1);
            self.dark() || matches!(self.fault, Fault::ReadOnce(k) if n == k) || matches!(self.fault, Fault::ReadFrom(k) if n >= k)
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
            if self.read_fails() {
                return Err(failed());
            }
            Ok(self.files.contains_key(name))
        }

        fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
            if self.read_fails() {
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

    /// The keep names a run may use: up to two files kept aside, the clipboard's and the actions'.
    const KEEPS: [&str; 2] = ["clipboard.json.unreadable-7", "actions.json.unreadable-7"];

    /// Which files a run replaces, how many are kept under another name first, the startup entry it sets, and whether
    /// it changes the clipboard history's limits (04's integration with PR 9).
    #[derive(Clone, Copy, Debug)]
    struct Case {
        /// An import replaces all five files; a restore the four group files, `userdata.json` the sentinel.
        import: bool,
        keeps: usize,
        autostart: Option<Intent>,
        /// The run's clipboard limits differ from the stored ones. The journal writes `clipboard.json` with the
        /// limits as stored (its text, `new clipboard.json`); the run applies the new limits afterwards through PR 9's
        /// step, which stores [`LIMITS`] in the file and then removes items with the confirmed count.
        limits: bool,
    }

    /// `clipboard.json` as PR 9's step stores it: the run's values with its new limits.
    const LIMITS: &str = "new clipboard.json, its limits";

    impl Case {
        fn names(self) -> &'static [&'static str] {
            if self.import {
                &FILES
            } else {
                &FILES[..4]
            }
        }

        fn keep_of(self, name: &str) -> Option<String> {
            KEEPS[..self.keeps].iter().find(|k| k.strip_prefix(name).is_some_and(|r| r.starts_with(".unreadable-"))).map(|k| k.to_string())
        }

        fn plan(self) -> Plan {
            let files = self.names().iter().map(|n| Entry { name: n.to_string(), text: format!("new {n}"), keep: self.keep_of(n) }).collect();
            Plan { files, autostart: self.autostart }
        }

        /// The folder before: every file old, and one unrelated file.
        fn before(self) -> BTreeMap<String, Vec<u8>> {
            let mut f: BTreeMap<String, Vec<u8>> = FILES.iter().map(|n| (n.to_string(), format!("old {n}").into_bytes())).collect();
            f.insert("history.db".into(), b"not touched".to_vec());
            f
        }

        /// The folder after: the run's files new, the rest as before, each kept file under its keep name.
        fn after(self) -> BTreeMap<String, Vec<u8>> {
            let mut f = self.before();
            for n in self.names() {
                f.insert(n.to_string(), format!("new {n}").into_bytes());
                if let Some(k) = self.keep_of(n) {
                    f.insert(k, format!("old {n}").into_bytes());
                }
            }
            f
        }

        /// The folder after the run and PR 9's step: as [`Case::after`], with `clipboard.json` as that step stores it.
        fn after_limits(self) -> BTreeMap<String, Vec<u8>> {
            let mut f = self.after();
            f.insert("clipboard.json".into(), LIMITS.as_bytes().to_vec());
            f
        }

        /// J1: wholly the old or wholly the new, and nothing of the journal's left. The new may hold the run's new
        /// clipboard limits only when it changes them: they are PR 9's step's, never the journal's.
        fn j1_whole(self, files: &BTreeMap<String, Vec<u8>>, what: &str) -> &'static str {
            if *files == self.before() {
                "old"
            } else if *files == self.after() || (self.limits && *files == self.after_limits()) {
                "new"
            } else {
                panic!("J1 broken ({what}, {self:?}): {:?}", files.iter().map(|(k, v)| (k, String::from_utf8_lossy(v))).collect::<Vec<_>>())
            }
        }

        /// The number, from 1, of the run's commit step: staging, each temporary file and the manifest's temporary
        /// file are three steps each, and the commit is the next.
        fn commit_step(self) -> usize {
            3 + self.names().len() * 3 + 3 + 1
        }

        /// What a run stopped by a power cut after `after` steps leaves once started again: the new files exactly
        /// when its commit step was done.
        fn outcome_of_cut(self, after: usize) -> &'static str {
            if after > self.commit_step() {
                "new"
            } else {
                "old"
            }
        }
    }

    fn cases() -> Vec<Case> {
        let on = Some(Intent { on: true });
        let off = Some(Intent { on: false });
        let mut v = Vec::new();
        for import in [true, false] {
            for keeps in 0..=2 {
                for autostart in [None, on, off] {
                    v.push(Case { import, keeps, autostart, limits: false });
                }
                // The app's runs always set the startup entry (an import its backup's, a restore off).
                for autostart in [on, off] {
                    v.push(Case { import, keeps, autostart, limits: true });
                }
            }
        }
        v
    }

    /// The startup entry, and the warnings that it was not applied, or may not have been; the keep names the last
    /// start's recovery reported, as a mask over [`KEEPS`]; and the clipboard history: whether PR 9's step queued its
    /// save of the run's limits, whether the store's writer put them on disk (`limits_stored`), whether the engine
    /// removed items with the confirmed count, and how often a notice said the limits were not applied, or may not
    /// have been.
    #[derive(Clone, Copy, Debug)]
    struct Entry0 {
        state: bool,
        warnings: usize,
        kept_told: u8,
        queued: bool,
        limits_stored: bool,
        removed: bool,
        limits_told: usize,
    }

    impl Entry0 {
        /// The entry before the run: the opposite of what the run sets.
        fn new(case: Case) -> Entry0 {
            Entry0 { state: !case.autostart.is_some_and(|i| i.on), warnings: 0, kept_told: 0, queued: false, limits_stored: false, removed: false, limits_told: 0 }
        }

        /// The write, then its confirmation (the read back), each a step in `power`, the disk's power: a stop or a
        /// failure falls before the write, between the two, or after. Applied only when both were done.
        fn set(&mut self, power: &MemDisk, i: Intent) -> bool {
            if power.dark() || power.step() != Go::Ok {
                return false;
            }
            self.state = i.on;
            !power.dark() && power.step() == Go::Ok
        }

        /// Placing a notice, a step in `power`; `warns`: it says the startup setting was not applied, or may not have
        /// been; `limits`: the same of the clipboard limits. Whether it was placed.
        fn notice(&mut self, power: &MemDisk, warns: bool, limits: bool) -> bool {
            if power.dark() || power.step() != Go::Ok {
                return false;
            }
            self.warnings += usize::from(warns);
            self.limits_told += usize::from(limits);
            true
        }

        /// PR 9's step after the run's files (`apply_agreed`), first half: its save of the new limits queued in the
        /// store, in memory only (a step in `power`).
        fn queue(&mut self, power: &MemDisk) -> bool {
            if power.dark() || power.step() != Go::Ok {
                return false;
            }
            self.queued = true;
            true
        }

        /// Its second half: the engine told with the confirmed count, the only place items go (a step).
        fn engine(&mut self, power: &MemDisk) -> bool {
            if power.dark() || power.step() != Go::Ok {
                return false;
            }
            self.removed = true;
            true
        }

        /// The store's writer: the queued limits on disk in `clipboard.json` (a step).
        fn write(&mut self, power: &MemDisk, disk: &mut MemDisk) -> bool {
            if power.dark() || power.step() != Go::Ok {
                return false;
            }
            disk.files.insert("clipboard.json".into(), LIMITS.as_bytes().to_vec());
            self.limits_stored = true;
            true
        }
    }

    /// A start that applies the backup's startup entry, which J5 forbids.
    #[derive(Clone, Copy, PartialEq)]
    enum Mutant {
        None,
        /// When it finishes files (the first ruling's J5c).
        WhenItFinishes,
        /// Whenever a manifest sets one.
        Always,
    }

    /// A start, as the store and the app run it: recovery at the first load, the start notice (a step), and the
    /// manifest closed once it was placed. `disk` may fail or lose its power; what it reached is in `disk` and
    /// `entry`. Returns the warnings this start placed. A [`Mutant`] start applies the backup's entry instead of
    /// telling.
    fn start_as(disk: &mut MemDisk, entry: &mut Entry0, mutant: Mutant) -> io::Result<usize> {
        let left = FILES.iter().any(|n| disk.files.contains_key(&tmp(n)));
        entry.kept_told = 0;
        let r = recover(disk, &mut |_| {})?;
        let power = disk.clone();
        let before = entry.warnings;
        if let Recovered::Finished { kept, .. } = &r {
            for (name, keep) in kept {
                let i = KEEPS.iter().position(|k| k == keep).unwrap_or_else(|| panic!("J4: {keep} is not a keep name of the run"));
                assert!(keep.starts_with(name.as_str()) && entry.kept_told & (1 << i) == 0, "one per file: {kept:?}");
                entry.kept_told |= 1 << i;
            }
        }
        match r {
            Recovered::Finished { startup: Startup::NotApplied(on), .. } => {
                let wrong = match mutant {
                    Mutant::None => false,
                    Mutant::WhenItFinishes => left,
                    Mutant::Always => true,
                };
                let applied = wrong && entry.set(&power, Intent { on });
                // The start notice always has the fixed clipboard sentence: a start never applies the limits.
                if entry.notice(&power, !applied, true) {
                    let _ = close(disk);
                }
            }
            Recovered::Refused(ref why) => panic!("J4: our own manifest is never refused: {why}"),
            _ => {}
        }
        Ok(entry.warnings - before)
    }

    fn start(disk: &mut MemDisk, entry: &mut Entry0) -> io::Result<usize> {
        start_as(disk, entry, Mutant::None)
    }

    /// A start on a working disk. It places exactly one warning when a manifest of a run with a startup entry is there
    /// (whatever that run did: a start never knows), and none otherwise; it reports every keep of the run when a
    /// manifest is there, whichever start moved the file (review 4), and none otherwise; and it leaves no manifest.
    fn restart(disk: &mut MemDisk, entry: &mut Entry0, case: Case, what: &str) {
        let manifest = disk.files.contains_key(MANIFEST);
        let expected = usize::from(case.autostart.is_some() && manifest);
        let (stored, removed, told) = (entry.limits_stored, entry.removed, entry.limits_told);
        let warned = start(disk, entry).expect("a start on a working disk");
        assert_eq!(warned, expected, "J5c ({case:?}, {what}): warnings at this start");
        assert_eq!((entry.limits_stored, entry.removed), (stored, removed), "({case:?}, {what}): a start applies no clipboard limit");
        assert_eq!(entry.limits_told - told, expected, "({case:?}, {what}): the limits sentence with the startup warning");
        if entry.limits_stored {
            assert_eq!(disk.files.get("clipboard.json").map(Vec::as_slice), Some(LIMITS.as_bytes()), "({case:?}, {what}): the journal never writes over the limits PR 9's step stored");
        }
        let all_keeps = (1u8 << case.keeps) - 1;
        assert_eq!(entry.kept_told, if manifest { all_keeps } else { 0 }, "({case:?}, {what}): the keeps this start reports");
        assert!(!disk.files.contains_key(MANIFEST), "({case:?}, {what}): a working start leaves no manifest");
    }

    /// Where the store's writer puts the limits PR 9's step saved on disk, against the run's later steps. It runs on
    /// its own thread, so anywhere from right after the save was queued to the flush the run waits on before it
    /// closes its record (fix round 3, L1).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum WriteBefore {
        Engine,
        Notice,
        Close,
    }

    const WRITERS: [WriteBefore; 3] = [WriteBefore::Engine, WriteBefore::Notice, WriteBefore::Close];

    /// The run, as the store and the app run it: the entry set as two steps in the disk's power, then PR 9's step for
    /// the limits, the run's notice (a step), and the manifest closed once it was placed.
    fn run_case(disk: &mut MemDisk, case: Case, entry: &mut Entry0) -> Result<Committed, NotRun> {
        run_with(disk, case, entry, WriteBefore::Close)
    }

    /// [`run_case`] with the writer's write where `writer` puts it. The order PR 9's step and the app keep: the save
    /// queued, the engine told, the write on disk, the record closed; the run closes it only once the flush confirmed
    /// the write (L1), so a stop before that leaves the record for the next start.
    fn run_with(disk: &mut MemDisk, case: Case, entry: &mut Entry0, writer: WriteBefore) -> Result<Committed, NotRun> {
        let power = disk.clone();
        let r = run(disk, &case.plan(), &mut |i| entry.set(&power, i));
        if let Ok(Committed { finished: true, autostart, .. }) = &r {
            let write = |at: WriteBefore, entry: &mut Entry0, disk: &mut MemDisk| !case.limits || writer != at || entry.write(&power, disk);
            if case.limits && !entry.queue(&power) {
                return r;
            }
            if !write(WriteBefore::Engine, entry, disk) {
                return r;
            }
            if case.limits && !entry.engine(&power) {
                return r;
            }
            if !write(WriteBefore::Notice, entry, disk) {
                return r;
            }
            if let Some(applied) = autostart {
                // The limits are applied once the engine was told: the run's notice says nothing of them.
                if !entry.notice(&power, !applied, false) {
                    return r;
                }
                if !write(WriteBefore::Close, entry, disk) {
                    return r;
                }
                let _ = close(disk);
            }
        }
        r
    }

    /// J5 once the files are settled: the entry holds the new state only when the files are new, nothing is told
    /// without a commit, and new files without the new state were told.
    fn j5_entry(case: Case, files: &str, entry: &Entry0, what: &str) {
        limits_property(case, files, entry, what);
        let Some(i) = case.autostart else {
            assert_eq!(entry.warnings, 0, "({case:?}, {what}): nothing to tell");
            return;
        };
        if files == "old" {
            assert_ne!(entry.state, i.on, "J5 ({case:?}, {what}): nothing is applied without the files");
            assert_eq!(entry.warnings, 0, "J5 ({case:?}, {what}): nothing to tell without a commit");
        } else {
            assert!(entry.state == i.on || entry.warnings > 0, "J5b, J5c ({case:?}, {what}): an entry not applied is told");
        }
    }

    /// The clipboard limits (04's integration with PR 9, condition 1, fix round 3 L1): `clipboard.json` holds the
    /// limits from before the run, or those PR 9's step saved, never the run's new limits written by the journal;
    /// items go and the limits reach the disk only through that step, after its save was queued; and a run whose
    /// files are new without its limits both on disk and in force told so.
    fn limits_property(case: Case, files: &str, entry: &Entry0, what: &str) {
        assert!(!(entry.removed || entry.limits_stored) || entry.queued, "({case:?}, {what}): only through PR 9's step, after its save");
        if !case.limits {
            assert!(!entry.queued && !entry.limits_stored && !entry.removed, "({case:?}, {what}): nothing of the clipboard's without new limits");
            return;
        }
        if files == "old" {
            assert!(!entry.queued && !entry.limits_stored && !entry.removed, "({case:?}, {what}): no limit without the files");
        } else {
            assert!((entry.removed && entry.limits_stored) || entry.limits_told > 0, "({case:?}, {what}): limits not on disk and in force are told");
        }
    }

    /// The steps and the reads of a working run, the startup entry's and the notice's included.
    fn steps(case: Case) -> (usize, usize) {
        let mut disk = MemDisk::working(case.before());
        let mut entry = Entry0::new(case);
        run_case(&mut disk, case, &mut entry).expect("a working run");
        assert_eq!(case.j1_whole(&disk.files, "a working run"), "new");
        (disk.taken.get(), disk.reads.get())
    }

    /// The faults of one sweep: each step once and from then on, each read or probe once and from then on.
    fn faults((steps, reads): (usize, usize)) -> Vec<Fault> {
        (0..steps).flat_map(|k| [Fault::Once(k), Fault::From(k)]).chain((0..reads).flat_map(|k| [Fault::ReadOnce(k), Fault::ReadFrom(k)])).collect()
    }

    /// J1, J5: a run stopped after each of its steps (creation, write and forcing to disk each a step, the startup
    /// write, its confirmation and the notice one each), with half writes or not, then the next start: the outcome is
    /// the committed one (new exactly when the commit step was done), nothing of the journal's is left, and the entry
    /// follows J5. A second start changes nothing and tells nothing.
    #[test]
    fn j1_j5_stopped_after_each_step_then_reopened() {
        for case in cases() {
            for tear in [false, true] {
                for after in 1..=steps(case).0 + 1 {
                    let mut disk = MemDisk::new(case.before(), Fault::Cut { after, tear });
                    let mut entry = Entry0::new(case);
                    let _ = run_case(&mut disk, case, &mut entry);
                    let what = format!("cut after {after}, tear {tear}");
                    let mut next = MemDisk::working(disk.files.clone());
                    restart(&mut next, &mut entry, case, &what);
                    let state = case.j1_whole(&next.files, &what);
                    assert_eq!(state, case.outcome_of_cut(after), "J1, J2 ({case:?}, {what}): the committed outcome");
                    j5_entry(case, state, &entry, &what);
                    let (files, on) = (next.files.clone(), entry.state);
                    restart(&mut next, &mut entry, case, &what);
                    assert_eq!((&next.files, entry.state), (&files, on), "a second start changes nothing ({case:?}, {what})");
                }
            }
        }
    }

    /// J1, J5c: the start itself stopped after each of its steps through its completion (bounded by a working start
    /// of the same folder, review 4), then started again: the committed outcome, the keeps reported, and the entry
    /// follows J5.
    #[test]
    fn j1_recovery_stopped_after_each_step() {
        for case in cases() {
            for after in 1..=steps(case).0 + 1 {
                let mut disk = MemDisk::new(case.before(), Fault::Cut { after, tear: true });
                let mut entry = Entry0::new(case);
                let _ = run_case(&mut disk, case, &mut entry);
                let mut probe = MemDisk::working(disk.files.clone());
                let _ = start(&mut probe, &mut entry.clone());
                for again in 1..=probe.taken.get() + 1 {
                    let mut entry = entry;
                    let mut second = MemDisk::new(disk.files.clone(), Fault::Cut { after: again, tear: false });
                    let _ = start(&mut second, &mut entry);
                    let mut last = MemDisk::working(second.files.clone());
                    let what = format!("run cut after {after}, start after {again}");
                    restart(&mut last, &mut entry, case, &what);
                    let state = case.j1_whole(&last.files, &what);
                    assert_eq!(state, case.outcome_of_cut(after), "J1, J2 ({case:?}, {what})");
                    j5_entry(case, state, &entry, &what);
                }
            }
        }
    }

    /// J2, J5c, the start swept: a run stopped after each of its steps, then a start with one failure at each of its
    /// steps and each of its reads and probes (once or from then on), then a working start: the committed outcome,
    /// one warning at that working start exactly when a manifest with a startup entry is still there, and J5.
    #[test]
    fn j2_the_start_after_a_stop_swept() {
        for case in cases() {
            for after in 1..=steps(case).0 + 1 {
                let mut disk = MemDisk::new(case.before(), Fault::Cut { after, tear: false });
                let mut entry = Entry0::new(case);
                let _ = run_case(&mut disk, case, &mut entry);
                let mut probe = MemDisk::working(disk.files.clone());
                let _ = start(&mut probe, &mut entry.clone());
                for fault in faults((probe.taken.get() + 1, probe.reads.get() + 1)) {
                    let mut entry = entry;
                    let mut failing = MemDisk::new(disk.files.clone(), fault);
                    let _ = start(&mut failing, &mut entry);
                    let what = format!("run cut after {after}, start {fault:?}");
                    let mut last = MemDisk::working(failing.files.clone());
                    restart(&mut last, &mut entry, case, &what);
                    let state = case.j1_whole(&last.files, &what);
                    assert_eq!(state, case.outcome_of_cut(after), "J1, J2 ({case:?}, {what})");
                    j5_entry(case, state, &entry, &what);
                }
            }
        }
    }

    /// Condition 1 of the integration with PR 9 and fix round 3's L1, counted: every run that changes the clipboard
    /// limits, with the store's writer at each of its places, stopped after each of its steps (half writes or not),
    /// then a working start. Each stop falls in one class, each with its exact `clipboard.json` and its exact warnings
    /// (the startup sentence and the limits sentence, from the start: the run's own notice says nothing of applied
    /// limits). A class L1 forbids, the record gone with the limits not on disk, fails. Prints each class's count.
    #[test]
    fn the_clipboard_limits_at_every_stop() {
        const CLASSES: [&str; 6] = [
            "old",
            "new, the limits as stored, told",
            "new limits stored, not yet in force, told",
            "items removed, the limits back at the old values, told (known limit)",
            "new limits stored and in force, told",
            "new limits stored and in force",
        ];
        let mut counts = [0usize; 6];
        let mut schedules = 0;
        for case in cases().into_iter().filter(|c| c.limits) {
            for writer in WRITERS {
                for tear in [false, true] {
                    for after in 1..=steps(case).0 + 1 {
                        let mut disk = MemDisk::new(case.before(), Fault::Cut { after, tear });
                        let mut entry = Entry0::new(case);
                        let _ = run_with(&mut disk, case, &mut entry, writer);
                        let what = format!("{writer:?}, cut after {after}, tear {tear}");
                        let record = disk.files.contains_key(MANIFEST);
                        let mut next = MemDisk::working(disk.files.clone());
                        restart(&mut next, &mut entry, case, &what);
                        let state = case.j1_whole(&next.files, &what);
                        limits_property(case, state, &entry, &what);
                        let class = match (state, record, entry.limits_stored, entry.removed) {
                            ("old", false, false, false) => 0,
                            ("new", true, false, false) => 1,
                            ("new", true, true, false) => 2,
                            ("new", true, false, true) => 3,
                            ("new", true, true, true) => 4,
                            ("new", false, true, true) => 5,
                            other => panic!("({case:?}, {what}): a stop no class allows (state, record, on disk, removed) {other:?}"),
                        };
                        let file = if entry.limits_stored { case.after_limits() } else if state == "new" { case.after() } else { case.before() };
                        assert_eq!(next.files, file, "({case:?}, {what}): {}: the files", CLASSES[class]);
                        let told = usize::from(record);
                        assert_eq!((entry.warnings, entry.limits_told), (told, told), "({case:?}, {what}): {}: the warnings", CLASSES[class]);
                        counts[class] += 1;
                        schedules += 1;
                    }
                }
            }
        }
        let line: Vec<String> = CLASSES.iter().zip(counts).map(|(c, n)| format!("{n} {c}")).collect();
        eprintln!("clipboard limits: {schedules} stopped runs: {}", line.join("; "));
        assert_eq!(counts.iter().sum::<usize>(), schedules);
        assert!(counts.iter().all(|n| *n > 0), "each class is reached: {counts:?}");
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

    /// J1, J2, J5: one failure at each step and at each read or probe of a run (the startup write, its confirmation
    /// and the notice included), once or from then on; for a lasting failure a start that still fails the same way;
    /// then a working start. A run that did not commit leaves the old files; a committed one the new files, whatever
    /// failed after the commit; the warnings follow J5c, and the entry J5. A second working start changes nothing.
    #[test]
    fn j2_one_failure_at_each_step_then_reopened() {
        for case in cases() {
            for fault in faults(steps(case)) {
                let mut disk = MemDisk::new(case.before(), fault);
                let mut entry = Entry0::new(case);
                let r = run_case(&mut disk, case, &mut entry);
                let what = format!("{fault:?}");
                if let Ok(c) = &r {
                    if !c.finished {
                        assert!(disk.files.contains_key(MANIFEST), "J2 ({case:?}, {what}): an unfinished run keeps its manifest");
                    }
                }
                let lasting = match fault {
                    Fault::From(_) => Some(Fault::From(0)),
                    Fault::ReadFrom(_) => Some(Fault::ReadFrom(0)),
                    _ => None,
                };
                if let Some(lasting) = lasting {
                    let mut broken = MemDisk::new(disk.files.clone(), lasting);
                    if start(&mut broken, &mut entry).is_err() {
                        assert!(broken.files.contains_key(MANIFEST) || !disk.files.contains_key(MANIFEST), "J2 ({case:?}, {what}): a start that cannot finish keeps the journal");
                    }
                    disk = broken;
                }
                let mut next = MemDisk::working(disk.files.clone());
                restart(&mut next, &mut entry, case, &what);
                let state = case.j1_whole(&next.files, &what);
                assert_eq!(state, if r.is_ok() { "new" } else { "old" }, "J1, J2 ({case:?}, {what}): the outcome is the run's: {r:?}");
                j5_entry(case, state, &entry, &what);
                let (files, on) = (next.files.clone(), entry.state);
                restart(&mut next, &mut entry, case, &what);
                assert_eq!((&next.files, entry.state), (&files, on), "a second start changes nothing ({case:?}, {what})");
            }
        }
    }

    /// The schedules, in the fault model, in which a later start undoes the person's own choice: one failure at any
    /// step of a run (once or from then on), the app runs on and the person sets the startup entry on the 常规 page,
    /// then the next start. Also returns how many of the runs were committed but unfinished.
    fn later_choice_undone(mutant: Mutant) -> (Vec<String>, usize) {
        let (mut schedules, mut unfinished) = (Vec::new(), 0);
        for case in cases().into_iter().filter(|c| c.autostart.is_some() && c.keeps <= 1 && !c.limits) {
            for k in 0..steps(case).0 {
                for fault in [Fault::Once(k), Fault::From(k)] {
                    for chosen in [false, true] {
                        let mut disk = MemDisk::new(case.before(), fault);
                        let mut entry = Entry0::new(case);
                        let r = run_case(&mut disk, case, &mut entry);
                        unfinished += usize::from(chosen && matches!(r, Ok(Committed { finished: false, .. })));
                        entry.state = chosen;
                        let mut next = MemDisk::working(disk.files.clone());
                        start_as(&mut next, &mut entry, mutant).expect("a start on a working disk");
                        if entry.state != chosen {
                            schedules.push(format!("{case:?}, {fault:?}, run {r:?}, person chose {chosen}, the next start set {}", entry.state));
                        }
                    }
                }
            }
        }
        (schedules, unfinished)
    }

    /// J5 in the fault model, the re-check's schedule: a rename after the commit fails, the run is committed but
    /// unfinished, the person sets the startup entry in the app, and the next start finishes the files. It tells; it
    /// never applies the backup's setting over the person's choice. 88 such runs.
    #[test]
    fn j5_the_persons_later_choice_stands_after_an_unfinished_run() {
        let (schedules, unfinished) = later_choice_undone(Mutant::None);
        assert_eq!(unfinished, 88, "the schedule's runs are all visited");
        assert!(schedules.is_empty(), "{} schedules:\n{}", schedules.len(), schedules.join("\n"));
    }

    /// The model catches the mutant "a start applies the backup's entry": applying it when the start finishes files
    /// undoes the person's choice in exactly the 88 runs of the schedule; applying it from any manifest, in more.
    #[test]
    fn j5_a_start_that_applies_the_entry_is_caught() {
        let (schedules, _) = later_choice_undone(Mutant::WhenItFinishes);
        assert_eq!(schedules.len(), 88, "{}", schedules.join("
"));
        assert!(schedules.iter().all(|s| s.contains("finished: false")));
        assert!(later_choice_undone(Mutant::Always).0.len() > 88);
    }

    /// J5a, J5b: the entry is applied once after the files; refused or failed, it is told, and the journal goes all
    /// the same. J5c: a start applies nothing, whether it finishes files or finds them all in place; it tells, and
    /// the manifest goes.
    #[test]
    fn j5_the_startup_entry_once() {
        let case = Case { import: false, keeps: 0, autostart: Some(Intent { on: false }), limits: false };
        let mut disk = MemDisk::working(case.before());
        let mut calls = 0;
        let c = run(&mut disk, &case.plan(), &mut |_| {
            calls += 1;
            false
        })
        .unwrap();
        assert_eq!((c, calls), (Committed { finished: true, autostart: Some(false), kept: Vec::new() }, 1));
        assert!(disk.files.contains_key(MANIFEST), "kept until the result is told");
        close(&mut disk).unwrap();
        assert_eq!(disk.files, case.after(), "J5a: no intent is kept");
        assert_eq!(recover(&mut disk, &mut |_| {}).unwrap(), Recovered::Nothing, "J5b: nothing is retried");
        // Settled: the stop fell between the last rename and the removal of the manifest.
        let mut files = case.after();
        files.insert(MANIFEST.into(), json(&Manifest { v: VERSION, files: case.names().iter().map(|n| ManifestFile { name: n.to_string(), keep: None }).collect(), autostart: case.autostart }));
        let mut disk = MemDisk::working(files);
        let r = recover(&mut disk, &mut |_| {}).unwrap();
        assert_eq!(r, Recovered::Finished { files: case.names().iter().map(|n| n.to_string()).collect(), kept: Vec::new(), startup: Startup::NotApplied(false) });
        close(&mut disk).unwrap();
        assert_eq!(disk.files, case.after(), "J5c: not applied, the manifest goes once told");
        // Closing a manifest with files still to finish, or one not of this build's, does nothing.
        for (name, text) in [(tmp("settings.json"), b"new".to_vec()), ("x".into(), Vec::new())] {
            let mut files = case.before();
            files.insert(MANIFEST.into(), if name == "x" { b"[1]".to_vec() } else { json(&Manifest { v: VERSION, files: vec![ManifestFile { name: "settings.json".into(), keep: None }], autostart: None }) });
            files.insert(name, text);
            let mut disk = MemDisk::working(files.clone());
            assert!(close(&mut disk).is_err());
            assert_eq!(disk.files, files);
        }
    }

    /// A new run starts only when no journal is there: one that is there is finished first.
    #[test]
    fn a_new_run_waits_for_the_journal_to_be_finished() {
        let case = Case { import: true, keeps: 0, autostart: Some(Intent { on: true }), limits: false };
        let commit = 3 + case.names().len() * 3 + 3;
        let mut disk = MemDisk::new(case.before(), Fault::Once(commit + 2));
        let mut entry = Entry0::new(case);
        assert!(!run_case(&mut disk, case, &mut entry).unwrap().finished);
        let mut disk = MemDisk::working(disk.files.clone());
        let left = disk.files.clone();
        let other = Case { import: false, keeps: 0, autostart: None, limits: false };
        assert!(matches!(run(&mut disk, &other.plan(), &mut |_| panic!()), Err(NotRun::InTheWay(n)) if n == MANIFEST));
        assert_eq!(disk.files, left, "refused, nothing changed");
        restart(&mut disk, &mut entry, case, "after an unfinished run");
        assert!(!entry.state && entry.warnings == 1, "J5c: finished, told, not applied");
        assert!(run(&mut disk, &other.plan(), &mut |_| panic!()).unwrap().finished);
    }

    #[test]
    fn screenshot_and_host_settings_recover_together_at_every_failure() {
        let before: BTreeMap<_, _> = IMPORT_FILES.iter().map(|s| (s.to_string(), b"old".to_vec())).collect();
        let after: BTreeMap<_, _> = IMPORT_FILES.iter().map(|s| (s.to_string(), b"new".to_vec())).collect();
        let plan = Plan { files: IMPORT_FILES.iter().map(|s| Entry { name: s.to_string(), text: "new".into(), keep: None }).collect(), autostart: None };
        let mut working = MemDisk::working(before.clone());
        assert!(run(&mut working, &plan, &mut |_| unreachable!()).unwrap().finished);
        for fault in faults((working.taken.get(), working.reads.get())) {
            let mut disk = MemDisk::new(before.clone(), fault);
            let committed = run(&mut disk, &plan, &mut |_| unreachable!()).is_ok();
            let mut restarted = MemDisk::working(disk.files);
            recover(&mut restarted, &mut |_| {}).unwrap();
            assert_eq!(&restarted.files, if committed { &after } else { &before }, "{fault:?}");
        }
    }

    /// J4: unrelated files, a temporary name that exists already, and manifests or staging records this build does
    /// not take, or not of the form it writes: nothing of them is changed or removed, and the record is left in place
    /// as evidence.
    #[test]
    fn j4_only_its_own_files() {
        let case = Case { import: true, keeps: 0, autostart: None, limits: false };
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
            // G1-3: positional forms, which the typed reading alone would take.
            r#"[1,[["settings.json",null]],null]"#.into(),
            r#"{"v":1,"files":[["settings.json",null]],"autostart":null}"#.into(),
            r#"{"v":1,"files":[{"name":"settings.json","keep":null}],"autostart":[true,null]}"#.into(),
            r#"{"v":1,"files":[{"name":"settings.json","keep":null}]}"#.into(),
            // Review 3, G1 1: a file without its `keep`, which the writer never leaves out; and other members off the
            // written form.
            r#"{"v":1,"files":[{"name":"settings.json"}],"autostart":null}"#.into(),
            r#"{"v":1,"files":[{"name":"settings.json","keep":null,"x":0}],"autostart":null}"#.into(),
            r#"{"v":1,"files":[{"name":"settings.json","keep":7}],"autostart":null}"#.into(),
            r#"{"v":1,"files":[{"name":"settings.json","keep":null}],"autostart":{}}"#.into(),
            r#"{"v":1,"files":[{"name":"settings.json","keep":null}],"autostart":{"on":true,"from":false}}"#.into(),
            r#"{"v":1,"files":[{"name":"settings.json","keep":null}],"autostart":{"on":1}}"#.into(),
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
            assert_eq!(disk.files, files, "J4 ({m})");
        }
        let bad_staging = [
            r#"{"v":1,"temps":["history.db"]}"#,
            r#"{"v":1,"temps":["..\\settings.json.import-tmp"]}"#,
            r#"{"v":1,"temps":[],"x":0}"#,
            // G1-3: a positional form, and text that is not a beginning of a written record.
            r#"[1,["settings.json.import-tmp"]]"#,
            r#"{"v":1,"temps":[["settings.json.import-tmp"]]}"#,
            r#"{"v":1,"temps":["settings.json.import-tmp"],}"#,
            r##"{"v":1,"temps":["settings.json.import-tmp"""##,
            r#"{"v":1,"temps":["actions.json.import-tmp","settings.js"#,
            // Review 3, G1 1: not complete as the writer makes it (the manifest's temporary file left out), out of
            // order, twice, or empty.
            r#"{"v":1,"temps":["settings.json.import-tmp"]}"#,
            r#"{"v":1,"temps":["clipboard.json.import-tmp","settings.json.import-tmp","import.pending.tmp"]}"#,
            r#"{"v":1,"temps":["settings.json.import-tmp","settings.json.import-tmp","import.pending.tmp"]}"#,
            r#"{"v":1,"temps":["import.pending.tmp"]}"#,
        ];
        for s in bad_staging {
            let mut files = case.before();
            files.insert(STAGING.into(), s.as_bytes().to_vec());
            files.insert(tmp("settings.json"), b"new".to_vec());
            let mut disk = MemDisk::working(files.clone());
            let mut notes = Vec::new();
            assert_eq!(recover(&mut disk, &mut |n| notes.push(n)).unwrap(), Recovered::Nothing);
            assert_eq!(disk.files, files, "J4: a staging record not of the written form is left, and removes nothing ({s})");
            assert!(notes.iter().any(|n| n.contains("refused")), "{s}: {notes:?}");
        }
        // A record cut short is removed alone: nothing it would name exists yet, and nothing else goes with it.
        for torn in [&br#"{"v":1,"temps":["settings.js"#[..], b"", br#"{"v":1,"temps":["settings.json.import-tmp","import.pend"#] {
            let mut files = case.before();
            files.insert(STAGING.into(), torn.to_vec());
            files.insert(tmp("settings.json"), b"someone else's".to_vec());
            let mut disk = MemDisk::working(files.clone());
            assert_eq!(recover(&mut disk, &mut |_| {}).unwrap(), Recovered::Nothing);
            files.remove(STAGING);
            assert_eq!(disk.files, files, "J4: only the torn record goes");
        }
        // Every beginning of every record this build writes is told torn; the whole record is not.
        let whole = json(&Staging { v: VERSION, temps: temps_for(&FILES[..4].iter().copied().collect()) });
        assert!((0..whole.len()).all(|n| torn_staging(&whole[..n])) && !torn_staging(&whole));
        // The names the journal may replace are exactly the stores' files.
        let mut store: Vec<&str> = crate::groups::Group::ALL.iter().map(|g| g.file()).collect();
        store.push("userdata.json");
        assert_eq!(store, FILES.to_vec());
        assert!(is_keep_name("settings.json", "settings.json.unreadable-17") && is_keep_name("settings.json", &keep_name_for("settings.json", 17, 2)));
        assert!(!is_keep_name("settings.json", "settings.json.unreadable-") && !is_keep_name("settings.json", "settings.json.unreadable-1\\..\\x"));
    }

    /// The clean-up fails: the staging record stays with what it names, and the next clean-up removes them.
    #[test]
    fn a_clean_up_that_fails_is_done_later() {
        let case = Case { import: true, keeps: 0, autostart: None, limits: false };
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
