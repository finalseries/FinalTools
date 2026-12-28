//! The standard dialog to choose one picture file, on a thread of its own.
//!
//! Windows connects to a web address that is entered in this dialog, before
//! any event or option lets the program object. So the two places that take
//! one are watched here: the file name and the address bar. Only windows of
//! this dialog are touched, all of them on this thread.
//!
//! Known exception, accepted by the owner: Windows may ask a site whether an
//! address exists while the user still types it, mostly on a busy computer.
//! Nothing here can prevent that and keep both fields.
use ft_common::wtr;
use ft_shot_core::notice::{Notice, PinError};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicIsize, Ordering},
        Arc,
    },
};
use windows::{
    core::{implement, w, Error, Interface, Ref, Result, BOOL, GUID, HRESULT, PWSTR},
    Win32::{
        Foundation::{ERROR_CANCELLED, E_ABORT, HWND, LPARAM, LRESULT, WPARAM},
        System::Com::*,
        UI::{
            Controls::{
                CBEIF_TEXT, CBEM_GETITEMW, CBENF_RETURN, CBEN_ENDEDITW, COMBOBOXEXITEMW,
                NMCBEENDEDITW, NMHDR,
            },
            Shell::{Common::COMDLG_FILTERSPEC, *},
            WindowsAndMessaging::*,
        },
    },
};

/// Windows keeps the last folder under this name, apart from that of saving.
/// https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-ifiledialog-setclientguid
pub const CLIENT: GUID = GUID::from_u128(0x6b1f0c52_9a3e_4d27_8c15_e2d7440fb9a6);

/// What acceptance builds change, to leave the user's own state alone.
#[derive(Clone)]
pub struct Setup {
    pub client: GUID,
    pub folder: Option<PathBuf>,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            client: CLIENT,
            folder: None,
        }
    }
}

/// The open dialog, for the UI thread.
#[derive(Default)]
pub struct Window {
    handle: AtomicIsize,
    closed: AtomicBool,
}

impl Window {
    /// From here on it cannot be brought back, only opened anew.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }

    pub fn closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// It was asked for again. Windows may refuse.
    pub fn to_front(&self) {
        let window = HWND(self.handle.load(Ordering::Acquire) as *mut _);
        // SAFETY: plain calls, which also take a window that is gone.
        unsafe {
            if IsWindow(Some(window)).as_bool() {
                // A message of the dialog, if one is open.
                bring(GetLastActivePopup(window));
            }
        }
    }
}

fn bring(window: HWND) {
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindowAsync(window, SW_RESTORE);
        }
        let _ = SetForegroundWindow(window);
        if GetForegroundWindow() != window {
            // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-flashwindowex
            let _ = FlashWindowEx(&FLASHWINFO {
                cbSize: size_of::<FLASHWINFO>() as u32,
                hwnd: window,
                dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
                ..Default::default()
            });
        }
    }
}

/// "https:", but not a drive, and not "shell:", which names local folders.
/// Windows completes an address without slashes or with backslashes.
pub(super) fn web_address(text: &str) -> bool {
    text.match_indices(':').any(|(at, _)| {
        let is_part = |c: char| c.is_ascii_alphanumeric() || "+-.".contains(c);
        let before = &text[..at];
        let scheme = &before[before.trim_end_matches(is_part).len()..];
        scheme.len() > 1 && !scheme.eq_ignore_ascii_case("shell")
    })
}

/// `GetWindow` and `ContextSensitiveHelp`, the whole interface.
/// https://learn.microsoft.com/en-us/windows/win32/api/oleidl/nn-oleidl-iolewindow
#[windows::core::interface("00000114-0000-0000-c000-000000000046")]
unsafe trait IOleWindow: windows::core::IUnknown {
    unsafe fn window(&self, window: *mut HWND) -> HRESULT;
    unsafe fn context_sensitive_help(&self, enter: BOOL) -> HRESULT;
}

type Proc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

#[derive(Clone)]
struct Watch {
    dialog: IFileDialog,
    window: Arc<Window>,
    back: HWND,
    refused: Arc<dyn Fn() + Send + Sync>,
}

thread_local! {
    static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) };
    static DIALOG_PROC: Cell<Option<Proc>> = const { Cell::new(None) };
    static BAR_PROC: Cell<Option<Proc>> = const { Cell::new(None) };
    /// The mouse is about to pick a web address from the list.
    static PICKED: Cell<bool> = const { Cell::new(false) };
    static WATCHED: Cell<bool> = const { Cell::new(false) };
}

fn watch() -> Option<Watch> {
    WATCH.with(|slot| slot.borrow().clone())
}

fn refuse() -> LRESULT {
    if let Some(watch) = watch() {
        (watch.refused)();
    }
    // Handled. The text stays, to be corrected.
    LRESULT(1)
}

unsafe fn next(proc: Option<Proc>, h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match proc {
            Some(_) => CallWindowProcW(proc, h, m, w, l),
            None => DefWindowProcW(h, m, w, l),
        }
    }
}

unsafe extern "system" fn dialog_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            // "打开", by any means. Only the dialog itself knows the name.
            WM_COMMAND if w.0 as u32 == IDOK.0 as u32 => {
                let name = watch().and_then(|watch| take_string(watch.dialog.GetFileName()).ok());
                if name.is_none_or(|name| web_address(&name)) {
                    return refuse();
                }
            }
            // The last moment at which it is still in the foreground.
            WM_WINDOWPOSCHANGING => {
                // SAFETY: the message carries this structure, on this thread.
                let hides = (*(l.0 as *const WINDOWPOS)).flags.contains(SWP_HIDEWINDOW);
                if let Some(watch) = watch().filter(|_| hides) {
                    watch.window.close();
                    if GetForegroundWindow() == h && IsWindow(Some(watch.back)).as_bool() {
                        let _ = SetForegroundWindow(watch.back);
                    }
                }
            }
            _ => {}
        }
        next(DIALOG_PROC.get(), h, m, w, l)
    }
}

/// The bar tells its parent that an address was entered, and goes there if
/// nobody objects. The key and the button end up here, and so does an earlier
/// address from the list. One picked with the mouse is told in two steps.
/// https://learn.microsoft.com/en-us/windows/win32/controls/cben-endedit
/// https://learn.microsoft.com/en-us/windows/win32/controls/cbn-selendok
unsafe extern "system" fn bar_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if m == WM_NOTIFY {
            // SAFETY: the message carries this header, on this thread. Its code
            // tells that the larger structure is there.
            let header = l.0 as *const NMHDR;
            if (*header).code == CBEN_ENDEDITW {
                let edit = &*header.cast::<NMCBEENDEDITW>();
                if edit.iWhy == CBENF_RETURN as i32 && web_address(&until_zero(&edit.szText)) {
                    return refuse();
                }
            }
        }
        if m == WM_COMMAND {
            match (w.0 >> 16) as u32 {
                CBN_SELENDOK => {
                    let list = HWND(l.0 as *mut _);
                    PICKED.set(web_address(&selected(list)));
                    if PICKED.get() {
                        // The list itself would connect next.
                        SendMessageW(list, CB_SETCURSEL, Some(WPARAM(usize::MAX)), None);
                        return LRESULT(0);
                    }
                }
                CBN_SELCHANGE if PICKED.replace(false) => return refuse(),
                _ => {}
            }
        }
        next(BAR_PROC.get(), h, m, w, l)
    }
}

fn until_zero(text: &[u16]) -> String {
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

/// https://learn.microsoft.com/en-us/windows/win32/controls/cbem-getitem
unsafe fn selected(list: HWND) -> String {
    let mut text = [0; 260];
    unsafe {
        let mut item = COMBOBOXEXITEMW {
            mask: CBEIF_TEXT,
            iItem: SendMessageW(list, CB_GETCURSEL, None, None).0,
            pszText: PWSTR(text.as_mut_ptr()),
            cchTextMax: text.len() as i32,
            ..Default::default()
        };
        let to = LPARAM(std::ptr::from_mut(&mut item) as isize);
        SendMessageW(list, CBEM_GETITEMW, None, Some(to));
        // The list may answer with a string of its own.
        item.pszText.to_string().unwrap_or_default()
    }
}

/// False if the window keeps its own procedure.
unsafe fn replace(
    window: HWND,
    proc: Proc,
    old: &'static std::thread::LocalKey<Cell<Option<Proc>>>,
) -> bool {
    if old.get().is_none() {
        // SAFETY: both are window procedures. Zero is a failure. No message
        // arrives in between, because the window belongs to this thread.
        unsafe {
            let before = SetWindowLongPtrW(window, GWLP_WNDPROC, proc as *const () as isize);
            old.set(std::mem::transmute::<isize, Option<Proc>>(before));
        }
    }
    old.get().is_some()
}

fn descendant(window: HWND, class: &str) -> Option<HWND> {
    struct Search<'a>(&'a str, Option<HWND>);
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        // SAFETY: the pointer is valid during the call below.
        let search = unsafe { &mut *(l.0 as *mut Search) };
        let mut name = [0; 64];
        let len = unsafe { GetClassNameW(h, &mut name) } as usize;
        if String::from_utf16_lossy(&name[..len]) == search.0 {
            search.1 = Some(h);
        }
        search.1.is_none().into()
    }
    let mut search = Search(class, None);
    let l = LPARAM(std::ptr::from_mut(&mut search) as isize);
    let _ = unsafe { EnumChildWindows(Some(window), Some(each), l) };
    search.1
}

/// Before the dialog is visible. The names of its parts are not documented.
/// Without them nobody could keep it off the network, so it must not open.
fn install() -> bool {
    if WATCHED.get() {
        return true;
    }
    let Some(watch) = watch() else {
        return false;
    };
    let mut window = HWND::default();
    unsafe {
        let Ok(ole) = watch.dialog.cast::<IOleWindow>() else {
            return false;
        };
        if ole.window(&mut window).is_err() || window.is_invalid() {
            return false;
        }
        if let Some(bar) = descendant(window, "Address Band Root") {
            if !replace(bar, bar_proc, &BAR_PROC) {
                return false;
            }
        } else if let Some(row) = descendant(window, "ReBarWindow32") {
            // No place to enter an address, instead of one that is not watched.
            let _ = ShowWindow(row, SW_HIDE);
        } else {
            return false;
        }
        if !replace(window, dialog_proc, &DIALOG_PROC) {
            return false;
        }
    }
    watch
        .window
        .handle
        .store(window.0 as isize, Ordering::Release);
    WATCHED.set(true);
    true
}

/// Show runs its own loop. This runs in it until the dialog is visible.
unsafe extern "system" fn tick(_: HWND, _: u32, timer: usize, _: u32) {
    let Some(watch) = watch() else { return };
    if !install() {
        // SAFETY: on the thread that runs Show.
        let _ = unsafe { watch.dialog.Close(E_ABORT) };
        return;
    }
    let window = HWND(watch.window.handle.load(Ordering::Acquire) as *mut _);
    unsafe {
        if IsWindowVisible(window).as_bool() {
            let _ = KillTimer(None, timer);
            bring(window);
        }
    }
}

#[implement(IFileDialogEvents)]
struct Events;

impl IFileDialogEvents_Impl for Events_Impl {
    fn OnFileOk(&self, _: Ref<'_, IFileDialog>) -> Result<()> {
        Ok(())
    }
    fn OnFolderChanging(&self, _: Ref<'_, IFileDialog>, _: Ref<'_, IShellItem>) -> Result<()> {
        Ok(())
    }
    /// The first one comes before the dialog is visible.
    fn OnFolderChange(&self, _: Ref<'_, IFileDialog>) -> Result<()> {
        install();
        Ok(())
    }
    fn OnSelectionChange(&self, _: Ref<'_, IFileDialog>) -> Result<()> {
        Ok(())
    }
    fn OnTypeChange(&self, _: Ref<'_, IFileDialog>) -> Result<()> {
        Ok(())
    }
    fn OnShareViolation(
        &self,
        _: Ref<'_, IFileDialog>,
        _: Ref<'_, IShellItem>,
    ) -> Result<FDE_SHAREVIOLATION_RESPONSE> {
        Ok(FDESVR_DEFAULT)
    }
    fn OnOverwrite(
        &self,
        _: Ref<'_, IFileDialog>,
        _: Ref<'_, IShellItem>,
    ) -> Result<FDE_OVERWRITE_RESPONSE> {
        Ok(FDEOR_DEFAULT)
    }
}

// SAFETY: only call with a task-allocated string returned by Shell.
unsafe fn take_string(ptr: Result<PWSTR>) -> Result<String> {
    let ptr = ptr?;
    let text = unsafe { ptr.to_string() };
    unsafe { CoTaskMemFree(Some(ptr.as_ptr().cast())) };
    Ok(text?)
}

/// https://learn.microsoft.com/windows/win32/api/shobjidl_core/ne-shobjidl_core-_fileopendialogoptions
fn options(defaults: FILEOPENDIALOGOPTIONS) -> FILEOPENDIALOGOPTIONS {
    (defaults & !(FOS_ALLOWMULTISELECT | FOS_PICKFOLDERS | FOS_NOVALIDATE | FOS_ALLNONSTORAGEITEMS))
        | FOS_FORCEFILESYSTEM
        | FOS_PATHMUSTEXIST
        | FOS_FILEMUSTEXIST
        | FOS_NOCHANGEDIR
        | FOS_DONTADDTORECENT
}

/// Blocks until the dialog is closed. `None` if it was cancelled. Before it
/// goes, `back` gets the foreground, if the dialog still has it. `refused` is
/// called for a web address. The dialog stays open then.
pub fn choose(
    setup: &Setup,
    window: Arc<Window>,
    back: HWND,
    refused: Arc<dyn Fn() + Send + Sync>,
) -> std::result::Result<Option<PathBuf>, Notice> {
    let cancelled = ERROR_CANCELLED.to_hresult();
    // SAFETY: a fresh thread. Every interface is released before this ends.
    let chosen = unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .and_then(|()| {
                let chosen = show(setup, window, back, refused);
                CoUninitialize();
                chosen
            })
    };
    match chosen {
        Ok(path) => Ok(Some(path)),
        Err(e) if e.code() == cancelled => Ok(None),
        Err(_) => Err(Notice::PinFailed {
            reason: PinError::Unreadable,
        }),
    }
}

fn show(
    setup: &Setup,
    window: Arc<Window>,
    back: HWND,
    refused: Arc<dyn Fn() + Send + Sync>,
) -> Result<PathBuf> {
    let filters = [
        COMDLG_FILTERSPEC {
            pszName: wtr!("图片", "Images"),
            pszSpec: w!("*.png;*.jpg;*.jpeg;*.bmp;*.gif"),
        },
        COMDLG_FILTERSPEC {
            pszName: wtr!("所有文件", "All Files"),
            pszSpec: w!("*.*"),
        },
    ];
    // SAFETY: all objects and callbacks stay on this thread. The strings are
    // static, or copied by the call.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetClientGuid(&setup.client)?;
        dialog.SetOptions(options(dialog.GetOptions()?))?;
        dialog.SetFileTypes(&filters)?;
        if let Some(folder) = &setup.folder {
            let folder: IShellItem = SHCreateItemFromParsingName(
                &windows::core::HSTRING::from(folder.as_os_str()),
                None,
            )?;
            dialog.SetFolder(&folder)?;
        }
        let events: IFileDialogEvents = Events.into();
        let cookie = dialog.Advise(&events)?;
        WATCH.with(|slot| {
            slot.replace(Some(Watch {
                dialog: dialog.cast()?,
                window,
                back,
                refused,
            }));
            Ok::<_, Error>(())
        })?;
        let timer = SetTimer(None, 0, 50, Some(tick));
        let result = if timer == 0 {
            Err(Error::from_thread())
        } else {
            dialog.Show(None)
        };
        let _ = KillTimer(None, timer);
        WATCH.with(|slot| slot.take());
        let _ = dialog.Unadvise(cookie);
        result?;
        let path = take_string(dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH));
        path.map(PathBuf::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_spelling_of_a_web_address_is_one_and_no_local_name_is() {
        for text in [
            "http://127.0.0.1/a.png",
            "HTTPS://example.test",
            r"http:\\127.0.0.1\a.png",
            "http:127.0.0.1/a.png",
            "  \"ftp://example.test/a.png\"",
            "\"a.png\" \"http://example.test/a.png\"",
            "file://example.test/a.png",
            "search-ms:query=a",
        ] {
            assert!(web_address(text), "{text}");
        }
        for text in [
            "",
            "a.png",
            r"C:\Pictures\a.png",
            r#""D:\a b.png""#,
            r"C:a.png",
            r"\\server\share\a.png",
            "shell:Downloads",
            "Shell:Pictures",
            "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}",
            r"%USERPROFILE%\a.png",
            "图片：一.png",
        ] {
            assert!(!web_address(text), "{text}");
        }
    }

    #[test]
    fn a_window_that_cannot_be_watched_is_a_failure() {
        thread_local!(static OLD: Cell<Option<Proc>> = const { Cell::new(None) });
        // No window at all. It belongs to nobody, so nothing is replaced.
        assert!(!unsafe { replace(HWND::default(), dialog_proc, &OLD) });
        assert!(OLD.get().is_none());
    }

    #[test]
    fn one_existing_file_is_chosen_and_nothing_is_recorded() {
        let unwanted = FOS_ALLOWMULTISELECT | FOS_PICKFOLDERS | FOS_NOVALIDATE;
        let flags = options(unwanted);
        assert_eq!((flags & unwanted).0, 0);
        let required = FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT;
        assert_eq!((flags & required).0, required.0);
    }
}
