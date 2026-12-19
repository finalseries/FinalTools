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
//! nor a backup waiting, or whose mark is not the folder's ([`start`]); the list of plug-ins turned off follows them.
//!
//! Every file operation goes through [`Fs`], so the steps are tested without a disk ([`tests`]), and the app passes
//! [`StdFs`].

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use ft_plugin_core::manifest::{self, is_device_name, is_id, Plugin};

use crate::package::Package;
use crate::record::Record;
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

/// The mark of the plug-in folder `dir`, if it holds a readable one.
fn mark_of(fs: &dyn Fs, dir: &Path) -> Option<String> {
    read_mark(fs, dir).ok().flatten()
}

/// The mark of the plug-in folder `dir`: `None` when it has none (a folder from before the mark) or one that is not a
/// mark; an error when the file is there and could not be read.
fn read_mark(fs: &dyn Fs, dir: &Path) -> io::Result<Option<String>> {
    let file = dir.join(MARK);
    if !fs.exists(&file) {
        return Ok(None);
    }
    let text = String::from_utf8(fs.read(&file)?).unwrap_or_default();
    Ok((!text.is_empty() && text.len() <= 40 && text.bytes().all(|b| b.is_ascii_digit())).then_some(text))
}

/// The file operations the installer makes.
pub trait Fs {
    fn exists(&self, p: &Path) -> bool;
    fn create_dir_all(&self, p: &Path) -> io::Result<()>;
    fn write(&self, p: &Path, data: &[u8]) -> io::Result<()>;
    /// A folder renamed; `to` must not be there.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    /// A file renamed over the file `to` in one step, replacing it if it is there.
    fn replace(&self, from: &Path, to: &Path) -> io::Result<()>;
    fn remove_dir_all(&self, p: &Path) -> io::Result<()>;
    fn read(&self, p: &Path) -> io::Result<Vec<u8>>;
    /// The names of the folders directly under `p`; an absent `p` has none.
    fn dir_names(&self, p: &Path) -> io::Result<Vec<String>>;
}

/// The real disk.
pub struct StdFs;

impl Fs for StdFs {
    fn exists(&self, p: &Path) -> bool {
        p.exists()
    }
    fn create_dir_all(&self, p: &Path) -> io::Result<()> {
        std::fs::create_dir_all(p)
    }
    fn write(&self, p: &Path, data: &[u8]) -> io::Result<()> {
        std::fs::write(p, data)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }
    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        // `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING` on Windows: the file under `to` is replaced in one step.
        std::fs::rename(from, to)
    }
    fn remove_dir_all(&self, p: &Path) -> io::Result<()> {
        std::fs::remove_dir_all(p)
    }
    fn read(&self, p: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(p)
    }
    fn dir_names(&self, p: &Path) -> io::Result<Vec<String>> {
        let entries = match std::fs::read_dir(p) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut names: Vec<String> = entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).filter_map(|e| e.file_name().into_string().ok()).collect();
        names.sort();
        Ok(names)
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
    /// The installed version's mark is there and could not be read; nothing was written.
    Mark(String),
    /// A new installation: a leftover id could not be taken off the list of plug-ins turned off; nothing was placed.
    List(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Name(n) => write!(f, "{n:?} is not a name a plug-in's folder may hold"),
            Failure::Folder(e) => write!(f, "the plug-ins folder could not be made ({e})"),
            Failure::Write(e) => write!(f, "a file could not be written ({e})"),
            Failure::SetAside(e) => write!(f, "the installed version could not be set aside ({e})"),
            Failure::Place(e) => write!(f, "the new files could not be put in place ({e}); the installed version is unchanged"),
            Failure::Lost(e) => write!(f, "the new files could not be put in place and the installed version could not be put back ({e}); it is put back at the next start"),
            Failure::Remove(e) => write!(f, "the folder could not be removed ({e})"),
            Failure::Mark(e) => write!(f, "the installed version's mark could not be read ({e})"),
            Failure::List(e) => write!(f, "the list of plug-ins turned off could not be written ({e})"),
        }
    }
}

impl std::error::Error for Failure {}

/// The staged folders of `id` of `kind`, the latest attempt first.
fn staged_of(fs: &dyn Fs, root: &Path, id: &str, kind: Kind) -> io::Result<Vec<String>> {
    let mut found: Vec<(u128, String)> = fs.dir_names(root)?.into_iter().filter_map(|n| staged(&n).filter(|(i, _, k)| *i == id && *k == kind).map(|(_, nonce, _)| (nonce, n.clone()))).collect();
    found.sort_by_key(|a| std::cmp::Reverse(a.0));
    Ok(found.into_iter().map(|(_, n)| n).collect())
}

/// The plug-in `id` as it stands: `target`, or, without it, its latest backup under `root`; `None` when neither is
/// there, so an install of it is a new installation.
fn current_of(fs: &dyn Fs, root: &Path, target: &Path, id: &str) -> Option<PathBuf> {
    if fs.exists(target) {
        return Some(target.to_path_buf());
    }
    staged_of(fs, root, id, Kind::Backup).ok()?.first().map(|b| root.join(b))
}

/// The list of the plug-ins the person turned off, under the plug-ins folder: one id per line, the file the plug-in
/// panel reads to skip them. Written whole: a temporary file, then renamed over it ([`Fs::replace`]).
pub const DISABLED: &str = "disabled.txt";
const DISABLED_TEMP: &str = "disabled.txt.tmp";

/// The ids in the list of plug-ins turned off, in its order, each once; lines that are not an id are passed over
/// (white space around one is not part of it). No file is an empty list.
pub fn read_disabled(fs: &dyn Fs, plugins: &Path) -> io::Result<Vec<String>> {
    let file = plugins.join(DISABLED);
    if !fs.exists(&file) {
        return Ok(Vec::new());
    }
    let bytes = fs.read(&file)?;
    let mut ids: Vec<String> = Vec::new();
    for line in String::from_utf8_lossy(&bytes).lines().map(str::trim) {
        if is_id(line) && !ids.iter().any(|i| i == line) {
            ids.push(line.to_string());
        }
    }
    Ok(ids)
}

/// The list written whole, one id and a line feed each: the temporary file, then renamed over the list. A failure
/// leaves the list as it was.
fn write_disabled(fs: &dyn Fs, plugins: &Path, ids: &[String]) -> io::Result<()> {
    fs.create_dir_all(plugins)?;
    let temp = plugins.join(DISABLED_TEMP);
    let text: String = ids.iter().map(|id| format!("{id}\n")).collect();
    fs.write(&temp, text.as_bytes())?;
    fs.replace(&temp, &plugins.join(DISABLED))
}

/// `id` put on the list of plug-ins turned off (`off`) or taken off it; the list as it is on disk is read first, and
/// written only when it changes.
pub fn set_disabled(fs: &dyn Fs, plugins: &Path, id: &str, off: bool) -> io::Result<()> {
    let mut ids = read_disabled(fs, plugins)?;
    if ids.iter().any(|i| i == id) == off {
        return Ok(());
    }
    if off {
        ids.push(id.to_string());
    } else {
        ids.retain(|i| i != id);
    }
    write_disabled(fs, plugins, &ids)
}

/// A stale backup retired: renamed to its `.done` name (a leftover `.done` of that name removed first).
fn retire(fs: &dyn Fs, root: &Path, backup: &str) -> io::Result<()> {
    let (id, nonce, _) = staged(backup).ok_or_else(|| io::Error::other("not a backup"))?;
    let done = root.join(staged_name(id, &nonce.to_string(), Kind::Done));
    if fs.exists(&done) {
        fs.remove_dir_all(&done)?;
    }
    fs.rename(&root.join(backup), &done)
}

/// Every backup of `id` retired; the first one that will not go is the error.
fn retire_all(fs: &dyn Fs, root: &Path, backups: &[String]) -> Result<(), String> {
    for b in backups {
        retire(fs, root, b).map_err(|e| format!("{b}: {e}"))?;
    }
    Ok(())
}

/// The `.done` folders of `id` removed where they can be; the next start tries the rest.
fn sweep_done(fs: &dyn Fs, root: &Path, id: &str) {
    for n in staged_of(fs, root, id, Kind::Done).unwrap_or_default() {
        let _ = fs.remove_dir_all(&root.join(n));
    }
}

/// The package written under `plugins/<id>/`, replacing what was there. `nonce` names this attempt (the app passes
/// the time, so a later attempt has a larger number); two steps of one id never run at once. The id and every file
/// name are checked before anything is written: an id by [`is_id`], a file by [`zip::is_plain_name`], and neither may
/// be a name Windows keeps for a device ([`is_device_name`]), whatever the package was read with.
///
/// The steps: the files into `<id>-<nonce>.new`, with the mark (the plug-in's as it stands, in its folder or in the
/// backup that is the plug-in, or `nonce` for a new installation); with a version installed, its stale backups retired and the version renamed to `<id>-<nonce>.old`; the
/// new folder renamed to `plugins/<id>`, the commit; then every backup of the id is stale and is retired and removed
/// where it can be.
pub fn install(fs: &dyn Fs, plugins: &Path, package: &Package, nonce: &str) -> Result<Placed, Failure> {
    let id = &package.plugin.id;
    if !is_id(id) || is_device_name(id) {
        return Err(Failure::Name(id.clone()));
    }
    if let Some(bad) = package.files.iter().find(|f| !zip::is_plain_name(&f.name) || is_device_name(&f.name)) {
        return Err(Failure::Name(bad.name.clone()));
    }
    let root = plugins.join(STAGING);
    fs.create_dir_all(&root).map_err(|e| Failure::Folder(e.to_string()))?;
    let target = plugin_dir(plugins, id);
    // The plug-in as it stands (its folder, or the backup that is the plug-in after a `Lost`) keeps its installation;
    // a mark that is there and cannot be read refuses the update rather than make it another installation.
    let mark = match current_of(fs, &root, &target, id) {
        Some(dir) => read_mark(fs, &dir).map_err(|e| Failure::Mark(e.to_string()))?,
        None => None,
    }
    .unwrap_or_else(|| nonce.to_string());
    let new = root.join(staged_name(id, nonce, Kind::New));
    if fs.exists(&new) {
        fs.remove_dir_all(&new).map_err(|e| Failure::Folder(e.to_string()))?;
    }
    fs.create_dir_all(&new).map_err(|e| Failure::Folder(e.to_string()))?;
    let files = package.files.iter().map(|f| (f.name.as_str(), f.data.as_slice())).chain([(MARK, mark.as_bytes())]);
    for (name, data) in files {
        if let Err(e) = fs.write(&new.join(name), data) {
            let _ = fs.remove_dir_all(&new);
            return Err(Failure::Write(e.to_string()));
        }
    }
    let backup = root.join(staged_name(id, nonce, Kind::Backup));
    let had = fs.exists(&target);
    if had {
        // With the version in place every backup of the id is stale: cleared first, so the one made now is the only one.
        let stale = staged_of(fs, &root, id, Kind::Backup).map_err(|e| e.to_string()).and_then(|b| retire_all(fs, &root, &b));
        if let Err(e) = stale.and_then(|()| fs.rename(&target, &backup).map_err(|e| e.to_string())) {
            let _ = fs.remove_dir_all(&new);
            return Err(Failure::SetAside(e));
        }
    }
    if let Err(e) = fs.rename(&new, &target) {
        let _ = fs.remove_dir_all(&new);
        if had {
            if let Err(back) = fs.rename(&backup, &target) {
                return Err(Failure::Lost(format!("{e}; {back}")));
            }
        }
        return Err(Failure::Place(e.to_string()));
    }
    // Committed. Every backup of the id is stale now (an older one too, left by an update that lost its version).
    if let Ok(stale) = staged_of(fs, &root, id, Kind::Backup) {
        for b in stale {
            let _ = retire(fs, &root, &b);
        }
    }
    sweep_done(fs, &root, id);
    Ok(Placed { target, mark })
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
    /// There was nothing of the plug-in: no folder, no backup.
    Absent,
    /// The plug-in was renamed away and removed.
    Gone,
    /// The plug-in was renamed away, so it is out; its files could not all be removed yet and wait under staging for
    /// [`clean_staging`] at the next start.
    Deferred,
}

/// The plug-in taken out. The plug-in is `plugins/<id>`, or, without it, the latest backup of the id (an update that
/// could not put it back). Every other backup of the id is stale and is retired first: one that would not go is
/// [`Failure::Remove`] with the plug-in untouched, since a backup left behind would come back at the next start. The
/// commit is the rename of the plug-in to `<id>-<nonce>.gone`; a rename that fails is [`Failure::Remove`] and the
/// plug-in is as it was; after it the plug-in is out whatever follows, and the renamed folder is removed if it can be.
pub fn remove(fs: &dyn Fs, plugins: &Path, id: &str, nonce: &str) -> Result<Removed, Failure> {
    let target = plugin_dir(plugins, id);
    let root = plugins.join(STAGING);
    let had = fs.exists(&target);
    let backups = staged_of(fs, &root, id, Kind::Backup).map_err(|e| Failure::Remove(e.to_string()))?;
    let (plugin, stale) = match (had, backups.split_first()) {
        (true, _) => (target, &backups[..]),
        (false, Some((latest, rest))) => (root.join(latest), rest),
        (false, None) => return Ok(Removed::Absent),
    };
    fs.create_dir_all(&root).map_err(|e| Failure::Remove(e.to_string()))?;
    retire_all(fs, &root, stale).map_err(Failure::Remove)?;
    let gone = root.join(staged_name(id, nonce, Kind::Gone));
    fs.rename(&plugin, &gone).map_err(|e| Failure::Remove(e.to_string()))?;
    sweep_done(fs, &root, id);
    Ok(if fs.remove_dir_all(&gone).is_ok() { Removed::Gone } else { Removed::Deferred })
}

/// [`install`], and on success the plug-in given its settings in `record`: kept as they were for an update (the same
/// mark, or settings that name none yet), the defaults for another installation. The app writes `record` after. A
/// new installation (neither a folder nor a backup of the id) starts turned on: an id left on the list of plug-ins
/// turned off (a removal whose write of the list failed) is taken off before anything is placed, and if that write
/// fails too nothing is ([`Failure::List`]).
pub fn install_recorded(fs: &dyn Fs, plugins: &Path, record: &mut Record, package: &Package, nonce: &str) -> Result<Placed, Failure> {
    let id = &package.plugin.id;
    if is_id(id) && current_of(fs, &plugins.join(STAGING), &plugin_dir(plugins, id), id).is_none() {
        set_disabled(fs, plugins, id, false).map_err(|e| Failure::List(e.to_string()))?;
    }
    let placed = install(fs, plugins, package, nonce)?;
    let settings = record.plugins.entry(package.plugin.id.clone()).or_default();
    if settings.install.as_ref().is_some_and(|m| *m != placed.mark) {
        *settings = crate::record::Settings::default();
    }
    settings.install = Some(placed.mark.clone());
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
    /// The staging folder could not be listed: nothing was done, and nothing is known of the backups in it.
    pub unlisted: bool,
}

/// What steps that did not finish left under staging (a crash, a power cut, a file that was held open), settled.
/// First, for each id with backups: without `plugins/<id>`, the latest backup is the plug-in and is renamed back
/// into place (if that fails, every backup of the id stays as it is); the others are stale and retired. Then every
/// folder under staging that is not a backup is removed: unfinished installs, retired backups, removed plug-ins, and
/// names the installer never makes.
pub fn clean_staging(fs: &dyn Fs, plugins: &Path) -> Cleaned {
    let root = plugins.join(STAGING);
    let mut cleaned = Cleaned::default();
    let Ok(names) = fs.dir_names(&root) else { return Cleaned { unlisted: true, ..cleaned } };
    let mut backups: BTreeMap<&str, Vec<(u128, &str)>> = BTreeMap::new();
    for n in &names {
        if let Some((id, nonce, Kind::Backup)) = staged(n) {
            backups.entry(id).or_default().push((nonce, n.as_str()));
        }
    }
    for (id, mut list) in backups {
        list.sort_by_key(|a| std::cmp::Reverse(a.0));
        let target = plugin_dir(plugins, id);
        let stale = if fs.exists(&target) {
            &list[..]
        } else if fs.rename(&root.join(list[0].1), &target).is_ok() {
            cleaned.restored.push(id.to_string());
            &list[1..]
        } else {
            cleaned.pending.push(id.to_string());
            continue;
        };
        for (_, b) in stale {
            let _ = retire(fs, &root, b);
        }
    }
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

/// What a start settled and found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Started {
    pub cleaned: Cleaned,
    pub found: Vec<Found>,
    /// Ids whose settings were in `plugins.json` with neither a folder nor a backup waiting, or with a folder of another
    /// installation: forgotten in the record (a removal whose write of `plugins.json` never happened). The app writes
    /// the record when this is not empty.
    pub forgotten: Vec<String>,
    /// Ids taken off the list of plug-ins turned off because their folder is gone (and no backup waits).
    pub enabled_again: Vec<String>,
}

/// A start: staging settled ([`clean_staging`]), the plug-ins listed ([`scan`]), and forgotten in `record` the
/// settings of ids that are neither installed nor waiting as a backup, and those that name another installation than
/// the folder's mark. When the plug-ins folder or the staging folder cannot be listed, nothing is forgotten for want
/// of a folder: a plug-in may be waiting there; a folder whose mark cannot be read keeps its settings. The list of
/// plug-ins turned off loses the same ids that are gone (one that fails to be written is tried again next time).
pub fn start(fs: &dyn Fs, plugins: &Path, record: &mut Record) -> Started {
    let cleaned = clean_staging(fs, plugins);
    let Ok(names) = fs.dir_names(plugins) else { return Started { cleaned, ..Started::default() } };
    let found = found_in(fs, plugins, names);
    let stale = |(id, s): (&String, &crate::record::Settings)| match found.iter().find(|f| &f.id == id) {
        Some(f) => matches!((&f.mark, &s.install), (Some(here), Some(theirs)) if here != theirs),
        None => !cleaned.unlisted && !cleaned.pending.contains(id),
    };
    let forgotten: Vec<String> = record.plugins.iter().filter(|e| stale(*e)).map(|(id, _)| id.clone()).collect();
    for id in &forgotten {
        record.forget(id);
    }
    let mut enabled_again = Vec::new();
    if !cleaned.unlisted {
        if let Ok(ids) = read_disabled(fs, plugins) {
            let (keep, gone): (Vec<String>, Vec<String>) = ids.into_iter().partition(|id| found.iter().any(|f| &f.id == id) || cleaned.pending.contains(id));
            if !gone.is_empty() && write_disabled(fs, plugins, &keep).is_ok() {
                enabled_again = gone;
            }
        }
    }
    Started { cleaned, found, forgotten, enabled_again }
}

/// One folder under `plugins/` named like an id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub id: String,
    /// The checked manifest, or why the folder is not a plug-in that can be loaded.
    pub plugin: Result<Plugin, String>,
    /// The folder's [`MARK`], if it holds a readable one.
    pub mark: Option<String>,
}

/// Every folder under `plugins/` whose name is an id, with its manifest checked: the file read, the manifest
/// decoded, its id the folder's, its module there. Folders with other names (staging among them) are not listed.
pub fn scan(fs: &dyn Fs, plugins: &Path) -> Vec<Found> {
    let Ok(names) = fs.dir_names(plugins) else { return Vec::new() };
    found_in(fs, plugins, names)
}

fn found_in(fs: &dyn Fs, plugins: &Path, names: Vec<String>) -> Vec<Found> {
    names
        .into_iter()
        .filter(|n| is_id(n))
        .map(|id| {
            let dir = plugin_dir(plugins, &id);
            let plugin = (|| {
                let bytes = fs.read(&dir.join(manifest::FILE)).map_err(|e| format!("{} not read ({e})", manifest::FILE))?;
                if bytes.len() > manifest::MAX_MANIFEST {
                    return Err(manifest::Refusal::TooLong.to_string());
                }
                let text = std::str::from_utf8(&bytes).map_err(|_| format!("{} is not UTF-8", manifest::FILE))?;
                let p = manifest::decode(text).map_err(|r| r.to_string())?;
                if p.id != id {
                    return Err(format!("the manifest's id {:?} is not the folder's", p.id));
                }
                if !fs.exists(&dir.join(&p.entry)) {
                    return Err(format!("the module {:?} is missing", p.entry));
                }
                Ok(p)
            })();
            let mark = mark_of(fs, &dir);
            Found { id, plugin, mark }
        })
        .collect()
}

#[cfg(test)]
mod tests;
