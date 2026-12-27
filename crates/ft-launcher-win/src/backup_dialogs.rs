//! Where a backup is written to or read from (REQ-433, REQ-434): the system's save and open dialogs, each a modal of
//! the launcher's while open (the tray and 退出 wait for it, G2-3). A desktop-test build never opens them: the path
//! comes from `backup-path.txt` in the data folder (the plan's section 9).

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::HWND;

/// The name the save dialog offers.
#[cfg(not(feature = "desktop-tests"))]
pub const DEFAULT_NAME: ft_common::lang::Text = ft_common::lang::Text::new("FinalTools 备份.json", "FinalTools backup.json");
/// The test builds' stand-in for the dialogs, in the data folder.
#[cfg(feature = "desktop-tests")]
pub const PATH_FILE: &str = "backup-path.txt";

/// The file to write the backup to; `None` when the user cancelled.
pub fn save_path(owner: HWND, data_dir: &Path) -> Option<PathBuf> {
    crate::dialogs::as_modal(|| pick(owner, data_dir, true))
}

/// The backup file to import; `None` when the user cancelled.
pub fn open_path(owner: HWND, data_dir: &Path) -> Option<PathBuf> {
    crate::dialogs::as_modal(|| pick(owner, data_dir, false))
}

#[cfg(feature = "desktop-tests")]
fn pick(_owner: HWND, data_dir: &Path, _save: bool) -> Option<PathBuf> {
    std::fs::read_to_string(data_dir.join(PATH_FILE)).ok().map(|p| PathBuf::from(p.trim()))
}

#[cfg(not(feature = "desktop-tests"))]
fn pick(owner: HWND, _data_dir: &Path, save: bool) -> Option<PathBuf> {
    use ft_common::tr;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Controls::Dialogs::{
        CommDlgExtendedError, GetOpenFileNameW, GetSaveFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST,
        OPENFILENAMEW,
    };
    let wide = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    // Pairs of a label and a pattern, each ended by a NUL, the list by a second NUL.
    let mut filter = wide(tr!("FinalTools 备份 (*.json)", "FinalTools backup (*.json)"));
    filter.push(0);
    filter.extend(wide("*.json"));
    filter.push(0);
    filter.extend(wide(tr!("所有文件", "All files")));
    filter.push(0);
    filter.extend(wide("*.*"));
    filter.extend([0, 0]);
    let mut buffer = vec![0u16; 32_768];
    if save {
        for (i, c) in DEFAULT_NAME.encode_utf16().enumerate() {
            buffer[i] = c;
        }
    }
    let mut ext = wide("json");
    ext.push(0);
    let mut title = wide(if save { tr!("导出备份", "Export backup") } else { tr!("导入备份", "Import backup") });
    title.push(0);
    // The OPENFILENAMEW page: OFN_OVERWRITEPROMPT makes the Save As dialog ask before an existing file is replaced;
    // OFN_NOCHANGEDIR "is ineffective for GetOpenFileName", so the open dialog may leave the current directory changed,
    // which nothing in this program reads (every path it uses is absolute).
    let flags = if save { OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR } else { OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST };
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        nFilterIndex: 1,
        lpstrFile: windows::core::PWSTR(buffer.as_mut_ptr()),
        nMaxFile: buffer.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        lpstrDefExt: PCWSTR(ext.as_ptr()),
        Flags: flags,
        ..Default::default()
    };
    // SAFETY: every buffer the structure points to lives on this stack across the call.
    let chosen = unsafe { if save { GetSaveFileNameW(&mut ofn) } else { GetOpenFileNameW(&mut ofn) } };
    if !chosen.as_bool() {
        // SAFETY: a plain query.
        let code = unsafe { CommDlgExtendedError() };
        if code.0 != 0 {
            crate::util::log(&format!("backup: the file dialog failed ({:#x})", code.0));
        }
        return None;
    }
    let len = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    Some(PathBuf::from(String::from_utf16_lossy(&buffer[..len])))
}
