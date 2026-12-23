//! What a plug-in asked the program to keep for it (`Save`, handed back with the next `Open`): one file a plug-in,
//! `plugin-data/<id>.bin` in the data folder, beside `plugins/` and not in it, since an update replaces the plug-in's
//! own folder whole. Beside it `plugin-data/<id>/`, which the plug-in's program works in and fills as it likes; it goes
//! with the plug-in, as the file does.
//!
//! The file is encrypted for the person's Windows account (DPAPI, with the plug-in's id mixed in): it may hold a key
//! the person typed. Inside, the bytes follow the mark of the installation that saved them
//! ([`ft_plugin_store::install::MARK`], which every update carries over; a folder put there by hand has none, and is
//! given one of this module's, [`OWN_MARK`], when it is first opened). A record of another installation is not handed over: a
//! plug-in removed and installed again starts with nothing, even if the removal could not take the file away. A
//! removal deletes the file, and a start deletes those of plug-ins that are gone ([`sweep`]).
//!
//! What cannot be read is never taken for "nothing kept" ([`Record::Failed`]): the session answers every `Save` with
//! `failed` then, so the file stays as it is.

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use ft_plugin_core::protocol::{SaveOutcome, MAX_RECORD};
use ft_plugin_host::Record;
use ft_plugin_store::install::{self, Fs as _, StdFs};
use windows::core::{w, Error, HRESULT};
use windows::Win32::Foundation::{LocalFree, ERROR_FILE_NOT_FOUND, ERROR_INVALID_DATA, ERROR_INVALID_PARAMETER, HLOCAL, NTE_BAD_KEY_STATE};
use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};

use crate::backup_disk::{move_new, move_over};
use crate::util::log;

/// The folder of the records, in the data folder.
pub const FOLDER: &str = "plugin-data";
/// The longest file read: the longest record, with room for its mark and what the encryption adds.
const MAX_FILE: usize = MAX_RECORD + (64 << 10);

/// The file in a plug-in's folder that names it when the installer did not ([`install::KEPT`]): [`OWN`], then the time it was made in 32
/// hexadecimal digits. An installer's mark is decimal digits alone, so the two are never taken for each other.
const OWN_MARK: &str = install::KEPT;
const OWN: &str = "kept-";

/// One read, write or removal at a time: a plug-in opened again reads after a write its last panel had begun, and a
/// removal leaves no write behind it.
static DISK: Mutex<()> = Mutex::new(());

fn disk() -> MutexGuard<'static, ()> {
    DISK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether this is a mark of this module's.
fn is_own(mark: &str) -> bool {
    mark.strip_prefix(OWN).is_some_and(|n| n.len() == 32 && n.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Where one plug-in's record is, and the installation it belongs to: one panel's, which reads the record when it
/// opens and saves it after.
#[derive(Clone, Debug)]
pub struct Keeper {
    file: PathBuf,
    id: String,
    /// The plug-in's own folder.
    folder: PathBuf,
    /// The mark the folder had when the record was last read. A save goes under it, and only while the folder still
    /// has it: one replaced by hand under an open panel is another installation, which that panel saves nothing for.
    opened: Option<String>,
}

fn file_of(data_dir: &Path, id: &str) -> PathBuf {
    data_dir.join(FOLDER).join(format!("{id}.bin"))
}

/// The folder plug-in `id`'s program works in.
pub fn folder_of(data_dir: &Path, id: &str) -> PathBuf {
    data_dir.join(FOLDER).join(id)
}

impl Keeper {
    pub fn new(data_dir: &Path, id: &str) -> Keeper {
        let folder = install::plugin_dir(&install::folder(data_dir), id);
        Keeper { file: file_of(data_dir, id), id: id.to_string(), folder, opened: None }
    }

    /// The mark the folder has now: this module's, which an update leaves beside the installer's it adds, or else the
    /// installer's; `None` when neither was made yet. An error when that cannot be told: a record saved under no mark would be taken for another
    /// installation's once the mark is read again.
    fn installation(&self) -> io::Result<Option<String>> {
        match StdFs.read(&self.folder.join(OWN_MARK), OWN.len() + 32) {
            Ok(bytes) => String::from_utf8(bytes)
                .ok()
                .filter(|m| is_own(m))
                .map(Some)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("{OWN_MARK} in its folder is not a mark"))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => install::read_mark(&StdFs, &self.folder),
            Err(e) => Err(e),
        }
    }

    /// A mark of this module's, put in the plug-in's folder whole. The folder is not this program's, so nothing that
    /// is there is written over, whenever it came: the file is made under a name of its own, moved to a free one, and
    /// taken away again where that fails.
    fn mark_folder(&self) -> io::Result<String> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(io::Error::other)?;
        let mark = format!("{OWN}{:032x}", now.as_nanos());
        let temp = self.folder.join(format!(".{mark}.tmp"));
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        let written = file.write_all(mark.as_bytes()).and_then(|()| file.sync_all());
        drop(file);
        if let Err(e) = written.and_then(|()| move_new(&temp, &self.folder.join(OWN_MARK))) {
            if let Err(e) = delete(&temp) {
                log(&format!("plugin {}: what a failed mark left could not be deleted ({e})", self.id));
            }
            return Err(e);
        }
        Ok(mark)
    }

    /// The record as last saved, for a panel that opens. A folder without a mark is given one now, so that one put in
    /// its place later is told from it; where that fails nothing could be saved, and the plug-in is told `failed`.
    ///
    /// For a program that goes on and is opened again, only while the folder is the one it was started from.
    pub fn load(&mut self) -> Record {
        let _disk = disk();
        let was = self.opened.take();
        let own = match self.installation() {
            Ok(own) if was.is_some() && own != was => {
                log(&format!("plugin {}: its folder is not the one it was started from; its record is left as it is", self.id));
                self.opened = was;
                return Record::Failed;
            }
            Ok(own) => own,
            Err(e) => {
                log(&format!("plugin {}: which installation it is could not be told ({e}); its record is left as it is", self.id));
                self.opened = was;
                return Record::Failed;
            }
        };
        let record = self.read(own.as_deref());
        if record == Record::Failed {
            self.opened = was;
            return record;
        }
        match own.map_or_else(|| self.mark_folder(), Ok) {
            Ok(mark) => self.opened = Some(mark),
            Err(e) => {
                log(&format!("plugin {}: its folder could not be marked ({e}); nothing is kept for it", self.id));
                return Record::Failed;
            }
        }
        record
    }

    /// What the file holds for the installation `own` (`None`: a folder with no mark yet).
    fn read(&self, own: Option<&str>) -> Record {
        let sealed = match StdFs.read(&self.file, MAX_FILE) {
            Ok(bytes) if bytes.len() <= MAX_FILE => bytes,
            Ok(_) => {
                log(&format!("plugin {}: its record is longer than any it saved; not read", self.id));
                return Record::Unreadable;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Record::Empty,
            Err(e) => {
                log(&format!("plugin {}: its record could not be read ({e}); kept as it is", self.id));
                return Record::Failed;
            }
        };
        let plain = match unseal(&sealed, &self.id) {
            Ok(plain) => plain,
            Err(e) => {
                log(&format!("plugin {}: its record could not be decrypted ({})", self.id, e.message().trim()));
                return if lost(&e) { Record::Unreadable } else { Record::Failed };
            }
        };
        let Some((mark, bytes)) = split(&plain) else {
            log(&format!("plugin {}: its record is damaged", self.id));
            return Record::Unreadable;
        };
        if own.is_some_and(|own| mark == own.as_bytes()) {
            Record::Data(bytes.to_vec())
        } else if own.is_none() && !mark.is_empty() && mark.iter().all(u8::is_ascii_digit) {
            // Whether it is this installation's cannot be told: neither handed over nor written over.
            log(&format!("plugin {}: its folder names no installation and its record does; kept as it is", self.id));
            Record::Failed
        } else {
            log(&format!("plugin {}: the record kept is of an earlier installation; not handed over", self.id));
            Record::Empty
        }
    }

    /// Keeps `bytes`, or forgets the record when there are none. `wanted` is asked once no other read or write is
    /// under way: false, nothing is written (the plug-in was stopped, or opened again since).
    pub fn save(&self, bytes: &[u8], wanted: &dyn Fn() -> bool) -> SaveOutcome {
        if bytes.len() > MAX_RECORD {
            return SaveOutcome::TooLarge;
        }
        let _disk = disk();
        if !wanted() {
            return SaveOutcome::Failed;
        }
        let done = self.still_opened().and_then(|mark| if bytes.is_empty() { forget(&self.file) } else { self.write(&mark, bytes) });
        match done {
            Ok(()) => SaveOutcome::Saved,
            Err(e) => {
                log(&format!("plugin {}: its record was not saved ({e})", self.id));
                SaveOutcome::Failed
            }
        }
    }

    /// Whether the folder is still the one the record was read for; true when it could not be read, since nothing is
    /// saved then.
    pub fn in_place(&self) -> bool {
        self.opened.is_none() || self.still_opened().is_ok()
    }

    /// The mark the record was read under, while the folder still has it.
    fn still_opened(&self) -> io::Result<String> {
        let opened = self.opened.clone().ok_or_else(|| io::Error::other("its record was not read"))?;
        if self.installation()?.as_ref() != Some(&opened) {
            return Err(io::Error::other("its folder is not the one it was opened from"));
        }
        Ok(opened)
    }

    fn write(&self, mark: &str, bytes: &[u8]) -> io::Result<()> {
        let mut plain = Vec::with_capacity(1 + mark.len() + bytes.len());
        plain.push(u8::try_from(mark.len()).map_err(|_| io::Error::other("the mark is too long"))?);
        plain.extend_from_slice(mark.as_bytes());
        plain.extend_from_slice(bytes);
        let sealed = seal(&plain, &self.id).map_err(|e| io::Error::other(e.message()))?;
        let temp = temp_of(&self.file);
        if let Some(folder) = self.file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        // On the disk before it takes the record's place, in one step: a cut leaves the one before or the new one, whole.
        let done = std::fs::File::create(&temp).and_then(|mut f| f.write_all(&sealed).and_then(|()| f.sync_all())).and_then(|()| move_over(&temp, &self.file));
        if done.is_err() {
            if let Err(e) = delete(&temp) {
                log(&format!("plugin {}: what a failed save left could not be deleted ({e})", self.id));
            }
        }
        done
    }
}

/// Where a record is written before it takes the place of the one before.
fn temp_of(file: &Path) -> PathBuf {
    file.with_extension("tmp")
}

/// What a cut write left goes, then the record: when either will not go, the record is still there.
fn forget(file: &Path) -> io::Result<()> {
    delete(&temp_of(file))?;
    delete(file)
}

/// The mark and the plug-in's bytes: the mark's length in one byte, the mark, the bytes.
fn split(plain: &[u8]) -> Option<(&[u8], &[u8])> {
    let (len, rest) = plain.split_first()?;
    rest.split_at_checked(usize::from(*len))
}

fn delete(file: &Path) -> io::Result<()> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The mark of plug-in `id`'s folder, for [`remove`], asked before the folder goes; `None` when it has none or that
/// cannot be told.
pub fn mark_of(data_dir: &Path, id: &str) -> Option<String> {
    Keeper::new(data_dir, id).installation().ok().flatten()
}

/// The mark in the folder of plug-in `id`, which the person allows to run; one of this module's is made if there is none.
pub fn marked(data_dir: &Path, id: &str) -> io::Result<String> {
    let _disk = disk();
    let keeper = Keeper::new(data_dir, id);
    keeper.installation()?.map_or_else(|| keeper.mark_folder(), Ok)
}

/// What a folder set aside ends with, after the plug-in's id and a number.
const GONE: &str = "gone";
/// The note beside a folder a program works in: the installation that was to be removed, whose folder it is
/// ([`installed_as`]), or [`REMOVED`]. Under any other installation nothing works in it until it is away.
const STALE: &str = "stale";
/// In the note: whose it is is gone for certain, or never had a mark. No installation is this.
const REMOVED: &str = "-";
/// Longer than any note.
const MAX_NOTE: usize = 128;

fn stale_of(data_dir: &Path, id: &str) -> PathBuf {
    data_dir.join(FOLDER).join(format!("{id}.{STALE}"))
}

/// Plug-in `id` as it is installed now: its mark, and which folder it is, for a copy put in its place later brings the
/// mark along. None when it has no mark, or one that is none.
fn installed_as(data_dir: &Path, id: &str) -> io::Result<Option<String>> {
    let keeper = Keeper::new(data_dir, id);
    match keeper.installation() {
        Ok(Some(mark)) => Ok(Some(install::folder_name(&mark, &StdFs.place(&keeper.folder)?))),
        Ok(None) => Ok(None),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => Ok(None),
        Err(e) => Err(e),
    }
}

/// Whether this is what [`installed_as`] says of some plug-in, whole.
fn is_installed_as(of: &str) -> bool {
    of.split_once(' ').is_some_and(|(mark, place)| (is_own(mark) || install::is_mark(mark)) && ft_win_common::files::is_place(place))
}

/// The note, if there is one; what is not text is none that [`settle`] understands.
fn noted(data_dir: &Path, id: &str) -> io::Result<Option<String>> {
    match StdFs.read(&stale_of(data_dir, id), MAX_NOTE) {
        Ok(bytes) => Ok(Some(String::from_utf8(bytes).unwrap_or_default())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// The note written whole, over the one before.
fn note(data_dir: &Path, id: &str, of: &str) -> io::Result<()> {
    let stale = stale_of(data_dir, id);
    let temp = data_dir.join(FOLDER).join(format!("{id}.{STALE}.tmp"));
    let done = std::fs::File::create(&temp).and_then(|mut f| f.write_all(of.as_bytes()).and_then(|()| f.sync_all())).and_then(|()| move_over(&temp, &stale));
    if done.is_err() {
        if let Err(e) = delete(&temp) {
            log(&format!("plugins: what a failed note on {id} left could not be deleted ({e})"));
        }
    }
    done
}

/// Plug-in `id` is about to be removed: whose the folder is that its program worked in is written down first, so that no
/// later installation is given it, whatever keeps it from being set aside then. An error when that cannot be, or whose it
/// is cannot be told now: the plug-in is not to be removed. Whether a note was made: a removal that does not come about takes it back then ([`stays`]).
pub fn leaves(data_dir: &Path, id: &str) -> io::Result<bool> {
    let there = match std::fs::symlink_metadata(folder_of(data_dir, id)) {
        Ok(_) => true,
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    // One that is there already is of an installation before this one, which never worked in the folder then.
    if !there || noted(data_dir, id)?.is_some() {
        return Ok(false);
    }
    note(data_dir, id, installed_as(data_dir, id)?.as_deref().unwrap_or(REMOVED)).map(|()| true)
}

/// Plug-in `id` was not removed after all: its folder stays its own.
pub fn stays(data_dir: &Path, id: &str) {
    // One that will not go does no harm: it names the installation that is there.
    if let Err(e) = delete(&stale_of(data_dir, id)) {
        log(&format!("plugins: the note on the folder of {id} could not be deleted ({e})"));
    }
}

/// Plug-in `id` was removed: the folder its program worked in is set aside at once, so that one installed again a
/// moment later starts with nothing. What there is to delete; none when there was no folder. One that will not move is an
/// error, and stays noted as such ([`settle`]) until a try that moves it. A file in it that somebody has open for a
/// moment, as a virus scanner does, is waited for as at an install.
pub fn set_aside(data_dir: &Path, id: &str) -> io::Result<Option<PathBuf>> {
    set_aside_by(data_dir, id, |from, to| StdFs.rename(from, to))
}

fn set_aside_by(data_dir: &Path, id: &str, rename: impl Fn(&Path, &Path) -> io::Result<()>) -> io::Result<Option<PathBuf>> {
    let folder = folder_of(data_dir, id);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let gone = data_dir.join(FOLDER).join(format!("{id}.{now}.{GONE}"));
    let moved = match rename(&folder, &gone) {
        Ok(()) => Some(gone),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => {
            log(&format!("plugins: the folder of {id} could not be set aside ({e}); tried again before anything works in it"));
            // Not even a copy of the removed one, mark and all, is given it. The note made before the removal does for
            // every other.
            if let Err(e) = note(data_dir, id, REMOVED) {
                log(&format!("plugins: that could not be written down ({e})"));
            }
            return Err(e);
        }
    };
    // One that stayed would have the next installation's folder taken for the old one.
    delete(&stale_of(data_dir, id))?;
    Ok(moved)
}

/// Before the program of plug-in `id` works in its folder: one of a removed installation goes, as by [`set_aside`]. An
/// error when it is still there, or whose it is cannot be told, as from a note this program does not understand: the
/// plug-in is not to be started, and its folder stays until the plug-in is removed.
pub fn settle(data_dir: &Path, id: &str) -> io::Result<Option<PathBuf>> {
    let Some(of) = noted(data_dir, id)? else { return Ok(None) };
    if of != REMOVED && !is_installed_as(&of) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "the note on its folder is not one"));
    }
    if installed_as(data_dir, id)? == Some(of) {
        // Its removal was cut short before it began.
        return delete(&stale_of(data_dir, id)).map(|()| None);
    }
    set_aside(data_dir, id)
}

/// A folder set aside goes, on the thread that calls. What stays is left to the next start.
pub fn discard(folder: &Path) {
    if let Err(e) = std::fs::remove_dir_all(folder) {
        log(&format!("plugins: {} could not be deleted ({e}); tried again at the next start", folder.display()));
    }
}

/// The installation `mark` of the plug-in was removed: the record it saved goes, and no other, since the plug-in may be
/// installed again by now. One that will not go now, or of which it cannot be told whose it is, is left to the next
/// start ([`sweep`]). It waits for another plug-in's read or write to end, so not on the window's thread.
pub fn remove(data_dir: &Path, id: &str, mark: &str) {
    let _disk = disk();
    let file = file_of(data_dir, id);
    // Nothing is being written now, so a copy there is what a cut write left.
    let ours = matches!(Keeper::new(data_dir, id).read(Some(mark)), Record::Data(_));
    // Both are tried: one that will not go keeps the other from nothing.
    for path in std::iter::once(temp_of(&file)).chain(ours.then_some(file)) {
        if let Err(e) = delete(&path) {
            log(&format!("plugins: the record of {id} could not be deleted ({e}); tried again at the next start"));
        }
    }
}

/// At a start that knows every plug-in there is: the records of the others go, and what a cut write left. The folders to
/// [`discard`], theirs and those set aside before, are given back: that may take a while.
pub fn sweep(data_dir: &Path, installed: &dyn Fn(&str) -> bool) -> Vec<PathBuf> {
    let _disk = disk();
    let mut folders = Vec::new();
    let Ok(entries) = std::fs::read_dir(data_dir.join(FOLDER)) else { return folders };
    for path in entries.flatten().map(|e| e.path()) {
        let id = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        if path.is_dir() {
            match path.extension().and_then(|e| e.to_str()) {
                Some(GONE) => folders.push(path),
                // Tried once: the start waits for nobody, and the next one tries again.
                None if !installed(id) => folders.extend(set_aside_by(data_dir, id, |from, to| std::fs::rename(from, to)).ok().flatten()),
                _ => {}
            }
            continue;
        }
        let gone = match path.extension().and_then(|e| e.to_str()) {
            Some("bin") => !installed(id),
            Some("tmp") => true,
            // Its folder may still be there, and is then looked at too: written again when it does not move.
            Some(STALE) => !installed(id) && std::fs::symlink_metadata(folder_of(data_dir, id)).is_err_and(|e| e.kind() == io::ErrorKind::NotFound),
            _ => false,
        };
        if gone {
            match delete(&path) {
                Ok(()) => log(&format!("plugins: a record left by {id} deleted")),
                Err(e) => log(&format!("plugins: a record left by {id} could not be deleted ({e}); tried again at the next start")),
            }
        }
    }
    folders
}

/// Whether a record that failed to decrypt with `e` is lost for good: damaged (cut to a few bytes, it is no valid
/// parameter), or sealed by another account or with a
/// key Windows no longer has (a password reset by an administrator). Any other failure may pass.
fn lost(e: &Error) -> bool {
    [HRESULT::from(ERROR_INVALID_DATA), HRESULT::from(ERROR_INVALID_PARAMETER), HRESULT::from(ERROR_FILE_NOT_FOUND), NTE_BAD_KEY_STATE].contains(&e.code())
}

fn blob(bytes: &[u8]) -> windows::core::Result<CRYPT_INTEGER_BLOB> {
    let len = u32::try_from(bytes.len()).map_err(|_| Error::from(ERROR_INVALID_DATA))?;
    // Only read through: both functions take the pointer as `const` data.
    Ok(CRYPT_INTEGER_BLOB { cbData: len, pbData: bytes.as_ptr().cast_mut() })
}

/// What DPAPI gave, copied and its memory given back.
///
/// # Safety
/// `out` was filled by a `CryptProtectData` or `CryptUnprotectData` that succeeded, and is used no more after.
unsafe fn taken(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    if out.pbData.is_null() {
        return Vec::new();
    }
    // SAFETY: DPAPI gave `cbData` bytes at `pbData`, this function's alone, to be freed with `LocalFree` once.
    unsafe {
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(out.pbData.cast())));
        bytes
    }
}

/// `plain` encrypted for the person's Windows account; opened again only with the same `id`.
fn seal(plain: &[u8], id: &str) -> windows::core::Result<Vec<u8>> {
    let (data, entropy) = (blob(plain)?, blob(id.as_bytes())?);
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: the input blobs point at `plain` and `id`, alive for the call, which only reads them; `out` is this
    // function's. No window is shown (`CRYPTPROTECT_UI_FORBIDDEN`).
    unsafe {
        CryptProtectData(&data, w!("FinalTools"), Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)?;
        Ok(taken(out))
    }
}

fn unseal(sealed: &[u8], id: &str) -> windows::core::Result<Vec<u8>> {
    let (data, entropy) = (blob(sealed)?, blob(id.as_bytes())?);
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as in `seal`.
    unsafe {
        CryptUnprotectData(&data, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)?;
        Ok(taken(out))
    }
}

/// The folder of plug-in `id` with the installer's mark `mark`, for the tests.
#[cfg(test)]
pub fn put(data_dir: &Path, id: &str, mark: &str) {
    let folder = install::plugin_dir(&install::folder(data_dir), id);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(install::MARK), mark).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ft-plugin-kept-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The plug-in `id` in a folder whose installer's mark is `mark`, its record read as a panel does when it opens.
    fn opened(dir: &Path, id: &str, mark: &str) -> Keeper {
        put(dir, id, mark);
        let mut k = Keeper::new(dir, id);
        k.load();
        k
    }

    /// The plug-in's folder goes, as a removal does it before the record.
    fn take_out(dir: &Path, id: &str) {
        std::fs::remove_dir_all(install::plugin_dir(&install::folder(dir), id)).unwrap();
    }

    fn always() -> bool {
        true
    }

    #[test]
    fn a_record_comes_back_as_saved_and_is_not_readable_on_disk() {
        let dir = data("round");
        let mut k = opened(&dir, "p", "17");
        assert_eq!(k.load(), Record::Empty);
        assert_eq!(k.save("sk-秘密".as_bytes(), &always), SaveOutcome::Saved);
        assert_eq!(k.load(), Record::Data("sk-秘密".into()));
        let on_disk = std::fs::read(&k.file).unwrap();
        assert!(!on_disk.windows(3).any(|w| w == b"sk-"), "encrypted");
        assert_eq!(k.save(b"new", &always), SaveOutcome::Saved);
        assert_eq!(k.load(), Record::Data(b"new".to_vec()));
        assert_eq!(k.save(b"", &always), SaveOutcome::Saved, "nothing in it forgets it");
        assert!(!k.file.exists());
        assert_eq!((k.load(), k.save(b"", &always)), (Record::Empty, SaveOutcome::Saved));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_longest_record_fits_and_a_longer_one_leaves_the_one_before() {
        let dir = data("long");
        let mut k = opened(&dir, "p", "17");
        let longest = vec![7; MAX_RECORD];
        assert_eq!(k.save(&longest, &always), SaveOutcome::Saved);
        assert_eq!(k.save(&vec![8; MAX_RECORD + 1], &always), SaveOutcome::TooLarge);
        assert!(k.load() == Record::Data(longest));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_record_is_handed_only_to_the_installation_and_the_plugin_that_saved_it() {
        let dir = data("mark");
        let folder = install::plugin_dir(&install::folder(&dir), "p");
        let first = opened(&dir, "p", "17");
        first.save(b"key", &always);
        put(&dir, "p", "18");
        assert_eq!(Keeper::new(&dir, "p").load(), Record::Empty, "installed again");
        std::fs::remove_file(folder.join(install::MARK)).unwrap();
        assert_eq!(Keeper::new(&dir, "p").load(), Record::Failed, "which installation cannot be told");
        assert!(!folder.join(OWN_MARK).exists(), "nor is it made another");
        std::fs::create_dir(folder.join(install::MARK)).unwrap();
        let mut unread = Keeper::new(&dir, "p");
        assert_eq!((unread.load(), unread.save(b"x", &always)), (Record::Failed, SaveOutcome::Failed), "a mark the disk does not give");
        let mut other = opened(&dir, "q", "17");
        std::fs::copy(&first.file, &other.file).unwrap();
        assert_eq!(other.load(), Record::Unreadable, "another plug-in's file under its name");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two folders put there by hand, one after the other, are two installations: neither has a mark of the
    /// installer's, and what the first left is not the second's.
    #[test]
    fn a_folder_without_a_mark_is_given_one_when_it_is_opened() {
        let dir = data("by-hand");
        let folder = install::plugin_dir(&install::folder(&dir), "p");
        let mut k = Keeper::new(&dir, "p");
        assert_eq!(k.save(b"key", &always), SaveOutcome::Failed, "not read yet");
        assert_eq!((k.load(), k.save(b"key", &always)), (Record::Failed, SaveOutcome::Failed), "no folder to mark, nothing kept");
        assert!(!k.file.exists());
        std::fs::create_dir_all(&folder).unwrap();
        // Files of the person's own with names near the mark's.
        let theirs = [".kept.tmp", ".kept-.tmp"].map(|name| folder.join(name));
        theirs.iter().for_each(|f| std::fs::write(f, "theirs").unwrap());
        assert_eq!(k.load(), Record::Empty);
        let mark = std::fs::read(folder.join(OWN_MARK)).unwrap();
        assert!(theirs.iter().all(|f| std::fs::read(f).unwrap() == b"theirs"));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 3, "the mark, and nothing else of this program's");
        assert_eq!(k.save(b"key", &always), SaveOutcome::Saved);
        let mut next = Keeper::new(&dir, "p");
        assert_eq!(next.load(), Record::Data(b"key".to_vec()));
        assert_eq!(std::fs::read(folder.join(OWN_MARK)).unwrap(), mark, "marked once");
        // One that came between the look for a mark and the making of it stays.
        assert!(next.mark_folder().is_err());
        assert_eq!(std::fs::read(folder.join(OWN_MARK)).unwrap(), mark);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 3, "and no copy is left");
        // A mark that is none: nothing handed over, nothing written over.
        std::fs::write(folder.join(OWN_MARK), "kept-1").unwrap();
        assert_eq!((k.load(), k.save(b"x", &always)), (Record::Failed, SaveOutcome::Failed));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The folder is replaced by hand while a panel of the plug-in before is open: that panel saves and forgets
    /// nothing more, whichever marks the two folders have, and leaves the new folder as it is.
    #[test]
    fn a_panel_saves_nothing_for_a_folder_put_in_place_of_its_own() {
        for (n, (before, after)) in [(None, None), (None, Some("18")), (Some("17"), None), (Some("17"), Some("18"))].into_iter().enumerate() {
            let dir = data(&format!("replaced-{n}"));
            let folder = install::plugin_dir(&install::folder(&dir), "p");
            let place = |mark: Option<&str>| {
                let _ = std::fs::remove_dir_all(&folder);
                std::fs::create_dir_all(&folder).unwrap();
                if let Some(mark) = mark {
                    put(&dir, "p", mark);
                }
            };
            place(before);
            let mut old = Keeper::new(&dir, "p");
            assert_eq!(old.load(), Record::Empty);
            assert_eq!(old.save(b"old", &always), SaveOutcome::Saved);
            let kept = std::fs::read(&old.file).unwrap();
            place(after);
            for bytes in [&b"late"[..], b""] {
                assert_eq!(old.save(bytes, &always), SaveOutcome::Failed, "{before:?} {after:?}");
            }
            assert_eq!(std::fs::read(&old.file).unwrap(), kept);
            assert!(!folder.join(OWN_MARK).exists());
            assert!(!matches!(Keeper::new(&dir, "p").load(), Record::Data(_)));
            assert_eq!(old.save(b"late", &always), SaveOutcome::Failed, "nor once the new one has a mark");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn a_damaged_record_is_unreadable_and_one_the_disk_does_not_give_is_kept() {
        let dir = data("damaged");
        let mut k = opened(&dir, "p", "17");
        k.save(b"key", &always);
        let mut bytes = std::fs::read(&k.file).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        std::fs::write(&k.file, bytes).unwrap();
        assert_eq!(k.load(), Record::Unreadable);
        for short in [&b""[..], b"damaged"] {
            std::fs::write(&k.file, short).unwrap();
            assert_eq!(k.load(), Record::Unreadable, "{} bytes", short.len());
        }
        std::fs::write(&k.file, vec![0; MAX_FILE + 1]).unwrap();
        assert_eq!(k.load(), Record::Unreadable);
        std::fs::remove_file(&k.file).unwrap();
        std::fs::create_dir(&k.file).unwrap();
        assert_eq!(k.load(), Record::Failed);
        assert_eq!(k.save(b"x", &always), SaveOutcome::Failed);
        assert!(!temp_of(&k.file).exists(), "a save that could not take the record's place leaves no copy");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_a_cut_write_left_goes_with_the_record() {
        let dir = data("cut");
        let k = opened(&dir, "p", "17");
        for by_removal in [false, true] {
            put(&dir, "p", "17");
            k.save(b"key", &always);
            std::fs::write(temp_of(&k.file), b"key").unwrap();
            if by_removal {
                take_out(&dir, "p");
                remove(&dir, "p", "17");
            } else {
                assert_eq!(k.save(b"", &always), SaveOutcome::Saved);
            }
            assert_eq!(std::fs::read_dir(dir.join(FOLDER)).unwrap().count(), 0);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The removal comes after the plug-in was installed again, or while an update has its folder away: that
    /// installation's record stays, the removed one's goes.
    #[test]
    fn a_late_removal_leaves_the_record_of_the_plugin_installed_since() {
        let dir = data("removed-late");
        opened(&dir, "p", "17").save(b"first", &always);
        assert_eq!(mark_of(&dir, "p").as_deref(), Some("17"));
        put(&dir, "p", "18");
        remove(&dir, "p", "17");
        assert!(!file_of(&dir, "p").exists(), "of the installation before");
        let mut again = opened(&dir, "p", "18");
        assert_eq!(again.save(b"second", &always), SaveOutcome::Saved);
        remove(&dir, "p", "17");
        assert_eq!(again.load(), Record::Data(b"second".to_vec()));
        take_out(&dir, "p");
        assert_eq!(mark_of(&dir, "p"), None);
        remove(&dir, "p", "17");
        put(&dir, "p", "18");
        assert_eq!(again.load(), Record::Data(b"second".to_vec()), "with its folder away for a moment");
        let mut bytes = std::fs::read(&again.file).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        std::fs::write(&again.file, bytes).unwrap();
        remove(&dir, "p", "18");
        assert!(again.file.exists(), "whose it is cannot be told: the next start's");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A copy that will not go (a folder stands in for a file held open): forgetting fails and the record stays, a
    /// removal takes the record all the same.
    #[test]
    fn a_copy_that_will_not_go_fails_a_forgetting_whole_and_not_a_removal() {
        let dir = data("held");
        let mut k = opened(&dir, "p", "17");
        k.save(b"key", &always);
        std::fs::create_dir(temp_of(&k.file)).unwrap();
        assert_eq!(k.save(b"", &always), SaveOutcome::Failed);
        assert_eq!(k.load(), Record::Data(b"key".to_vec()));
        take_out(&dir, "p");
        remove(&dir, "p", "17");
        assert!(!k.file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_save_no_longer_wanted_writes_nothing() {
        let dir = data("late");
        let mut k = opened(&dir, "p", "17");
        k.save(b"new", &always);
        assert_eq!(k.save(b"old", &|| false), SaveOutcome::Failed);
        assert_eq!(k.load(), Record::Data(b"new".to_vec()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_that_does_not_move_is_kept_in_mind_until_it_does() {
        let dir = data("stale");
        let folder = folder_of(&dir, "p");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("db"), b"old").unwrap();
        assert_eq!(settle(&dir, "p").unwrap(), None, "nothing was removed");
        let held = std::fs::File::open(folder.join("db")).unwrap();
        // Let go of in time, it moves.
        std::fs::create_dir_all(folder_of(&dir, "soon")).unwrap();
        let soon = std::fs::File::create(folder_of(&dir, "soon").join("db")).unwrap();
        let letting_go = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            drop(soon);
        });
        assert!(set_aside(&dir, "soon").unwrap().is_some());
        letting_go.join().unwrap();
        assert!(set_aside(&dir, "p").is_err());
        assert!(settle(&dir, "p").is_err() && folder.join("db").exists(), "still in the way");
        sweep(&dir, &|_| false);
        assert!(settle(&dir, "p").is_err(), "a start does not forget it either");
        drop(held);
        let gone = settle(&dir, "p").unwrap().expect("it moved");
        assert!(gone.join("db").exists() && !folder.exists());
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(settle(&dir, "p").unwrap(), None, "the next installation's stays");
        assert_eq!(set_aside(&dir, "none").unwrap(), None);
        // A removed one's is nobody's, not even a copy's that has its mark.
        put(&dir, "p", "17");
        assert!(leaves(&dir, "p").unwrap());
        let held = std::fs::File::create(folder.join("db")).unwrap();
        assert!(set_aside(&dir, "p").is_err());
        drop(held);
        assert!(settle(&dir, "p").unwrap().is_some());
        std::fs::create_dir_all(&folder).unwrap();
        // One that never moved, and whose plug-in did not come back, is gone with the next start.
        std::fs::write(stale_of(&dir, "q"), REMOVED).unwrap();
        sweep(&dir, &|id| id == "p");
        assert!(!stale_of(&dir, "q").exists() && folder.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Whose the folder is is known before the removal, so nothing that fails after it gives the folder to another.
    #[test]
    fn a_removal_notes_whose_the_folder_is_before_it_begins() {
        let dir = data("leaves");
        put(&dir, "p", "17");
        assert!(!leaves(&dir, "p").unwrap() && !dir.join(FOLDER).exists(), "no folder, no note");
        let folder = folder_of(&dir, "p");
        std::fs::create_dir_all(&folder).unwrap();
        leaves(&dir, "p").unwrap();
        let first = noted(&dir, "p").unwrap().unwrap();
        assert!(first.starts_with("17 "), "{first}");
        // Cut short before the removal, or failed: the folder is still its own.
        assert_eq!((settle(&dir, "p").unwrap(), noted(&dir, "p").unwrap()), (None, None));
        assert!(leaves(&dir, "p").unwrap());
        stays(&dir, "p");
        assert!(folder.exists() && noted(&dir, "p").unwrap().is_none());
        // Cut short after it: the next installation's is a new one.
        leaves(&dir, "p").unwrap();
        put(&dir, "p", "18");
        assert!(!leaves(&dir, "p").unwrap());
        assert_eq!(noted(&dir, "p").unwrap(), Some(first), "still the one before's");
        assert!(settle(&dir, "p").unwrap().is_some() && !folder.exists());
        // Also when that is a copy of the one before, mark and all.
        std::fs::create_dir_all(&folder).unwrap();
        leaves(&dir, "p").unwrap();
        let its = install::plugin_dir(&install::folder(&dir), "p");
        std::fs::rename(&its, dir.join("away")).unwrap();
        put(&dir, "p", "18");
        assert!(settle(&dir, "p").unwrap().is_some() && !folder.exists());
        std::fs::create_dir_all(&folder).unwrap();
        // A note that is none moves nothing, until the plug-in is removed.
        let good = installed_as(&dir, "p").unwrap().unwrap();
        for odd in ["", "18", "18 ", " ", &good[1..], &good[..good.len() - 1], &format!("{good} "), &good.replace(' ', "x ")] {
            std::fs::write(stale_of(&dir, "p"), odd).unwrap();
            let kept = settle(&dir, "p").is_err() && !leaves(&dir, "p").unwrap() && folder.exists();
            // Without its first digit the mark is another's.
            assert_eq!(kept, odd != &good[1..], "{odd:?}");
            std::fs::create_dir_all(&folder).unwrap();
        }
        std::fs::write(stale_of(&dir, "p"), b"\xff 1").unwrap();
        assert!(settle(&dir, "p").is_err());
        assert!(set_aside(&dir, "p").unwrap().is_some() && noted(&dir, "p").unwrap().is_none());
        // While whose it is cannot be told nothing is removed, and nothing noted.
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::remove_file(its.join(install::MARK)).unwrap();
        std::fs::create_dir(its.join(install::MARK)).unwrap();
        assert!(leaves(&dir, "p").is_err() && noted(&dir, "p").unwrap().is_none());
        std::fs::remove_dir_all(&its).unwrap();
        put(&dir, "p", "18");
        // Without the note there is no removal.
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::create_dir(dir.join(FOLDER).join("p.stale.tmp")).unwrap();
        assert!(leaves(&dir, "p").is_err() && settle(&dir, "p").unwrap().is_none());
        std::fs::create_dir(stale_of(&dir, "p")).unwrap();
        assert!(leaves(&dir, "p").is_err() && settle(&dir, "p").is_err(), "one that cannot be read");
        assert!(folder.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_sweep_takes_the_records_of_plugins_that_are_gone() {
        let dir = data("sweep");
        for id in ["here", "gone"] {
            opened(&dir, id, "17").save(b"x", &always);
        }
        let cut = dir.join(FOLDER).join("here.tmp");
        std::fs::write(&cut, b"half").unwrap();
        sweep(&dir, &|id| id == "here");
        assert_eq!(Keeper::new(&dir, "here").load(), Record::Data(b"x".to_vec()));
        assert_eq!(Keeper::new(&dir, "gone").load(), Record::Empty);
        assert!(!cut.exists());
        take_out(&dir, "here");
        remove(&dir, "here", "17");
        assert_eq!(std::fs::read_dir(dir.join(FOLDER)).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
