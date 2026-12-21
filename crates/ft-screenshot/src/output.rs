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
    path::{Component, Path, Prefix},
    sync::atomic::{AtomicU64, AtomicU8, Ordering},
};
use windows::Win32::{
    Foundation::{
        ERROR_DISK_FULL, ERROR_FILENAME_EXCED_RANGE, ERROR_HANDLE_DISK_FULL, WIN32_ERROR,
    },
    Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE,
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

pub struct Save<'a> {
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
                if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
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
        write: impl FnOnce(&mut File) -> Result<(), Error>,
        sync: impl FnOnce(&File) -> io::Result<()>,
    ) -> Result<FileName, Error> {
        let (temp, mut file) = self.create_temp(cancel)?;
        write(&mut file)?;
        sync(&file).map_err(write_error)?;
        // Link only complete bytes. A hard link cannot replace an existing
        // name. Closing the handle removes just the temporary link. Fail
        // closed on filesystems without links instead of copying in place.
        self.publish(cancel, |dest| fs::hard_link(&temp, dest))
    }

    fn create_temp(&self, cancel: &Cancellation) -> Result<(std::path::PathBuf, File), Error> {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        // The OS owns cleanup from creation, including process termination.
        // No directory scan or deletion by name, even on a failed commit.
        loop {
            cancel.check()?;
            let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
            let leaf = format!(".ft-shot-{}-{serial}.tmp", std::process::id());
            let path = self.folder.join(leaf);
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
                .share_mode(0)
                .open(&path)
            {
                Ok(file) => return Ok((path, file)),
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
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    cancel
                        .0
                        .compare_exchange(PUBLISHING, ACTIVE, Ordering::SeqCst, Ordering::SeqCst)
                        .map_err(|_| Error::Cancelled)?;
                }
                // NTFS can report ERROR_INVALID_NAME for an overlong leaf.
                Err(e) if long_leaf && e.kind() == io::ErrorKind::InvalidFilename => {
                    return Err(Error::Failed(SaveError::PathTooLong));
                }
                Err(e) => return Err(write_error(e)),
            }
        }
        Err(Error::Failed(SaveError::Write))
    }
}

fn write_error(e: io::Error) -> Error {
    failure(&e, SaveError::Write)
}

fn failure(e: &io::Error, fallback: SaveError) -> Error {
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
