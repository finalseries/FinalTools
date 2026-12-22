//! The data folder as the import journal uses it (`ft_prefs_core::journal`, SAFE-405), and the export's write.
//!
//! A temporary file is created exclusively (`create_new`: an existing file is never truncated) and forced to disk with
//! `FlushFileBuffers` (`File::sync_all`) before the journal goes on. A rename goes through `MoveFileExW` with
//! `MOVEFILE_WRITE_THROUGH`: the function's page says of that flag, "The function does not return until the file is
//! actually moved on the disk", so the commit point is on disk before any file is replaced, and every rename before
//! the manifest is removed. `MOVEFILE_REPLACE_EXISTING` is given only where a file is meant to be replaced.

use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use ft_prefs_core::journal::{Disk, RECORD_CAP};
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};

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

fn move_file(from: &Path, to: &Path, flags: MOVE_FILE_FLAGS) -> io::Result<()> {
    let (from, to) = (wide(from), wide(to));
    // SAFETY: both strings are NUL-terminated and live across the call.
    unsafe { MoveFileExW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), flags) }.map_err(|e| io::Error::from_raw_os_error(e.code().0 & 0xFFFF))
}

/// Moves `from` to `to`, which must not exist: one that does is left as it is and the move fails.
pub(crate) fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    move_file(from, to, MOVEFILE_WRITE_THROUGH)
}

/// Moves `from` over `to`, or to where nothing is yet.
pub(crate) fn move_over(from: &Path, to: &Path) -> io::Result<()> {
    move_file(from, to, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)
}

/// Creates `path`, which must not exist, writes `bytes` and forces them to disk.
fn create_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

/// Unit tests only: called after each file the journal creates, with its folder and name, so a test can pause a run
/// there (G2-2).
#[cfg(test)]
pub(crate) static AFTER_CREATE: std::sync::Mutex<Option<CreateHook>> = std::sync::Mutex::new(None);
#[cfg(test)]
pub(crate) type CreateHook = fn(&Path, &str);

impl Disk for FolderDisk {
    fn create_synced(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        create_synced(&self.dir.join(name), bytes)?;
        #[cfg(test)]
        {
            let hook = *AFTER_CREATE.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(hook) = hook {
                hook(&self.dir, name);
            }
        }
        Ok(())
    }

    fn replace(&mut self, from: &str, to: &str) -> io::Result<()> {
        move_over(&self.dir.join(from), &self.dir.join(to))
    }

    fn rename_new(&mut self, from: &str, to: &str) -> io::Result<()> {
        move_new(&self.dir.join(from), &self.dir.join(to))
    }

    fn exists(&self, name: &str) -> io::Result<bool> {
        match std::fs::symlink_metadata(self.dir.join(name)) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        match std::fs::File::open(self.dir.join(name)) {
            Ok(f) => {
                let mut bytes = Vec::new();
                f.take(RECORD_CAP as u64 + 1).read_to_end(&mut bytes)?;
                Ok(Some(bytes))
            }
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
}

/// Why an export was not written.
#[derive(Debug)]
pub enum WriteRefused {
    /// The chosen file is in the data folder, where the live files, the history and the journal are.
    InDataFolder,
    /// The folder of the chosen file, or the data folder, could not be resolved as the file system names it, so it
    /// cannot be told that the one is outside the other (G1-8).
    Unresolved(io::Error),
    Failed(io::Error),
}

/// The folder `path` is in, as the file system names it.
fn real_parent(path: &Path) -> io::Result<PathBuf> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::canonicalize(parent)
}

/// Writes an export to `dest` (REQ-433): to a temporary file beside it, created exclusively under a name no other
/// write uses, forced to disk, then renamed over `dest`. The user chose to replace `dest` in the save dialog; no
/// other file is touched. A destination in the data folder is refused, so no live, history or journal file can be
/// replaced by a backup.
pub fn write_backup(dest: &Path, data_dir: &Path, bytes: &[u8]) -> Result<(), WriteRefused> {
    let data = std::fs::canonicalize(data_dir).map_err(WriteRefused::Unresolved)?;
    if real_parent(dest).map_err(WriteRefused::Unresolved)?.starts_with(&data) {
        return Err(WriteRefused::InDataFolder);
    }
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut attempt = 0;
    let tmp = loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = dest.with_file_name(format!("{name}.{}-{n}.ft-tmp", std::process::id()));
        match create_synced(&tmp, bytes) {
            Ok(()) => break tmp,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && attempt < 100 => attempt += 1,
            Err(e) => {
                if e.kind() != io::ErrorKind::AlreadyExists {
                    let _ = std::fs::remove_file(&tmp);
                }
                return Err(WriteRefused::Failed(e));
            }
        }
    };
    move_file(&tmp, dest, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        WriteRefused::Failed(e)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_prefs_core::journal::{self, Entry, Plan, Recovered, MANIFEST, STAGING};

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ft-journal-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    /// The journal on the real file system, in a temporary folder: a run replaces every file, an existing one too,
    /// keeps the one it was told to, and leaves nothing of its own.
    #[test]
    fn a_run_on_a_real_folder() {
        let dir = temp_dir("run");
        std::fs::write(dir.join("settings.json"), "old").unwrap();
        std::fs::write(dir.join("clipboard.json"), "unusable").unwrap();
        let mut disk = FolderDisk::new(&dir);
        let plan = Plan {
            files: vec![
                Entry { name: "settings.json".into(), text: "new 1".into(), keep: None },
                Entry { name: "clipboard.json".into(), text: "new 2".into(), keep: Some("clipboard.json.unreadable-5".into()) },
                Entry { name: "userdata.json".into(), text: "new 3".into(), keep: None },
            ],
            autostart: Some(journal::Intent { on: true }),
        };
        let mut set = None;
        let c = journal::run(&mut disk, &plan, &mut |i| {
            set = Some(i.on);
            true
        })
        .unwrap();
        assert!(c.finished);
        assert_eq!(set, Some(true));
        assert!(dir.join(MANIFEST).exists(), "kept until the result is told");
        journal::close(&mut disk).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("settings.json")).unwrap(), "new 1");
        assert_eq!(std::fs::read_to_string(dir.join("clipboard.json")).unwrap(), "new 2");
        assert_eq!(std::fs::read_to_string(dir.join("clipboard.json.unreadable-5")).unwrap(), "unusable");
        assert_eq!(names(&dir), vec!["clipboard.json", "clipboard.json.unreadable-5", "settings.json", "userdata.json"], "nothing of the journal's left");
        // A temporary name that is there already is never truncated: the run refuses and changes nothing.
        std::fs::write(dir.join("settings.json.import-tmp"), "someone else's").unwrap();
        let plan = Plan { files: vec![Entry { name: "settings.json".into(), text: "newer".into(), keep: None }], autostart: None };
        assert!(matches!(journal::run(&mut disk, &plan, &mut |_| true), Err(journal::NotRun::InTheWay(_))));
        assert_eq!(std::fs::read_to_string(dir.join("settings.json.import-tmp")).unwrap(), "someone else's");
        assert_eq!(journal::recover(&mut disk, &mut |_| {}).unwrap(), Recovered::Nothing);
        assert!(dir.join("settings.json.import-tmp").exists(), "J4: no staging record names it");
        // A committed manifest found at start is finished.
        std::fs::remove_file(dir.join("settings.json.import-tmp")).unwrap();
        std::fs::write(dir.join("settings.json.import-tmp"), "newest").unwrap();
        std::fs::write(dir.join(MANIFEST), r#"{"v":1,"files":[{"name":"settings.json","keep":null}],"autostart":null}"#).unwrap();
        std::fs::write(dir.join(STAGING), r#"{"v":1,"temps":["settings.json.import-tmp","import.pending.tmp"]}"#).unwrap();
        assert!(matches!(journal::recover(&mut disk, &mut |_| {}).unwrap(), Recovered::Finished { .. }));
        assert_eq!(std::fs::read_to_string(dir.join("settings.json")).unwrap(), "newest");
        assert!(!dir.join(MANIFEST).exists() && !dir.join(STAGING).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Finding 7: the export goes through a temporary file of its own and replaces only the chosen file; a sibling
    /// `.tmp` of the same name stays, and a destination in the data folder is refused.
    #[test]
    fn an_export_replaces_only_the_chosen_file() {
        let root = temp_dir("export");
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(root.join("report.json"), "old backup").unwrap();
        std::fs::write(root.join("report.json.tmp"), "the user's own").unwrap();
        write_backup(&root.join("report.json"), &data, b"new backup").unwrap();
        assert_eq!(std::fs::read_to_string(root.join("report.json")).unwrap(), "new backup");
        assert_eq!(std::fs::read_to_string(root.join("report.json.tmp")).unwrap(), "the user's own");
        assert_eq!(names(&root), vec!["data", "report.json", "report.json.tmp"]);
        std::fs::write(data.join("userdata.json"), "live").unwrap();
        for dest in [data.join("userdata.json"), data.join("backup.json"), data.join(".").join("x.json")] {
            assert!(matches!(write_backup(&dest, &data, b"backup"), Err(WriteRefused::InDataFolder)), "{}", dest.display());
        }
        assert_eq!(std::fs::read_to_string(data.join("userdata.json")).unwrap(), "live");
        assert_eq!(names(&data), vec!["userdata.json"]);
        // G1-8: either folder unresolved, on its own: refused, nothing written.
        let gone = root.join("gone");
        assert!(matches!(write_backup(&gone.join("x.json"), &data, b"backup"), Err(WriteRefused::Unresolved(_))), "the destination's folder");
        assert!(matches!(write_backup(&root.join("y.json"), &gone, b"backup"), Err(WriteRefused::Unresolved(_))), "the data folder");
        assert_eq!(names(&root), vec!["data", "report.json", "report.json.tmp"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Review 3, G2 1, through the fake the test builds use: a Run value that is present but names nothing is
    /// removed by a restore's off, and its absence is read back; the 常规 page's own code is not involved.
    #[test]
    fn off_removes_a_present_value_that_names_nothing() {
        use crate::startup::{FileEntry, RawEntry, StartupEntry, FAKE_FILE};
        struct Seam(FileEntry);
        impl ft_prefs_core::backup::StartupIo for Seam {
            fn read(&self) -> Result<RawEntry, String> {
                self.0.read().map_err(|e| format!("{e:?}"))
            }
            fn write(&self, command: &str) -> Result<(), String> {
                self.0.write(command).map_err(|e| format!("{e:?}"))
            }
            fn remove(&self) -> Result<(), String> {
                self.0.remove().map_err(|e| format!("{e:?}"))
            }
        }
        let dir = temp_dir("startup-empty");
        std::fs::write(dir.join(FAKE_FILE), ft_prefs_core::startup::encode_fake(&RawEntry { command: Some(String::new()), approved: None })).unwrap();
        let seam = Seam(FileEntry::in_dir(&dir));
        let exe = Path::new(r"C:\FT\finaltools.exe");
        assert_eq!(ft_prefs_core::backup::apply_startup(&seam, Some(exe), false, &mut |_| {}), Ok(()));
        assert_eq!(seam.0.read().unwrap().command, None, "absence read back");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
