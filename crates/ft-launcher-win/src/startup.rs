//! The seam the app reaches the startup entry through (04-preferences' REQ-410). This crate makes no registry call:
//! the real entry lives in the root binary, behind 03's build wall, and every test build uses [`FileEntry`], a file
//! in the data folder with the pure crate's codec.

use std::path::{Path, PathBuf};

pub use ft_prefs_core::startup::{RawEntry, ARG, VALUE_NAME};

/// The file name of the fake, in the data folder.
pub const FAKE_FILE: &str = "startup-entry.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartupError {
    /// The system refused, with this error code.
    Refused(u32),
    /// A cargo-built copy never writes the real entry (03's gate).
    DevelopmentBuild,
    /// The entry could not be read or written for another reason, logged.
    Unavailable,
    /// This build hands no entry over (`Options.startup` is `None`).
    NotProvided,
}

/// The Run value and its approval twin, read together; the approval value is never written (D6).
pub trait StartupEntry {
    fn read(&self) -> Result<RawEntry, StartupError>;
    /// Writes the Run value; an existing one is replaced.
    fn write(&self, command: &str) -> Result<(), StartupError>;
    /// Removes the Run value; absent already is `Ok`.
    fn remove(&self) -> Result<(), StartupError>;
}

/// The fake: `<data dir>\startup-entry.json`, compiled in every build and used by every test build.
pub struct FileEntry {
    path: PathBuf,
}

impl FileEntry {
    pub fn in_dir(data_dir: &Path) -> FileEntry {
        FileEntry { path: data_dir.join(FAKE_FILE) }
    }

    fn load(&self) -> Result<RawEntry, StartupError> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => ft_prefs_core::startup::decode_fake(&text).map_err(|e| {
                crate::util::log(&format!("startup fake: {e:?}"));
                StartupError::Unavailable
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(RawEntry::default()),
            Err(e) => {
                crate::util::log(&format!("startup fake: {e}"));
                Err(StartupError::Unavailable)
            }
        }
    }

    fn store(&self, raw: &RawEntry) -> Result<(), StartupError> {
        ft_win_common::files::write_replace(&self.path, &ft_prefs_core::startup::encode_fake(raw)).map_err(|e| {
            crate::util::log(&format!("startup fake: {e}"));
            StartupError::Unavailable
        })
    }
}

impl StartupEntry for FileEntry {
    fn read(&self) -> Result<RawEntry, StartupError> {
        self.load()
    }

    fn write(&self, command: &str) -> Result<(), StartupError> {
        let mut raw = self.load()?;
        raw.command = Some(command.to_string());
        self.store(&raw)
    }

    fn remove(&self) -> Result<(), StartupError> {
        let mut raw = self.load()?;
        if raw.command.is_none() {
            return Ok(());
        }
        raw.command = None;
        self.store(&raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_entry_round_trip() {
        let dir = std::env::temp_dir().join(format!("ft-startup-fake-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = FileEntry::in_dir(&dir);
        assert_eq!(f.read(), Ok(RawEntry::default()), "an absent file is the default");
        assert_eq!(f.remove(), Ok(()), "removing nothing is fine");
        assert!(!dir.join(FAKE_FILE).exists(), "and writes no file");
        f.write("\"C:\\FT\\finaltools.exe\" --autostart").unwrap();
        assert_eq!(f.read(), Ok(RawEntry { command: Some("\"C:\\FT\\finaltools.exe\" --autostart".to_string()), approved: None }));
        // A staged approval (a desktop test writes it) survives the write of the command.
        let staged = RawEntry { command: Some("x".to_string()), approved: Some(vec![3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]) };
        f.store(&staged).unwrap();
        f.write("y").unwrap();
        assert_eq!(f.read(), Ok(RawEntry { command: Some("y".to_string()), approved: staged.approved.clone() }));
        f.remove().unwrap();
        assert_eq!(f.read(), Ok(RawEntry { command: None, approved: staged.approved }));
        std::fs::write(dir.join(FAKE_FILE), "not json").unwrap();
        assert_eq!(f.read(), Err(StartupError::Unavailable));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
