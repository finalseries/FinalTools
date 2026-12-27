//! What a save needs of Windows beyond the standard library.
use ft_screenshot::output::Disk;
use std::{
    fs::{File, OpenOptions},
    io,
    os::windows::{
        ffi::OsStrExt,
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle},
    },
    path::{Path, PathBuf},
};
use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{
        FileDispositionInfo, FileRenameInfo, GetFileInformationByHandle,
        GetVolumeInformationByHandleW, ReOpenFile, SetFileInformationByHandle,
        BY_HANDLE_FILE_INFORMATION, DELETE, FILE_DISPOSITION_INFO, FILE_FLAG_DELETE_ON_CLOSE,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_RENAME_INFO, FILE_SHARE_DELETE,
    },
    System::{Com::CoTaskMemFree, SystemServices::FILE_SUPPORTS_HARD_LINKS},
    UI::Shell::{FOLDERID_Pictures, SHGetKnownFolderPath, KF_FLAG_DONT_VERIFY},
};

pub struct System;

impl Disk for System {
    // https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-getvolumeinformationbyhandlew
    fn links(&self, file: &File) -> bool {
        let mut flags = 0;
        let handle = HANDLE(file.as_raw_handle());
        // SAFETY: the file owns the handle and outlives the call.
        unsafe { GetVolumeInformationByHandleW(handle, None, None, None, Some(&mut flags), None) }
            .map_or(true, |()| flags & FILE_SUPPORTS_HARD_LINKS != 0)
    }

    // https://learn.microsoft.com/windows/win32/api/winbase/ns-winbase-file_disposition_info
    fn mark_deleted(&self, file: &File, deleted: bool) -> io::Result<()> {
        let info = FILE_DISPOSITION_INFO {
            DeleteFile: deleted.into(),
        };
        // SAFETY: the buffer is the documented one for this class, with its size.
        unsafe {
            SetFileInformationByHandle(
                HANDLE(file.as_raw_handle()),
                FileDispositionInfo,
                (&raw const info).cast(),
                size_of_val(&info) as u32,
            )
        }
        .map_err(|_| io::Error::last_os_error())
    }

    // https://learn.microsoft.com/windows/win32/api/winbase/ns-winbase-file_rename_info
    fn rename_new(&self, file: &File, to: &Path) -> io::Result<()> {
        let name: Vec<u16> = to.as_os_str().encode_wide().collect();
        // The structure has room for the null at the end of the name.
        let size = size_of::<FILE_RENAME_INFO>() + size_of_val(&name[..]);
        let mut buffer = vec![0_u64; size.div_ceil(size_of::<u64>())];
        let info: *mut FILE_RENAME_INFO = buffer.as_mut_ptr().cast();
        // SAFETY: the buffer is aligned for the structure and holds it with the
        // whole name. All zero, it says to replace nothing.
        unsafe {
            (*info).FileNameLength = size_of_val(&name[..]) as u32;
            (&raw mut (*info).FileName)
                .cast::<u16>()
                .copy_from_nonoverlapping(name.as_ptr(), name.len());
            SetFileInformationByHandle(
                HANDLE(file.as_raw_handle()),
                FileRenameInfo,
                info.cast(),
                size as u32,
            )
        }
        .map_err(|_| io::Error::last_os_error())
    }

    // https://learn.microsoft.com/windows/win32/api/winbase/nf-winbase-reopenfile
    fn discard(&self, file: File, path: &Path) {
        let ours = identity(&file);
        // Its handle shares nothing, so a second one has to wait for its end.
        drop(file);
        let again = OpenOptions::new()
            .access_mode(DELETE.0 | FILE_READ_ATTRIBUTES.0)
            .share_mode(FILE_SHARE_DELETE.0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(path);
        let Ok(again) = again else { return };
        if ours.is_none() || ours != identity(&again) {
            return;
        }
        // Without a mark this is the other way to delete by handle, not by path.
        // SAFETY: the file owns the handle and outlives the call. The new handle
        // belongs to nobody else, and closing it removes the file.
        unsafe {
            if let Ok(last) = ReOpenFile(
                HANDLE(again.as_raw_handle()),
                DELETE.0,
                FILE_SHARE_DELETE,
                FILE_FLAG_DELETE_ON_CLOSE,
            ) {
                drop(File::from_raw_handle(last.0));
            }
        }
    }
}

/// What tells a file from all others on this computer: its disk, its number
/// there, and when it was made, as a number can be given again.
fn identity(file: &File) -> Option<[u32; 5]> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the file owns the handle and outlives the call.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }.ok()?;
    Some([
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
        info.ftCreationTime.dwHighDateTime,
        info.ftCreationTime.dwLowDateTime,
    ])
}

/// The user's folder for pictures, wherever it was moved to.
// https://learn.microsoft.com/windows/win32/api/shlobj_core/nf-shlobj_core-shgetknownfolderpath
pub fn pictures() -> Option<PathBuf> {
    // SAFETY: the shell allocates the returned string with the COM allocator.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DONT_VERIFY, None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as *const _));
        text.map(PathBuf::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_screenshot::output::{Cancellation, Image, Save};
    use ft_shot_core::{
        notice::FileName,
        output::{NameSource, SaveName},
        settings::{Format, SaveMode},
    };
    use std::{
        fs,
        io::Write,
        sync::atomic::{AtomicU32, Ordering},
    };
    use windows::Win32::Foundation::GENERIC_WRITE;

    /// The real calls, on a disk that says it has no links. NTFS stands in for
    /// those that have none.
    struct NoLinks;

    impl Disk for NoLinks {
        fn links(&self, _: &File) -> bool {
            false
        }
        fn mark_deleted(&self, file: &File, deleted: bool) -> io::Result<()> {
            System.mark_deleted(file, deleted)
        }
        fn rename_new(&self, file: &File, to: &Path) -> io::Result<()> {
            System.rename_new(file, to)
        }
        fn discard(&self, file: File, path: &Path) {
            System.discard(file, path);
        }
    }

    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let leaf = format!("ft-disk-{}-{id}", std::process::id());
            let path = std::env::temp_dir().join(leaf);
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn count(&self) -> usize {
            fs::read_dir(&self.0).unwrap().count()
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn save(disk: &dyn Disk, folder: &Path) -> FileName {
        let name = SaveName::resolve(NameSource::Explicit("a.png"), Format::Png).unwrap();
        let request = Save {
            disk,
            image: Image {
                width: 1,
                height: 1,
                bgra: &[1, 2, 3, 255],
            },
            folder,
            mode: SaveMode::Automatic,
            name: &name,
            quality: 85,
        };
        request.run(&Cancellation::default()).unwrap()
    }

    fn named(leaf: &str) -> FileName {
        FileName::try_from(leaf.to_owned()).unwrap()
    }

    /// As a save opens it.
    fn open(path: &Path) -> File {
        fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .access_mode(GENERIC_WRITE.0 | DELETE.0)
            .share_mode(0)
            .open(path)
            .unwrap()
    }

    #[test]
    fn a_save_without_links_replaces_nothing_and_leaves_nothing_else() {
        let dir = Sandbox::new();
        let old = dir.0.join("a.png");
        fs::write(&old, b"original").unwrap();
        assert_eq!(save(&NoLinks, &dir.0), named("a (2).png"));
        assert_eq!(save(&NoLinks, &dir.0), named("a (3).png"));
        assert_eq!(save(&System, &dir.0), named("a (4).png"));
        assert_eq!(fs::read(&old).unwrap(), b"original");
        let sizes = ["a (2).png", "a (3).png", "a (4).png"]
            .map(|leaf| image::image_dimensions(dir.0.join(leaf)).unwrap());
        assert_eq!(sizes, [(1, 1); 3]);
        assert_eq!(dir.count(), 4);
        // Longer than the 260 characters an ordinary path may have.
        let deep = dir.0.join("b".repeat(130)).join("c".repeat(130));
        assert_eq!(save(&NoLinks, &deep), named("a.png"));
        assert_eq!(fs::read_dir(deep).unwrap().count(), 1);
    }

    #[test]
    fn the_mark_removes_the_file_with_its_handle_unless_it_was_taken_back() {
        let dir = Sandbox::new();
        let (from, to) = (dir.0.join("from"), dir.0.join("to"));
        let mut file = open(&from);
        System.mark_deleted(&file, true).unwrap();
        file.write_all(b"part").unwrap();
        drop(file);
        assert_eq!(dir.count(), 0);

        let mut file = open(&from);
        System.mark_deleted(&file, true).unwrap();
        file.write_all(b"all").unwrap();
        System.mark_deleted(&file, false).unwrap();
        fs::write(&to, b"old").unwrap();
        let taken = System.rename_new(&file, &to).unwrap_err();
        assert_eq!(taken.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&to).unwrap(), b"old");
        fs::remove_file(&to).unwrap();
        System.rename_new(&file, &to).unwrap();
        drop(file);
        assert_eq!(fs::read(&to).unwrap(), b"all");
        assert_eq!(dir.count(), 1);
    }

    #[test]
    fn a_file_without_a_mark_is_discarded_but_not_one_that_took_its_path() {
        let dir = Sandbox::new();
        let (path, moved) = (dir.0.join("part"), dir.0.join("moved"));
        System.discard(open(&path), &path);
        assert_eq!(dir.count(), 0);

        let file = open(&path);
        System.rename_new(&file, &moved).unwrap();
        fs::write(&path, b"other").unwrap();
        System.discard(file, &path);
        assert_eq!(fs::read(&path).unwrap(), b"other");
        assert_eq!(dir.count(), 2);
    }

    #[test]
    fn a_process_that_ends_while_it_writes_leaves_nothing() {
        const CHILD: &str = "FT_TEST_DISK_EXIT";
        if let Some(folder) = std::env::var_os(CHILD) {
            let mut file = open(&PathBuf::from(folder).join("part"));
            System.mark_deleted(&file, true).unwrap();
            file.write_all(b"part").unwrap();
            std::process::exit(42);
        }
        let dir = Sandbox::new();
        let name = module_path!().split_once("::").unwrap().1;
        let test = format!("{name}::a_process_that_ends_while_it_writes_leaves_nothing");
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &test])
            .env(CHILD, &dir.0)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(42));
        assert_eq!(dir.count(), 0);
    }

    #[test]
    fn a_disk_that_takes_links_says_so() {
        let dir = Sandbox::new();
        let (a, b) = (dir.0.join("a"), dir.0.join("b"));
        let said = System.links(&File::create(&a).unwrap());
        // One that says so can still refuse them.
        assert!(said || fs::hard_link(a, b).is_err());
    }

    /// The share for administrators stands in for a server. Not every computer
    /// lets the user in there.
    #[test]
    fn a_folder_on_the_network_works_like_any_other() {
        let dir = Sandbox::new();
        let local = fs::canonicalize(&dir.0).unwrap();
        let local = local.to_str().unwrap().strip_prefix(r"\\?\").unwrap();
        let share = PathBuf::from(format!(r"\\localhost\{}${}", &local[..1], &local[2..]));
        if fs::read_dir(&share).is_err() {
            eprintln!("NOT RUN: no access to {}$", &local[..1]);
            return;
        }
        let folder = share.join("new");
        assert_eq!(save(&System, &folder), named("a.png"));
        assert_eq!(save(&System, &folder), named("a (2).png"));
        assert_eq!(save(&NoLinks, &folder), named("a (3).png"));
        assert_eq!(fs::read_dir(dir.0.join("new")).unwrap().count(), 3);
    }

    #[test]
    fn there_is_a_folder_for_pictures() {
        assert!(pictures().unwrap().is_absolute());
    }
}
