//! What is asked of Windows: folders, drives and the change journal. Nothing here opens a file for its content, and
//! nothing needs more rights than the user has.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::Path;
use std::time::SystemTime;

use ft_files_core::block::{Listing, Store};
use ft_files_core::kinds;
use ft_files_core::tier::names_from_records;
use ft_files_core::wire::{Computer, Unsearched};
use windows::core::{GUID, HSTRING, PCWSTR};
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_DIRECTORY, ERROR_FILE_NOT_FOUND, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES,
    ERROR_PATH_NOT_FOUND, HANDLE, WIN32_ERROR,
};
use windows::Win32::Storage::FileSystem::{
    FileIdBothDirectoryInfo, FileIdBothDirectoryRestartInfo, FileIdType, FindClose, FindFirstFileW, GetDriveTypeW,
    GetFileInformationByHandle, GetFileInformationByHandleEx, GetFinalPathNameByHandleW, GetLogicalDrives,
    GetVolumeInformationByHandleW, OpenFileById, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_BOTH_DIR_INFO,
    FILE_ID_DESCRIPTOR, FILE_ID_DESCRIPTOR_0, FILE_LIST_DIRECTORY, FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, SYNCHRONIZE, WIN32_FIND_DATAW,
};
use windows::Win32::System::Ioctl::{
    FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_UNPRIVILEGED_USN_JOURNAL, READ_USN_JOURNAL_DATA_V0, USN_JOURNAL_DATA_V0,
    USN_REASON_BASIC_INFO_CHANGE, USN_REASON_CLOSE, USN_REASON_DATA_EXTEND, USN_REASON_DATA_OVERWRITE,
    USN_REASON_DATA_TRUNCATION, USN_REASON_FILE_CREATE, USN_REASON_FILE_DELETE, USN_REASON_HARD_LINK_CHANGE,
    USN_REASON_NAMED_DATA_EXTEND, USN_REASON_NAMED_DATA_OVERWRITE, USN_REASON_NAMED_DATA_TRUNCATION,
    USN_REASON_RENAME_NEW_NAME, USN_REASON_RENAME_OLD_NAME, USN_REASON_REPARSE_POINT_CHANGE,
    USN_REASON_SECURITY_CHANGE, USN_REASON_STREAM_CHANGE,
};
use windows::Win32::System::IO::DeviceIoControl;

/// A whole number of 8 bytes, as the structures in it have to stand at such places.
pub type Buffer = Vec<u64>;

pub fn buffer() -> Buffer {
    vec![0; 8192]
}

const EVERYONE: u32 = FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0;

fn handle(f: &File) -> HANDLE {
    HANDLE(f.as_raw_handle())
}

/// The form of a path without a limit of its length. `path` is a full path, a drive being `C:`.
fn long(path: &[u16]) -> std::ffi::OsString {
    let mut out: Vec<u16> = r"\\?\".encode_utf16().collect();
    out.extend(path);
    if path.last() == Some(&u16::from(b':')) {
        out.push(u16::from(b'\\'));
    }
    std::ffi::OsString::from_wide(&out)
}

/// Opens a folder for reading the names in it, a link as the link it is.
pub fn open_folder(path: &[u16]) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY.0 | SYNCHRONIZE.0)
        .share_mode(EVERYONE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(long(path))
}

/// The attributes of a folder whose names are kept elsewhere: reading them would fetch them. Windows tells them only
/// to one who reads the folder over it.
const AWAY: u32 = FILE_ATTRIBUTE_RECALL_ON_OPEN.0 | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0;

/// Whether this folder or one over it is kept elsewhere. An error when that cannot be found out.
fn is_away(path: &[u16]) -> io::Result<bool> {
    // From the drive down, so that nothing is asked about what is in such a folder.
    let ends = (4..path.len()).filter(|n| path[*n] == u16::from(b'\\')).chain([path.len()]);
    for end in ends.skip_while(|n| *n < 4) {
        let name: Vec<u16> = long(&path[..end]).encode_wide().chain([0]).collect();
        let mut found = WIN32_FIND_DATAW::default();
        // SAFETY: the text ends with a NUL and outlives the call, the structure is written whole, and the handle is
        // closed once.
        // https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-findfirstfilew
        unsafe { FindFirstFileW(PCWSTR(name.as_ptr()), &mut found).map(|h| drop(FindClose(h)))? };
        if found.dwFileAttributes & AWAY != 0 {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Opens a folder a person or Windows named, to ask what it is and not for its names. An error when it is kept
/// elsewhere, or may be. `follow`: where a link leads to, rather than the link.
pub fn resolve(path: &[u16], follow: bool) -> io::Result<File> {
    let away = || io::Error::from(io::ErrorKind::Unsupported);
    if is_away(path)? {
        return Err(away());
    }
    let link = if follow { 0 } else { FILE_FLAG_OPEN_REPARSE_POINT.0 };
    let f = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES.0 | SYNCHRONIZE.0)
        .share_mode(EVERYONE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_NO_RECALL.0 | link)
        .open(long(path))?;
    // A link may lead to such a folder.
    match final_path(&f) {
        Some(p) if follow && is_away(&p)? => Err(away()),
        _ => Ok(f),
    }
}

/// What it means that a folder could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// There is no such folder any more.
    Gone,
    /// This user may not.
    Denied,
    /// Another program has it for itself, for example: it may be possible later.
    NotNow,
}

pub fn why(e: &io::Error) -> Why {
    // The code of Windows, by itself or in an HRESULT.
    let code = e.raw_os_error().map(|c| if c as u32 >> 16 == 0x8007 { c & 0xFFFF } else { c });
    match code.map(|c| WIN32_ERROR(c as u32)) {
        // The last one is said of a number no folder has.
        Some(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND | ERROR_DIRECTORY | ERROR_INVALID_PARAMETER) => Why::Gone,
        Some(ERROR_ACCESS_DENIED) => Why::Denied,
        _ => Why::NotNow,
    }
}

/// Opens a folder by its number; `on` is any folder of the drive.
pub fn open_numbered(on: &File, number: u64) -> io::Result<File> {
    let id = FILE_ID_DESCRIPTOR {
        dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32,
        Type: FileIdType,
        Anonymous: FILE_ID_DESCRIPTOR_0 { FileId: number as i64 },
    };
    // SAFETY: `on` is open throughout and `id` is a whole descriptor of the kind it names. The new handle has one owner.
    // https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-openfilebyid
    unsafe {
        let new = OpenFileById(
            handle(on),
            &id,
            FILE_LIST_DIRECTORY.0 | SYNCHRONIZE.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
        )?;
        Ok(File::from_raw_handle(new.0))
    }
}

/// The path Windows has for an open folder, without a separator at the end. `None` when it is not on a drive with a
/// letter.
pub fn final_path(f: &File) -> Option<Vec<u16>> {
    let mut path = vec![0u16; 40_000];
    // SAFETY: the handle is open and the call writes at most as many characters as the slice has.
    // https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getfinalpathnamebyhandlew
    let len = unsafe { GetFinalPathNameByHandleW(handle(f), &mut path, FILE_NAME_NORMALIZED) } as usize;
    let path = path.get(..len)?.strip_prefix(&r"\\?\".encode_utf16().collect::<Vec<_>>()[..])?;
    let path = path.strip_suffix(&[u16::from(b'\\')]).unwrap_or(path);
    (path.get(1) == Some(&u16::from(b':'))).then(|| path.to_vec())
}

/// The number of an open file or folder on its drive.
pub fn number(f: &File) -> io::Result<u64> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open and the structure is written whole.
    unsafe { GetFileInformationByHandle(handle(f), &mut info)? };
    Ok(u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow))
}

/// The serial number of the drive an open folder is on, and whether it is NTFS.
pub fn volume(f: &File) -> io::Result<(u64, bool)> {
    let (mut serial, mut name) = (0, [0u16; 32]);
    // SAFETY: the handle is open; the call writes one number and at most as many characters as the slice has.
    unsafe { GetVolumeInformationByHandleW(handle(f), None, Some(&mut serial), None, None, Some(&mut name))? };
    Ok((serial.into(), name.starts_with(&"NTFS\0".encode_utf16().collect::<Vec<_>>())))
}

/// The drives with a letter, `C:` for example, and why one is not searched. A disc drive is none of them.
fn drives() -> io::Result<Vec<(String, Result<(), Unsearched>)>> {
    // The numbers `GetDriveTypeW` gives.
    // https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getdrivetypew
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    const REMOTE: u32 = 4;
    const DISC: u32 = 5;
    // SAFETY: neither call has more than a constant or a string that outlives it.
    let all = unsafe { GetLogicalDrives() };
    if all == 0 {
        return Err(io::Error::last_os_error());
    }
    let there = (0..26u8).filter(|n| all >> n & 1 == 1).map(|n| format!("{}:", (b'A' + n) as char));
    let kind = |d: &String| unsafe { GetDriveTypeW(&HSTRING::from(format!(r"{d}\"))) };
    let known = there
        .filter_map(|d| match kind(&d) {
            REMOVABLE => Some((d, Err(Unsearched::Removable))),
            REMOTE => Some((d, Err(Unsearched::Network))),
            FIXED => {
                let top: Vec<u16> = d.encode_utf16().collect();
                let ntfs = open_folder(&top).and_then(|f| volume(&f)).map_err(|_| Unsearched::Closed);
                Some((d, ntfs.and_then(|(_, ntfs)| if ntfs { Ok(()) } else { Err(Unsearched::Format) })))
            }
            DISC => None,
            _ => Some((d, Err(Unsearched::Other))),
        })
        .collect();
    Ok(known)
}

/// Those that are searched.
pub fn fixed_drives() -> Vec<String> {
    drives().unwrap_or_default().into_iter().filter(|d| d.1.is_ok()).map(|d| d.0).collect()
}

/// What the choices need to know of the computer. Nothing is read from a drive for it.
pub fn look() -> io::Result<Computer> {
    let (searched, left_out): (Vec<_>, Vec<_>) = drives()?.into_iter().partition(|d| d.1.is_ok());
    let records = searched.iter().map(|d| records(&d.0)).sum::<Option<u64>>();
    Ok(Computer {
        memory: installed()?,
        names: records.map(names_from_records),
        hard_disk: searched.iter().any(|d| hard_disk(&d.0)),
        searched: searched.into_iter().map(|d| d.0).collect(),
        left_out: left_out.into_iter().filter_map(|(d, why)| Some((d, why.err()?))).collect(),
    })
}

/// The memory built in, or what Windows can use of it when the computer does not say.
fn installed() -> io::Result<u64> {
    use windows::Win32::System::SystemInformation::{
        GetPhysicallyInstalledSystemMemory, GlobalMemoryStatusEx, MEMORYSTATUSEX,
    };
    let mut kb = 0;
    // SAFETY: both calls fill what they are given, whose size the second reads from it.
    if unsafe { GetPhysicallyInstalledSystemMemory(&mut kb) }.is_ok() {
        return Ok(kb << 10);
    }
    let mut s = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut s)? };
    Ok(s.ullTotalPhys)
}

/// How many file records an NTFS drive has room for in its table.
fn records(drive: &str) -> Option<u64> {
    use windows::Win32::System::Ioctl::{FSCTL_GET_NTFS_VOLUME_DATA, NTFS_VOLUME_DATA_BUFFER};
    // Any folder of the drive will do, and the drive itself will not without special rights.
    let f = open_folder(&drive.encode_utf16().collect::<Vec<_>>()).ok()?;
    let (mut data, mut len) = (NTFS_VOLUME_DATA_BUFFER::default(), 0);
    // SAFETY: the handle is open and the call writes at most the size of the structure.
    // https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_get_ntfs_volume_data
    unsafe {
        DeviceIoControl(
            handle(&f),
            FSCTL_GET_NTFS_VOLUME_DATA,
            None,
            0,
            Some((&raw mut data).cast()),
            size_of_val(&data) as u32,
            Some(&mut len),
            None,
        )
    }
    .ok()?;
    u64::try_from(data.MftValidDataLength).ok()?.checked_div(data.BytesPerFileRecordSegment.into())
}

/// Desktop, documents, downloads, pictures, music, videos and OneDrive, where there are such folders.
pub fn personal_folders() -> Vec<String> {
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_OneDrive, FOLDERID_Pictures,
        FOLDERID_Videos,
    };
    [
        FOLDERID_Desktop,
        FOLDERID_Documents,
        FOLDERID_Downloads,
        FOLDERID_Pictures,
        FOLDERID_Music,
        FOLDERID_Videos,
        FOLDERID_OneDrive,
    ]
    .iter()
    .filter_map(known_folder)
    .collect()
}

fn known_folder(id: &GUID) -> Option<String> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DONT_VERIFY};
    // SAFETY: the text is read before it is given back, once, as the call asks for.
    // https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shgetknownfolderpath
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        text
    }
}

/// The bytes at `at`, or an error when the structure they should be in was cut.
fn bytes<const N: usize>(d: &[u8], at: usize) -> io::Result<[u8; N]> {
    d.get(at..).and_then(|d| d.first_chunk()).copied().ok_or_else(|| io::ErrorKind::InvalidData.into())
}

fn as_bytes(buf: &Buffer) -> &[u8] {
    // SAFETY: the same memory; any bytes are numbers and the other way round.
    unsafe { std::slice::from_raw_parts(buf.as_ptr().cast(), size_of_val(&buf[..])) }
}

/// What a folder says of one entry besides its name.
struct Entry {
    attributes: u32,
    /// The kind of link it is.
    link: u32,
    number: u64,
    /// When it was made and when it was written last, in seconds since 1601.
    created: u64,
    written: u64,
}

/// How many of the units Windows counts time in a second has.
const TICKS: u64 = 10_000_000;
/// From 1601 to 1970, in seconds.
const TO_1970: u64 = 11_644_473_600;

/// Calls `f` with every entry of an open folder.
fn entries(folder: &File, buf: &mut Buffer, mut f: impl FnMut(&[u16], Entry)) -> io::Result<()> {
    use std::mem::offset_of;
    let mut class = FileIdBothDirectoryRestartInfo;
    let mut name = Vec::new();
    loop {
        // SAFETY: the handle is open and the call writes at most the length of the buffer, which is aligned to 8 bytes.
        // https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-getfileinformationbyhandleex
        let more = unsafe {
            GetFileInformationByHandleEx(handle(folder), class, buf.as_mut_ptr().cast(), size_of_val(&buf[..]) as u32)
        };
        match more {
            Err(e) if e.code() == ERROR_NO_MORE_FILES.to_hresult() => return Ok(()),
            more => more?,
        }
        class = FileIdBothDirectoryInfo;
        let mut d = as_bytes(buf);
        loop {
            let four = |at| Ok::<_, io::Error>(u32::from_le_bytes(bytes(d, at)?));
            let next = four(offset_of!(FILE_ID_BOTH_DIR_INFO, NextEntryOffset))? as usize;
            let len = four(offset_of!(FILE_ID_BOTH_DIR_INFO, FileNameLength))? as usize;
            let attributes = four(offset_of!(FILE_ID_BOTH_DIR_INFO, FileAttributes))?;
            // Of a link this is its kind.
            let link = four(offset_of!(FILE_ID_BOTH_DIR_INFO, EaSize))?;
            let number = u64::from_le_bytes(bytes(d, offset_of!(FILE_ID_BOTH_DIR_INFO, FileId))?);
            let seconds = |at| Ok::<_, io::Error>(i64::from_le_bytes(bytes(d, at)?).max(0) as u64 / TICKS);
            let created = seconds(offset_of!(FILE_ID_BOTH_DIR_INFO, CreationTime))?;
            let written = seconds(offset_of!(FILE_ID_BOTH_DIR_INFO, LastWriteTime))?;
            let at = offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
            let text = d.get(at..at + len).ok_or(io::ErrorKind::InvalidData)?;
            name.clear();
            name.extend(text.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)));
            if name != [46] && name != [46, 46] {
                f(&name, Entry { attributes, link, number, created, written });
            }
            if next == 0 {
                break;
            }
            d = d.get(next..).ok_or(io::ErrorKind::InvalidData)?;
        }
    }
}

/// How the folders of a drive are told apart.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Numbers {
    /// By the numbers NTFS gives them, which they keep when they move.
    Own,
    /// By a number made from the path: this is the folder's.
    Path(u64),
}

/// The number of a folder by its path, `over` being that of the folder it is in. Upper case is no difference.
pub fn number_by_path(over: u64, name: &[u16]) -> u64 {
    let fold = String::from_utf16_lossy(name).to_lowercase();
    let start = over.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xCBF2_9CE4_8422_2325;
    let step = |h: u64, b: u8| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3);
    // A number that is no folder's is not needed: 0 does as well as any other.
    fold.bytes().fold(start, step)
}

/// The names in an open folder. Links to folders are names like others, and so is a folder whose names are kept
/// elsewhere, as reading them would fetch them.
pub fn list(folder: &File, buf: &mut Buffer, numbers: Numbers) -> io::Result<Listing> {
    let mut l = Listing::default();
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs()) + TO_1970;
    entries(folder, buf, |name, e| {
        let has = |a: u32| e.attributes & a != 0;
        // The bit of a kind of link that stands for something else than this folder.
        // https://learn.microsoft.com/en-us/windows/win32/api/winnt/nf-winnt-isreparsetagnamesurrogate
        let leads_away = has(FILE_ATTRIBUTE_REPARSE_POINT.0) && e.link & 0x2000_0000 != 0;
        let is_folder = has(FILE_ATTRIBUTE_DIRECTORY.0);
        let number = match numbers {
            Numbers::Own => e.number,
            Numbers::Path(over) => number_by_path(over, name),
        };
        l.push(is_folder, name, (is_folder && !leads_away && !has(AWAY)).then_some(number));
        if !is_folder {
            l.date(kinds::changed(e.created, e.written, now));
        }
    })?;
    Ok(l)
}

/// The change journal of a drive: Windows writes down there which files were created, deleted and renamed.
pub struct Journal(File);

/// Where the journal is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    /// A new journal has another one.
    pub id: u64,
    pub first: i64,
    pub next: i64,
}

/// What happened to one file or folder.
pub struct Change {
    pub number: u64,
    /// The folder it is, or was, in.
    pub over: u64,
    pub is_folder: bool,
    /// It was created, deleted or renamed, or became a link: the names in `over` are others.
    pub names: bool,
    pub deleted: bool,
    /// Who may read it is another now.
    pub rights: bool,
    /// It was written, or its dates were set, and the program that did it is done with it.
    pub dates: bool,
}

impl Journal {
    /// `drive` is `C:`. An error when the drive has no journal, or when Windows does not let this user read it.
    pub fn open(drive: &str) -> io::Result<(Journal, Now)> {
        let f = OpenOptions::new()
            .access_mode(FILE_TRAVERSE.0 | SYNCHRONIZE.0)
            .share_mode(EVERYONE)
            .open(format!(r"\\.\{drive}"))?;
        let journal = Journal(f);
        let now = journal.now()?;
        journal.changes(now.id, now.next, &mut buffer(), |_| ())?;
        Ok((journal, now))
    }

    pub fn now(&self) -> io::Result<Now> {
        let (mut data, mut len) = (USN_JOURNAL_DATA_V0::default(), 0);
        // SAFETY: the handle is open and the call writes at most the size of the structure.
        // https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_query_usn_journal
        unsafe {
            DeviceIoControl(
                handle(&self.0),
                FSCTL_QUERY_USN_JOURNAL,
                None,
                0,
                Some(std::ptr::from_mut(&mut data).cast()),
                size_of_val(&data) as u32,
                Some(&mut len),
                None,
            )?
        };
        Ok(Now { id: data.UsnJournalID, first: data.FirstUsn, next: data.NextUsn })
    }

    /// Calls `f` with the changes from `from` on, as many as fit into the buffer, and gives the place after them: the
    /// same one when there are none. An error when the journal does not go back that far any more.
    pub fn changes(&self, id: u64, from: i64, buf: &mut Buffer, mut f: impl FnMut(Change)) -> io::Result<i64> {
        let names = USN_REASON_FILE_CREATE
            | USN_REASON_FILE_DELETE
            | USN_REASON_HARD_LINK_CHANGE
            | USN_REASON_RENAME_OLD_NAME
            | USN_REASON_RENAME_NEW_NAME
            | USN_REASON_REPARSE_POINT_CHANGE;
        let dates = USN_REASON_DATA_OVERWRITE
            | USN_REASON_DATA_EXTEND
            | USN_REASON_DATA_TRUNCATION
            // What is written beside the content, a mark on a download for example, changes the date as well.
            | USN_REASON_NAMED_DATA_OVERWRITE
            | USN_REASON_NAMED_DATA_EXTEND
            | USN_REASON_NAMED_DATA_TRUNCATION
            | USN_REASON_STREAM_CHANGE
            | USN_REASON_BASIC_INFO_CHANGE;
        let ask = READ_USN_JOURNAL_DATA_V0 {
            StartUsn: from,
            ReasonMask: names | dates | USN_REASON_SECURITY_CHANGE,
            UsnJournalID: id,
            ..Default::default()
        };
        let mut len = 0;
        // SAFETY: the handle is open, the question is whole, and the call writes at most the length of the buffer.
        // https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_read_unprivileged_usn_journal
        unsafe {
            DeviceIoControl(
                handle(&self.0),
                FSCTL_READ_UNPRIVILEGED_USN_JOURNAL,
                Some(std::ptr::from_ref(&ask).cast()),
                size_of_val(&ask) as u32,
                Some(buf.as_mut_ptr().cast()),
                size_of_val(&buf[..]) as u32,
                Some(&mut len),
                None,
            )?
        };
        let d = as_bytes(buf).get(..len as usize).ok_or(io::ErrorKind::InvalidData)?;
        let next = i64::from_le_bytes(bytes(d, 0)?);
        let mut rest = &d[8..];
        while !rest.is_empty() {
            // USN_RECORD_V2, the only kind the question above is answered with.
            let len = u32::from_le_bytes(bytes(rest, 0)?) as usize;
            if len < 60 || u16::from_le_bytes(bytes(rest, 4)?) != 2 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let reason = u32::from_le_bytes(bytes(rest, 40)?);
            f(Change {
                number: u64::from_le_bytes(bytes(rest, 8)?),
                over: u64::from_le_bytes(bytes(rest, 16)?),
                is_folder: u32::from_le_bytes(bytes(rest, 52)?) & FILE_ATTRIBUTE_DIRECTORY.0 != 0,
                names: reason & names != 0,
                deleted: reason & USN_REASON_FILE_DELETE != 0,
                rights: reason & USN_REASON_SECURITY_CHANGE != 0,
                // Until it is closed the folder may still have the date from before.
                dates: reason & dates != 0 && reason & USN_REASON_CLOSE != 0,
            });
            rest = rest.get(len..).ok_or(io::ErrorKind::InvalidData)?;
        }
        Ok(next)
    }
}

/// The file with the packed names.
pub struct Disk(pub File);

impl Disk {
    /// Only one program at a time has it open.
    pub fn open(path: &Path) -> io::Result<Disk> {
        let f = OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(0).open(path)?;
        Ok(Disk(f))
    }
}

impl Store for Disk {
    fn read(&self, mut at: u64, mut to: &mut [u8]) -> io::Result<()> {
        while !to.is_empty() {
            let n = self.0.seek_read(to, at)?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            (at, to) = (at + n as u64, &mut to[n..]);
        }
        Ok(())
    }
    fn write(&self, mut at: u64, mut from: &[u8]) -> io::Result<()> {
        while !from.is_empty() {
            let n = self.0.seek_write(from, at)?;
            if n == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            (at, from) = (at + n as u64, &from[n..]);
        }
        Ok(())
    }
}

/// Puts `new` in the place of `old`; whatever happens, one of the two is there whole.
pub fn put_in_place(new: &Path, old: &Path) -> io::Result<()> {
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let (new, old) = (wide(new), wide(old));
    // SAFETY: both texts end with a NUL and outlive the call.
    unsafe {
        let how = MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH;
        MoveFileExW(PCWSTR(new.as_ptr()), PCWSTR(old.as_ptr()), how)?;
    }
    Ok(())
}

/// As long as it is there, this thread gives way to everything else the computer does (PERF-1405). Not to be held
/// together with a lock: a search would wait for it, and it may have to wait for every other program.
pub struct GivingWay(Way);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// For the processor, and what it reads is the first that Windows drops from its cache.
    Processor,
    /// For the drive too. Windows then reads next to nothing for it while another program uses the drive, so this is
    /// for hard disks only, where every read is felt by the others.
    Drive,
}

impl GivingWay {
    pub fn begin(way: Way) -> GivingWay {
        use windows::Win32::System::Threading::{
            MEMORY_PRIORITY_VERY_LOW, THREAD_MODE_BACKGROUND_BEGIN, THREAD_PRIORITY_LOWEST,
        };
        match way {
            Way::Processor => set_priority(THREAD_PRIORITY_LOWEST, Some(MEMORY_PRIORITY_VERY_LOW)),
            Way::Drive => set_priority(THREAD_MODE_BACKGROUND_BEGIN, None),
        }
        GivingWay(way)
    }
}

impl Drop for GivingWay {
    fn drop(&mut self) {
        use windows::Win32::System::Threading::{
            MEMORY_PRIORITY_NORMAL, THREAD_MODE_BACKGROUND_END, THREAD_PRIORITY_NORMAL,
        };
        match self.0 {
            Way::Processor => set_priority(THREAD_PRIORITY_NORMAL, Some(MEMORY_PRIORITY_NORMAL)),
            Way::Drive => set_priority(THREAD_MODE_BACKGROUND_END, None),
        }
    }
}

fn set_priority(
    p: windows::Win32::System::Threading::THREAD_PRIORITY,
    memory: Option<windows::Win32::System::Threading::MEMORY_PRIORITY>,
) {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadInformation, SetThreadPriority, ThreadMemoryPriority, MEMORY_PRIORITY_INFORMATION,
    };
    // SAFETY: only this thread is changed, and the structure outlives the call that reads it. Without them the work is
    // done all the same.
    // https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-setthreadinformation
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), p);
        if let Some(memory) = memory {
            let info = MEMORY_PRIORITY_INFORMATION { MemoryPriority: memory };
            let size = size_of_val(&info) as u32;
            let _ = SetThreadInformation(GetCurrentThread(), ThreadMemoryPriority, (&raw const info).cast(), size);
        }
    }
}

/// Whether the drive says that it has to move to another place before it can read there. `drive` is `C:`.
pub fn hard_disk(drive: &str) -> bool {
    use windows::Win32::System::Ioctl::{
        PropertyStandardQuery, StorageDeviceSeekPenaltyProperty, DEVICE_SEEK_PENALTY_DESCRIPTOR,
        IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_PROPERTY_QUERY,
    };
    // Asked for nothing but itself, a drive can be opened without special rights.
    let open = OpenOptions::new().access_mode(0).share_mode(EVERYONE).open(format!(r"\\.\{drive}"));
    let Ok(f) = open else { return false };
    let ask = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceSeekPenaltyProperty,
        QueryType: PropertyStandardQuery,
        ..Default::default()
    };
    let (mut said, mut len) = (DEVICE_SEEK_PENALTY_DESCRIPTOR::default(), 0);
    // SAFETY: the handle is open; the call reads and writes at most the sizes of the two structures.
    // https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-ioctl_storage_query_property
    let done = unsafe {
        DeviceIoControl(
            handle(&f),
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&raw const ask).cast()),
            size_of_val(&ask) as u32,
            Some((&raw mut said).cast()),
            size_of_val(&said) as u32,
            Some(&mut len),
            None,
        )
    };
    done.is_ok() && len as usize == size_of_val(&said) && said.IncursSeekPenalty != 0
}

/// Lets go of the memory that was freed and is still held for the next use.
pub fn give_back() {
    use windows::Win32::System::Memory::{HeapOptimizeResources, HeapSetInformation};
    use windows::Win32::System::SystemServices::{
        HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, HEAP_OPTIMIZE_RESOURCES_INFORMATION,
    };
    let info = HEAP_OPTIMIZE_RESOURCES_INFORMATION { Version: HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, Flags: 0 };
    // SAFETY: the structure outlives the call that reads it; without a heap it is about all of this program.
    // https://learn.microsoft.com/en-us/windows/win32/api/heapapi/nf-heapapi-heapsetinformation
    let _ =
        unsafe { HeapSetInformation(None, HeapOptimizeResources, Some((&raw const info).cast()), size_of_val(&info)) };
}

/// The bytes of memory this program has for itself.
pub fn memory() -> u64 {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of_val(&counters) as u32;
    // SAFETY: the call fills the larger of the two structures it takes, told apart by the size.
    let _ = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), std::ptr::from_mut(&mut counters).cast(), size) };
    counters.PrivateUsage as u64
}
