//! Resolve one save using a frozen settings snapshot and the last successful
//! directory of this host session. The picker never receives image data.
use super::{failure, Cancellation, Error, Image, Save};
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

/// SaveAs is the one-off recovery action after a failed automatic save.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Save,
    SaveAs,
}

pub struct Prompt<'a> {
    pub folder: &'a Path,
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
pub struct Saved {
    pub folder: SaveFolder,
    pub file_name: FileName,
}

fn local_folder(path: &Path) -> Result<SaveFolder, Error> {
    let path = path.to_str().ok_or(Error::Failed(SaveError::Write))?;
    if path.encode_utf16().count() >= 32_768 {
        return Err(Error::Failed(SaveError::PathTooLong));
    }
    SaveFolder::try_from(path.to_owned()).map_err(|_| Error::Failed(SaveError::Write))
}

// Walk only missing components, never switch drives or create directories
// while choosing a location. Unavailable roots and denied access are errors.
fn initial_folder(path: &Path) -> Result<&Path, Error> {
    local_folder(path)?;
    for candidate in path.ancestors() {
        match fs::read_dir(candidate) {
            Ok(_) => return Ok(candidate),
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(failure(&e, SaveError::Write)),
        }
    }
    Err(Error::Failed(SaveError::Write))
}

impl Destination {
    /// Capture callers supply the Run snapshot. Pin callers obtain fresh
    /// settings at the start of each save, before showing the dialog.
    pub fn choose(
        settings: &SaveOptions,
        previous: Option<&SaveFolder>,
        action: Action,
        time: LocalTime,
        pick: impl FnOnce(&Prompt<'_>) -> Result<Option<Choice>, SaveError>,
    ) -> Result<Self, Error> {
        let name = SaveName::resolve(NameSource::Default(time), settings.format)
            .map_err(|_| Error::Failed(SaveError::Write))?;
        let quality = settings.quality;
        if action == Action::Save && settings.save_mode == SaveMode::Automatic {
            let folder = local_folder(Path::new(&settings.folder))?;
            return Ok(Self {
                folder,
                mode: SaveMode::Automatic,
                name,
                quality,
            });
        }
        let prompt = Prompt {
            folder: initial_folder(Path::new(
                previous.map_or(settings.folder.as_str(), SaveFolder::path),
            ))?,
            format: settings.format,
            name: name.leaf(),
            time,
        };
        let choice = pick(&prompt)
            .map_err(Error::Failed)?
            .ok_or(Error::Cancelled)?;
        let invalid = || Error::Failed(SaveError::Write);
        let folder = local_folder(choice.path.parent().ok_or_else(invalid)?)?;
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

    pub fn write(self, image: Image<'_>, cancel: &Cancellation) -> Result<Saved, Error> {
        let file_name = Save {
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
