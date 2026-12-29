//! What the launcher window opens over itself: popup menus, the alias prompt and the system file dialogs. Each
//! runs a modal loop; the caller holds no borrow of the app state across these calls.

use ft_common::{tr, trf};
use std::cell::{Cell, RefCell};

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::HFONT;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::Ime::{ImmAssociateContext, HIMC};
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VIRTUAL_KEY, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::Shell::{
    FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
    FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Controls::BST_CHECKED;
use windows::Win32::UI::WindowsAndMessaging::{
    IsDialogMessageW, BM_GETCHECK, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, DC_HASDEFID, DM_GETDEFID, HMENU, WM_COMMAND, WS_TABSTOP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow, DispatchMessageW,
    GetMessageW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, LoadCursorW, PostMessageW, PostQuitMessage,
    RegisterClassExW, SendMessageW, SetForegroundWindow, SetMenuDefaultItem, ShowWindow, TrackPopupMenuEx, TranslateMessage,
    CS_HREDRAW, CS_VREDRAW, ES_AUTOHSCROLL, IDC_ARROW, MSG, SW_SHOW, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TPM_TOPALIGN, WA_INACTIVE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_ACTIVATE, WM_CLOSE, WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_ERASEBKGND, WM_KEYDOWN, WM_NULL, WM_SETFONT,
    WNDCLASSEXW, WS_BORDER, WS_CHILD, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

use crate::menu_frame::{fill_round, mix, Frame};
use crate::theme::{Palette, Rgb};
use crate::util::{log, take_co_string};
use windows::core::PWSTR;
use windows::Win32::Foundation::COLORREF;
use windows::Win32::Graphics::Gdi::{
    CreateFontIndirectW, CreateSolidBrush, DeleteObject, CLEARTYPE_QUALITY, DrawTextW, FillRect, GetDC, MonitorFromPoint, RedrawWindow, ReleaseDC, SelectObject,
    SetBkColor, SetBkMode, SetTextColor, BACKGROUND_MODE, CLR_INVALID, DT_CALCRECT, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, HBRUSH, HDC, LOGFONTW,
    MONITOR_DEFAULTTONEAREST, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, TRANSPARENT, DT_WORDBREAK,
};
use windows::Win32::UI::Accessibility::{MSAAMENUINFO, MSAA_MENU_SIG};
use windows::Win32::UI::Controls::Dialogs::CHOOSECOLORW;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_DEFAULT, ODS_DISABLED, ODS_GRAYED, ODS_SELECTED, ODT_MENU};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, SystemParametersInfoForDpi, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    EndMenu, GetClientRect, InsertMenuItemW, SetMenuInfo, MENUINFO, MENUITEMINFOW, MFT_OWNERDRAW, MFT_SEPARATOR, MIIM_DATA, MIIM_FTYPE,
    MIIM_ID, MIM_BACKGROUND, NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS,
};

pub const PROMPT_CLASS: &str = "FinalTools.Prompt";

thread_local! {
    /// Set while a menu, prompt or dialog of the launcher is open: the launcher window does not hide then.
    static MODAL: Cell<u32> = const { Cell::new(0) };
    /// The prompt's answer: `Some(true)` confirmed, `Some(false)` cancelled.
    static PROMPT_DONE: Cell<Option<bool>> = const { Cell::new(None) };
}

pub fn modal_open() -> bool {
    MODAL.with(|m| m.get() > 0)
}

struct Modal;

impl Modal {
    fn enter() -> Modal {
        MODAL.with(|m| m.set(m.get() + 1));
        Modal
    }
}

impl Drop for Modal {
    fn drop(&mut self) {
        let left = MODAL.with(|m| {
            m.set(m.get().saturating_sub(1));
            m.get()
        });
        if left == 0 {
            crate::app::modal_ended();
        }
    }
}

/// Runs `f` as a modal of the launcher's, as [`pick_path`] runs its dialog (04's PR 10, owner approved).
pub(crate) fn as_modal<T>(f: impl FnOnce() -> T) -> T {
    let _modal = Modal::enter();
    f()
}

/// Whether a window belongs to this process.
pub fn ours(hwnd: HWND) -> bool {
    if hwnd.is_invalid() {
        return false;
    }
    let mut pid = 0u32;
    // SAFETY: plain queries.
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut pid));
        pid == windows::Win32::System::Threading::GetCurrentProcessId()
    }
}

/// A window of FinalTools that counts as this program for 01's REQ-02 and REQ-03 and as "not an origin": every
/// window of the process except the settings window once it is up (04-preferences' D9), and the notes' window as well,
/// which a history item can be pasted into (02's REQ-287).
pub fn counts_as_ours(hwnd: HWND) -> bool {
    ours(hwnd) && !works_like_another(hwnd)
}

/// Whether a window is one of FinalTools that the person works in as in another program's: the settings window or the notes'
/// window, once it is up.
pub fn works_like_another(hwnd: HWND) -> bool {
    crate::centre::is_other(hwnd) || crate::app::notes_is_other(hwnd)
}

/// Which corner of a menu stands where it is shown; the system moves it where the screen has no room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    BottomLeft,
    BottomRight,
}

/// Shows a popup menu at a screen point and returns the index of the chosen entry, separators counted.
pub fn track_menu(owner: HWND, entries: &[MenuEntry], at: POINT) -> Option<usize> {
    track_menu_from(owner, entries, at, Corner::TopLeft)
}

/// [`track_menu`] with this corner of the menu at the point.
pub fn track_menu_from(owner: HWND, entries: &[MenuEntry], at: POINT, corner: Corner) -> Option<usize> {
    let _modal = Modal::enter();
    // SAFETY: a menu created, shown and destroyed here; the owner is our window.
    unsafe {
        // The item data is declared before the guard, so it is dropped after it: it outlives the menu that points
        // into it on every way out.
        let mut items: Vec<MenuItemData> = entries.iter().map(MenuItemData::of).collect();
        // R14: the guard owns the menu from its creation, so every early return destroys it.
        let mut guard = MenuGuard::new(CreatePopupMenu().ok()?);
        guard.fill(&mut items, menu_look(at)?);
        let menu = guard.menu;
        let _ = SetForegroundWindow(owner);
        let corner = match corner {
            Corner::TopLeft => TPM_LEFTALIGN | TPM_TOPALIGN,
            Corner::BottomLeft => TPM_LEFTALIGN | TPM_BOTTOMALIGN,
            Corner::BottomRight => TPM_RIGHTALIGN | TPM_BOTTOMALIGN,
        };
        let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON | corner;
        let cmd = TrackPopupMenuEx(menu, flags.0, at.x, at.y, owner, None).0;
        let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
        usize::try_from(cmd).ok().filter(|&c| c >= 1 && c <= entries.len()).map(|c| c - 1)
    }
}

/// An entry of a menu of ours. `glyph` is of Segoe MDL2 Assets, before the label; the labels of a menu line up when any entry
/// has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    Item { label: String, glyph: Option<char>, default: bool },
    Separator,
}

impl MenuEntry {
    pub fn plain(label: impl Into<String>) -> MenuEntry {
        MenuEntry::Item { label: label.into(), glyph: None, default: false }
    }

    pub fn with_glyph(label: impl Into<String>, glyph: char) -> MenuEntry {
        MenuEntry::Item { label: label.into(), glyph: Some(glyph), default: false }
    }

    pub fn label(&self) -> Option<&str> {
        match self {
            MenuEntry::Item { label, .. } => Some(label),
            MenuEntry::Separator => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuResult {
    /// The index of the chosen entry among `entries`, separators counted.
    Chosen(usize),
    Dismissed,
    /// The owner could not be given the foreground, so no menu was tracked: it would stay up without input.
    ForegroundRefused,
}

/// Shows a popup menu of items and separators at a screen point, the default item bold. The owner must be the
/// foreground window first (the menu would not close on a click outside otherwise), so a refused foreground shows
/// nothing and is logged.
pub fn track_menu_entries(owner: HWND, entries: &[MenuEntry], at: POINT) -> MenuResult {
    let _modal = Modal::enter();
    // SAFETY: a menu created, shown and destroyed here; the owner is our window.
    unsafe {
        if !SetForegroundWindow(owner).as_bool() {
            crate::util::log("tray: menu not shown, the foreground could not be taken");
            return MenuResult::ForegroundRefused;
        }
        // The item data is declared before the guard, so it is dropped after it: it outlives the menu that points
        // into it on every way out.
        let mut items: Vec<MenuItemData> = entries.iter().map(MenuItemData::of).collect();
        let Ok(menu) = CreatePopupMenu() else { return MenuResult::Dismissed };
        let mut guard = MenuGuard::new(menu);
        let Some(look) = menu_look(at) else { return MenuResult::Dismissed };
        guard.fill(&mut items, look);
        if let Some(i) = entries.iter().position(|e| matches!(e, MenuEntry::Item { default: true, .. })) {
            let _ = SetMenuDefaultItem(menu, (i + 1) as u32, 0);
        }
        let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_TOPALIGN;
        let cmd = TrackPopupMenuEx(menu, flags.0, at.x, at.y, owner, None).0;
        let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
        match usize::try_from(cmd).ok().filter(|&c| c >= 1 && c <= entries.len()) {
            Some(c) => MenuResult::Chosen(c - 1),
            None => MenuResult::Dismissed,
        }
    }
}

/// The system file or folder dialog, owned by the launcher window.
pub fn pick_path(owner: HWND, folder: bool) -> Option<String> {
    pick(owner, folder, None, if folder { tr!("添加文件夹", "Add Folder") } else { tr!("添加文件", "Add Files") })
}

/// [`pick_path`] for a folder that something goes to; `title` says what.
pub fn pick_folder(owner: HWND, title: &str) -> Option<String> {
    pick(owner, true, None, title)
}

/// One file, `shows` as in [`pick_files`].
pub fn pick_file(owner: HWND, title: &str, shows: (&str, &str)) -> Option<String> {
    pick(owner, false, Some(shows), title)
}

fn pick(owner: HWND, folder: bool, shows: Option<(&str, &str)>, title: &str) -> Option<String> {
    let _modal = Modal::enter();
    // SAFETY: COM calls on a dialog created here; the returned string is freed by `take_co_string`.
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let mut o = d.GetOptions().ok()?;
        o |= FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST;
        o |= if folder { FOS_PICKFOLDERS } else { FOS_FILEMUSTEXIST };
        d.SetOptions(o).ok()?;
        let _ = d.SetTitle(&HSTRING::from(title));
        if let Some(shows) = shows {
            show_at_first(&d, shows);
        }
        d.Show(Some(owner)).ok()?;
        let item = d.GetResult().ok()?;
        let path = take_co_string(item.GetDisplayName(SIGDN_FILESYSPATH).ok()?);
        (!path.is_empty()).then_some(path)
    }
}

/// The files the dialog lists at first, by the name of their kind and their patterns; every file is one choice away.
fn show_at_first(d: &IFileOpenDialog, (name, patterns): (&str, &str)) {
    let (name, patterns) = (HSTRING::from(name), HSTRING::from(patterns));
    let all = COMDLG_FILTERSPEC { pszName: ft_common::wtr!("所有文件", "All Files"), pszSpec: w!("*.*") };
    // SAFETY: a COM call on a live dialog; the strings outlive it.
    let _ = unsafe { d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(patterns.as_ptr()) }, all]) };
}

/// The items a multiple pick gave, as the system dialog hands them out (04-preferences' REQ-426): how many, and each
/// one's file system path. `None` when the system could not give it.
pub trait PickedItems {
    fn count(&self) -> Option<u32>;
    fn path(&self, index: u32) -> Option<String>;
}

/// What a multiple pick gave: the paths, the first of each path identity only (as 01 adds a user item), and how
/// many items had no readable path and were left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picked {
    pub paths: Vec<String>,
    pub unreadable: usize,
}

/// Collects the paths of a multiple pick; `None` (cancelled, or no results) is an empty pick. The dialog hands the
/// items out one by one, so there is no buffer to split.
pub fn collect_picked(items: Option<&dyn PickedItems>) -> Picked {
    let mut out = Picked::default();
    let Some(items) = items else { return out };
    let Some(n) = items.count() else { return out };
    let mut seen = std::collections::HashSet::new();
    for i in 0..n {
        match items.path(i).filter(|p| !p.is_empty()) {
            Some(p) => {
                if seen.insert(ft_launcher_core::catalog::EntryKey::for_user_item(&p)) {
                    out.paths.push(p);
                }
            }
            None => out.unreadable += 1,
        }
    }
    out
}

struct ShellItems(windows::Win32::UI::Shell::IShellItemArray);

impl PickedItems for ShellItems {
    fn count(&self) -> Option<u32> {
        // SAFETY: a COM call on the array the dialog gave.
        unsafe { self.0.GetCount() }.ok()
    }

    fn path(&self, index: u32) -> Option<String> {
        // SAFETY: COM calls on the array the dialog gave; the string is freed by `take_co_string`.
        unsafe {
            let item = self.0.GetItemAt(index).ok()?;
            Some(take_co_string(item.GetDisplayName(SIGDN_FILESYSPATH).ok()?))
        }
    }
}

/// The system file dialog with several files allowed, owned by `owner` (04-preferences' 添加文件…); folders stay one
/// per pick through [`pick_path`]. `shows` is what it lists at first: a name for it and its patterns, as `*.png;*.jpg`.
/// A cancel gives an empty pick.
pub fn pick_files(owner: HWND, title: &str, shows: Option<(&str, &str)>) -> Picked {
    let _modal = Modal::enter();
    // SAFETY: COM calls on a dialog created here.
    let results = unsafe {
        (|| {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let o = d.GetOptions().ok()? | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_FILEMUSTEXIST | FOS_ALLOWMULTISELECT;
            d.SetOptions(o).ok()?;
            let _ = d.SetTitle(&HSTRING::from(title));
            if let Some(shows) = shows {
                show_at_first(&d, shows);
            }
            d.Show(Some(owner)).ok()?;
            d.GetResults().ok()
        })()
    };
    collect_picked(results.map(ShellItems).as_ref().map(|r| r as &dyn PickedItems))
}

/// The system's save dialog, owned by `owner`: a file named `name` at first, of the one kind `kind` whose extension is
/// `extension`. It asks before a file that is there is replaced. `None` when the person cancelled.
pub fn save_file(owner: HWND, title: &str, name: &str, kind: &str, extension: &str) -> Option<String> {
    let _modal = Modal::enter();
    let pattern = HSTRING::from(format!("*.{extension}"));
    let (title, name, kind, extension) = (HSTRING::from(title), HSTRING::from(name), HSTRING::from(kind), HSTRING::from(extension));
    // SAFETY: COM calls on a dialog created here; the strings outlive it, and the returned one is freed by `take_co_string`.
    unsafe {
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_OVERWRITEPROMPT).ok()?;
        let _ = d.SetTitle(&title);
        let _ = d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(kind.as_ptr()), pszSpec: PCWSTR(pattern.as_ptr()) }]);
        let _ = d.SetDefaultExtension(&extension);
        let _ = d.SetFileName(&name);
        d.Show(Some(owner)).ok()?;
        let path = take_co_string(d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?);
        (!path.is_empty()).then_some(path)
    }
}

unsafe extern "system" fn prompt_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ACTIVATE if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE && !counts_as_ours(HWND(lp.0 as *mut _)) => {
            PROMPT_DONE.with(|d| d.set(Some(false)));
        }
        WM_CLOSE => {
            PROMPT_DONE.with(|d| d.set(Some(false)));
            return LRESULT(0);
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT => {
            if let Some(r) = prompt_colour(HDC(wp.0 as *mut _)) {
                return r;
            }
        }
        WM_ERASEBKGND => {
            if let Some(r) = prompt_erase(hwnd, HDC(wp.0 as *mut _)) {
                return r;
            }
        }
        // D1: 取消 is the default of the clear dialog and of every confirm step, so the dialog manager's Enter on a
        // control that is not a push button chooses it (`IsDialogMessageW` asks for the default with `DM_GETDEFID`).
        DM_GETDEFID => return LRESULT(((DC_HASDEFID as isize) << 16) | ID_CANCEL as isize),
        // The clear dialog's buttons; Enter and Esc arrive here the same way (`IsDialogMessageW`).
        WM_COMMAND if matches!(wp.0 & 0xFFFF, ID_OK | ID_CANCEL) => {
            PROMPT_DONE.with(|d| d.set(Some(wp.0 & 0xFFFF == ID_OK)));
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: default handling of a message for our window.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn register_prompt_class(instance: HINSTANCE) {
    let class = HSTRING::from(PROMPT_CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(prompt_proc),
        hInstance: instance,
        // SAFETY: a system cursor.
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        // The background is the palette's, painted on WM_ERASEBKGND.
        hbrBackground: HBRUSH::default(),
        lpszClassName: PCWSTR(class.as_ptr()),
        ..Default::default()
    };
    // SAFETY: the class structure and its strings outlive the call; registering twice only fails.
    unsafe {
        RegisterClassExW(&wc);
    }
}

/// A window destroyed when this goes out of scope.
struct DestroyOnDrop(HWND);

impl Drop for DestroyOnDrop {
    fn drop(&mut self) {
        // SAFETY: destroying a window this module created, once.
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

/// The alias prompt (implementer-chosen means for REQ-33): one input line under a label, owned by the launcher
/// window; Enter confirms, Esc cancels, and so does activating another application.
pub fn ask_alias(owner: HWND, name: &str, dpi: u32, font: HFONT, detach_input_method: bool) -> Option<String> {
    let _modal = Modal::enter();
    let px = |dip: i32| dip * dpi as i32 / 96;
    // SAFETY: windows created, run and destroyed here; every string outlives its call.
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None).ok()?.into();
        register_prompt_class(instance);
        let mut owner_rect = RECT::default();
        let _ = GetWindowRect(owner, &mut owner_rect);
        let (w, h) = (owner_rect.right - owner_rect.left, px(96));
        let prompt = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            &HSTRING::from(PROMPT_CLASS),
            ft_common::wtr!("添加别名", "Add Alias"),
            WS_POPUP | WS_BORDER,
            owner_rect.left,
            owner_rect.top + px(56),
            w,
            h,
            Some(owner),
            None,
            Some(instance),
            None,
        )
        .ok()?;
        // Destroys the prompt and its children on every way out, early ones included.
        let _prompt_guard = DestroyOnDrop(prompt);
        let _open = OpenPrompt::set(prompt);
        let label = HSTRING::from(trf!("为「{name}」添加别名（Enter 确认，Esc 取消）", "Add an alias for “{name}”. Press Enter to add it, or Esc to cancel."));
        let label_w = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), &label, WS_CHILD | WS_VISIBLE, px(12), px(10), w - px(24), px(28), Some(prompt), None, Some(instance), None).ok();
        let edit = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            w!(""),
            WS_CHILD | WS_VISIBLE | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            px(12),
            px(44),
            w - px(24),
            px(36),
            Some(prompt),
            None,
            Some(instance),
            None,
        )
        .ok()?;
        for c in [label_w, Some(edit)].into_iter().flatten() {
            SendMessageW(c, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
        }
        if detach_input_method {
            ImmAssociateContext(edit, HIMC::default());
        }
        PROMPT_DONE.with(|d| d.set(None));
        let _ = ShowWindow(prompt, SW_SHOW);
        let _ = SetForegroundWindow(prompt);
        let _ = SetFocus(Some(edit));
        let mut msg = MSG::default();
        let confirmed = loop {
            if let Some(done) = PROMPT_DONE.with(|d| d.get()) {
                break done;
            }
            let r = GetMessageW(&mut msg, None, 0, 0).0;
            if r <= 0 {
                if r == 0 {
                    PostQuitMessage(msg.wParam.0 as i32);
                }
                break false;
            }
            if msg.hwnd == edit && msg.message == WM_KEYDOWN {
                let vk = VIRTUAL_KEY(msg.wParam.0 as u16);
                if vk == VK_RETURN || vk == VK_ESCAPE {
                    PROMPT_DONE.with(|d| d.set(Some(vk == VK_RETURN)));
                    continue;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        };
        let text = text_of(edit);
        let alias = text.trim().to_string();
        (confirmed && !alias.is_empty()).then_some(alias)
    }
}

const ID_OK: usize = 1;
const ID_CANCEL: usize = 2;
const ID_PINNED_TOO: usize = 3;

/// The clear dialog (REQ-292, REQ-293; plan 1.6): what is cleared, the check box 同时移除置顶项 (off, and
/// focused so Space ticks it), 清空 and 取消. 取消 is the default on every path (04-preferences' D1, SAFE-404): Enter
/// cancels unless 清空 has the focus; Esc cancels, and so does activating another application. `scope` names what is
/// cleared. `Some(pinned_too)` when confirmed.
pub fn ask_clear(owner: HWND, scope: &str, dpi: u32, font: HFONT) -> Option<bool> {
    // 400 wide, so the Chinese sentence (18 characters of the 20 DIP font, 360 DIP) stands on the label's one line.
    let label = trf!("{scope}？置顶的条目默认保留。", "{scope}? Pinned items are kept unless you choose to remove them.");
    ask(tr!("清空剪贴板历史", "Clear Clipboard History"), &label, Some(tr!("同时移除置顶项", "Also remove pinned items")), tr!("清空", "Clear"), owner, dpi, font)
}

/// 04-preferences' confirm step (SAFE-404, REQ-429, REQ-432): `text`, then `ok` and 取消, 取消 the default and
/// focused, so Enter or Space at once cancels; Esc cancels, and so does activating another application. True only
/// when `ok` was chosen.
pub fn ask_confirm(owner: HWND, title: &str, text: &str, ok: &str, dpi: u32, font: HFONT) -> bool {
    ask(title, text, None, ok, owner, dpi, font).is_some()
}

/// The two dialogs' one body: `label` over an optional check box, then `ok` and 取消 at the bottom right. 取消 is
/// the default button and the prompt answers `DM_GETDEFID` with it, so Enter on anything but `ok` cancels.
/// `Some(checked)` when `ok` was chosen.
fn ask(title: &str, label: &str, check: Option<&str>, ok: &str, owner: HWND, dpi: u32, font: HFONT) -> Option<bool> {
    let _modal = Modal::enter();
    let px = |dip: i32| dip * dpi as i32 / 96;
    // SAFETY: windows created, run and destroyed here; every string outlives its call.
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None).ok()?.into();
        register_prompt_class(instance);
        let mut owner_rect = RECT::default();
        let _ = GetWindowRect(owner, &mut owner_rect);
        let w = px(400);
        let Places { label_h, check_y, ok_w: ok_wide, h } = places(label, check.is_some(), ok, w, dpi, font);
        let x = owner_rect.left + ((owner_rect.right - owner_rect.left) - w) / 2;
        let dialog = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            &HSTRING::from(PROMPT_CLASS),
            &HSTRING::from(title),
            WS_POPUP | WS_BORDER,
            x,
            owner_rect.top + px(56),
            w,
            h,
            Some(owner),
            None,
            Some(instance),
            None,
        )
        .ok()?;
        let _guard = DestroyOnDrop(dialog);
        let _open = OpenPrompt::set(dialog);
        let child = |class: PCWSTR, text: &HSTRING, style: WINDOW_STYLE, x: i32, y: i32, cw: i32, ch: i32, id: usize| {
            CreateWindowExW(WINDOW_EX_STYLE(0), class, text, WS_CHILD | WS_VISIBLE | style, x, y, cw, ch, Some(dialog), Some(HMENU(id as *mut _)), Some(instance), None).ok()
        };
        // A label shows `&&` as `&` and would take a single one for an access key.
        let label_w = child(w!("STATIC"), &HSTRING::from(label.replace('&', "&&")), WINDOW_STYLE(0), px(12), px(12), w - px(24), label_h, 0);
        let check_w = match check {
            Some(text) => Some(child(w!("BUTTON"), &HSTRING::from(text), WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32), px(12), check_y, w - px(24), px(28), ID_PINNED_TOO)?),
            None => None,
        };
        let ok_w = child(w!("BUTTON"), &HSTRING::from(ok), WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32), w - px(108) - ok_wide, h - px(52), ok_wide, px(32), ID_OK);
        let cancel = child(w!("BUTTON"), &HSTRING::from(tr!("取消", "Cancel")), WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32), w - px(100), h - px(52), px(88), px(32), ID_CANCEL)?;
        for c in [label_w, check_w, ok_w, Some(cancel)].into_iter().flatten() {
            SendMessageW(c, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
        }
        PROMPT_DONE.with(|d| d.set(None));
        let _ = ShowWindow(dialog, SW_SHOW);
        let _ = SetForegroundWindow(dialog);
        let _ = SetFocus(Some(check_w.unwrap_or(cancel)));
        let mut msg = MSG::default();
        let confirmed = loop {
            if let Some(done) = PROMPT_DONE.with(|d| d.get()) {
                break done;
            }
            let r = GetMessageW(&mut msg, None, 0, 0).0;
            if r <= 0 {
                if r == 0 {
                    PostQuitMessage(msg.wParam.0 as i32);
                }
                break false;
            }
            // Tab, Space, Enter and Esc as in a dialog box.
            if IsDialogMessageW(dialog, &msg).as_bool() {
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        };
        let checked = check_w.is_some_and(|c| SendMessageW(c, BM_GETCHECK, None, None).0 == BST_CHECKED.0 as isize);
        confirmed.then_some(checked)
    }
}

/// What of [`ask`]'s dialog goes by its texts.
struct Places {
    label_h: i32,
    check_y: i32,
    ok_w: i32,
    h: i32,
}

/// With a label of one line the clear dialog has 02's layout exactly: the label 28 high, the check box at 48 and a
/// height of 156, each scaled on its own. A longer label wraps inside the dialog and moves what is below it, and a
/// button with a longer text than 88 holds is as wide as that takes.
fn places(label: &str, check: bool, ok: &str, w: i32, dpi: u32, font: HFONT) -> Places {
    let px = |dip: i32| dip * dpi as i32 / 96;
    let label_h = label_height(label, w - px(24), font).max(px(28));
    let ok: Vec<u16> = ok.encode_utf16().collect();
    Places {
        label_h,
        check_y: px(48) + label_h - px(28),
        ok_w: (text_size(&ok, font).0 + px(24)).max(px(88)),
        h: if check { px(156) + label_h - px(28) } else { px(12) + label_h + px(8) + px(32) + px(20) },
    }
}

/// The height `text` takes wrapped at `width` in `font`.
fn label_height(text: &str, width: i32, font: HFONT) -> i32 {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    // An empty slice reaches DrawTextW as a dangling pointer with a count of 0: an empty text measures nothing.
    if wide.is_empty() {
        return 0;
    }
    let mut r = RECT { left: 0, top: 0, right: width.max(1), bottom: 0 };
    // SAFETY: measuring on the screen's device context with our own font, released here.
    unsafe {
        let dc = GetDC(None);
        let old = SelectObject(dc, font.into());
        DrawTextW(dc, &mut wide, &mut r, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX | DT_LEFT);
        SelectObject(dc, old);
        ReleaseDC(None, dc);
    }
    r.bottom - r.top
}

/// The text of an edit control.
pub fn text_of(edit: HWND) -> String {
    // SAFETY: the buffer is sized from the control's own length.
    unsafe {
        let n = GetWindowTextLengthW(edit).max(0) as usize;
        let mut buf = vec![0u16; n + 1];
        let got = GetWindowTextW(edit, &mut buf).max(0) as usize;
        String::from_utf16_lossy(&buf[..got.min(n)])
    }
}

// ------------------------------------------------------------------------------------------- 04's PR 4: the look

thread_local! {
    /// The palette menus and prompts open in, and the colour of disabled menu items (R3: `secondary` in the two
    /// shades, `COLOR_GRAYTEXT` under high contrast): set by the app before the message loop and on every change.
    static LOOK: Cell<Option<(Palette, Rgb)>> = const { Cell::new(None) };
    /// Whether that palette is the system's high contrast one: its two selection colours mark the item chosen in a menu then,
    /// and nothing is mixed.
    static HIGH_CONTRAST: Cell<bool> = const { Cell::new(false) };
    /// The prompts' background brush, made from [`LOOK`]; replaced with it.
    static PROMPT_BRUSH: Cell<HBRUSH> = const { Cell::new(HBRUSH(std::ptr::null_mut())) };
    /// R15: the prompt open now (the alias prompt or the clear dialog), so a palette change can redraw it.
    static OPEN_PROMPT: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    /// The colour dialog's sixteen custom colours, kept for the run and never saved (Q7 a).
    static CUSTOM_COLOURS: Cell<[COLORREF; 16]> = const { Cell::new([COLORREF(0x00FF_FFFF); 16]) };
    /// R8: set while the system colour dialog is open. Not [`MODAL`]: our own prompts and menus are unchanged.
    static SYSTEM_DIALOG: Cell<bool> = const { Cell::new(false) };
}

/// The palette changed: a tracked menu of ours is ended (R6, `EndMenu`), later menus open in the new palette and an
/// open prompt redraws in it (R15).
pub fn palette_changed(p: Palette, disabled: Rgb, high_contrast: bool) {
    LOOK.with(|l| l.set(Some((p, disabled))));
    HIGH_CONTRAST.with(|h| h.set(high_contrast));
    // SAFETY: a brush the prompts use; the old one is deleted once the new one is in place.
    unsafe {
        let brush = CreateSolidBrush(p.background.colorref());
        let old = PROMPT_BRUSH.with(|b| b.replace(brush));
        if !old.is_invalid() {
            let _ = DeleteObject(old.into());
        }
    }
    // R6: a menu tracked now was opened in the old palette; it ends, and the next one opens in the new one.
    end_menu("look");
    let prompt = OPEN_PROMPT.with(|o| o.get());
    if !prompt.is_invalid() {
        // SAFETY: repainting our own open prompt and its children.
        unsafe {
            let _ = RedrawWindow(Some(prompt), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN);
        }
    }
}

/// The language of the interface changed (04's REQ-442): a tracked menu of ours is ended, as by a change of the palette. A
/// prompt that is open asks what it was opened to ask, in the words it began with.
pub fn language_changed() {
    end_menu("language");
}

fn end_menu(changed: &str) {
    if MENU_LOOK.with(|l| l.get()).is_some() {
        // SAFETY: ends this thread's active menu, the one tracked by `track_menu` or `track_menu_entries`.
        let ended = unsafe { EndMenu() }.is_ok();
        log(&format!("menu: ended by a change of the {changed} ({})", if ended { "done" } else { "refused" }));
    }
}

/// R8 (a): whether the system colour dialog is open; the summons are inert then, each with one log line.
pub fn system_dialog_open() -> bool {
    SYSTEM_DIALOG.with(|d| d.get())
}

/// Marks the prompt open now for [`palette_changed`]; clears the mark on every way out, before the window goes.
struct OpenPrompt;

impl OpenPrompt {
    fn set(hwnd: HWND) -> OpenPrompt {
        OPEN_PROMPT.with(|o| o.set(hwnd));
        OpenPrompt
    }
}

impl Drop for OpenPrompt {
    fn drop(&mut self) {
        OPEN_PROMPT.with(|o| o.set(HWND::default()));
    }
}

/// What one owner-drawn menu item carries, pointed at by its item data. The accessibility block is first, as the
/// MSAAMENUINFO page requires, so a screen reader reads the label without an IAccessible of ours. A separator has
/// no item data at all (R14: `MFT_OWNERDRAW | MFT_SEPARATOR`, no command id, no accessible label).
#[repr(C)]
struct MenuItemData {
    msaa: MSAAMENUINFO,
    /// The whole label, NUL-terminated, tab included; `msaa.pszWText` points here.
    label: Vec<u16>,
    /// The label split at its tab (R14): the name, drawn left, and the shortcut, drawn right-aligned; the history's
    /// item menu writes `"{name}\t{key}"` [app.rs:2694].
    name: Vec<u16>,
    shortcut: Vec<u16>,
    glyph: Option<char>,
    /// Measured and drawn with the look's bold font (`MEASUREITEMSTRUCT` has no item state, so the measure reads it
    /// here).
    default: bool,
    separator: bool,
}

/// The palette, the three fonts, the background brush and the DPI a menu was opened with: one snapshot for its life.
/// The fonts come from `SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS.0, …, dpi)` at `dpi` (R14, S8).
#[derive(Clone, Copy)]
struct MenuLook {
    palette: Palette,
    disabled: Rgb,
    font: HFONT,
    bold: HFONT,
    glyphs: HFONT,
    brush: HBRUSH,
    dpi: u32,
    high_contrast: bool,
    /// Room is left for a glyph before every label.
    has_glyphs: bool,
}

thread_local! {
    /// The look of the menu tracked now; `None` outside a menu.
    static MENU_LOOK: Cell<Option<MenuLook>> = const { Cell::new(None) };
    /// The window of that menu, from its first drawing on.
    static MENU_FRAME: RefCell<Option<Frame>> = const { RefCell::new(None) };
}

impl MenuItemData {
    fn of(entry: &MenuEntry) -> MenuItemData {
        match entry {
            MenuEntry::Item { label, glyph, default } => MenuItemData { glyph: *glyph, ..MenuItemData::item(label, *default) },
            MenuEntry::Separator => MenuItemData::separator(),
        }
    }

    fn item(label: &str, default: bool) -> MenuItemData {
        let (name, shortcut) = split_label(label);
        let mut whole: Vec<u16> = label.encode_utf16().collect();
        let chars = u32::try_from(whole.len()).unwrap_or(0);
        whole.push(0);
        let mut data = MenuItemData {
            msaa: MSAAMENUINFO { dwMSAASignature: MSAA_MENU_SIG as u32, cchWText: chars, pszWText: PWSTR::null() },
            label: whole,
            name: name.encode_utf16().collect(),
            shortcut: shortcut.encode_utf16().collect(),
            glyph: None,
            default,
            separator: false,
        };
        // The vector's buffer stays where it is when the structure moves.
        data.msaa.pszWText = PWSTR(data.label.as_mut_ptr());
        data
    }

    fn separator() -> MenuItemData {
        MenuItemData { msaa: MSAAMENUINFO::default(), label: Vec::new(), name: Vec::new(), shortcut: Vec::new(), glyph: None, default: false, separator: true }
    }
}

/// A label split at its first tab: the name, and the shortcut drawn right-aligned (empty when there is no tab).
fn split_label(label: &str) -> (&str, &str) {
    label.split_once('\t').unwrap_or((label, ""))
}

/// The snapshot of [`LOOK`]: the system's menu font and its bold form made at the DPI of the monitor that holds `at`
/// (the tray menu's owner, the hidden launcher window, may sit on another monitor), and the background brush.
fn menu_look(at: POINT) -> Option<MenuLook> {
    let (palette, disabled) = LOOK.with(|l| l.get())?;
    // SAFETY: plain queries; the structure is sized and outlives the call; the objects made here are owned by the
    // returned look and deleted by the menu's guard.
    unsafe {
        let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        let (mut dx, mut dy) = (96u32, 96u32);
        let dpi = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() { dx.max(96) } else { 96 };
        let mut m = NONCLIENTMETRICSW { cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
        let mut lf = if SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS.0, m.cbSize, Some(&mut m as *mut _ as *mut _), 0, dpi).is_ok() {
            m.lfMenuFont
        } else {
            log("menu: the system's menu font could not be read; the default font is used");
            LOGFONTW { lfHeight: -px_at(12, dpi), ..Default::default() }
        };
        let font = CreateFontIndirectW(&lf);
        lf.lfWeight = 700;
        let bold = CreateFontIndirectW(&lf);
        let mut lf = LOGFONTW { lfHeight: -px_at(GLYPH_DIP, dpi), lfQuality: CLEARTYPE_QUALITY, ..Default::default() };
        for (to, from) in lf.lfFaceName.iter_mut().zip(ft_ui::theme::GLYPH_FONT.encode_utf16()) {
            *to = from;
        }
        let glyphs = CreateFontIndirectW(&lf);
        let brush = CreateSolidBrush(palette.background.colorref());
        let high_contrast = HIGH_CONTRAST.with(|h| h.get());
        Some(MenuLook { palette, disabled, font, bold, glyphs, brush, dpi, high_contrast, has_glyphs: false })
    }
}

/// `v` logical pixels at `dpi`.
fn px_at(v: i32, dpi: u32) -> i32 {
    let v = i64::from(v) * i64::from(dpi.max(1));
    i32::try_from(if v >= 0 { (v + 48) / 96 } else { (v - 48) / 96 }).unwrap_or(0)
}

/// R14: owns a popup menu from `CreatePopupMenu` on. Its drop destroys the menu, then deletes the look's GDI
/// objects (three fonts and the brush) and clears [`MENU_LOOK`]; the item data it holds outlives the menu.
struct MenuGuard {
    menu: HMENU,
    look: Option<MenuLook>,
}

impl MenuGuard {
    fn new(menu: HMENU) -> MenuGuard {
        MenuGuard { menu, look: None }
    }

    /// Appends `items` as owner-drawn items pointing into `items` (ids from 1; separators with no id), sets the
    /// menu's background brush (`MIM_BACKGROUND`) and holds `look` for the measure and draw calls.
    fn fill(&mut self, items: &mut [MenuItemData], look: MenuLook) {
        let look = MenuLook { has_glyphs: items.iter().any(|i| i.glyph.is_some()), ..look };
        self.look = Some(look);
        MENU_LOOK.with(|l| l.set(Some(look)));
        for (i, item) in items.iter_mut().enumerate() {
            let info = if item.separator {
                MENUITEMINFOW { cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_FTYPE, fType: MFT_OWNERDRAW | MFT_SEPARATOR, ..Default::default() }
            } else {
                MENUITEMINFOW {
                    cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                    fMask: MIIM_FTYPE | MIIM_ID | MIIM_DATA,
                    fType: MFT_OWNERDRAW,
                    wID: u32::try_from(i + 1).unwrap_or(0),
                    dwItemData: item as *mut MenuItemData as usize,
                    ..Default::default()
                }
            };
            // SAFETY: our own menu; the item data outlives the menu (the caller declares it before the guard).
            unsafe {
                let _ = InsertMenuItemW(self.menu, u32::try_from(i).unwrap_or(u32::MAX), true, &info);
            }
        }
        let mi = MENUINFO { cbSize: std::mem::size_of::<MENUINFO>() as u32, fMask: MIM_BACKGROUND, hbrBack: look.brush, ..Default::default() };
        // SAFETY: our own menu; the brush lives as long as the guard.
        unsafe {
            let _ = SetMenuInfo(self.menu, &mi);
        }
    }
}

impl Drop for MenuGuard {
    fn drop(&mut self) {
        MENU_LOOK.with(|l| l.set(None));
        drop(MENU_FRAME.with(|f| f.borrow_mut().take()));
        // SAFETY: our own menu, destroyed once; then the objects only it used.
        unsafe {
            let _ = DestroyMenu(self.menu);
            if let Some(l) = self.look {
                let _ = DeleteObject(l.font.into());
                let _ = DeleteObject(l.bold.into());
                let _ = DeleteObject(l.glyphs.into());
                let _ = DeleteObject(l.brush.into());
            }
        }
    }
}

/// `WM_MEASUREITEM` with `ODT_MENU`, sent to the menu's owner: the size of one of our items, the name and the
/// shortcut column, in the bold font for the default item. False when the item is not one of ours.
pub fn measure_menu_item(m: &mut MEASUREITEMSTRUCT) -> bool {
    if m.CtlType != ODT_MENU {
        return false;
    }
    let Some(look) = MENU_LOOK.with(|l| l.get()) else { return false };
    let s = |v: i32| px_at(v, look.dpi);
    if m.itemData == 0 {
        m.itemWidth = 0;
        m.itemHeight = s(SEPARATOR_DIP) as u32;
        return true;
    }
    // SAFETY: our own item data, set by `MenuGuard::fill` and alive while the menu is tracked.
    let data = unsafe { &*(m.itemData as *const MenuItemData) };
    let font = if data.default { look.bold } else { look.font };
    let (nw, nh) = text_size(&data.name, font);
    let (sw, _) = if data.shortcut.is_empty() { (0, 0) } else { text_size(&data.shortcut, font) };
    let gap = if data.shortcut.is_empty() { 0 } else { s(SHORTCUT_GAP_DIP) };
    let glyph = if look.has_glyphs { s(GLYPH_COLUMN_DIP) } else { 0 };
    m.itemWidth = u32::try_from((2 * s(ITEM_PAD_DIP) + glyph + nw + gap + sw).max(s(MENU_MIN_DIP))).unwrap_or(0);
    m.itemHeight = u32::try_from((nh + 2 * s(ITEM_VPAD_DIP)).max(s(ITEM_MIN_DIP))).unwrap_or(0);
    true
}

/// Logical pixels of the owner-drawn menu items.
const ITEM_PAD_DIP: i32 = 13;
const ITEM_VPAD_DIP: i32 = 7;
const ITEM_MIN_DIP: i32 = 34;
const SHORTCUT_GAP_DIP: i32 = 24;
const SEPARATOR_DIP: i32 = 9;
const MENU_MIN_DIP: i32 = 168;
/// A glyph, and it with what is free after it.
const GLYPH_DIP: i32 = 15;
const GLYPH_COLUMN_DIP: i32 = 27;
/// What is free around the shape of the item chosen, at its sides and above and below, and its corners.
const CHOSEN_SIDE_DIP: i32 = 3;
const CHOSEN_GAP_DIP: i32 = 1;
const CHOSEN_ROUND_DIP: i32 = 5;
/// How much of the text's colour it has, of 255.
const CHOSEN_TINT: u8 = 24;

/// The width and height of `text` in `font`, on the screen.
fn text_size(text: &[u16], font: HFONT) -> (i32, i32) {
    let mut wide = text.to_vec();
    if wide.is_empty() {
        wide.push(u16::from(b' '));
    }
    let mut r = RECT::default();
    // SAFETY: the screen's device context, released here; the font is selected and restored.
    unsafe {
        let hdc = GetDC(None);
        let old = SelectObject(hdc, font.into());
        DrawTextW(hdc, &mut wide, &mut r, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_CALCRECT);
        SelectObject(hdc, old);
        ReleaseDC(None, hdc);
    }
    (r.right - r.left, r.bottom - r.top)
}

/// `WM_DRAWITEM` with `ODT_MENU`: draws one item in the menu's palette. The selected item has a rounded shape in a tint of the
/// text's colour behind it, or the selection colours under high contrast; the default item is bold, `ODS_DISABLED` takes the disabled colour, the shortcut is right-aligned, separators are
/// a line in the border colour. False when the item is not one of ours.
pub fn draw_menu_item(d: &DRAWITEMSTRUCT) -> bool {
    if d.CtlType != ODT_MENU {
        return false;
    }
    let Some(look) = MENU_LOOK.with(|l| l.get()) else { return false };
    let p = look.palette;
    MENU_FRAME.with(|f| {
        let mut frame = f.borrow_mut();
        if frame.is_none() {
            *frame = Frame::of_open_menu(p.background, p.border);
        }
    });
    let s = |v: i32| px_at(v, look.dpi);
    let r = d.rcItem;
    // SAFETY: brushes made, used and deleted here, on the device context the menu handed us.
    let fill = |c: Rgb, rect: &RECT| unsafe {
        let b = CreateSolidBrush(c.colorref());
        FillRect(d.hDC, rect, b);
        let _ = DeleteObject(b.into());
    };
    if d.itemData == 0 {
        fill(p.background, &r);
        let mid = r.top + (r.bottom - r.top) / 2;
        let line = RECT { left: r.left + s(ITEM_PAD_DIP), top: mid, right: r.right - s(ITEM_PAD_DIP), bottom: mid + s(1).max(1) };
        fill(p.border, &line);
        return true;
    }
    // SAFETY: our own item data, set by `MenuGuard::fill` and alive while the menu is tracked.
    let data = unsafe { &*(d.itemData as *const MenuItemData) };
    let selected = d.itemState.0 & ODS_SELECTED.0 != 0;
    let disabled = d.itemState.0 & (ODS_DISABLED.0 | ODS_GRAYED.0) != 0;
    // The name, and what is less than it: the glyph and the shortcut.
    let (fore, less) = match (selected, disabled) {
        (_, true) => (look.disabled, look.disabled),
        (true, false) if look.high_contrast => (p.selected_text, p.selected_text),
        (_, false) => (p.text, p.secondary),
    };
    fill(p.background, &r);
    if selected && !disabled {
        if look.high_contrast {
            fill(p.selected_background, &r);
        } else {
            let shape = RECT { left: r.left + s(CHOSEN_SIDE_DIP), top: r.top + s(CHOSEN_GAP_DIP), right: r.right - s(CHOSEN_SIDE_DIP), bottom: r.bottom - s(CHOSEN_GAP_DIP) };
            fill_round(d.hDC, &shape, s(CHOSEN_ROUND_DIP), mix(p.text, p.background, CHOSEN_TINT), p.background);
        }
    }
    let bold = data.default || d.itemState.0 & ODS_DEFAULT.0 != 0;
    let font = if bold { look.bold } else { look.font };
    let mut name_rect = RECT { left: r.left + s(ITEM_PAD_DIP), top: r.top, right: r.right - s(ITEM_PAD_DIP), bottom: r.bottom };
    let mut key_rect = name_rect;
    let mut glyph_rect = name_rect;
    if look.has_glyphs {
        name_rect.left += s(GLYPH_COLUMN_DIP);
    }
    let mut name = data.name.clone();
    let mut glyph: Vec<u16> = data.glyph.iter().collect::<String>().encode_utf16().collect();
    let mut key = data.shortcut.clone();
    // SAFETY: drawing into the device context the menu handed us, with the look's font, background mode and text
    // colour, each put back as it was.
    unsafe {
        let old = SelectObject(d.hDC, font.into());
        let old_mode = SetBkMode(d.hDC, TRANSPARENT);
        let old_colour = SetTextColor(d.hDC, fore.colorref());
        if !name.is_empty() {
            DrawTextW(d.hDC, &mut name, &mut name_rect, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
        }
        SetTextColor(d.hDC, less.colorref());
        if !key.is_empty() {
            DrawTextW(d.hDC, &mut key, &mut key_rect, DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
        }
        if !glyph.is_empty() {
            SelectObject(d.hDC, look.glyphs.into());
            DrawTextW(d.hDC, &mut glyph, &mut glyph_rect, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
        }
        SelectObject(d.hDC, old);
        if old_colour != COLORREF(CLR_INVALID) {
            SetTextColor(d.hDC, old_colour);
        }
        // Zero: the mode could not be read, so there is nothing to put back.
        if let Ok(mode @ 1..) = u32::try_from(old_mode) {
            SetBkMode(d.hDC, BACKGROUND_MODE(mode));
        }
    }
    true
}

/// `WM_CTLCOLORSTATIC` and `WM_CTLCOLOREDIT` in a prompt: the palette's text on its background.
fn prompt_colour(hdc: HDC) -> Option<LRESULT> {
    let (p, _) = LOOK.with(|l| l.get())?;
    let brush = PROMPT_BRUSH.with(|b| b.get());
    if brush.is_invalid() {
        return None;
    }
    // SAFETY: colours set on the device context the control handed us; the brush outlives the prompt's paint.
    unsafe {
        SetTextColor(hdc, p.text.colorref());
        SetBkColor(hdc, p.background.colorref());
    }
    Some(LRESULT(brush.0 as isize))
}

/// `WM_ERASEBKGND` in a prompt.
fn prompt_erase(hwnd: HWND, hdc: HDC) -> Option<LRESULT> {
    let brush = PROMPT_BRUSH.with(|b| b.get());
    if brush.is_invalid() {
        return None;
    }
    let mut r = RECT::default();
    // SAFETY: filling our own prompt's client area on the device context we were handed.
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
        FillRect(hdc, &r, brush);
    }
    Some(LRESULT(1))
}

/// The structure for the colour dialog: our custom colours, the start colour selected, the full dialog shown and
/// every colour allowed. No hook (R8 a).
#[cfg_attr(feature = "desktop-tests", allow(dead_code))]
fn choose_colour_params(owner: HWND, start: Rgb, custom: &mut [COLORREF; 16]) -> CHOOSECOLORW {
    use windows::Win32::UI::Controls::Dialogs::{CC_ANYCOLOR, CC_FULLOPEN, CC_RGBINIT};
    CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner,
        rgbResult: start.colorref(),
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN | CC_ANYCOLOR,
        ..Default::default()
    }
}

/// Holds [`SYSTEM_DIALOG`] for the colour dialog's life.
struct SystemDialog;

impl SystemDialog {
    fn enter() -> SystemDialog {
        SYSTEM_DIALOG.with(|d| d.set(true));
        SystemDialog
    }
}

impl Drop for SystemDialog {
    fn drop(&mut self) {
        SYSTEM_DIALOG.with(|d| d.set(false));
        crate::app::quit_again();
    }
}

/// The system colour dialog (REQ-413's 取色控件) over `owner`, the settings window, which it disables while open;
/// `None` when cancelled. Counts as a modal of ours (the tray is inert and 退出 does nothing until it closes) and as
/// the system dialog (R8 a: the summons are inert too).
#[cfg(not(feature = "desktop-tests"))]
pub fn pick_colour(owner: HWND, start: Rgb) -> Option<Rgb> {
    let _modal = Modal::enter();
    let _dialog = SystemDialog::enter();
    let mut custom = CUSTOM_COLOURS.with(|c| c.get());
    let mut params = choose_colour_params(owner, start, &mut custom);
    // SAFETY: the structure and the custom colours it points at outlive the call.
    let ok = unsafe { windows::Win32::UI::Controls::Dialogs::ChooseColorW(&mut params) }.as_bool();
    if !ok {
        // FALSE is a cancel, a close or an error: `CommDlgExtendedError` gives zero for the first two and the error's
        // code otherwise. An error is logged; the page shows nothing new, as for a cancel.
        // SAFETY: a plain query, right after the call that failed.
        let code = unsafe { windows::Win32::UI::Controls::Dialogs::CommDlgExtendedError() }.0;
        if code != 0 {
            crate::util::log(&format!("settings: error: the colour dialog failed (CommDlgExtendedError {code:#06X})"));
        }
    }
    CUSTOM_COLOURS.with(|c| c.set(custom));
    ok.then(|| {
        let c = params.rgbResult.0;
        Rgb((c & 0xFF) as u8, ((c >> 8) & 0xFF) as u8, ((c >> 16) & 0xFF) as u8)
    })
}

/// The desktop tests' stand-in: the dialog is never opened, and the answer is 取消.
#[cfg(feature = "desktop-tests")]
pub fn pick_colour(owner: HWND, start: Rgb) -> Option<Rgb> {
    let _modal = Modal::enter();
    let _dialog = SystemDialog::enter();
    let _ = (owner, start, CUSTOM_COLOURS.with(|c| c.get()));
    None
}

#[cfg(test)]
mod ask_tests {
    use super::*;
    use windows::Win32::Graphics::Gdi::{CreateFontW, DeleteObject, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS};

    /// 04's REQ-442: 02's layout stays for texts that fit it, and a longer one is shown whole.
    #[test]
    fn a_dialog_has_room_for_the_texts_of_either_language() {
        for dpi in [96, 144] {
            let px = |dip: i32| dip * dpi as i32 / 96;
            // SAFETY: a font of the test's own, deleted below.
            let font = unsafe { CreateFontW(-px(20), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI")) };
            let of = |label: &str, check: bool, ok: &str| places(label, check, ok, px(400), dpi, font);
            let short = of("Clear?", true, "Clear");
            assert_eq!((short.label_h, short.check_y, short.ok_w, short.h), (px(28), px(48), px(88), px(156)));
            let long = "Clear all of the clipboard history? Pinned items are kept unless you choose to remove them.";
            let wrapped = of(long, true, "Delete Permanently");
            assert!(wrapped.label_h >= label_height(long, px(376), font) && wrapped.label_h > px(28));
            assert!(wrapped.check_y >= px(12) + wrapped.label_h && wrapped.check_y + px(28) <= wrapped.h - px(52), "the check box is between the label and the buttons");
            assert!(wrapped.ok_w > px(150) && px(108) + wrapped.ok_w <= px(400), "{}", wrapped.ok_w);
            let confirm = of(long, false, "OK");
            assert!(px(12) + confirm.label_h <= confirm.h - px(52));
            // SAFETY: nothing uses it any more.
            let _ = unsafe { DeleteObject(font.into()) };
        }
    }
}

#[cfg(test)]
mod pick_tests {
    use super::{collect_picked, Picked, PickedItems};

    /// A dialog's results played by a test: the count it reports, and each item's path or none.
    struct Items(Option<u32>, Vec<Option<&'static str>>);

    impl PickedItems for Items {
        fn count(&self) -> Option<u32> {
            self.0
        }
        fn path(&self, index: u32) -> Option<String> {
            self.1.get(index as usize).copied().flatten().map(str::to_string)
        }
    }

    fn picked(paths: &[&str], unreadable: usize) -> Picked {
        Picked { paths: paths.iter().map(|p| p.to_string()).collect(), unreadable }
    }

    #[test]
    fn every_item_counted_is_taken_in_order() {
        let items = Items(Some(3), vec![Some(r"C:\a.txt"), Some(r"C:\b.txt"), Some(r"D:\c.txt")]);
        assert_eq!(collect_picked(Some(&items)), picked(&[r"C:\a.txt", r"C:\b.txt", r"D:\c.txt"], 0));
    }

    #[test]
    fn an_item_without_a_readable_path_is_left_out_and_counted() {
        let items = Items(Some(3), vec![Some(r"C:\a.txt"), None, Some("")]);
        assert_eq!(collect_picked(Some(&items)), picked(&[r"C:\a.txt"], 2));
    }

    #[test]
    fn a_cancel_an_empty_selection_and_an_unknown_count_give_nothing() {
        assert_eq!(collect_picked(None), Picked::default(), "a cancel");
        assert_eq!(collect_picked(Some(&Items(Some(0), vec![]))), Picked::default(), "an empty selection");
        assert_eq!(collect_picked(Some(&Items(None, vec![Some(r"C:\a.txt")]))), Picked::default(), "no count");
    }

    #[test]
    fn the_same_path_twice_is_taken_once() {
        let items = Items(Some(3), vec![Some(r"C:\Docs\a.txt"), Some(r"c:\docs\A.TXT"), Some(r"C:\Docs\b.txt")]);
        assert_eq!(collect_picked(Some(&items)), picked(&[r"C:\Docs\a.txt", r"C:\Docs\b.txt"], 0));
    }

    #[test]
    fn a_count_larger_than_the_items_given_counts_the_rest_as_unreadable() {
        let items = Items(Some(2), vec![Some(r"C:\a.txt")]);
        assert_eq!(collect_picked(Some(&items)), picked(&[r"C:\a.txt"], 1));
    }
}
