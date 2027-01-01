//! The folder for recordings, and the names in it.
use ft_screenshot::output::{failure, Error};
use ft_shot_core::{notice::SaveError, output::LocalTime, record::Left, settings::valid_folder};
use std::{
    borrow::Cow,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::OpenOptionsExt,
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    time::Duration,
};
use windows::{
    core::{HSTRING, PCWSTR},
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, GENERIC_WRITE, HANDLE},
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

/// A little less than the most this file can have on its disk, if that is known
/// to be little. Only FAT32 has such a limit.
// https://learn.microsoft.com/windows/win32/fileio/filesystem-functionality-comparison
pub fn largest(file: &File) -> Option<u64> {
    let mut kind = [0_u16; 32];
    // SAFETY: an open file, and a valid place with its length.
    unsafe {
        let file = HANDLE(file.as_raw_handle());
        GetVolumeInformationByHandleW(file, None, None, None, None, Some(&mut kind)).ok()?;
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
pub fn give_name(file: &Path, folder: &Path, names: impl Iterator<Item = String>) -> Option<Named> {
    give_name_to(
        &open_for(file, DELETE | FILE_READ_ATTRIBUTES, ANYONE).ok()?,
        folder,
        names,
    )
}

/// A file under its new name, and as it is then.
pub type Named = (PathBuf, Option<State>);

/// The same for this very file, whatever its name is by now. It is open with
/// the right to delete it. It stays in the folder that it is in: `folder` is
/// what the user calls that one.
pub fn give_name_to(
    file: &File,
    folder: &Path,
    names: impl Iterator<Item = String>,
) -> Option<Named> {
    let way = way_to(file)?;
    for leaf in names.take(NAMES) {
        let to = way.with_file_name(&leaf);
        match rename(file, &to) {
            // A disk can give it another number with the name.
            Ok(()) => {
                let state = State::of_open(file).ok();
                return Some((called(file, folder.join(leaf), to, state), state));
            }
            Err(e)
                if [ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS]
                    .iter()
                    .any(|code| e.code() == code.to_hresult()) => {}
            Err(_) => return None,
        }
    }
    None
}

/// This path, if it leads to the file. If a link in it leads elsewhere by now,
/// it is the one without links. A disk does not need to have a letter, and then
/// it is `way`, which is as [`way_to`] says.
pub fn called(file: &File, path: PathBuf, way: PathBuf, state: Option<State>) -> PathBuf {
    let there = State::of(&path).ok().map(|there| there.number);
    if state.is_some_and(|state| there == Some(state.number)) {
        return path;
    }
    let Some(real) = real_path(file, VOLUME_NAME_DOS) else {
        return way;
    };
    match real.to_str() {
        Some(real) => match real.strip_prefix(r"\\?\UNC\") {
            Some(share) => PathBuf::from(format!(r"\\{share}")),
            None => PathBuf::from(real.strip_prefix(r"\\?\").unwrap_or(real)),
        },
        None => real.into(),
    }
}

// https://learn.microsoft.com/windows/win32/api/winbase/ns-winbase-file_rename_info
fn rename(file: &File, to: &Path) -> windows::core::Result<()> {
    let to: Vec<u16> = any_length(to).as_os_str().encode_wide().collect();
    let long = size_of_val(&to[..]);
    let size = size_of::<FILE_RENAME_INFO>() + long;
    // As the structure is aligned. All zero: no file is replaced, and the name
    // is a whole path with a null after it.
    let mut info = vec![0_u64; size.div_ceil(8)];
    let at = info.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: there is room for the structure and the name behind it.
    unsafe {
        (*at).FileNameLength = long as u32;
        let name = (&raw mut (*at).FileName).cast::<u16>();
        name.copy_from_nonoverlapping(to.as_ptr(), to.len());
        let file = HANDLE(file.as_raw_handle());
        SetFileInformationByHandle(file, FileRenameInfo, at.cast(), size as u32)
    }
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

/// What tells a file from every other one on this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Number([u32; 5]);

/// A file, and that nobody has written to it since.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub number: Number,
    /// Its size and when it was last written to.
    content: [u32; 4],
}

impl State {
    pub fn of(file: &Path) -> std::io::Result<Self> {
        open_for(file, FILE_READ_ATTRIBUTES, ANYONE).and_then(|file| Self::of_open(&file))
    }

    // https://learn.microsoft.com/windows/win32/api/fileapi/ns-fileapi-by_handle_file_information
    pub fn of_open(file: &File) -> std::io::Result<Self> {
        let mut of = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: an open file and a place for the answer.
        unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut of) }?;
        let (made, written) = (of.ftCreationTime, of.ftLastWriteTime);
        Ok(Self {
            number: Number([
                of.dwVolumeSerialNumber,
                of.nFileIndexHigh,
                of.nFileIndexLow,
                made.dwHighDateTime,
                made.dwLowDateTime,
            ]),
            content: [
                of.nFileSizeHigh,
                of.nFileSizeLow,
                written.dwHighDateTime,
                written.dwLowDateTime,
            ],
        })
    }
}

/// A path to this very file without a link or a drive letter in it. Nobody can
/// make it lead to another one as long as the file is open and is not shared for
/// a deletion, for no folder above an open file can be renamed or replaced.
pub fn way_to(file: &File) -> Option<PathBuf> {
    let mut way = OsString::from(r"\\?\GLOBALROOT");
    way.push(real_path(file, VOLUME_NAME_NT)?);
    Some(way.into())
}

// https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-getfinalpathnamebyhandlew
fn real_path(file: &File, kind: GETFINALPATHNAMEBYHANDLE_FLAGS) -> Option<OsString> {
    let mut path = vec![0; 1 << 15];
    // SAFETY: an open file and a place for the path.
    let len = unsafe { GetFinalPathNameByHandleW(HANDLE(file.as_raw_handle()), &mut path, kind) };
    let path = path.get(..len as usize).filter(|path| !path.is_empty())?;
    Some(OsString::from_wide(path))
}

/// Removes this very file if it is still called so and is as it was. False if it
/// is there after this.
pub fn remove_own(file: &Path, own: State) -> bool {
    for _ in 0..20 {
        // Nobody can write to it between the look and the end.
        match open_for(file, DELETE | FILE_READ_ATTRIBUTES, FILE_SHARE_READ) {
            Ok(there) => match State::of_open(&there) {
                Ok(other) if other.number != own.number => return true,
                Ok(other) if other != own => return false,
                Ok(_) if delete(&there) => return true,
                _ => (),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return true,
            Err(_) => (),
        }
        // A scanner can hold a new one for a moment.
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

const ANYONE: FILE_SHARE_MODE =
    FILE_SHARE_MODE(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0);

fn open_for(
    file: &Path,
    access: FILE_ACCESS_RIGHTS,
    share: FILE_SHARE_MODE,
) -> std::io::Result<File> {
    OpenOptions::new()
        .access_mode(access.0)
        .share_mode(share.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(file)
}

/// It is gone when it is closed. It is open with the right to delete it.
// https://learn.microsoft.com/windows/win32/api/winbase/ns-winbase-file_disposition_info
pub fn delete(file: &File) -> bool {
    let gone = FILE_DISPOSITION_INFO {
        DeleteFile: true.into(),
    };
    // SAFETY: an open file, and the size of what is given.
    unsafe {
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileDispositionInfo,
            (&raw const gone).cast(),
            size_of_val(&gone) as u32,
        )
    }
    .is_ok()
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
                let named = give_name(&entry.path(), folder, name.finished());
                films.extend(named.map(|(film, _)| film));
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
