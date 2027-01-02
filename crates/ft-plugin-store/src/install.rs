//! A package into the plug-ins folder, whole or not at all; a plug-in taken out; what a start finds left over. Every
//! step is a few renames of whole folders, and what each folder under `plugins/.staging/` is follows from its name:
//!
//! - `<id>-<nonce>.new`: the files of an install being written. Never committed; always removed.
//! - `<id>-<nonce>.old`: the installed version set aside by an update, a **backup**. While `plugins/<id>` is absent
//!   the latest backup of the id is the plug-in itself (a cut between the two renames of an update, or an update
//!   that could not put it back) and goes back under its name at the next start; while `plugins/<id>` is there,
//!   every backup of the id is stale.
//! - `<id>-<nonce>.done`: a stale backup, retired by renaming; always removed.
//! - `<id>-<nonce>.gone`: a removal that committed; always removed, never put back.
//!
//! Each plug-in folder holds a mark, [`MARK`]: the number of the install that first put the plug-in there, carried
//! over by every update. The plug-in's settings in `plugins.json` name the mark they belong to, so settings left by
//! a removal whose write of `plugins.json` never happened are not taken for those of a later installation.
//!
//! The plug-ins the person turned off are listed in `plugins/disabled.txt` ([`DISABLED`]), one id per line, the file
//! the plug-in panel reads to skip them; it is written whole through a temporary file. A committed removal takes the
//! id off the list, a new installation (no folder and no backup of the id) takes a leftover id off before it is
//! placed, and a start takes off the ids whose folder is gone.
//!
//! What holds after every single file operation, and so after a failure or a crash anywhere (the tests try them all):
//!
//! 1. The id's committed version (the last update or install whose files were renamed into place, or none after a
//!    removal whose rename into `.gone` happened) is whole in `plugins/<id>`, or, with `plugins/<id>` absent, whole in
//!    the latest backup of the id; nothing else holds it.
//! 2. After a committed removal there is neither `plugins/<id>` nor any backup of the id, so nothing can come back.
//! 3. A backup is never removed. A stale one is renamed to `.done` first; one that cannot be renamed stays and is
//!    tried again later. The only copy is never touched but by the rename that puts it back.
//!
//! The steps that keep it: an update clears the id's stale backups before it sets the installed version aside, so at
//! most one backup is ever the plug-in; a removal clears every stale backup before its commit and refuses if one
//! will not go; a start puts the latest backup back where `plugins/<id>` is absent, retires the rest, and removes
//! everything that is not a backup. A plug-in's settings in `plugins.json` follow the same commits
//! ([`install_recorded`], [`remove_recorded`]), and a start forgets the settings of an id that has neither a folder
//! nor a backup waiting, and gives settings of its own to a folder whose mark the record has none for ([`start`]); the
//! list of plug-ins turned off follows them.
//!
//! A question the disk cannot answer (whether a folder is there, what a folder holds, a mark, `plugins.json`, the list
//! of plug-ins turned off) is unknown, never "not there". A step that needs the answer stops before it changes
//! anything and says so ([`Failure::Unknown`]); a start leaves the part that needs it for the next start.
//!
//! Every file operation goes through [`Fs`], so the steps are tested without a disk ([`tests`]), and the app passes
//! [`StdFs`].

use std::collections::HashSet;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ft_plugin_core::manifest::{self, is_device_name, is_id, Plugin};
use ft_plugin_core::version::Version;

use crate::package::Package;
use crate::record::{self, Record};
use crate::zip;

/// The plug-ins folder under the data folder.
pub const FOLDER: &str = "plugins";
/// Staging and set-aside folders live here, under the plug-ins folder; nothing in it is a plug-in.
pub const STAGING: &str = ".staging";

pub fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join(FOLDER)
}

pub fn plugin_dir(plugins: &Path, id: &str) -> PathBuf {
    plugins.join(id)
}

/// The file in a plug-in's folder that names its installation: the decimal number of the install that first put it
/// there. A package file never starts with a dot ([`zip::is_plain_name`]), so it cannot be one of the plug-in's own.
pub const MARK: &str = ".install";

/// `p` read, at most its first `max + 1` bytes ([`Fs::read`]); `None` when the disk answers that it is not there. Any
/// other failure is an error: never taken for "not there".
fn read_if_there(fs: &dyn Fs, p: &Path, max: usize) -> io::Result<Option<Vec<u8>>> {
    match fs.read(p, max) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// The mark of the plug-in folder `dir`: `None` when it has none (a folder from before the mark, or one not made by
/// the installer) or one that is not a mark; an error when it could not be read.
pub fn read_mark(fs: &dyn Fs, dir: &Path) -> io::Result<Option<String>> {
    let Some(bytes) = read_if_there(fs, &dir.join(MARK), MAX_MARK)? else { return Ok(None) };
    let text = String::from_utf8(bytes).unwrap_or_default();
    Ok(is_mark(&text).then_some(text))
}

/// The longest mark.
const MAX_MARK: usize = 40;

/// Whether this is a mark of the installer's.
pub fn is_mark(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_MARK && text.bytes().all(|b| b.is_ascii_digit())
}

/// The file the program puts in a folder that has no [`MARK`] (one put there by hand), to name the installation what it
/// keeps for the plug-in belongs to. An update carries it over beside the mark it gives the folder.
pub const KEPT: &str = ".kept";

/// A file longer than its limit `max`: as one that could not be read.
fn too_long(p: &Path, max: usize) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("{} is longer than {max} bytes", p.display()))
}

/// A file that would be longer than its limit `max` once written: not written, since it could not be read back.
fn too_long_to_write(p: &Path, max: usize) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("{} would be longer than {max} bytes; not written", p.display()))
}

/// The file operations the installer makes. A query that cannot be answered is an error, never "not there": every
/// step that needs the answer stops before it changes anything ([`Failure::Unknown`]).
pub trait Fs {
    /// Whether `p` is there; an error when the disk cannot tell.
    fn exists(&self, p: &Path) -> io::Result<bool>;
    fn create_dir_all(&self, p: &Path) -> io::Result<()>;
    fn write(&self, p: &Path, data: &[u8]) -> io::Result<()>;
    /// A folder renamed; `to` must not be there.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    /// A file renamed over the file `to` in one step, replacing it if it is there.
    fn replace(&self, from: &Path, to: &Path) -> io::Result<()>;
    fn remove_dir_all(&self, p: &Path) -> io::Result<()>;
    /// The file's bytes, at most its first `max + 1`: a file longer than `max` is told by its length, and never read
    /// whole. [`io::ErrorKind::NotFound`] when it is not there.
    fn read(&self, p: &Path, max: usize) -> io::Result<Vec<u8>>;
    /// The names of the folders directly under `p`; an absent `p` has none. An entry that cannot be read, or whose
    /// type cannot be told, makes the whole listing an error.
    fn dir_names(&self, p: &Path) -> io::Result<Vec<String>>;
    /// What tells the folder `p` from any other: kept by a rename, and another one for a copy, or for a folder made in
    /// its place later.
    fn place(&self, p: &Path) -> io::Result<String>;
}

/// The real disk.
pub struct StdFs;

/// How long a folder's rename waits for a file in it that somebody has open. A program just written is read by the virus
/// scanner, and Windows refuses to rename the folder until it is done.
const HELD: Duration = Duration::from_secs(2);

/// Whether this is what Windows says of a folder with an open file in it: `ERROR_ACCESS_DENIED`, `ERROR_SHARING_VIOLATION`.
fn is_held(e: &io::Error) -> bool {
    matches!(e.raw_os_error(), Some(5 | 32))
}

impl Fs for StdFs {
    fn exists(&self, p: &Path) -> io::Result<bool> {
        // `Ok(false)` only when the system says the path is not there; a refusal or any other failure is an error.
        p.try_exists()
    }
    fn create_dir_all(&self, p: &Path) -> io::Result<()> {
        std::fs::create_dir_all(p)
    }
    fn write(&self, p: &Path, data: &[u8]) -> io::Result<()> {
        std::fs::write(p, data)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        let until = Instant::now() + HELD;
        loop {
            match std::fs::rename(from, to) {
                Err(e) if is_held(&e) && Instant::now() < until && matches!(to.try_exists(), Ok(false)) => std::thread::sleep(Duration::from_millis(20)),
                done => return done,
            }
        }
    }
    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        // `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING` on Windows: the file under `to` is replaced in one step.
        std::fs::rename(from, to)
    }
    fn remove_dir_all(&self, p: &Path) -> io::Result<()> {
        std::fs::remove_dir_all(p)
    }
    fn read(&self, p: &Path, max: usize) -> io::Result<Vec<u8>> {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(p)?.take((max as u64).saturating_add(1)).read_to_end(&mut bytes)?;
        Ok(bytes)
    }
    fn dir_names(&self, p: &Path) -> io::Result<Vec<String>> {
        let entries = match std::fs::read_dir(p) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                // A name that is not Unicode is no id and no name the installer makes: known, and not ours.
                if let Ok(name) = entry.file_name().into_string() {
                    names.push(name);
                }
            }
        }
        names.sort();
        Ok(names)
    }
    #[cfg(windows)]
    fn place(&self, p: &Path) -> io::Result<String> {
        ft_win_common::files::place(p)
    }
    #[cfg(not(windows))]
    fn place(&self, p: &Path) -> io::Result<String> {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(p).map(|m| format!("{:x}-{:x}", m.dev(), m.ino()))
    }
}

/// What a folder under staging is, by the suffix of its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An install's files being written.
    New,
    /// The installed version set aside by an update.
    Backup,
    /// A stale backup, retired.
    Done,
    /// A removal that committed.
    Gone,
}

impl Kind {
    fn suffix(self) -> &'static str {
        match self {
            Kind::New => ".new",
            Kind::Backup => ".old",
            Kind::Done => ".done",
            Kind::Gone => ".gone",
        }
    }
}

/// The name of the folder of `kind` for attempt `nonce` of `id`.
pub fn staged_name(id: &str, nonce: &str, kind: Kind) -> String {
    format!("{id}-{nonce}{}", kind.suffix())
}

/// A name under staging read back: the id, the attempt's number and the kind; `None` for a name the installer never
/// makes (removed by a start as a leftover).
pub fn staged(name: &str) -> Option<(&str, u128, Kind)> {
    let (stem, kind) = [Kind::New, Kind::Backup, Kind::Done, Kind::Gone].into_iter().find_map(|k| name.strip_suffix(k.suffix()).map(|s| (s, k)))?;
    let (id, nonce) = stem.rsplit_once('-')?;
    if !is_id(id) || nonce.is_empty() || !nonce.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((id, nonce.parse().ok()?, kind))
}

/// Which step failed, with the system's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The id or a file name is not one the folder may hold (a name Windows keeps for a device among them); nothing
    /// was written.
    Name(String),
    /// The disk could not say what the step needs to know (whether a folder is there, what staging holds, the
    /// installed version's mark, the list of plug-ins turned off); nothing was changed.
    Unknown(String),
    /// The plug-ins or staging folder could not be made.
    Folder(String),
    /// A file could not be written to the staging folder.
    Write(String),
    /// The folder already there could not be set aside (or an earlier backup of it cleared first); it is unchanged.
    SetAside(String),
    /// The staging folder could not be renamed into place; what was there is back.
    Place(String),
    /// The staging folder could not be renamed into place and the set-aside folder could not be put back: the
    /// plug-in waits under staging and goes back under its name at the next start.
    Lost(String),
    /// Taking out: the folder (or a stale backup of it) could not be renamed away; the plug-in is as it was.
    Remove(String),
    /// A new installation: a leftover id could not be taken off the list of plug-ins turned off; nothing was placed.
    List(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Name(n) => write!(f, "{n:?} is not a name a plug-in's folder may hold"),
            Failure::Unknown(e) => write!(f, "the plug-ins folder could not be read ({e}); nothing was changed"),
            Failure::Folder(e) => write!(f, "the plug-ins folder could not be made ({e})"),
            Failure::Write(e) => write!(f, "a file could not be written ({e})"),
            Failure::SetAside(e) => write!(f, "the installed version could not be set aside ({e})"),
            Failure::Place(e) => write!(f, "the new files could not be put in place ({e}); the installed version is unchanged"),
            Failure::Lost(e) => write!(f, "the new files could not be put in place and the installed version could not be put back ({e}); it is put back at the next start"),
            Failure::Remove(e) => write!(f, "the folder could not be removed ({e})"),
            Failure::List(e) => write!(f, "the list of plug-ins turned off could not be written ({e})"),
        }
    }
}

impl std::error::Error for Failure {}

fn unknown(what: &Path, e: io::Error) -> Failure {
    Failure::Unknown(format!("{}: {e}", what.display()))
}

/// The staged folders of `id` of `kind` among `names` (a listing of staging), the latest attempt first.
fn of_kind(names: &[String], id: &str, kind: Kind) -> Vec<String> {
    let mut found: Vec<(u128, String)> = names.iter().filter_map(|n| staged(n).filter(|(i, _, k)| *i == id && *k == kind).map(|(_, nonce, _)| (nonce, n.clone()))).collect();
    found.sort_by_key(|a| std::cmp::Reverse(a.0));
    found.into_iter().map(|(_, n)| n).collect()
}


/// What a step knows of the plug-in `id` before it changes anything: whether `plugins/<id>` is there, what staging
/// holds, and so where the plug-in stands (its folder, or, without it, its latest backup; `None` when neither is
/// there, and then only, an install of it is a new installation). Any answer the disk cannot give is the error.
struct Standing {
    root: PathBuf,
    target: PathBuf,
    had: bool,
    staging: Vec<String>,
    backups: Vec<String>,
}

impl Standing {
    fn of(fs: &dyn Fs, plugins: &Path, id: &str) -> Result<Standing, Failure> {
        let root = plugins.join(STAGING);
        let target = plugin_dir(plugins, id);
        let staging = fs.dir_names(&root).map_err(|e| unknown(&root, e))?;
        let had = fs.exists(&target).map_err(|e| unknown(&target, e))?;
        let backups = of_kind(&staging, id, Kind::Backup);
        Ok(Standing { root, target, had, staging, backups })
    }

    fn current(&self) -> Option<PathBuf> {
        if self.had {
            Some(self.target.clone())
        } else {
            self.backups.first().map(|b| self.root.join(b))
        }
    }
}

/// The installation an update would keep, including its latest backup while the live folder awaits restoration.
/// Only a known absence of both lets the caller discard data from an earlier installation.
pub fn current_folder(fs: &dyn Fs, plugins: &Path, id: &str) -> Result<Option<PathBuf>, Failure> {
    if !is_id(id) || is_device_name(id) {
        return Err(Failure::Name(id.to_string()));
    }
    Ok(Standing::of(fs, plugins, id)?.current())
}

/// The list of the plug-ins the person turned off, under the plug-ins folder: one id per line, the file the plug-in
/// panel reads to skip them. Written whole: a temporary file, then renamed over it ([`Fs::replace`]).
pub const DISABLED: &str = "disabled.txt";
const DISABLED_TEMP: &str = "disabled.txt.tmp";
/// The longest list of plug-ins turned off: as long as a manifest may be (design.md, section 2). A longer one is
/// read as one that cannot be read.
pub const MAX_DISABLED: usize = manifest::MAX_MANIFEST;

/// The ids in the list of plug-ins turned off, in its order, each once; lines that are not an id are passed over
/// (white space around one is not part of it). No file is an empty list; a file that cannot be read, or is longer
/// than [`MAX_DISABLED`], is an error.
pub fn read_disabled(fs: &dyn Fs, plugins: &Path) -> io::Result<Vec<String>> {
    let path = plugins.join(DISABLED);
    let Some(bytes) = read_if_there(fs, &path, MAX_DISABLED)? else { return Ok(Vec::new()) };
    if bytes.len() > MAX_DISABLED {
        return Err(too_long(&path, MAX_DISABLED));
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines = text.lines().map(str::trim);
    let mut ids: Vec<String> = Vec::new();
    for line in lines.by_ref() {
        if ids.iter().any(|id| id == line) || !is_id(line) {
            continue;
        }
        ids.push(line.to_owned());
        // Small lists (even with many repeats) need only the result vector. Once enough distinct ids
        // accumulate, index them to avoid a quadratic scan. Keep the remaining ids in file order.
        if ids.len() == 32 {
            let mut seen: HashSet<_> = ids.iter().map(String::as_str).collect();
            let rest: Vec<_> = lines.filter(|&id| is_id(id) && seen.insert(id)).collect();
            ids.extend(rest.into_iter().map(str::to_owned));
            break;
        }
    }
    Ok(ids)
}

/// The list written whole, one id and a line feed each: the temporary file, then renamed over the list. A failure
/// leaves the list as it was; so does a list longer than [`MAX_DISABLED`], which could not be read back, and is not
/// written at all.
fn write_disabled(fs: &dyn Fs, plugins: &Path, ids: &[String]) -> io::Result<()> {
    let text: String = ids.iter().map(|id| format!("{id}\n")).collect();
    if text.len() > MAX_DISABLED {
        return Err(too_long_to_write(&plugins.join(DISABLED), MAX_DISABLED));
    }
    fs.create_dir_all(plugins)?;
    let temp = plugins.join(DISABLED_TEMP);
    fs.write(&temp, text.as_bytes())?;
    fs.replace(&temp, &plugins.join(DISABLED))
}

/// `id` put on the list of plug-ins turned off (`off`) or taken off it; the list as it is on disk is read first (a
/// list that cannot be read is not written), and written only when it changes. The answer is the list as it now is
/// on disk.
pub fn set_disabled(fs: &dyn Fs, plugins: &Path, id: &str, off: bool) -> io::Result<Vec<String>> {
    let mut ids = read_disabled(fs, plugins)?;
    if ids.iter().any(|i| i == id) == off {
        return Ok(ids);
    }
    if off {
        ids.push(id.to_string());
    } else {
        ids.retain(|i| i != id);
    }
    write_disabled(fs, plugins, &ids)?;
    Ok(ids)
}

/// `plugins.json` (the record) as it is on disk: the defaults when there is none; the decoding's refusal when it is
/// there and not a record this build understands, bytes that are not UTF-8 among them (decoded strictly: a byte
/// replaced would make another record of it); an error when it could not be read or is longer than
/// [`record::MAX_FILE`]. In both of the last two nothing is known of the settings, and the app writes nothing over
/// them.
pub fn read_record(fs: &dyn Fs, file: &Path) -> io::Result<Result<Record, record::DecodeError>> {
    Ok(match read_if_there(fs, file, record::MAX_FILE)? {
        Some(bytes) if bytes.len() > record::MAX_FILE => return Err(too_long(file, record::MAX_FILE)),
        None => Ok(Record::default()),
        Some(bytes) => match String::from_utf8(bytes) {
            Ok(text) => record::decode(&text),
            Err(e) => Err(record::DecodeError::Json(format!("not UTF-8 ({e})"))),
        },
    })
}

/// `plugins.json` written whole: `plugins.json.tmp`, then renamed over it in one step ([`Fs::replace`]). A record
/// longer than [`record::MAX_FILE`], which could not be read back, is not written at all: the error says so and the
/// file stays as it was.
pub fn write_record(fs: &dyn Fs, file: &Path, r: &Record) -> io::Result<()> {
    let text = record::encode(r);
    if text.len() > record::MAX_FILE {
        return Err(too_long_to_write(file, record::MAX_FILE));
    }
    let temp = file.with_extension("json.tmp");
    fs.write(&temp, text.as_bytes())?;
    fs.replace(&temp, file)
}

/// A stale backup retired: renamed to its `.done` name; a leftover `.done` of that name in `staging` (a listing of
/// the staging folder) is removed first.
fn retire(fs: &dyn Fs, root: &Path, backup: &str, staging: &[String]) -> io::Result<()> {
    let (id, nonce, _) = staged(backup).ok_or_else(|| io::Error::other("not a backup"))?;
    let done = staged_name(id, &nonce.to_string(), Kind::Done);
    if staging.contains(&done) {
        fs.remove_dir_all(&root.join(&done))?;
    }
    fs.rename(&root.join(backup), &root.join(done))
}

/// Every backup of `backups` retired; the first one that will not go is the error.
fn retire_all(fs: &dyn Fs, root: &Path, backups: &[String], staging: &[String]) -> Result<(), String> {
    for b in backups {
        retire(fs, root, b, staging).map_err(|e| format!("{b}: {e}"))?;
    }
    Ok(())
}

/// After a commit: the backups of `id` (stale now) retired and the `.done` folders removed where they can be. Only
/// tidying: a staging folder that cannot be listed is left to the next start, which retires what this did not.
fn tidy(fs: &dyn Fs, root: &Path, id: &str) {
    let Ok(staging) = fs.dir_names(root) else { return };
    for b in of_kind(&staging, id, Kind::Backup) {
        let _ = retire(fs, root, &b, &staging);
    }
    let Ok(staging) = fs.dir_names(root) else { return };
    for n in of_kind(&staging, id, Kind::Done) {
        let _ = fs.remove_dir_all(&root.join(n));
    }
}

/// The package written under `plugins/<id>/`, replacing what was there. `nonce` names this attempt (the app passes
/// the time, so a later attempt has a larger number); two steps of one id never run at once. The id and every file
/// name are checked before anything is written: an id by [`is_id`], a file by [`zip::is_plain_name`], and neither may
/// be a name Windows keeps for a device ([`is_device_name`]), whatever the package was read with.
///
/// First what the step needs to know, before anything changes: whether `plugins/<id>` is there, what staging holds,
/// and the mark of the plug-in as it stands; any of it the disk cannot answer is [`Failure::Unknown`]. Then the files
/// into `<id>-<nonce>.new`, with [`KEPT`] if the plug-in has it and the mark (the plug-in's as it stands, in its folder or in the backup that is the
/// plug-in, or `nonce` for a new installation); with a version installed, its stale backups retired and the version
/// renamed to `<id>-<nonce>.old`; the new folder renamed to `plugins/<id>`, the commit; then the backups, stale now,
/// retired and removed where they can be.
pub fn install(fs: &dyn Fs, plugins: &Path, package: &Package, nonce: &str) -> Result<Placed, Failure> {
    let id = &package.plugin.id;
    if !is_id(id) || is_device_name(id) {
        return Err(Failure::Name(id.clone()));
    }
    if let Some(bad) = package.files.iter().find(|f| !zip::is_plain_name(&f.name) || is_device_name(&f.name)) {
        return Err(Failure::Name(bad.name.clone()));
    }
    let s = Standing::of(fs, plugins, id)?;
    // The plug-in as it stands keeps its installation; a mark that cannot be read refuses the step rather than make
    // it another installation.
    let mark = match s.current() {
        Some(dir) => read_mark(fs, &dir).map_err(|e| unknown(&dir, e))?,
        None => None,
    }
    .unwrap_or_else(|| nonce.to_string());
    let kept = match s.current() {
        Some(dir) => read_if_there(fs, &dir.join(KEPT), MAX_MARK).map_err(|e| unknown(&dir, e))?.filter(|k| k.len() <= MAX_MARK),
        None => None,
    };
    let new_name = staged_name(id, nonce, Kind::New);
    let new = s.root.join(&new_name);
    fs.create_dir_all(&s.root).map_err(|e| Failure::Folder(e.to_string()))?;
    if s.staging.contains(&new_name) {
        fs.remove_dir_all(&new).map_err(|e| Failure::Folder(e.to_string()))?;
    }
    fs.create_dir_all(&new).map_err(|e| Failure::Folder(e.to_string()))?;
    let files = package.files.iter().map(|f| (f.name.as_str(), f.data.as_slice())).chain([(MARK, mark.as_bytes())]).chain(kept.as_deref().map(|k| (KEPT, k)));
    for (name, data) in files {
        if let Err(e) = fs.write(&new.join(name), data) {
            let _ = fs.remove_dir_all(&new);
            return Err(Failure::Write(e.to_string()));
        }
    }
    let backup = s.root.join(staged_name(id, nonce, Kind::Backup));
    if s.had {
        // With the version in place every backup of the id is stale: cleared first, so the one made now is the only one.
        let set_aside = retire_all(fs, &s.root, &s.backups, &s.staging).and_then(|()| fs.rename(&s.target, &backup).map_err(|e| e.to_string()));
        if let Err(e) = set_aside {
            let _ = fs.remove_dir_all(&new);
            return Err(Failure::SetAside(e));
        }
    }
    if let Err(e) = fs.rename(&new, &s.target) {
        let _ = fs.remove_dir_all(&new);
        if s.had {
            if let Err(back) = fs.rename(&backup, &s.target) {
                return Err(Failure::Lost(format!("{e}; {back}")));
            }
        }
        return Err(Failure::Place(e.to_string()));
    }
    // Committed. Every backup of the id is stale now (an older one too, left by an update that lost its version).
    tidy(fs, &s.root, id);
    Ok(Placed { target: s.target, mark })
}

/// Where an install put the plug-in, and the mark of its installation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    pub target: PathBuf,
    pub mark: String,
}

/// How a removal ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removed {
    /// There was nothing of the plug-in: no folder, no backup (both known).
    Absent,
    /// The plug-in was renamed away and removed.
    Gone,
    /// The plug-in was renamed away, so it is out; its files could not all be removed yet and wait under staging for
    /// the next start.
    Deferred,
}

/// The plug-in taken out. The plug-in is `plugins/<id>`, or, without it, the latest backup of the id (an update that
/// could not put it back); a disk that cannot say which is [`Failure::Unknown`], with nothing changed. Every other
/// backup of the id is stale and is retired first: one that would not go is [`Failure::Remove`] with the plug-in
/// untouched, since a backup left behind would come back at the next start. The commit is the rename of the plug-in
/// to `<id>-<nonce>.gone`; a rename that fails is [`Failure::Remove`] and the plug-in is as it was; after it the
/// plug-in is out whatever follows, and the renamed folder is removed if it can be.
pub fn remove(fs: &dyn Fs, plugins: &Path, id: &str, nonce: &str) -> Result<Removed, Failure> {
    let s = Standing::of(fs, plugins, id)?;
    let Some(plugin) = s.current() else { return Ok(Removed::Absent) };
    let stale = if s.had { &s.backups[..] } else { &s.backups[1..] };
    fs.create_dir_all(&s.root).map_err(|e| Failure::Remove(e.to_string()))?;
    retire_all(fs, &s.root, stale, &s.staging).map_err(Failure::Remove)?;
    let gone = s.root.join(staged_name(id, nonce, Kind::Gone));
    fs.rename(&plugin, &gone).map_err(|e| Failure::Remove(e.to_string()))?;
    tidy(fs, &s.root, id);
    Ok(if fs.remove_dir_all(&gone).is_ok() { Removed::Gone } else { Removed::Deferred })
}

/// [`install`], and on success the plug-in given its settings in `record`: kept as they were for an update (the same
/// mark, or settings that name none yet), the defaults for another installation. The app writes `record` after. A
/// new installation (neither a folder nor a backup of the id, both known) starts turned on: an id left on the list of
/// plug-ins turned off (a removal whose write of the list failed) is taken off before anything is placed, and if that
/// write fails too nothing is ([`Failure::List`]). A disk that cannot say whether it is a new installation, or a list
/// that cannot be read, is [`Failure::Unknown`] with nothing changed.
pub fn install_recorded(fs: &dyn Fs, plugins: &Path, record: &mut Record, package: &Package, nonce: &str) -> Result<Placed, Failure> {
    let id = &package.plugin.id;
    if current_folder(fs, plugins, id)?.is_none() {
        let list = plugins.join(DISABLED);
        let mut ids = read_disabled(fs, plugins).map_err(|e| unknown(&list, e))?;
        if ids.iter().any(|i| i == id) {
            ids.retain(|i| i != id);
            write_disabled(fs, plugins, &ids).map_err(|e| Failure::List(e.to_string()))?;
        }
    }
    let placed = install(fs, plugins, package, nonce)?;
    let settings = record.plugins.entry(package.plugin.id.clone()).or_default();
    if settings.install.as_ref().is_some_and(|m| *m != placed.mark) {
        *settings = record::Settings::default();
    }
    settings.install = Some(placed.mark.clone());
    // One the disk will not tell from another is asked about before it runs.
    settings.placed = fs.place(&placed.target).ok().map(|place| folder_name(&placed.mark, &place));
    Ok(placed)
}

/// [`install_recorded`] for a package of the person's own files, which the store neither lists nor signed, and which they
/// said is to run: the folder is theirs ([`Found::from_store`] is false, so nothing updates it unasked) and allowed. One the
/// disk will not tell from another is asked about before it runs.
pub fn install_own(fs: &dyn Fs, plugins: &Path, record: &mut Record, package: &Package, nonce: &str) -> Result<Placed, Failure> {
    let id = &package.plugin.id;
    let placed = install_recorded(fs, plugins, record, package, nonce)?;
    let allowed = look(fs, plugins, id).and_then(|f| f.allowance());
    let settings = record.plugins.entry(id.clone()).or_default();
    (settings.placed, settings.allowed) = (None, allowed);
    Ok(placed)
}

/// [`remove`], and on success the plug-in's settings forgotten in `record` and its id taken off the list of plug-ins
/// turned off. The app writes `record` after; a start forgets them too if either write never happened ([`start`]).
pub fn remove_recorded(fs: &dyn Fs, plugins: &Path, record: &mut Record, id: &str, nonce: &str) -> Result<Removed, Failure> {
    let removed = remove(fs, plugins, id, nonce)?;
    record.forget(id);
    let _ = set_disabled(fs, plugins, id, false);
    Ok(removed)
}

/// What a start found under staging and did with it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cleaned {
    /// Ids whose plug-in was found only as a backup, and put back under its name.
    pub restored: Vec<String>,
    /// Ids whose plug-in is only a backup that could not be put back now; it stays for the next start.
    pub pending: Vec<String>,
    /// Leftovers removed.
    pub removed: usize,
    /// Leftovers that could not be removed or retired now (backups among them, which are never removed here); tried
    /// again at the next start.
    pub left: usize,
    /// What the disk could not say (the staging folder's listing, whether a plug-in's folder is there): nothing was
    /// done, and the next start tries again.
    pub unknown: Option<String>,
}

/// What steps that did not finish left under staging (a crash, a power cut, a file that was held open), settled.
/// First what it needs to know: the staging folder's listing and, for each id with backups, whether `plugins/<id>`
/// is there; any of it the disk cannot answer stops the whole cleaning before it changes anything. Then for each id
/// with backups: without `plugins/<id>`, the latest backup is the plug-in and is renamed back into place (if that
/// fails, every backup of the id stays as it is); the others are stale and retired. Then every folder under staging
/// that is not a backup is removed: unfinished installs, retired backups, removed plug-ins, and names the installer
/// never makes.
pub fn clean_staging(fs: &dyn Fs, plugins: &Path) -> Cleaned {
    let root = plugins.join(STAGING);
    let stop = |what: &Path, e: io::Error| Cleaned { unknown: Some(format!("{}: {e}", what.display())), ..Cleaned::default() };
    let names = match fs.dir_names(&root) {
        Ok(n) => n,
        Err(e) => return stop(&root, e),
    };
    let mut ids: Vec<&str> = names.iter().filter_map(|n| staged(n).filter(|s| s.2 == Kind::Backup).map(|s| s.0)).collect();
    ids.sort();
    ids.dedup();
    let mut plan = Vec::new();
    for id in ids {
        let target = plugin_dir(plugins, id);
        match fs.exists(&target) {
            Ok(there) => plan.push((id, target, there, of_kind(&names, id, Kind::Backup))),
            Err(e) => return stop(&target, e),
        }
    }
    let mut cleaned = Cleaned::default();
    for (id, target, there, list) in plan {
        let stale = if there {
            &list[..]
        } else if fs.rename(&root.join(&list[0]), &target).is_ok() {
            cleaned.restored.push(id.to_string());
            &list[1..]
        } else {
            cleaned.pending.push(id.to_string());
            continue;
        };
        for b in stale {
            let _ = retire(fs, &root, b, &names);
        }
    }
    // Only tidying from here: a listing that fails leaves the leftovers to the next start.
    let Ok(names) = fs.dir_names(&root) else { return cleaned };
    for n in names {
        if matches!(staged(&n), Some((_, _, Kind::Backup))) {
            cleaned.left += 1;
        } else if fs.remove_dir_all(&root.join(&n)).is_ok() {
            cleaned.removed += 1;
        } else {
            cleaned.left += 1;
        }
    }
    cleaned
}

/// Why the person's keywords were not set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeywordsFailure {
    /// Not keywords the rules allow.
    Refused(record::KeywordsRefusal),
    /// The installation the settings would belong to could not be told (staging, the plug-in's folder or its mark
    /// could not be read): nothing was set; the person tries again later.
    Unknown(String),
    /// The plug-in is not installed (neither its folder nor a backup of it).
    Absent,
}

/// The person's keywords for `id` (`None` puts the manifest's back) set in `record`, bound to the installation on
/// disk: the mark of the plug-in as it stands ([`Record::set_keywords`]). A mark the disk cannot give sets nothing
/// ([`KeywordsFailure::Unknown`]), so settings are never written without the installation they belong to. The app
/// writes `record` after.
pub fn set_keywords(fs: &dyn Fs, plugins: &Path, record: &mut Record, id: &str, keywords: Option<Vec<String>>) -> Result<(), KeywordsFailure> {
    if let Some(k) = &keywords {
        record::check_keywords(k).map_err(KeywordsFailure::Refused)?;
    }
    let mark = installed_mark(fs, plugins, id)?;
    record.set_keywords(id, keywords, mark.as_deref()).map_err(KeywordsFailure::Refused)
}

/// Whether `plugin` runs all the time, set in `record` for the installation on disk, as [`set_keywords`] does.
pub fn set_background(fs: &dyn Fs, plugins: &Path, record: &mut Record, plugin: &Plugin, on: bool) -> Result<(), KeywordsFailure> {
    record.set_background(plugin, on, installed_mark(fs, plugins, &plugin.id)?.as_deref());
    Ok(())
}

/// Whether plug-in `id` shows in the input row, set in `record` for the installation on disk, as [`set_keywords`] does.
pub fn set_gauges(fs: &dyn Fs, plugins: &Path, record: &mut Record, id: &str, on: bool) -> Result<(), KeywordsFailure> {
    record.set_gauges(id, on, installed_mark(fs, plugins, id)?.as_deref());
    Ok(())
}

/// The mark of plug-in `id` as it stands; none for a folder that has none.
fn installed_mark(fs: &dyn Fs, plugins: &Path, id: &str) -> Result<Option<String>, KeywordsFailure> {
    if !is_id(id) {
        return Err(KeywordsFailure::Absent);
    }
    let s = Standing::of(fs, plugins, id).map_err(|f| KeywordsFailure::Unknown(f.to_string()))?;
    let dir = s.current().ok_or(KeywordsFailure::Absent)?;
    read_mark(fs, &dir).map_err(|e| KeywordsFailure::Unknown(format!("{}: {e}", dir.display())))
}

/// What a start settled and found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Started {
    pub cleaned: Cleaned,
    /// The plug-ins' folders, for the pages; empty when the plug-ins folder could not be listed.
    pub found: Vec<Found>,
    /// Ids whose settings were in `plugins.json` with neither a folder nor a backup waiting: forgotten in the record
    /// (a removal whose write of `plugins.json` never happened).
    pub forgotten: Vec<String>,
    /// Ids whose folder holds a mark the record had no settings for (an install whose write of `plugins.json` never
    /// happened), or settings of another installation: given settings of their own, the defaults with the folder's
    /// mark; or settings that named no installation: given the folder's mark, their keywords kept. The app writes the
    /// record when this or `forgotten` is not empty.
    pub recorded: Vec<String>,
    /// Ids taken off the list of plug-ins turned off because their folder is gone (and no backup waits).
    pub enabled_again: Vec<String>,
    /// What the disk could not say, so that a part of the start was left for the next one: the staging folder or
    /// whether a folder is there (nothing done), the plug-ins folder or a mark (the record and the list untouched),
    /// the list of plug-ins turned off (the list untouched).
    pub unknown: Vec<String>,
}

/// A start. Staging settled ([`clean_staging`]); the plug-ins listed with their marks ([`scan`]); `record` brought in
/// line with them: the settings of ids that are neither installed nor waiting as a backup forgotten, an installed
/// folder with a mark given settings of its own when the record has none for it, or only another installation's,
/// and settings that name no installation given the folder's mark; the list of plug-ins turned off cleared of the ids that are gone. `record` is `None` when
/// `plugins.json` could not be read: nothing is known of the settings, and they are left alone.
///
/// Whatever the disk cannot answer is unknown, never "not there": the part of the start that needs the answer is left
/// for the next start, with nothing changed by it, and the rest goes on only where it does not depend on it. A failed
/// write (of the list) is tried again at the next start too.
pub fn start(fs: &dyn Fs, plugins: &Path, record: Option<&mut Record>) -> Started {
    let cleaned = clean_staging(fs, plugins);
    let mut started = Started::default();
    if let Some(why) = &cleaned.unknown {
        started.unknown.push(why.clone());
        started.found = scan(fs, plugins).unwrap_or_default();
        started.cleaned = cleaned;
        return started;
    }
    let (found, marks) = match fs.dir_names(plugins) {
        Ok(names) => found_in(fs, plugins, names),
        Err(e) => {
            started.unknown.push(format!("{}: {e}", plugins.display()));
            started.cleaned = cleaned;
            return started;
        }
    };
    let mut known = true;
    for m in &marks {
        if let Err(why) = m {
            started.unknown.push(why.clone());
            known = false;
        }
    }
    if known {
        // Share the membership check between the record and disabled.txt. Only build an index
        // when both the list and the number of lookups are large enough to warrant it.
        let ids = || found.iter().map(|f| f.id.as_str()).chain(cleaned.pending.iter().map(String::as_str));
        let mut index = None;
        let mut lookups = 0usize;
        let mut here = |id: &str| {
            lookups += 1;
            if lookups == 32 && found.len() + cleaned.pending.len() >= 64 {
                index = Some(ids().collect::<HashSet<_>>());
            }
            match &index {
                Some(set) => set.contains(id),
                None => ids().any(|other| other == id),
            }
        };
        if let Some(record) = record {
            started.forgotten = record.plugins.keys().filter(|id| !here(id)).cloned().collect();
            for id in &started.forgotten {
                record.forget(id);
            }
            for f in &found {
                let Some(mark) = &f.mark else { continue };
                match record.plugins.get_mut(&f.id) {
                    Some(s) if s.install.as_ref() == Some(mark) => continue,
                    // Settings that name no installation (written before the mark existed): this one's, kept.
                    Some(s) if s.install.is_none() => s.install = Some(mark.clone()),
                    _ => {
                        record.plugins.insert(f.id.clone(), record::Settings { install: Some(mark.clone()), ..record::Settings::default() });
                    }
                }
                started.recorded.push(f.id.clone());
            }
        }
        match read_disabled(fs, plugins) {
            Ok(ids) => {
                let (keep, gone): (Vec<String>, Vec<String>) = ids.into_iter().partition(|id| here(id));
                if !gone.is_empty() && write_disabled(fs, plugins, &keep).is_ok() {
                    started.enabled_again = gone;
                }
            }
            Err(e) => started.unknown.push(format!("{}: {e}", plugins.join(DISABLED).display())),
        }
    }
    started.cleaned = cleaned;
    started.found = found;
    started
}

/// How a folder is written down that something is to hold for and for no other: its mark, and which folder it is
/// ([`Fs::place`]).
pub fn folder_name(mark: &str, place: &str) -> String {
    format!("{mark} {place}")
}

/// One folder under `plugins/` named like an id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub id: String,
    /// The checked manifest, or why the folder is not a plug-in that can be loaded.
    pub plugin: Result<Plugin, String>,
    /// What its manifest has to be told before its removal, also where the rest of it is refused ([`manifest::removal_in`]).
    pub removal: Option<String>,
    /// It does not load because it was built for an earlier host API: it wants an update, and is not damaged.
    pub outdated: bool,
    /// The version of an outdated one, if its manifest says one that can be read.
    pub outdated_version: Option<Version>,
    /// The folder's [`MARK`], if it holds a readable one.
    pub mark: Option<String>,
    /// The folder's [`KEPT`], if it holds a readable one.
    pub kept: Option<String>,
    /// Which folder it is ([`Fs::place`]), if the disk could tell.
    pub place: Option<String>,
}

impl Found {
    /// Whether the store put it there, by what the store wrote down when it did: the mark and which folder. The mark
    /// alone does not tell, for a folder copied from elsewhere brings one along.
    pub fn from_store(&self, record: &Record) -> bool {
        let (Some(mark), Some(place)) = (&self.mark, &self.place) else { return false };
        record.plugins.get(&self.id).is_some_and(|s| s.placed == Some(folder_name(mark, place)))
    }

    /// What is written down when the person allows this folder: its mark, and which folder it is, so that a copy put in
    /// its place, mark and all, is asked about again. None before it has a mark.
    pub fn allowance(&self) -> Option<String> {
        Some(folder_name(self.kept.as_ref().or(self.mark.as_ref())?, self.place.as_ref()?))
    }

    /// Whether it may be started: one put there by hand only once the person allowed it, this folder and no other.
    pub fn may_run(&self, record: &Record) -> bool {
        self.from_store(record) || self.allowance().is_some_and(|a| record.plugins.get(&self.id).is_some_and(|s| s.allowed == Some(a)))
    }
}

/// Every folder under `plugins/` whose name is an id, with its manifest checked: the file read, the manifest
/// decoded, its id the folder's, its program there. Folders with other names (staging among them) are not listed. A
/// plug-ins folder that cannot be listed is the error (the app keeps what it showed).
pub fn scan(fs: &dyn Fs, plugins: &Path) -> io::Result<Vec<Found>> {
    Ok(found_in(fs, plugins, fs.dir_names(plugins)?).0)
}

// Starting threads can cost more than a small scan, especially when Windows reports more CPUs than the process can use.
const MIN_PARALLEL_SCAN: usize = 1_000;

/// The launcher's read-only [`scan`] on disk. At most four readers including the caller, all using the same listing.
pub fn scan_disk(plugins: &Path) -> io::Result<Vec<Found>> {
    let mut names = StdFs.dir_names(plugins)?;
    let readers = if names.len() < MIN_PARALLEL_SCAN {
        1
    } else {
        std::thread::available_parallelism().map_or(1, |n| n.get().min(4))
    };
    if readers > 1 {
        names.retain(|name| is_id(name));
    }
    if readers == 1 || names.len() < MIN_PARALLEL_SCAN {
        return Ok(found_in(&StdFs, plugins, names).0);
    }

    let size = names.len().div_ceil(readers);
    let rest = names.split_off(size);
    let read = |part: &[String]| found_in(&StdFs, plugins, part.to_vec()).0;
    Ok(std::thread::scope(|scope| {
        let jobs: Vec<_> = rest
            .chunks(size)
            .map(|part| std::thread::Builder::new().spawn_scoped(scope, move || read(part)).map_err(|_| part))
            .collect();
        // The caller reads the first part and any part whose thread could not start, in listing order.
        let mut found = found_in(&StdFs, plugins, names).0;
        found.reserve_exact(rest.len());
        for job in jobs {
            found.extend(match job {
                Ok(worker) => worker.join().unwrap(),
                Err(part) => read(part),
            });
        }
        found
    }))
}

/// The folder of plug-in `id` as [`scan`] would give it now; one that is not there is one that does not load.
pub fn look(fs: &dyn Fs, plugins: &Path, id: &str) -> Option<Found> {
    found_in(fs, plugins, vec![id.to_string()]).0.pop()
}

/// The folders, and for each one whether its mark could be read (the error says which could not).
fn found_in(fs: &dyn Fs, plugins: &Path, names: Vec<String>) -> (Vec<Found>, Vec<Result<(), String>>) {
    names
        .into_iter()
        .filter(|n| is_id(n))
        .map(|id| {
            let dir = plugin_dir(plugins, &id);
            let (mut outdated, mut outdated_version, mut removal) = (false, None, None);
            let plugin = (|| {
                let bytes = fs.read(&dir.join(manifest::FILE), manifest::MAX_MANIFEST).map_err(|e| format!("{} not read ({e})", manifest::FILE))?;
                if bytes.len() > manifest::MAX_MANIFEST {
                    return Err(manifest::Refusal::TooLong.to_string());
                }
                let text = std::str::from_utf8(&bytes).map_err(|_| format!("{} is not UTF-8", manifest::FILE))?;
                // Without escapes a JSON key must appear literally, even in a manifest that decode refuses.
                if text.contains('\\') || text.contains("\"removal\"") {
                    removal = manifest::removal_in(text, ft_common::lang::current().tag());
                }
                let not_its = |other: &str| format!("the manifest's id {other:?} is not the folder's");
                let p = manifest::decode(text).map_err(|r| {
                    if matches!(r, manifest::Refusal::Api(api) if api < ft_plugin_core::API) {
                        // An update would put another plug-in in its place, were it not the one the folder is named for.
                        let of: Option<manifest::Manifest> = serde_json::from_str(text).ok();
                        if let Some(m) = of.as_ref().filter(|m| m.id != id) {
                            return not_its(&m.id);
                        }
                        outdated = true;
                        outdated_version = of.and_then(|m| Version::parse(&m.version));
                    }
                    r.to_string()
                })?;
                if p.id != id {
                    return Err(not_its(&p.id));
                }
                match fs.exists(&dir.join(&p.entry)) {
                    Ok(true) => Ok(p),
                    Ok(false) => Err(format!("the program {:?} is missing", p.entry)),
                    Err(e) => Err(format!("the program {:?} could not be checked ({e})", p.entry)),
                }
            })();
            let (mark, known) = match read_mark(fs, &dir) {
                Ok(m) => (m, Ok(())),
                Err(e) => (None, Err(format!("{}: {e}", dir.join(MARK).display()))),
            };
            let kept = read_if_there(fs, &dir.join(KEPT), MAX_MARK).ok().flatten().filter(|k| k.len() <= MAX_MARK).and_then(|k| String::from_utf8(k).ok());
            let place = fs.place(&dir).ok();
            (Found { id, plugin, removal, outdated, outdated_version, mark, kept, place }, known)
        })
        .unzip()
}

#[cfg(test)]
mod tests;
