//! File helpers: a write that replaces a file whole, and setting aside a file that could not be used.

use std::fs::OpenOptions;
use std::io::{self, Write as _};
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ};

/// Writes `text` to a temporary file beside `path` (its name and `.tmp`), then renames it over `path`. One at a time in
/// this process. Another process that writes the same file meanwhile fails: the temporary file is this one's until it has
/// its new name. `path` itself may not end in `.tmp`, which is for these: it could be another file's temporary one.
pub fn write_replace(path: &Path, text: &str) -> io::Result<()> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let mut tmp = path.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_os_string();
    // As Windows takes the name: without the dots and spaces at its end, in any case.
    if tmp.to_string_lossy().trim_end_matches(['.', ' ']).to_ascii_lowercase().ends_with(".tmp") {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    tmp.push(".tmp");
    let tmp = path.with_file_name(tmp);
    // Nobody else may write while this is open; the rename may go on under it.
    let mut file = OpenOptions::new().write(true).create(true).truncate(true).share_mode((FILE_SHARE_READ | FILE_SHARE_DELETE).0).open(&tmp)?;
    file.write_all(text.as_bytes())?;
    std::fs::rename(&tmp, path)?;
    drop(file);
    Ok(())
}

/// What tells the folder `path` from any other on this machine: its volume, its number there and when it was made. A
/// rename keeps it; a copy, or another folder made under the same name later, has one of its own. An error on a file
/// system that has no such number (FAT gives the short one it has to the next folder too): nothing is to be held for a
/// folder there.
/// <https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_id_info>
pub fn place(path: &Path) -> io::Result<String> {
    use std::os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    };
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{FileIdInfo, GetFileInformationByHandleEx, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_INFO};
    // Opened for nothing but the question, which stands in nobody's way.
    let folder = std::fs::OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0).open(path)?;
    let made = folder.metadata()?.creation_time();
    let mut id = FILE_ID_INFO::default();
    // SAFETY: the handle is open for the call, and the structure is the one it fills, with its size.
    unsafe { GetFileInformationByHandleEx(HANDLE(folder.as_raw_handle()), FileIdInfo, (&raw mut id).cast(), size_of::<FILE_ID_INFO>() as u32)? };
    Ok(format!("{:016x}-{:032x}-{made:016x}", id.VolumeSerialNumber, u128::from_le_bytes(id.FileId.Identifier)))
}

/// Whether this is written as [`place`] writes one. No version of FinalTools that was released wrote another kind.
pub fn is_place(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    parts.iter().map(|p| p.len()).eq([16, 32, 16]) && parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Renames `path` to `<name>.unreadable-<seconds>[-n]` and returns the new path; returns `path` itself when
/// it could not be renamed.
pub fn set_aside(path: &Path) -> PathBuf {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut n = 0;
    loop {
        let suffix = if n == 0 { format!("{name}.unreadable-{secs}") } else { format!("{name}.unreadable-{secs}-{n}") };
        let target = path.with_file_name(suffix);
        if !target.exists() {
            return match std::fs::rename(path, &target) {
                Ok(()) => target,
                Err(_) => path.to_path_buf(),
            };
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_written_at_once_get_their_own_text_whole() {
        let dir = std::env::temp_dir().join(format!("ft-write-replace-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let text = |name: &str, n: usize| format!("{name} {n} ").repeat(2000 + n);
        std::thread::scope(|s| {
            for name in ["a.json", "a.txt", "a", "a.json"] {
                let dir = &dir;
                s.spawn(move || (0..50).for_each(|n| write_replace(&dir.join(name), &text(name, n)).unwrap()));
            }
        });
        for name in ["a.json", "a.txt", "a"] {
            assert_eq!(std::fs::read_to_string(dir.join(name)).unwrap(), text(name, 49));
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3, "no temporary file is left");
        // Another process at the same file.
        let theirs = OpenOptions::new().write(true).create(true).truncate(true).open(dir.join("a.json.tmp")).unwrap();
        assert!(write_replace(&dir.join("a.json"), "x").is_err());
        write_replace(&dir.join("a.txt"), &text("a.txt", 49)).unwrap();
        drop(theirs);
        assert_eq!(std::fs::read_to_string(dir.join("a.json")).unwrap(), text("a.json", 49));
        write_replace(&dir.join("a.json"), "x").unwrap();
        // One that another's temporary file would take the place of.
        for name in ["a.txt.tmp", "a.TMP", ".tmp", ".TMP", "a.tmp. "] {
            assert_eq!(write_replace(&dir.join(name), "x").unwrap_err().kind(), io::ErrorKind::InvalidInput, "{name}");
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3, "and nothing is made");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
