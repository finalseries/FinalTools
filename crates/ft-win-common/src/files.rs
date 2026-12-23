//! File helpers: a write that replaces a file whole, and setting aside a file that could not be used.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Writes `text` to a temporary file beside `path` (its extension replaced by `json.tmp`), then renames it
/// over `path`.
pub fn write_replace(path: &Path, text: &str) -> io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// What tells the folder `path` from any other on this machine: its volume, its number there and when it was made. A
/// rename keeps it; a copy, or another folder made under the same name later, has one of its own. The number is the long
/// one where the file system has it, as ReFS needs; the time is for one that gives a number out again, as FAT does.
/// <https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_id_info>
/// <https://learn.microsoft.com/en-us/windows/win32/api/fileapi/ns-fileapi-by_handle_file_information>
pub fn place(path: &Path) -> io::Result<String> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FileIdInfo, GetFileInformationByHandle, GetFileInformationByHandleEx, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_INFO,
    };
    // Opened for nothing but the question, which stands in nobody's way.
    let folder = std::fs::OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0).open(path)?;
    let handle = HANDLE(folder.as_raw_handle());
    let (mut info, mut long) = (BY_HANDLE_FILE_INFORMATION::default(), FILE_ID_INFO::default());
    // SAFETY: the handle is open for both calls, and each structure is the one its call fills, with its size.
    let has_long = unsafe {
        GetFileInformationByHandle(handle, &mut info)?;
        GetFileInformationByHandleEx(handle, FileIdInfo, (&raw mut long).cast(), size_of::<FILE_ID_INFO>() as u32).is_ok()
    };
    let (volume, number) = if has_long {
        (long.VolumeSerialNumber, u128::from_le_bytes(long.FileId.Identifier))
    } else {
        (info.dwVolumeSerialNumber.into(), u128::from(info.nFileIndexHigh) << 32 | u128::from(info.nFileIndexLow))
    };
    let made = u64::from(info.ftCreationTime.dwHighDateTime) << 32 | u64::from(info.ftCreationTime.dwLowDateTime);
    Ok(format!("{volume:016x}-{number:032x}-{made:016x}"))
}

/// Whether this is written as [`place`] writes one.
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
