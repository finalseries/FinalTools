//! Resolve one save using a frozen settings snapshot and the last successful
//! directory of this host session. The picker never receives image data.
use super::{Cancellation, Disk, Error, Image, Save};
use ft_shot_core::{
    notice::{FileName, Notice, SaveError},
    output::{LocalTime, NameSource, SaveName},
    settings::{Format, SaveMode},
    wire::{SaveFolder, SaveOptions},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[cfg(test)]
mod tests;

/// SaveAs opens the dialog whatever the settings say.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Save,
    SaveAs,
}

pub struct Prompt<'a> {
    /// Where to begin. None leaves that to Windows.
    pub folder: Option<&'a Path>,
    pub format: Format,
    pub name: &'a str,
    time: LocalTime,
}

impl Prompt<'_> {
    /// Only the still-untouched suggestion follows a type change. The
    /// caller tracks edits and file selections, including an identical leaf.
    pub fn suggestion(&self, format: Format, explicit: bool) -> Option<SaveName> {
        if explicit {
            return None;
        }
        SaveName::resolve(NameSource::Default(self.time), format).ok()
    }
}

pub struct Choice {
    pub path: PathBuf,
    pub format: Format,
}

/// The destination owns all parameters needed by a background write.
pub struct Destination {
    folder: SaveFolder,
    mode: SaveMode,
    name: SaveName,
    quality: u8,
}

/// Only a completed, non-replacing write may advance the session directory.
#[derive(Clone)]
pub struct Saved {
    pub folder: SaveFolder,
    pub file_name: FileName,
}

fn save_folder(path: &Path) -> Result<SaveFolder, Error> {
    let path = path.to_str().ok_or(Error::Failed(SaveError::Write))?;
    if path.encode_utf16().count() >= 32_768 {
        return Err(Error::Failed(SaveError::PathTooLong));
    }
    SaveFolder::try_from(path.to_owned()).map_err(|_| Error::Failed(SaveError::Write))
}

// Walk only missing components, never switch drives or create directories
// while choosing a location. None for unavailable roots and denied access.
fn usable(path: &Path) -> Option<&Path> {
    save_folder(path).ok()?;
    for candidate in path.ancestors() {
        match fs::read_dir(candidate) {
            Ok(_) => return Some(candidate),
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => return None,
        }
    }
    None
}

/// SC-EDGE-302: a drive that is gone must not keep the dialog from opening.
fn initial_folder(wanted: &Path, pictures: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
    if let Some(folder) = usable(wanted) {
        return Some(folder.to_owned());
    }
    usable(&pictures()?).map(Path::to_owned)
}

impl Destination {
    /// Capture callers supply the Run snapshot. Pin callers obtain fresh
    /// settings at the start of each save, before showing the dialog.
    /// `pictures` is where that begins if the folder cannot be used.
    pub fn choose(
        settings: &SaveOptions,
        previous: Option<&SaveFolder>,
        action: Action,
        time: LocalTime,
        pictures: impl FnOnce() -> Option<PathBuf>,
        pick: impl FnOnce(&Prompt<'_>) -> Result<Option<Choice>, SaveError>,
    ) -> Result<Self, Error> {
        let name = SaveName::resolve(NameSource::Default(time), settings.format)
            .map_err(|_| Error::Failed(SaveError::Write))?;
        let quality = settings.quality;
        if action == Action::Save && settings.save_mode == SaveMode::Automatic {
            let folder = save_folder(Path::new(&settings.folder))?;
            return Ok(Self {
                folder,
                mode: SaveMode::Automatic,
                name,
                quality,
            });
        }
        let wanted = previous.map_or(settings.folder.as_str(), SaveFolder::path);
        let folder = initial_folder(Path::new(wanted), pictures);
        let prompt = Prompt {
            folder: folder.as_deref(),
            format: settings.format,
            name: name.leaf(),
            time,
        };
        let choice = pick(&prompt)
            .map_err(Error::Failed)?
            .ok_or(Error::Cancelled)?;
        let invalid = || Error::Failed(SaveError::Write);
        let folder = save_folder(choice.path.parent().ok_or_else(invalid)?)?;
        let leaf = choice
            .path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(invalid)?;
        let name =
            SaveName::resolve(NameSource::Explicit(leaf), choice.format).map_err(|_| invalid())?;
        Ok(Self {
            folder,
            mode: SaveMode::Ask,
            name,
            quality,
        })
    }

    pub fn write(
        self,
        image: Image<'_>,
        cancel: &Cancellation,
        disk: &dyn Disk,
    ) -> Result<Saved, Error> {
        let file_name = Save {
            disk,
            image,
            folder: Path::new(self.folder.path()),
            mode: self.mode,
            name: &self.name,
            quality: self.quality,
        }
        .run(cancel)?;
        Ok(Saved {
            folder: self.folder,
            file_name,
        })
    }
}

impl Error {
    pub fn notice(&self) -> Option<Notice> {
        match self {
            Self::Cancelled => None,
            Self::OutOfMemory => Some(Notice::OutOfMemory),
            Self::Failed(reason) => Some(Notice::SaveFailed { reason: *reason }),
        }
    }
}
