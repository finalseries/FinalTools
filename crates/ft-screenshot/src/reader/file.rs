//! Opens a file only to read it. Others may write, move and delete it
//! meanwhile (SAFE-1502). One that is only in the cloud is never opened, which
//! could download it (REQ-1524).
use std::{
    ffi::OsString,
    fs::{File, OpenOptions},
    os::windows::{
        ffi::OsStringExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::{
            FileIoPriorityHintInfo, GetFileAttributesW, GetFileType, IoPriorityHintLow,
            SetFileInformationByHandle, FILE_ATTRIBUTE_OFFLINE,
            FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
            FILE_FLAG_OPEN_NO_RECALL, FILE_IO_PRIORITY_HINT_INFO, FILE_SHARE_DELETE,
            FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TYPE_DISK, INVALID_FILE_ATTRIBUTES,
        },
    },
};

/// https://learn.microsoft.com/en-us/windows/win32/fileio/file-attribute-constants
const AWAY: u32 = FILE_ATTRIBUTE_RECALL_ON_OPEN.0
    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0
    | FILE_ATTRIBUTE_OFFLINE.0;

/// The Windows calls, so that tests need no cloud.
pub trait Files {
    type File;
    /// Without opening it.
    fn attributes(&self, path: &Path) -> Option<u32>;
    fn open(&self, path: &Path) -> Option<Self::File>;
    fn attributes_of(&self, file: &Self::File) -> Option<u32>;
}

pub fn is_here(files: &impl Files, path: &Path) -> bool {
    files.attributes(path).is_some_and(|a| a & AWAY == 0)
}

/// Asked again once it is open: it may have been sent away in between.
pub fn open<F: Files>(files: &F, path: &Path) -> Option<F::File> {
    if !is_here(files, path) {
        return None;
    }
    let file = files.open(path)?;
    let here = files.attributes_of(&file)? & AWAY == 0;
    here.then_some(file)
}

pub fn path(units: &[u16]) -> PathBuf {
    OsString::from_wide(units).into()
}

pub struct Drive;

impl Files for Drive {
    type File = File;

    fn attributes(&self, path: &Path) -> Option<u32> {
        let path = long(path);
        // SAFETY: a text that ends with zero and outlives the call.
        let found = unsafe { GetFileAttributesW(PCWSTR(path.as_ptr())) };
        (found != INVALID_FILE_ATTRIBUTES).then_some(found)
    }

    fn open(&self, path: &Path) -> Option<File> {
        let file = OpenOptions::new()
            .read(true)
            .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0)
            .custom_flags(FILE_FLAG_OPEN_NO_RECALL.0)
            .open(path)
            .ok()?;
        // SAFETY: the handle is open. Devices and pipes could block for good.
        let kind = unsafe { GetFileType(HANDLE(file.as_raw_handle())) };
        (kind == FILE_TYPE_DISK).then_some(file)
    }

    fn attributes_of(&self, file: &File) -> Option<u32> {
        Some(file.metadata().ok()?.file_attributes())
    }
}

/// `GetFileAttributesW` takes a longer path only in this form.
/// https://learn.microsoft.com/en-us/windows/win32/fileio/maximum-file-path-limitation
fn long(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    const USUAL: usize = 248;
    let plain: Vec<u16> = path.as_os_str().encode_wide().collect();
    let with = |head: &str, rest: &[u16]| head.encode_utf16().chain(rest.iter().copied()).collect();
    let is = |at: usize, c: char| plain.get(at) == Some(&(c as u16));
    let mut path: Vec<u16> = if plain.len() < USUAL {
        plain
    } else if is(1, ':') {
        with(r"\\?\", &plain)
    } else if is(0, '\\') && is(1, '\\') && !is(2, '?') && !is(2, '.') {
        with(r"\\?\UNC\", &plain[2..])
    } else {
        plain
    };
    path.push(0);
    path
}

/// Reads of this file come after those of other programs. Not the lowest
/// priority there is: on a busy hard disk nothing would arrive in time.
/// https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_io_priority_hint_info
pub fn give_way(file: &File) {
    /// Eight bytes apart, as the system asks for.
    #[repr(align(8))]
    struct Hint(FILE_IO_PRIORITY_HINT_INFO);
    let hint = Hint(FILE_IO_PRIORITY_HINT_INFO {
        PriorityHint: IoPriorityHintLow,
    });
    // SAFETY: the structure outlives the call that reads it. Without it the
    // file is read all the same.
    unsafe {
        let _ = SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileIoPriorityHintInfo,
            (&raw const hint.0).cast(),
            size_of::<FILE_IO_PRIORITY_HINT_INFO>() as u32,
        );
    }
}
