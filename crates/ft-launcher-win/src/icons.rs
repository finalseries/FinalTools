//! Entry icons (REQ-25, WIN-11), extracted at the window's pixel size on a thread of their own. A failed
//! extraction is remembered as such and drawn as the placeholder.
//!
//! A found file has the icon of its type. The file itself is not asked for one, because that would read it: 14's SAFE-1402
//! forbids that, and it would fetch a file that is in the cloud only (14's REQ-1419).

use std::sync::mpsc::{channel, Receiver, Sender};

use ft_launcher_core::catalog::{Entry, EntryKey, LaunchTarget};
use windows::core::{Interface, HSTRING};
use windows::Win32::Foundation::{HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows::Win32::UI::Shell::{
    ILFree, IShellItem, IShellItemImageFactory, SHCreateItemFromIDList, SHCreateItemFromParsingName, SHSimpleIDListFromPath, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::sources::app_parsing_name;
use crate::util::{guarded, Apartment};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum IconOf {
    Entry(EntryKey),
    Folder,
    /// The files with this extension, in lower case and with its dot; empty for those without one.
    Type(String),
}

impl IconOf {
    /// Of a found file or folder with this name.
    pub fn found(name: &str, is_folder: bool) -> IconOf {
        if is_folder {
            return IconOf::Folder;
        }
        // Text after a dot that is no extension, as in `1. first draft`, names no type.
        let is_type = |t: &&str| t.chars().nth(20).is_none() && t.chars().all(|c| !c.is_whitespace() && !c.is_control());
        IconOf::Type(name.rfind('.').map(|at| &name[at..]).filter(is_type).unwrap_or_default().to_lowercase())
    }
}

pub struct IconRequest {
    pub of: IconOf,
    /// Of an entry: what the shell is asked for.
    pub source: String,
    pub px: u32,
}

pub struct IconReady {
    pub of: IconOf,
    pub px: u32,
    /// Premultiplied BGRA, `px` x `px`; `None` when the system had no icon.
    pub pixels: Option<Vec<u8>>,
}

/// What the shell is asked for: the shortcut or file itself, or the packaged app's item.
pub fn source_of(entry: &Entry) -> String {
    match &entry.launch {
        LaunchTarget::Packaged { app_id } => app_parsing_name(app_id),
        LaunchTarget::ShellFile { file, .. } => file.clone(),
    }
}

/// Starts the icon thread. Every finished icon is sent back and announced with `msg` posted to `hwnd`.
pub fn spawn(hwnd: isize, msg: u32) -> (Sender<IconRequest>, Receiver<IconReady>) {
    let (req_tx, req_rx) = channel::<IconRequest>();
    let (done_tx, done_rx) = channel::<IconReady>();
    let _ = std::thread::Builder::new().name("icons".into()).spawn(move || {
        let _apartment = Apartment::enter();
        while let Ok(r) = req_rx.recv() {
            let pixels = guarded("icon extraction", || extract(&item(&r.of, &r.source)?, r.px)).flatten();
            if done_tx.send(IconReady { of: r.of, px: r.px, pixels }).is_err() {
                break;
            }
            // SAFETY: posting to a window of this process; a failure only loses the redraw hint.
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as *mut _)), msg, WPARAM(0), LPARAM(0));
            }
        }
    });
    (req_tx, done_rx)
}

fn item(of: &IconOf, source: &str) -> Option<IShellItem> {
    let named = |name: &HSTRING| {
        // SAFETY: a plain call with a string that outlives it.
        unsafe { SHCreateItemFromParsingName(name, None) }.ok()
    };
    match of {
        IconOf::Entry(_) => named(&HSTRING::from(source)),
        // A folder like any other.
        IconOf::Folder => named(&HSTRING::from(std::env::current_exe().ok()?.parent()?.as_os_str())),
        IconOf::Type(ext) => {
            // For a file that need not be there: nothing is looked for on the drive.
            // https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shsimpleidlistfrompath
            // SAFETY: the list is used while it is there and freed once.
            unsafe {
                let list = SHSimpleIDListFromPath(&HSTRING::from(format!(r"C:\file{ext}")));
                if list.is_null() {
                    return None;
                }
                let item = SHCreateItemFromIDList(list);
                ILFree(Some(list));
                item.ok()
            }
        }
    }
}

fn extract(item: &IShellItem, px: u32) -> Option<Vec<u8>> {
    let side = i32::try_from(px).ok()?;
    // SAFETY: COM and GDI calls on objects created here; the bitmap is deleted and the DC released.
    unsafe {
        let factory: IShellItemImageFactory = item.cast().ok()?;
        let hbm = factory.GetImage(SIZE { cx: side, cy: side }, SIIGBF_ICONONLY | SIIGBF_RESIZETOFIT).ok()?;
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: side,
                biHeight: -side,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; px as usize * px as usize * 4];
        let hdc = GetDC(None);
        let lines = GetDIBits(hdc, hbm, 0, px, Some(bgra.as_mut_ptr() as *mut _), &mut bmi, DIB_RGB_COLORS);
        ReleaseDC(None, hdc);
        let _ = DeleteObject(hbm.into());
        (lines != 0).then_some(bgra)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_type_of_a_found_file_is_its_extension() {
        let of = |name| IconOf::found(name, false);
        assert_eq!(of("报告.DOCX"), IconOf::Type(".docx".into()));
        assert_eq!(of("a.tar.gz"), IconOf::Type(".gz".into()));
        for none in ["Makefile", "1. first draft", "a.aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", ""] {
            assert_eq!(of(none), IconOf::Type(String::new()), "{none}");
        }
        assert_eq!(IconOf::found("a.txt", true), IconOf::Folder);
    }

    /// Of types every Windows has. None of these files is there.
    #[test]
    fn types_have_icons_without_a_file() {
        let _apartment = Apartment::enter();
        let icon = |name: &str, folder| extract(&item(&IconOf::found(name, folder), "")?, 32);
        let all = [icon("a.txt", false), icon("a.exe", false), icon("a.png", false), icon("a", false), icon("a", true)];
        for (n, i) in all.iter().enumerate() {
            let i = i.as_ref().unwrap_or_else(|| panic!("{n} has none"));
            assert!(i.iter().any(|b| *b != 0), "{n} is empty");
        }
        assert_ne!(all[0], all[3], "text");
        assert_ne!(all[0], all[4], "a folder");
    }
}
