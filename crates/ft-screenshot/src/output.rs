//! Save one final image on a worker thread. The caller retains the source
//! and updates the session directory only on success.
use ft_shot_core::{
    notice::{FileName, SaveError},
    output::SaveName,
    settings::SaveMode,
};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufWriter, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Component, Path, PathBuf, Prefix},
    sync::atomic::{AtomicU64, AtomicU8, Ordering},
};
use windows::Win32::{
    Foundation::{
        ERROR_ACCESS_DENIED, ERROR_CALL_NOT_IMPLEMENTED, ERROR_DISK_FULL,
        ERROR_FILENAME_EXCED_RANGE, ERROR_HANDLE_DISK_FULL, ERROR_INVALID_FUNCTION,
        ERROR_NOT_SUPPORTED, GENERIC_WRITE, WIN32_ERROR,
    },
    Storage::FileSystem::{DELETE, FILE_FLAG_DELETE_ON_CLOSE},
};

pub mod capture;
pub mod copy;
pub mod dialog;
mod encode;

#[cfg(test)]
pub(crate) fn encode_to_memory(
    image: &Image<'_>,
    format: ft_shot_core::settings::Format,
    quality: u8,
) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    encode::prepare(image, format, quality)?.write(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests;

/// Top-down, tightly packed, straight-alpha BGRA8 after compositing annotations.
pub struct Image<'a> {
    pub width: u32,
    pub height: u32,
    pub bgra: &'a [u8],
}

/// What the standard library has no call for. The program brings it along, as
/// this library has no unsafe code.
pub trait Disk: Sync {
    /// Whether the disk of this file has hard links. True if it does not say.
    fn links(&self, file: &File) -> bool;
    /// With the mark, the file goes away with its last handle.
    fn mark_deleted(&self, file: &File, deleted: bool) -> io::Result<()>;
    /// Gives the open file another name on its disk. Fails with
    /// `AlreadyExists` instead of replacing anything.
    fn rename_new(&self, file: &File, to: &Path) -> io::Result<()>;
    /// Removes a file that takes no mark. Something else that got its path
    /// in the meantime stays.
    fn discard(&self, file: File, path: &Path);
}

pub struct Save<'a> {
    pub disk: &'a dyn Disk,
    pub image: Image<'a>,
    pub folder: &'a Path,
    pub mode: SaveMode,
    pub name: &'a SaveName,
    pub quality: u8,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Cancelled,
    OutOfMemory,
    Failed(SaveError),
}

const ACTIVE: u8 = 0;
const PUBLISHING: u8 = 1;
const CANCELLED: u8 = 2;

/// One per request. Cancellation can prevent publication, never undo it.
#[derive(Default)]
pub struct Cancellation(AtomicU8);

impl Cancellation {
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst) & CANCELLED != 0
    }

    /// False if a commit already started. A collision still honours the
    /// cancellation before trying another name.
    pub fn cancel(&self) -> bool {
        self.0.fetch_or(CANCELLED, Ordering::SeqCst) & PUBLISHING == 0
    }

    fn check(&self) -> Result<(), Error> {
        if self.0.load(Ordering::SeqCst) == ACTIVE {
            Ok(())
        } else {
            Err(Error::Cancelled)
        }
    }
}

impl Save<'_> {
    /// Returns just the actual leaf for Notice::Saved. The caller supplies
    /// the resolved folder and filename from the same settings snapshot.
    pub fn run(&self, cancel: &Cancellation) -> Result<FileName, Error> {
        cancel.check()?;
        self.name
            .check_size(self.image.width, self.image.height)
            .map_err(Error::Failed)?;
        if !self.folder.is_absolute()
            || !matches!(self.folder.components().next(), Some(Component::Prefix(p))
                if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)
                    | Prefix::UNC(..) | Prefix::VerbatimUNC(..)))
        {
            return Err(Error::Failed(SaveError::Write));
        }
        let pixels = encode::prepare(&self.image, self.name.format(), self.quality)?;
        cancel.check()?;
        if self.mode == SaveMode::Automatic {
            fs::create_dir_all(self.folder).map_err(|e| failure(&e, SaveError::CreateFolder))?;
        }
        self.stage(
            cancel,
            |file| {
                let mut writer = BufWriter::new(file);
                pixels.write(&mut writer)?;
                writer.flush().map_err(write_error)
            },
            File::sync_all,
        )
    }

    fn stage(
        &self,
        cancel: &Cancellation,
        write: impl Fn(&mut File) -> Result<(), Error>,
        sync: impl Fn(&File) -> io::Result<()>,
    ) -> Result<FileName, Error> {
        let (temp, mut file) = self.create_temp(cancel, Cleanup::OnClose)?;
        if self.disk.links(&file) {
            write(&mut file)?;
            sync(&file).map_err(write_error)?;
            // Link only complete bytes. A hard link cannot replace an existing
            // name. Closing the handle removes just the temporary link.
            let mut refused = false;
            let result = self.publish(cancel, |dest| {
                fs::hard_link(&temp, dest).inspect_err(|e| refused = no_links(e))
            });
            if !refused {
                return result;
            }
            cancel.check()?;
        }
        drop(file);
        self.stage_by_move(cancel, write, sync)
    }

    /// For disks without hard links, such as FAT32 and exFAT (SC-REQ-316).
    /// Such a move cannot replace an existing name either. A file that is to
    /// go away with its handle cannot be kept, so this one is only marked for
    /// deletion, and only the move itself runs without the mark. A process
    /// that ends right then leaves it under its temporary name (SC-EDGE-309).
    /// The move goes through the open handle ([`Disk::rename_new`]), not by
    /// path, so the file is never closed, and open to others, before it has
    /// its final name.
    fn stage_by_move(
        &self,
        cancel: &Cancellation,
        write: impl Fn(&mut File) -> Result<(), Error>,
        sync: impl Fn(&File) -> io::Result<()>,
    ) -> Result<FileName, Error> {
        let (temp, mut file) = self.create_temp(cancel, Cleanup::ByMark)?;
        write(&mut file)?;
        sync(&file).map_err(write_error)?;
        // Without the limit on the length of a path.
        let folder = fs::canonicalize(self.folder).unwrap_or_else(|_| self.folder.to_owned());
        let mut unmarked = false;
        let result = self.publish(cancel, |dest| {
            self.disk.mark_deleted(&file, false)?;
            let dest = folder.join(dest.file_name().unwrap_or_default());
            let moved = self.disk.rename_new(&file, &dest);
            if moved.is_err() {
                self.disk
                    .mark_deleted(&file, true)
                    .inspect_err(|_| unmarked = true)?;
            }
            moved
        });
        if unmarked {
            self.disk.discard(file, &temp);
        }
        result
    }

    fn create_temp(
        &self,
        cancel: &Cancellation,
        cleanup: Cleanup,
    ) -> Result<(PathBuf, File), Error> {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        // The OS owns cleanup from creation, including process termination.
        // No directory scan, and no deletion by name.
        loop {
            cancel.check()?;
            let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
            let leaf = format!(".ft-shot-{}-{serial}.tmp", std::process::id());
            let path = self.folder.join(leaf);
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            match cleanup {
                Cleanup::OnClose => options.custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0),
                Cleanup::ByMark => options.access_mode(GENERIC_WRITE.0 | DELETE.0),
            }
            .share_mode(0);
            match options.open(&path) {
                Ok(file) => {
                    if matches!(cleanup, Cleanup::ByMark) {
                        if let Err(e) = self.disk.mark_deleted(&file, true) {
                            self.disk.discard(file, &path);
                            return Err(write_error(e));
                        }
                    }
                    return Ok((path, file));
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(write_error(e)),
            }
        }
    }

    fn publish(
        &self,
        cancel: &Cancellation,
        mut link: impl FnMut(&Path) -> io::Result<()>,
    ) -> Result<FileName, Error> {
        for leaf in self.name.candidates() {
            let long_leaf = leaf.encode_utf16().count() > 255;
            let dest = self.folder.join(&leaf);
            let actual = FileName::try_from(leaf).map_err(|_| Error::Failed(SaveError::Write))?;
            cancel
                .0
                .compare_exchange(ACTIVE, PUBLISHING, Ordering::SeqCst, Ordering::SeqCst)
                .map_err(|_| Error::Cancelled)?;
            match link(&dest) {
                Ok(()) => return Ok(actual),
                Err(e) => {
                    // Nothing has this name now, so a cancellation counts again.
                    cancel
                        .0
                        .compare_exchange(PUBLISHING, ACTIVE, Ordering::SeqCst, Ordering::SeqCst)
                        .map_err(|_| Error::Cancelled)?;
                    match e.kind() {
                        io::ErrorKind::AlreadyExists => (),
                        // NTFS can report ERROR_INVALID_NAME for an overlong leaf.
                        io::ErrorKind::InvalidFilename if long_leaf => {
                            return Err(Error::Failed(SaveError::PathTooLong));
                        }
                        _ => return Err(write_error(e)),
                    }
                }
            }
        }
        Err(Error::Failed(SaveError::Write))
    }
}

/// What removes the temporary file if it does not get its name. The OS does it
/// in both cases, also when the process ends.
#[derive(Clone, Copy)]
enum Cleanup {
    OnClose,
    ByMark,
}

/// Whether a link failed for want of links. A server can also deny them on a
/// disk that takes new files. If it denies the move too, that is the answer.
fn no_links(e: &io::Error) -> bool {
    matches!(
        e.raw_os_error().map(|code| WIN32_ERROR(code as u32)),
        Some(
            ERROR_INVALID_FUNCTION
                | ERROR_NOT_SUPPORTED
                | ERROR_CALL_NOT_IMPLEMENTED
                | ERROR_ACCESS_DENIED
        )
    )
}

fn write_error(e: io::Error) -> Error {
    failure(&e, SaveError::Write)
}

pub fn failure(e: &io::Error, fallback: SaveError) -> Error {
    use io::ErrorKind;
    let reason = match e.kind() {
        ErrorKind::OutOfMemory => return Error::OutOfMemory,
        ErrorKind::PermissionDenied => SaveError::Permission,
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => SaveError::DiskFull,
        _ => match e.raw_os_error().map(|code| WIN32_ERROR(code as u32)) {
            Some(ERROR_HANDLE_DISK_FULL | ERROR_DISK_FULL) => SaveError::DiskFull,
            Some(ERROR_FILENAME_EXCED_RANGE) => SaveError::PathTooLong,
            _ => fallback,
        },
    };
    Error::Failed(reason)
}
