//! What is asked of Windows about files and folders: names, numbers, sizes and times. Every handle is shared with
//! everybody and closed at once, so nothing here stands in the way of who changes, moves or deletes a file (SAFE-1502).

use std::ffi::OsString;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle};

use ft_shots_core::{FileId, Time};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    ERROR_DIRECTORY, ERROR_FILE_NOT_FOUND, ERROR_INVALID_NAME, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, ERROR_PATH_NOT_FOUND, HANDLE, WIN32_ERROR,
};
use windows::Win32::Security::Cryptography::{
    BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHashData, BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALG_HANDLE,
};
use windows::Win32::Storage::FileSystem::{
    ExtendedFileIdType, FileAttributeTagInfo, FileIdExtdDirectoryInfo, FileIdExtdDirectoryRestartInfo, FileIdInfo, FileIdType, FindClose, FindFirstFileW, GetDriveTypeW,
    GetFileInformationByHandleEx, GetFinalPathNameByHandleW, GetVolumeInformationByHandleW, GetVolumePathNameW, OpenFileById, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAG_OVERLAPPED, FILE_FLAG_SEQUENTIAL_SCAN, FILE_ID_128, FILE_ID_DESCRIPTOR, FILE_ID_DESCRIPTOR_0,
    FILE_ID_EXTD_DIR_INFO, FILE_ID_INFO, FILE_LIST_DIRECTORY, FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, SYNCHRONIZE,
    BusType1394, BusTypeSd, BusTypeUsb, GETFINALPATHNAMEBYHANDLE_FLAGS, VOLUME_NAME_GUID, VOLUME_NAME_NONE, WIN32_FIND_DATAW,
};
use windows::Win32::System::Ioctl::{PropertyStandardQuery, StorageDeviceProperty, IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_QUERY};
use windows::Win32::System::WindowsProgramming::{DRIVE_CDROM, DRIVE_REMOTE, DRIVE_REMOVABLE};
use windows::Win32::System::IO::DeviceIoControl;

const EVERYONE: u32 = FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0;
const SEPARATOR: u16 = b'\\' as u16;

fn handle(f: &File) -> HANDLE {
    HANDLE(f.as_raw_handle())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// A full path as everything here takes it: one kind of separator, and none at the end but that of a drive.
pub fn tidy(path: &[u16]) -> Vec<u16> {
    let mut out: Vec<u16> = path.iter().map(|c| if *c == u16::from(b'/') { SEPARATOR } else { *c }).collect();
    while out.len() > 3 && out.last() == Some(&SEPARATOR) {
        out.pop();
    }
    out
}

/// The form of a path without a limit of its length.
fn long(path: &[u16]) -> OsString {
    let mut out = match path {
        [SEPARATOR, SEPARATOR, c, ..] if *c != u16::from(b'?') && *c != u16::from(b'.') => [&wide(r"\\?\UNC")[..], &path[1..]].concat(),
        [SEPARATOR, SEPARATOR, ..] => path.to_vec(),
        _ => [&wide(r"\\?\")[..], path].concat(),
    };
    if out.last() == Some(&u16::from(b':')) {
        out.push(SEPARATOR);
    }
    OsString::from_wide(&out)
}

/// The folder and the name in it.
pub fn split(path: &[u16]) -> (&[u16], &[u16]) {
    let at = path.iter().rposition(|c| *c == SEPARATOR).unwrap_or(0);
    // That of a drive has the separator.
    let folder = if at == 2 { &path[..3.min(path.len())] } else { &path[..at] };
    (folder, path.get(at + 1..).unwrap_or(&[]))
}

pub fn join(folder: &[u16], name: &[u16]) -> Vec<u16> {
    let separator: &[u16] = if folder.last() == Some(&SEPARATOR) { &[] } else { &[SEPARATOR] };
    [folder, separator, name].concat()
}

/// Two names are one when this is the same.
pub fn fold(name: &[u16]) -> Vec<u16> {
    let one = |c: u16| {
        let lower = char::from_u32(c.into()).map(|c| c.to_lowercase());
        // Windows compares letter by letter: one that becomes two stays.
        lower.filter(|l| l.len() == 1).and_then(|mut l| u16::try_from(u32::from(l.next()?)).ok()).unwrap_or(c)
    };
    name.iter().map(|c| one(*c)).collect()
}

/// What a file is found as.
#[derive(Clone, PartialEq, Eq)]
pub struct Entry {
    /// As it is written on the drive.
    pub name: Vec<u16>,
    pub id: u128,
    pub size: u64,
    pub created: Time,
    pub modified: Time,
    attributes: u32,
    /// It stands for something else than itself.
    pub link: bool,
}

impl Entry {
    fn has(&self, a: u32) -> bool {
        self.attributes & a != 0
    }

    pub fn is_folder(&self) -> bool {
        self.has(FILE_ATTRIBUTE_DIRECTORY.0)
    }

    /// Kept elsewhere: reading it, or the names in it, would fetch it.
    pub fn is_away(&self) -> bool {
        self.has(AWAY)
    }

    fn of(name: Vec<u16>, m: &Metadata) -> Entry {
        let (created, modified) = (millis(m.creation_time() as i64), millis(m.last_write_time() as i64));
        Entry { name, id: 0, size: m.file_size(), created, modified, attributes: m.file_attributes(), link: false }
    }
}

const AWAY: u32 = FILE_ATTRIBUTE_RECALL_ON_OPEN.0 | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0 | FILE_ATTRIBUTE_OFFLINE.0;

/// From the time of Windows, in units of 100 nanoseconds since 1601.
pub fn millis(time: i64) -> Time {
    time / 10_000 - 11_644_473_600_000
}

/// The drive something is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume {
    pub serial: u64,
    /// Its files have numbers they keep.
    numbered: bool,
}

impl Volume {
    fn of(f: &File) -> io::Result<(Volume, u128)> {
        let (mut short, mut system) = (0, [0u16; 32]);
        // SAFETY: the handle is open; the call writes one number and at most as many characters as the slice has.
        let named = unsafe { GetVolumeInformationByHandleW(handle(f), None, Some(&mut short), None, None, Some(&mut system)) };
        // FAT makes its numbers from where a file is written down, and gives them to others.
        let lasting = named.is_ok() && !system.starts_with(&wide("FAT")) && !system.starts_with(&wide("exFAT"));
        let mut id = FILE_ID_INFO::default();
        // SAFETY: the handle is open for the call, and the structure is the one it fills, with its size.
        let known = unsafe { GetFileInformationByHandleEx(handle(f), FileIdInfo, (&raw mut id).cast(), size_of::<FILE_ID_INFO>() as u32) };
        match known {
            Ok(()) => Ok((Volume { serial: id.VolumeSerialNumber, numbered: lasting }, u128::from_le_bytes(id.FileId.Identifier))),
            Err(_) => named.map(|()| (Volume { serial: short.into(), numbered: false }, 0)).map_err(Into::into),
        }
    }

    /// The number of a file: its own, or on drives without such numbers one made from its path.
    pub fn number(&self, id: u128, path: &[u16]) -> FileId {
        const MADE: u128 = 1 << 127;
        let own = self.numbered && id != 0 && id != u128::MAX;
        let step = |h: u128, c: &u16| (h ^ u128::from(*c)).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013B);
        let made = || MADE | fold(path).iter().fold(0x6C62_272E_07BB_0142_62B8_2175_6295_C58D, step);
        FileId { volume: self.serial, file: if own { id } else { made() } }
    }
}

/// Whether what an error says is that there is no such thing. Otherwise it is not known.
pub fn is_missing(e: &io::Error) -> bool {
    // The code of Windows, by itself or in an HRESULT.
    let code = e.raw_os_error().map(|c| if c as u32 >> 16 == 0x8007 { c & 0xFFFF } else { c });
    // The one about a parameter is said of a number no file has.
    let missing = [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_DIRECTORY, ERROR_INVALID_NAME, ERROR_INVALID_PARAMETER];
    code.is_some_and(|c| missing.contains(&WIN32_ERROR(c as u32)))
}

fn open(path: &[u16], access: u32, flags: u32) -> io::Result<File> {
    let flags = FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_NO_RECALL.0 | flags;
    OpenOptions::new().access_mode(access | SYNCHRONIZE.0).share_mode(EVERYONE).custom_flags(flags).open(long(path))
}

/// Whether the names in this folder are kept elsewhere. Windows says so only to one who asks the folder over it.
fn is_folder_away(path: &[u16]) -> io::Result<bool> {
    if path.len() <= 3 {
        return Ok(false);
    }
    let name: Vec<u16> = long(path).encode_wide().chain([0]).collect();
    let mut found = WIN32_FIND_DATAW::default();
    // SAFETY: the text ends with a NUL and outlives the call, the structure is written whole, and the handle is closed
    // once. https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-findfirstfilew
    unsafe { FindFirstFileW(PCWSTR(name.as_ptr()), &mut found).map(|h| drop(FindClose(h)))? };
    Ok(found.dwFileAttributes & AWAY != 0)
}

/// A folder to read the names of, and its drive. A link leads to its folder.
pub fn open_folder(path: &[u16]) -> io::Result<(File, Volume)> {
    folder(path, 0)
}

/// The same, to be told of changes in it.
pub fn open_watched(path: &[u16]) -> io::Result<(File, Volume)> {
    folder(path, FILE_FLAG_OVERLAPPED.0)
}

fn folder(path: &[u16], flags: u32) -> io::Result<(File, Volume)> {
    // The root of what another computer shares has no folder over it to ask.
    match is_folder_away(path) {
        Ok(true) => return Err(io::ErrorKind::Unsupported.into()),
        Err(e) if is_missing(&e) && !path.starts_with(&[SEPARATOR, SEPARATOR]) => return Err(e),
        _ => {}
    }
    let f = open(path, FILE_LIST_DIRECTORY.0 | FILE_READ_ATTRIBUTES.0, flags)?;
    if !f.metadata()?.is_dir() {
        return Err(io::Error::from_raw_os_error(ERROR_DIRECTORY.0 as i32));
    }
    let volume = Volume::of(&f)?.0;
    Ok((f, volume))
}

/// Only its names, sizes and times are asked for.
pub fn stat(path: &[u16]) -> io::Result<(Entry, FileId)> {
    of_open(&open(path, FILE_READ_ATTRIBUTES.0, FILE_FLAG_OPEN_REPARSE_POINT.0)?, path)
}

fn of_open(f: &File, path: &[u16]) -> io::Result<(Entry, FileId)> {
    // Without the drive, which not every one has a letter for. The name may have been asked for in another case.
    let name = path_of(f, VOLUME_NAME_NONE.0).ok().map(|p| split(&p).1.to_vec()).filter(|n| !n.is_empty());
    let mut entry = Entry::of(name.unwrap_or_else(|| split(path).1.to_vec()), &f.metadata()?);
    if entry.has(FILE_ATTRIBUTE_REPARSE_POINT.0) {
        let mut tag = FILE_ATTRIBUTE_TAG_INFO::default();
        // SAFETY: the handle is open for the call, and the structure is the one it fills, with its size.
        let known = unsafe { GetFileInformationByHandleEx(handle(f), FileAttributeTagInfo, (&raw mut tag).cast(), size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32) };
        entry.link = known.is_err() || leads_away(tag.ReparseTag);
    }
    let (volume, id) = Volume::of(f)?;
    let id = volume.number(id, path);
    entry.id = id.file;
    Ok((entry, id))
}

/// The bit of a kind of link that stands for something else than this file.
/// https://learn.microsoft.com/en-us/windows/win32/api/winnt/nf-winnt-isreparsetagnamesurrogate
fn leads_away(tag: u32) -> bool {
    tag & 0x2000_0000 != 0
}

/// Where an open file is. No error here is one of [`is_missing`]: it is there, whatever Windows cannot say of its path.
fn path_of(f: &File, kind: u32) -> io::Result<Vec<u16>> {
    let mut path = vec![0u16; 1024];
    loop {
        // SAFETY: the handle is open and the call writes at most as many characters as the slice has.
        // https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getfinalpathnamebyhandlew
        let len = unsafe { GetFinalPathNameByHandleW(handle(f), &mut path, GETFINALPATHNAMEBYHANDLE_FLAGS(FILE_NAME_NORMALIZED.0 | kind)) } as usize;
        match len {
            0 => return Err(io::Error::other(io::Error::last_os_error())),
            len if len < path.len() => {
                path.truncate(len);
                return Ok(path);
            }
            len => path.resize(len + 1, 0),
        }
    }
}

/// Where the file with this number is now, if it is anywhere on the drive `near` is on.
pub fn find(near: &[u16], id: FileId) -> io::Result<(Vec<u16>, Entry)> {
    // A drive that is not there says nothing of its files (REQ-1507).
    let (root, volume) = root(near).map_err(|_| io::ErrorKind::NotConnected)?;
    let missing = || io::Error::from_raw_os_error(ERROR_FILE_NOT_FOUND.0 as i32);
    if volume.serial != id.volume || !volume.numbered {
        return Err(if volume.serial == id.volume { missing() } else { io::ErrorKind::NotConnected.into() });
    }
    let long_one = id.file >> 64 != 0;
    let what = FILE_ID_DESCRIPTOR {
        dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32,
        Type: if long_one { ExtendedFileIdType } else { FileIdType },
        Anonymous: if long_one {
            FILE_ID_DESCRIPTOR_0 { ExtendedFileId: FILE_ID_128 { Identifier: id.file.to_le_bytes() } }
        } else {
            FILE_ID_DESCRIPTOR_0 { FileId: id.file as i64 }
        },
    };
    // SAFETY: `root` is open throughout and `what` is a whole descriptor of the kind it names. The handle has one owner.
    // https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-openfilebyid
    let f = unsafe {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let new = OpenFileById(handle(&root), &what, FILE_READ_ATTRIBUTES.0 | SYNCHRONIZE.0, share, None, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)?;
        File::from_raw_handle(new.0)
    };
    let path = path_of(&f, 0)?;
    let unc = wide(r"\\?\UNC\");
    let path = match path.strip_prefix(&unc[..]) {
        Some(rest) => [&[SEPARATOR, SEPARATOR], rest].concat(),
        None => path.strip_prefix(&unc[..4]).unwrap_or(&path).to_vec(),
    };
    // Where a deleted file is while somebody still has it open.
    let deleted = fold(&wide(r"\$Extend\$Deleted\"));
    if fold(&path).windows(deleted.len()).any(|p| p == deleted) {
        return Err(missing());
    }
    let (entry, _) = of_open(&f, &path)?;
    Ok((path, entry))
}

/// The root of the drive this path is on, while there is one.
pub fn root(path: &[u16]) -> io::Result<(File, Volume)> {
    let name: Vec<u16> = path.iter().copied().chain([0]).collect();
    let mut root = vec![0u16; path.len().max(260) + 1];
    // SAFETY: the text ends with a NUL and outlives the call, which writes at most as many characters as the slice has.
    unsafe { GetVolumePathNameW(PCWSTR(name.as_ptr()), &mut root)? };
    root.truncate(root.iter().position(|c| *c == 0).unwrap_or(root.len()));
    let f = open(&root, FILE_READ_ATTRIBUTES.0, 0)?;
    let volume = Volume::of(&f)?.0;
    Ok((f, volume))
}

/// Whether the drive with this number is there, where `path` says it is.
pub fn is_there(path: &[u16], volume: u64) -> bool {
    root(path).is_ok_and(|(_, v)| v.serial == volume)
}

/// Whether another computer has it: that one may take long to answer.
pub fn is_remote(path: &[u16]) -> bool {
    if path.starts_with(&[SEPARATOR, SEPARATOR]) {
        return true;
    }
    let root: Vec<u16> = path.iter().take(2).copied().chain([SEPARATOR, 0]).collect();
    // SAFETY: the text ends with a NUL and outlives the call.
    unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) == DRIVE_REMOTE }
}

/// Whether this open folder is on a drive the person may take out. While something on it is open, Windows does not let it
/// go. A disk on a USB cable counts, although Windows calls it a fixed one.
pub fn is_removable(folder: &File) -> bool {
    let Some(device) = device_of(folder) else { return false };
    let root: Vec<u16> = device.iter().copied().chain([SEPARATOR, 0]).collect();
    // SAFETY: the text ends with a NUL and outlives the call.
    let kind = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
    let taken_out = |d: STORAGE_DEVICE_DESCRIPTOR| d.RemovableMedia != 0 || [BusTypeUsb, BusType1394, BusTypeSd].contains(&d.BusType);
    [DRIVE_REMOVABLE, DRIVE_CDROM].contains(&kind) || storage(&device).is_some_and(taken_out)
}

/// The drive, whatever letter or folder leads to it. Those of other computers have none.
fn device_of(f: &File) -> Option<Vec<u16>> {
    let mut path = path_of(f, VOLUME_NAME_GUID.0).ok()?;
    let end = path.iter().position(|c| *c == u16::from(b'}'))?;
    path.truncate(end + 1);
    Some(path)
}

fn storage(device: &[u16]) -> Option<STORAGE_DEVICE_DESCRIPTOR> {
    // Nothing on the drive is asked for, which everybody may.
    let f = open(device, 0, 0).ok()?;
    let query = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceProperty, QueryType: PropertyStandardQuery, ..Default::default() };
    let (mut found, mut bytes) = (STORAGE_DEVICE_DESCRIPTOR::default(), 0);
    // SAFETY: the handle is open for the call, and both structures are the ones this question has, with their sizes. What
    // does not fit is left out. https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-ioctl_storage_query_property
    unsafe {
        let (from, to) = ((&raw const query).cast(), (&raw mut found).cast());
        DeviceIoControl(handle(&f), IOCTL_STORAGE_QUERY_PROPERTY, Some(from), size_of_val(&query) as u32, Some(to), size_of_val(&found) as u32, Some(&mut bytes), None).ok()?;
    }
    (bytes as usize >= size_of_val(&found)).then_some(found)
}

pub fn is_reachable(path: &[u16]) -> bool {
    match open(path, FILE_READ_ATTRIBUTES.0, 0) {
        Ok(_) => true,
        // There is somebody who says so.
        Err(e) => is_missing(&e) && root(path).is_ok(),
    }
}

/// Calls `each` with everything in an open folder. Numbers are given as [`Volume::number`] has them.
pub fn list(folder: &File, volume: Volume, path: &[u16], buf: &mut Vec<u64>, mut each: impl FnMut(Entry)) -> io::Result<()> {
    let mut class = FileIdExtdDirectoryRestartInfo;
    buf.resize(8192, 0);
    loop {
        // SAFETY: the handle is open and the call writes at most the length of the buffer, which is aligned to 8 bytes.
        // https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-getfileinformationbyhandleex
        let more = unsafe { GetFileInformationByHandleEx(handle(folder), class, buf.as_mut_ptr().cast(), size_of_val(&buf[..]) as u32) };
        match more {
            Err(e) if e.code() == ERROR_NO_MORE_FILES.to_hresult() => return Ok(()),
            // Not every file system knows this question.
            Err(_) if class == FileIdExtdDirectoryRestartInfo => return list_plain(volume, path, each),
            more => more?,
        }
        class = FileIdExtdDirectoryInfo;
        // SAFETY: the same memory; any bytes are numbers and the other way round.
        let mut d: &[u8] = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast(), size_of_val(&buf[..])) };
        loop {
            let (next, entry) = read_entry(d).ok_or(io::ErrorKind::InvalidData)?;
            if entry.name != [46] && entry.name != [46, 46] {
                let id = volume.number(entry.id, &join(path, &entry.name)).file;
                each(Entry { id, ..entry });
            }
            if next == 0 {
                break;
            }
            d = d.get(next..).ok_or(io::ErrorKind::InvalidData)?;
        }
    }
}

/// The first entry in `d` and how far the next is.
fn read_entry(d: &[u8]) -> Option<(usize, Entry)> {
    use std::mem::offset_of;
    type Info = FILE_ID_EXTD_DIR_INFO;
    fn at<const N: usize>(d: &[u8], at: usize) -> Option<[u8; N]> {
        d.get(at..)?.first_chunk().copied()
    }
    let four = |o| at(d, o).map(u32::from_le_bytes);
    let eight = |o| at(d, o).map(i64::from_le_bytes);
    let attributes = four(offset_of!(Info, FileAttributes))?;
    let name = offset_of!(Info, FileName);
    let name = d.get(name..name + four(offset_of!(Info, FileNameLength))? as usize)?;
    let entry = Entry {
        name: name.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect(),
        id: u128::from_le_bytes(at(d, offset_of!(Info, FileId))?),
        size: eight(offset_of!(Info, EndOfFile))? as u64,
        created: millis(eight(offset_of!(Info, CreationTime))?),
        modified: millis(eight(offset_of!(Info, LastWriteTime))?),
        attributes,
        link: attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 && leads_away(four(offset_of!(Info, ReparsePointTag))?),
    };
    Some((four(offset_of!(Info, NextEntryOffset))? as usize, entry))
}

fn list_plain(volume: Volume, path: &[u16], mut each: impl FnMut(Entry)) -> io::Result<()> {
    for e in std::fs::read_dir(long(path))? {
        let e = e?;
        let name: Vec<u16> = e.file_name().encode_wide().collect();
        let full = join(path, &name);
        let link = e.file_type()?.is_symlink();
        // The numbers have to be asked for one by one, where there are any.
        let id = if volume.numbered { stat(&full).map_or(0, |s| s.0.id) } else { 0 };
        each(Entry { id: volume.number(id, &full).file, link, ..Entry::of(name, &e.metadata()?) });
    }
    Ok(())
}

/// Whether Windows notes that this file came from the internet.
/// https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-fscc/6e3f7352-d11c-4d76-8c39-2516a9df36e8
pub fn is_downloaded(path: &[u16]) -> bool {
    let mut mark = Vec::new();
    let read = content(&[path, &wide(":Zone.Identifier")].concat()).and_then(|f| f.take(4096).read_to_end(&mut mark));
    let mark = String::from_utf8_lossy(&mark);
    let zone = mark.lines().find_map(|l| l.trim().strip_prefix("ZoneId=")?.trim().parse::<u32>().ok());
    read.is_ok() && zone.is_some_and(|z| z >= 3)
}

/// Where the size of a picture is said, near its start.
pub fn head(path: &[u16]) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    content(path)?.take(256 << 10).read_to_end(&mut out)?;
    Ok(out)
}

pub fn part(path: &[u16], from: u64, out: &mut Vec<u8>, most: u64) -> io::Result<()> {
    let mut f = content(path)?;
    f.seek(SeekFrom::Start(from))?;
    out.clear();
    f.take(most).read_to_end(out)?;
    Ok(())
}

fn content(path: &[u16]) -> io::Result<File> {
    let flags = FILE_FLAG_OPEN_NO_RECALL.0 | FILE_FLAG_SEQUENTIAL_SCAN.0;
    OpenOptions::new().read(true).share_mode(EVERYONE).custom_flags(flags).open(long(path))
}

/// SHA-256, a part at a time.
pub struct Sha256(BCRYPT_HASH_HANDLE);

// SAFETY: one thread at a time uses it, as `&mut` and ownership see to.
unsafe impl Send for Sha256 {}

impl Sha256 {
    pub fn new() -> io::Result<Sha256> {
        let mut hash = BCRYPT_HASH_HANDLE::default();
        // SAFETY: the algorithm is a handle Windows always has open; it allocates the memory itself, and the new handle has
        // one owner. https://learn.microsoft.com/en-us/windows/win32/api/bcrypt/nf-bcrypt-bcryptcreatehash
        unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash, None, None, 0).ok()? };
        Ok(Sha256(hash))
    }

    pub fn add(&mut self, bytes: &[u8]) -> io::Result<()> {
        // SAFETY: the handle is this value's, and the bytes are only read.
        unsafe { BCryptHashData(self.0, bytes, 0).ok()? };
        Ok(())
    }

    pub fn finish(self) -> io::Result<[u8; 32]> {
        let mut out = [0; 32];
        // SAFETY: the handle is this value's and used no more after; the slice is as long as the result.
        unsafe { BCryptFinishHash(self.0, &mut out, 0).ok()? };
        Ok(out)
    }
}

impl Drop for Sha256 {
    fn drop(&mut self) {
        // SAFETY: the handle is this value's, closed once.
        let _ = unsafe { BCryptDestroyHash(self.0) };
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    /// A folder of its own for a test, gone after it.
    pub struct Temp(pub PathBuf);

    impl Temp {
        pub fn new(name: &str) -> Temp {
            let path = std::env::temp_dir().join(format!("ft-shots-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            // As Windows has it, without short names.
            let path = std::fs::canonicalize(path).unwrap();
            Temp(PathBuf::from(path.to_str().unwrap().trim_start_matches(r"\\?\")))
        }

        pub fn at(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub fn w(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().collect()
    }

    #[test]
    fn paths_are_taken_apart() {
        let s = |s: &str| wide(s);
        assert_eq!(split(&s(r"C:\a\b.png")), (&s(r"C:\a")[..], &s("b.png")[..]));
        assert_eq!(split(&s(r"C:\b.png")), (&s(r"C:\")[..], &s("b.png")[..]));
        assert_eq!(join(&s(r"C:\"), &s("b")), s(r"C:\b"));
        assert_eq!(join(&s(r"C:\a"), &s("b")), s(r"C:\a\b"));
        assert_eq!(tidy(&s("C:/a/b/")), s(r"C:\a\b"));
        assert_eq!(tidy(&s(r"C:\")), s(r"C:\"));
        assert_eq!(long(&s(r"\\nas\x\y")), OsString::from(r"\\?\UNC\nas\x\y"));
        assert_eq!(fold(&s("ÄB截İ")), s("äb截İ"));
    }

    #[test]
    fn a_listing_and_a_single_question_say_the_same() {
        let t = Temp::new("disk");
        std::fs::write(t.at("Ä 截圖.png"), b"12345").unwrap();
        std::fs::create_dir(t.at("sub")).unwrap();
        let path = w(&t.0);
        let (f, volume) = open_folder(&path).unwrap();
        let mut all = Vec::new();
        list(&f, volume, &path, &mut Vec::new(), |e| all.push(e)).unwrap();
        all.sort_by_key(|e| e.is_folder());
        assert_eq!(all.len(), 2);
        assert!(all[1].is_folder() && !all[0].is_folder());
        let (one, id) = stat(&w(&t.at("ä 截圖.PNG"))).unwrap();
        assert!(one == all[0], "with the name as it is on the drive");
        assert_eq!((one.size, id.volume), (5, volume.serial));
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        assert!((now - one.created).abs() < 60_000, "{}", now - one.created);
        let mut plain = Vec::new();
        list_plain(volume, &path, |e| plain.push(e)).unwrap();
        plain.sort_by_key(|e| e.is_folder());
        assert!(plain == all);
        // It is found by its number wherever it goes on the drive, and not when it is gone.
        std::fs::rename(t.at("Ä 截圖.png"), t.at("sub").join("a.png")).unwrap();
        assert!(is_missing(&stat(&w(&t.at("Ä 截圖.png"))).err().unwrap()));
        let (now_at, e) = find(&path, id).unwrap();
        assert!(now_at == w(&t.at("sub").join("a.png")) && e.size == 5);
        std::fs::remove_file(t.at("sub").join("a.png")).unwrap();
        let gone = find(&path, id).map(|f| String::from_utf16_lossy(&f.0));
        assert!(gone.as_ref().is_err_and(is_missing), "{gone:?}");
        let other = FileId { volume: id.volume ^ 1, ..id };
        assert!(find(&path, other).is_err_and(|e| !is_missing(&e)), "another drive says nothing of it");
        assert!(is_there(&path, id.volume) && !is_there(&path, other.volume));
        assert!(open_folder(&w(&t.at("none"))).is_err_and(|e| is_missing(&e)));
        assert!(!is_remote(&path) && is_remote(&wide(r"\\nas\x")));
        // SAFETY: it only returns a number.
        let letters = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
        if let Some(free) = (0..26u8).rev().find(|n| letters & (1 << n) == 0) {
            let away = wide(&format!(r"{}:\a\b.png", char::from(b'A' + free)));
            assert!(stat(&away).is_err_and(|e| is_missing(&e)));
            assert!(find(&away, id).is_err_and(|e| !is_missing(&e)), "its drive is not there");
        }
    }

    /// What is open is there, also when Windows has no path for it.
    #[test]
    fn a_path_that_is_not_known_is_not_a_missing_file() {
        // It has none, and the code for that is also said of files that are not there.
        let nothing = File::open("NUL").unwrap();
        assert!(path_of(&nothing, 0).is_err_and(|e| !is_missing(&e)));
    }

    #[test]
    fn what_a_drive_is_connected_by_is_known() {
        let t = Temp::new("drive");
        let f = open_folder(&w(&t.0)).unwrap().0;
        let device = device_of(&f).unwrap();
        assert!(String::from_utf16_lossy(&device).starts_with(r"\\?\Volume{"));
        let found = storage(&device).unwrap();
        assert_eq!(is_removable(&f), found.RemovableMedia != 0 || [BusTypeUsb, BusType1394, BusTypeSd].contains(&found.BusType));
    }

    #[test]
    fn a_drive_without_numbers_has_them_from_the_path() {
        let v = Volume { serial: 7, numbered: false };
        let (a, b) = (v.number(5, &wide(r"E:\A.png")), v.number(9, &wide(r"E:\a.PNG")));
        assert_eq!(a, b);
        assert_ne!(a, v.number(5, &wide(r"E:\b.png")));
        assert_eq!(Volume { serial: 7, numbered: true }.number(5, &wide(r"E:\b.png")), FileId { volume: 7, file: 5 });
    }

    #[test]
    fn content_is_read_in_parts() {
        let t = Temp::new("content");
        std::fs::write(t.at("a.png"), b"abc").unwrap();
        let path = w(&t.at("a.png"));
        let (mut sha, mut buf) = (Sha256::new().unwrap(), Vec::new());
        part(&path, 0, &mut buf, 2).unwrap();
        assert_eq!(buf, b"ab");
        sha.add(&buf).unwrap();
        part(&path, 2, &mut buf, 2).unwrap();
        sha.add(&buf).unwrap();
        let hex: String = sha.finish().unwrap().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert!(!is_downloaded(&path));
        for (mark, says) in [("[ZoneTransfer]\r\nZoneId=3\r\n", true), ("[ZoneTransfer]\r\nZoneId=1\r\n", false)] {
            std::fs::write(format!("{}:Zone.Identifier", t.at("a.png").display()), mark).unwrap();
            assert_eq!(is_downloaded(&path), says);
        }
    }
}
