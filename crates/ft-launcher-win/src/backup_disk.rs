//! The data folder as the import journal uses it (`ft_prefs_core::journal`, SAFE-405).
//!
//! A temporary file is forced to disk with `FlushFileBuffers` (`File::sync_all`) before the journal goes on. A rename
//! goes through `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH`: the function's page says of
//! the second flag, "The function does not return until the file is actually moved on the disk", so the commit point
//! is on disk before any file is replaced, and every rename before the manifest is removed.

use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use ft_prefs_core::journal::Disk;
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};

pub struct FolderDisk {
    dir: PathBuf,
}

impl FolderDisk {
    pub fn new(dir: &Path) -> FolderDisk {
        FolderDisk { dir: dir.to_path_buf() }
    }
}

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

impl Disk for FolderDisk {
    fn write_synced(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let mut f = std::fs::File::create(self.dir.join(name))?;
        f.write_all(bytes)?;
        f.sync_all()
    }

    fn replace(&mut self, from: &str, to: &str) -> io::Result<()> {
        let (from, to) = (wide(&self.dir.join(from)), wide(&self.dir.join(to)));
        // SAFETY: both strings are NUL-terminated and live across the call.
        unsafe { MoveFileExW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) }
            .map_err(|e| io::Error::from_raw_os_error(e.code().0 & 0xFFFF))
    }

    fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        match std::fs::read(self.dir.join(name)) {
            Ok(b) => Ok(Some(b)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn remove(&mut self, name: &str) -> io::Result<()> {
        match std::fs::remove_file(self.dir.join(name)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    fn list(&self) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for e in std::fs::read_dir(&self.dir)? {
            let e = e?;
            if e.file_type()?.is_file() {
                names.push(e.file_name().to_string_lossy().into_owned());
            }
        }
        Ok(names)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_prefs_core::journal::{self, Plan, Recovered, MANIFEST};

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ft-journal-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// The journal on the real file system, in a temporary folder: a run replaces every file, an existing one too.
    #[test]
    fn a_run_on_a_real_folder() {
        let dir = temp_dir("run");
        std::fs::write(dir.join("settings.json"), "old").unwrap();
        let mut disk = FolderDisk::new(&dir);
        let plan = Plan { files: vec![("settings.json".into(), "new 1".into()), ("userdata.json".into(), "new 2".into())], autostart: Some(true) };
        let mut set = None;
        let c = journal::run(&mut disk, &plan, &mut |on| {
            set = Some(on);
            true
        })
        .unwrap();
        assert!(c.renamed);
        assert_eq!(set, Some(true));
        assert_eq!(std::fs::read_to_string(dir.join("settings.json")).unwrap(), "new 1");
        assert_eq!(std::fs::read_to_string(dir.join("userdata.json")).unwrap(), "new 2");
        let mut left = disk.list().unwrap();
        left.sort();
        assert_eq!(left, vec!["settings.json", "userdata.json"], "nothing of the journal's left");
        // A committed manifest found at start is finished.
        std::fs::write(dir.join("settings.json.import-tmp"), "newer").unwrap();
        std::fs::write(dir.join(MANIFEST), r#"{"files":["settings.json"],"autostart":null}"#).unwrap();
        assert_eq!(journal::recover_files(&mut disk).unwrap(), Recovered::Finished { files: vec!["settings.json".into()] });
        assert_eq!(std::fs::read_to_string(dir.join("settings.json")).unwrap(), "newer");
        assert!(!dir.join(MANIFEST).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
