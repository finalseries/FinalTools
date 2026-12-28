//! The folder for recordings, and the names in it.
use ft_screenshot::output::{failure, Error};
use ft_shot_core::{
    notice::SaveError,
    output::LocalTime,
    record::{Ended, Left},
    settings::valid_folder,
};
use std::{
    borrow::Cow,
    fs::{self, OpenOptions},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::{Path, PathBuf},
    time::Duration,
};
use windows::{
    core::{HSTRING, PCWSTR},
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, GENERIC_WRITE},
        Storage::FileSystem::*,
        System::{
            Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
            SystemInformation::GetLocalTime,
        },
        UI::{
            Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems, ShellExecuteW},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
};

/// More names than this are taken by something that goes wrong.
pub const NAMES: usize = 1000;

pub fn local_time() -> LocalTime {
    // SAFETY: the system gives a calendar by value.
    let now = unsafe { GetLocalTime() };
    LocalTime {
        year: now.wYear,
        month: now.wMonth as u8,
        day: now.wDay as u8,
        hour: now.wHour as u8,
        minute: now.wMinute as u8,
        second: now.wSecond as u8,
    }
}

/// The path for functions that take 260 characters otherwise.
// https://learn.microsoft.com/windows/win32/fileio/maximum-file-path-limitation
pub fn any_length(path: &Path) -> Cow<'_, Path> {
    let long = path.as_os_str().len() >= 240;
    match path.to_str().filter(|_| long) {
        Some(path) if !path.starts_with(r"\\?\") => {
            let path = path.replace('/', r"\");
            Cow::Owned(PathBuf::from(match path.strip_prefix(r"\\") {
                Some(share) => format!(r"\\?\UNC\{share}"),
                None => format!(r"\\?\{path}"),
            }))
        }
        _ => Cow::Borrowed(path),
    }
}

fn name(path: &Path) -> HSTRING {
    HSTRING::from(&*any_length(path))
}

/// Makes the folder if there is none, and sees whether files can be made in it.
pub fn prepare(folder: &str) -> Result<PathBuf, SaveError> {
    let reason = |e: &std::io::Error, fallback| match failure(e, fallback) {
        Error::Failed(reason) => reason,
        _ => fallback,
    };
    if !valid_folder(folder) {
        return Err(SaveError::CreateFolder);
    }
    let folder = PathBuf::from(folder);
    fs::create_dir_all(&folder).map_err(|e| reason(&e, SaveError::CreateFolder))?;
    let trial = folder.join(format!("~ft-{}.tmp", std::process::id()));
    // It is gone again when it is closed.
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .access_mode(GENERIC_WRITE.0 | DELETE.0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
        .open(trial)
        .map_err(|e| reason(&e, SaveError::Write))?;
    Ok(folder)
}

/// Bytes the user can still write there. The folder may have to be made yet.
// https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-getdiskfreespaceexw
pub fn free(folder: &Path) -> Option<u64> {
    let there = folder.ancestors().find(|p| p.is_dir())?;
    let mut free = 0;
    // SAFETY: a valid path and a place for the number.
    unsafe {
        GetDiskFreeSpaceExW(&name(there), Some(&mut free), None, None).ok()?;
    }
    Some(free)
}

/// A little less than the most a file can have on this disk, if that is known
/// to be little. Only FAT32 has such a limit.
// https://learn.microsoft.com/windows/win32/fileio/filesystem-functionality-comparison
pub fn largest(folder: &Path) -> Option<u64> {
    let (mut root, mut kind) = ([0_u16; 1024], [0_u16; 32]);
    // SAFETY: valid places with their lengths.
    unsafe {
        GetVolumePathNameW(&name(folder), &mut root).ok()?;
        let root = PCWSTR(root.as_ptr());
        GetVolumeInformationW(root, None, None, None, None, Some(&mut kind)).ok()?;
    }
    let kind = String::from_utf16_lossy(&kind);
    most(kind.trim_end_matches('\0'))
}

fn most(kind: &str) -> Option<u64> {
    let small = matches!(kind, "FAT32" | "FAT");
    // What the encoder still has, and the end of the file, need room as well.
    small.then_some((4 << 30) - (64 << 20))
}

/// The first of the names that is free. It never replaces a file.
// https://learn.microsoft.com/windows/win32/api/winbase/nf-winbase-movefileexw
pub fn give_name(
    file: &Path,
    folder: &Path,
    names: impl Iterator<Item = String>,
) -> Option<PathBuf> {
    for leaf in names.take(NAMES) {
        let to = folder.join(leaf);
        // SAFETY: two valid paths.
        let moved = unsafe { MoveFileExW(&name(file), &name(&to), MOVE_FILE_FLAGS(0)) };
        match moved {
            Ok(()) => return Some(to),
            Err(e)
                if [ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS]
                    .iter()
                    .any(|code| e.code() == code.to_hresult()) => {}
            Err(_) => return None,
        }
    }
    None
}

/// One of our own files. A scanner can hold a new one for a moment.
pub fn remove(file: &Path) {
    for _ in 0..20 {
        match fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => return,
        }
    }
}

/// Whether a program has the file open, as the recording does that writes it.
fn in_use(file: &Path) -> bool {
    let alone = OpenOptions::new().read(true).share_mode(0).open(file);
    alone.is_err()
}

/// What recordings that did not end have left in the folder. The new name says
/// that the user was told, so that it is only told once. A file that is still
/// being written keeps its name.
pub fn left(folder: &str) -> Vec<PathBuf> {
    let Some(entries) = valid_folder(folder)
        .then(|| fs::read_dir(folder).ok())
        .flatten()
    else {
        return Vec::new();
    };
    let folder = Path::new(folder);
    let mut films = Vec::new();
    for entry in entries.flatten() {
        let leaf = entry.file_name();
        let file = entry.file_type().is_ok_and(|kind| kind.is_file());
        match leaf.to_str().filter(|_| file).and_then(Left::of) {
            Some(_) if in_use(&entry.path()) => (),
            Some(Left::Film(name)) => {
                films.extend(give_name(&entry.path(), folder, name.finished()));
            }
            Some(Left::Scratch) => {
                let _ = fs::remove_file(entry.path());
            }
            None => (),
        }
    }
    films
}

pub fn leaf(file: &Path) -> String {
    file.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Outside of the bar's thread, for the shell can take its time.
fn with_shell(call: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        // SAFETY: once for this thread.
        unsafe {
            let ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            call();
            if ready {
                CoUninitialize();
            }
        }
    });
}

// https://learn.microsoft.com/windows/win32/api/shellapi/nf-shellapi-shellexecutew
pub fn play(file: &Path) {
    let file = HSTRING::from(file);
    // SAFETY: a valid path to a film of our own, for the program the user chose.
    with_shell(move || unsafe {
        ShellExecuteW(
            None,
            windows::core::w!("open"),
            &file,
            None,
            None,
            SW_SHOWNORMAL,
        );
    });
}

// https://learn.microsoft.com/windows/win32/api/shlobj_core/nf-shlobj_core-shopenfolderandselectitems
pub fn show_in_folder(file: &Path) {
    let path: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: the path ends with a null. The list is freed after its only use.
    with_shell(move || unsafe {
        let item = ILCreateFromPathW(PCWSTR(path.as_ptr()));
        if !item.is_null() {
            let _ = SHOpenFolderAndSelectItems(item, None, 0);
            ILFree(Some(item));
        }
    });
}

/// How the end is told.
pub fn said(file: &Path, ended: Ended) -> String {
    ended.text(&leaf(file))
}

#[cfg(test)]
#[test]
fn only_a_long_path_is_written_the_long_way() {
    let long = "x".repeat(240);
    let of = |path: String| any_length(Path::new(&path)).to_str().unwrap().to_owned();
    assert_eq!(of(r"C:\a.mp4".into()), r"C:\a.mp4");
    assert_eq!(of(format!(r"C:\{long}/a")), format!(r"\\?\C:\{long}\a"));
    assert_eq!(
        of(format!(r"\\pc\d\{long}")),
        format!(r"\\?\UNC\pc\d\{long}")
    );
    let already = format!(r"\\?\C:\{long}");
    assert_eq!(of(already.clone()), already);
}

#[cfg(test)]
#[test]
fn only_a_disk_with_a_small_limit_has_one() {
    assert_eq!(most("NTFS"), None);
    assert_eq!(most("exFAT"), None);
    assert!(most("FAT32").unwrap() < 4 << 30);
}
