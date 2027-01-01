//! The copy of a file (SC-REQ-1153): a list with its path, and that it is to be
//! copied, not moved. Acceptance builds leave this module out, as they do with
//! that of the pictures.
use ft_screenshot::output::copy::Attempt;
use std::{os::windows::ffi::OsStrExt, path::Path};
use windows::{
    core::{w, Owned},
    Win32::{
        Foundation::{HANDLE, HGLOBAL, HWND},
        System::{DataExchange::*, Memory::*},
    },
};

// https://learn.microsoft.com/windows/win32/dataxchg/standard-clipboard-formats
const CF_HDROP: u32 = 15;
// https://learn.microsoft.com/windows/win32/com/dropeffect-constants
const DROPEFFECT_COPY: u32 = 1;

/// One attempt, without waiting. The owner is a window of the calling thread,
/// never null. The old contents go only once all is ready.
// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setclipboarddata
pub fn put(owner: HWND, file: &Path) -> Attempt<()> {
    // SAFETY: a name that ends with a null.
    let effect = unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) };
    if effect == 0 {
        return Attempt::Failed;
    }
    let list = block(&drop_list(file)).map(|block| (CF_HDROP, block));
    let copy = block(&DROPEFFECT_COPY.to_le_bytes()).map(|block| (effect, block));
    let (Some(list), Some(copy)) = (list, copy) else {
        return Attempt::OutOfMemory;
    };
    // SAFETY: it is closed again below, by the thread that opened it.
    unsafe {
        if OpenClipboard(Some(owner)).is_err() {
            return Attempt::Busy(());
        }
        let outcome = if EmptyClipboard().is_err() {
            Attempt::Failed
        } else if [list, copy]
            .into_iter()
            .all(|(format, block)| set(format, block))
        {
            Attempt::Committed
        } else {
            // Without the second one it could be moved.
            let _ = EmptyClipboard();
            Attempt::Cleared
        };
        let _ = CloseClipboard();
        outcome
    }
}

/// The header says where the list begins and that it is UTF-16. A null ends each
/// path, and another one the list.
// https://learn.microsoft.com/windows/win32/api/shlobj_core/ns-shlobj_core-dropfiles
fn drop_list(file: &Path) -> Vec<u8> {
    let header = [20_u32, 0, 0, 0, 1].into_iter().flat_map(u32::to_le_bytes);
    let path = file.as_os_str().encode_wide().chain([0, 0]);
    header.chain(path.flat_map(u16::to_le_bytes)).collect()
}

fn block(bytes: &[u8]) -> Option<Owned<HGLOBAL>> {
    // SAFETY: a private block with room for every byte, locked only while it is
    // filled. Owned frees it unless the clipboard takes it over.
    unsafe {
        let block = Owned::new(GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?);
        let at = GlobalLock(*block).cast::<u8>();
        if at.is_null() {
            return None;
        }
        at.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        let _ = GlobalUnlock(*block);
        Some(block)
    }
}

/// The clipboard is open and ours.
unsafe fn set(format: u32, block: Owned<HGLOBAL>) -> bool {
    let taken = unsafe { SetClipboardData(format, Some(HANDLE(block.0))) }.is_ok();
    if taken {
        // The system owns the memory from here on.
        std::mem::forget(block);
    }
    taken
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

    /// Windows reads the one path from it, also one that is no text.
    #[test]
    fn the_list_has_the_path_as_it_is() {
        let odd = [0x44, 0x3A, 0x5C, 0xD800, 0x61];
        for path in [
            OsString::from(r"D:\錄屏\錄屏 20270101-101112 (2).mp4"),
            OsString::from_wide(&odd),
        ] {
            let list = block(&drop_list(Path::new(&path))).unwrap();
            let list = HDROP(list.0);
            let mut read = [0; 260];
            // SAFETY: a list that is there until the end of the test.
            let (count, len) = unsafe {
                let count = DragQueryFileW(list, u32::MAX, None);
                (count, DragQueryFileW(list, 0, Some(&mut read)))
            };
            assert_eq!(count, 1);
            assert_eq!(OsString::from_wide(&read[..len as usize]), path);
        }
    }
}
