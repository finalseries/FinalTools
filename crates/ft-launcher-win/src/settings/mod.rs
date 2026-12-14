//! 04-preferences' settings window (REQ-402 to REQ-406): an ordinary top-level window with a list of pages beside
//! the page shown. It opens from the 设置 action while the input window still shows, takes the foreground, and only
//! then lets the input window hide. One window at a time; closing destroys it.
//!
//! A value changes one field at a time. A choice or a check box makes its change at once; a number field's text
//! becomes a change at Enter, when the field loses the focus, at a page switch and at close. Each change waits in
//! `PENDING`, in the order the user made it, until the hub (the app's [`Hooks::run`]) resolves it over the values in
//! effect then. While a field has typed text or a waiting change, a refresh from outside leaves it alone.
//!
//! The window's state lives in `Cell`s that are copied out and written back, never borrowed across a call that can
//! send a message, so every message that arrives inside one of its own calls finds the state free. `PENDING` is a
//! `RefCell` borrowed only for pure work.

pub mod appearance;
mod controls;
pub mod general;
mod launcher;
pub mod layout;
pub mod page;

use std::cell::{Cell, RefCell};

use ft_launcher_core::settings::Settings;
use ft_prefs_core::fields::{self, LauncherField, LimitField, Pending};
use windows::core::{w, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, EndPaint, FillRect, GetMonitorInfoW, GetObjectW, MapWindowPoints, MonitorFromWindow, HGDIOBJ, LOGFONTW,
    InvalidateRect, RedrawWindow, SetBkColor, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, HBRUSH, HDC, HFONT,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, PAINTSTRUCT, RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{SetScrollInfo, DRAWITEMSTRUCT, EM_SETSEL, MEASUREITEMSTRUCT, ODT_BUTTON};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, GetKeyState, SetFocus, VK_ESCAPE, VK_LBUTTON, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::render::FONT;
use crate::theme::{Palette, Rgb};
use crate::tool::{after_hide, check, Lost, Started};
use crate::util::{guarded, log};

pub use fields::{Change, Done};
pub use appearance::{AppearanceDone, AppearanceEdit, AppearanceHooks, AppearanceNow};
pub use general::{GeneralDone, GeneralEdit, GeneralHooks, GeneralNow};
pub use page::{Current, PageId};
use launcher::Reason;
use page::Page;

/// The window's class; the desktop tests find it by this name in the launcher's process.
pub const CLASS: &str = "FinalTools.Settings";
/// The child that holds one page and scrolls.
const HOST_CLASS: &str = "FinalTools.SettingsPage";
const TITLE: &str = "FinalTools 设置";
/// Posted when a number field loses the focus: the hub runs at the next turn of a message loop, never inside the
/// call that moved the focus.
const WM_SETTINGS_COMMIT: u32 = WM_APP + 21;
const ID_PAGES: u16 = 100;
const FONT_DIP: i32 = 15;
const PAGE_ROW_DIP: i32 = 28;
const CHOICE_ROW_DIP: i32 = 24;
const ROW_PAD_DIP: i32 = 8;
const WHEEL_DIP: i32 = 48;

/// How the window is reached.
pub enum Entry {
    /// The 设置 action, run from the input window, which holds the foreground.
    Action { launcher: HWND },
    /// The tray menu's 设置 (04's REQ-411): no foreground precondition, no focus check after; `Up` unless the window
    /// could not be made.
    Tray { launcher: HWND },
}

/// What the window needs from the app.
#[derive(Clone, Copy)]
pub struct Hooks {
    /// The hub: runs the waiting changes in order ([`run_queue`]).
    pub run: fn(),
    /// The values the pages show now; `None` if the app state is in use.
    pub current: fn() -> Option<Current>,
}

/// Where the window opens and how it looks.
#[derive(Clone, Copy)]
pub struct Look {
    pub palette: Palette,
    pub work: RECT,
    pub dpi: u32,
}

impl Look {
    /// The work area and DPI of the monitor `from` is on.
    pub fn at(from: HWND, palette: Palette) -> Option<Look> {
        let (work, dpi) = monitor_of(from)?;
        Some(Look { palette, work, dpi })
    }
}

/// The window, copied out of its cell for each use.
#[derive(Clone, Copy)]
struct Window {
    hwnd: HWND,
    pages: HWND,
    host: HWND,
    page: Page,
    font: HFONT,
    brush: HBRUSH,
    palette: Palette,
    dpi: u32,
    scroll: i32,
    content: i32,
    /// The control that had the focus when the window was last deactivated.
    focus: HWND,
}

thread_local! {
    static SLOT: Cell<Option<Window>> = const { Cell::new(None) };
    /// Set for the whole of an open: the window then counts as one of ours (D9).
    static OPENING: Cell<bool> = const { Cell::new(false) };
    static PENDING: RefCell<Pending> = RefCell::new(Pending::default());
    /// The values the pages last took from outside, to tell which fields a refresh changes.
    static SHOWN: RefCell<Option<Current>> = const { RefCell::new(None) };
    static HOOKS: Cell<Option<Hooks>> = const { Cell::new(None) };
    /// Set once the window is going: a focus change destruction causes is not a commit.
    static CLOSING: Cell<bool> = const { Cell::new(false) };
    static RUNNING: Cell<bool> = const { Cell::new(false) };
    /// The fields a hub run refused, with the reason shown, since a close or a page switch was asked.
    static REFUSED: RefCell<Vec<LauncherField>> = const { RefCell::new(Vec::new()) };
    /// A close asked while a hub run was under way: the run closes the window when it ends.
    static CLOSE_WAITS: Cell<bool> = const { Cell::new(false) };
    static LOST: Cell<Lost> = const { Cell::new(Lost::Nothing) };
    /// Which of the two classes, the window's and the page host's, are registered.
    static REGISTERED: Cell<[bool; 2]> = const { Cell::new([false, false]) };
    #[cfg(feature = "desktop-tests")]
    static DPI_RECT: Cell<Option<RECT>> = const { Cell::new(None) };
    /// The 常规 page's hooks, installed once by the app; without them the page is not listed.
    static GENERAL: Cell<Option<GeneralHooks>> = const { Cell::new(None) };
    /// The values the 常规 page last took from the app: what a click is applied against.
    static SHOWN_GENERAL: RefCell<Option<GeneralNow>> = const { RefCell::new(None) };
    /// The 外观 page's hooks, installed once by the app; without them the page is not listed.
    static APPEARANCE: Cell<Option<AppearanceHooks>> = const { Cell::new(None) };
    /// The values the 外观 page last took from the app: what an edit is applied against.
    static SHOWN_APPEARANCE: Cell<Option<AppearanceNow>> = const { Cell::new(None) };
    /// The typed edit of 自定义颜色 (S5, S6): its base pair and cut marker while text is typed and not committed;
    /// ended by a commit, a refusal, Esc, a page switch, a close or the window's destruction.
    static APPEARANCE_TYPED: Cell<appearance::TypedEdit> = const { Cell::new(appearance::TypedEdit::new()) };
    /// R11: the commit made by this close or page switch refused the typed colour. Cleared at the top of
    /// `close_asked` and `switch_to`, as `REFUSED` is; a reason line on show (a `Stale` line included) holds nothing.
    static APPEARANCE_REFUSED: Cell<bool> = const { Cell::new(false) };
    /// R12: the last custom colour of this opening of the window, which the 自定义 row commits; cleared when the
    /// window is destroyed.
    static LAST_CUSTOM: Cell<Option<Rgb>> = const { Cell::new(None) };
    /// R1: high contrast as the app resolved it, for the title bar; `false` until the app says otherwise.
    static HIGH_CONTRAST: Cell<bool> = const { Cell::new(false) };
}

#[cfg(feature = "desktop-tests")]
thread_local! {
    /// R18: advanced each time `close_asked` returns, so a test knows its close was handled.
    static CLOSE_SEQ: Cell<u64> = const { Cell::new(0) };
}

/// Test builds only (R18): one more close handled.
fn close_handled() {
    #[cfg(feature = "desktop-tests")]
    CLOSE_SEQ.with(|c| c.set(c.get() + 1));
}

/// Installs the 常规 page's hooks; from then on the window lists 常规 first. Called once, before the message loop.
pub fn install_general(hooks: GeneralHooks) {
    GENERAL.with(|g| g.set(Some(hooks)));
}

fn general_now() -> Option<GeneralNow> {
    GENERAL.with(|g| g.get()).and_then(|h| (h.current)())
}

/// The pages the window lists: 输入窗, with 常规 and 外观 each when the app installed its hooks (the window's own
/// tests install none and see 输入窗 alone).
pub fn pages_shown() -> &'static [PageId] {
    use PageId::{Appearance, General, Launcher};
    match (GENERAL.with(|g| g.get().is_some()), APPEARANCE.with(|a| a.get().is_some())) {
        (true, true) => PageId::ALL,
        (true, false) => &[General, Launcher],
        (false, true) => &[Launcher, Appearance],
        (false, false) => &[Launcher],
    }
}

/// Installs the 外观 page's hooks; from then on the window lists 外观. Called once, before the message loop.
pub fn install_appearance(hooks: AppearanceHooks) {
    APPEARANCE.with(|a| a.set(Some(hooks)));
}

fn appearance_now() -> Option<AppearanceNow> {
    APPEARANCE.with(|a| a.get()).and_then(|h| (h.current)())
}

/// The app's publish after any accepted change of what 外观 shows (an edit, a hand edit of `preferences.json`, a
/// change of the system's mode or high contrast): the page shows `now`. A refresh never overwrites typed text: the
/// field changes only while nothing is typed (R18, as PR 2's `changed`).
pub fn appearance_changed(now: &AppearanceNow) {
    SHOWN_APPEARANCE.with(|s| s.set(Some(*now)));
    let Some(w) = slot() else { return };
    // R12: a stored custom colour is this opening's last custom colour too.
    if let ft_prefs_core::prefs::Accent::Custom(c) = now.accent {
        LAST_CUSTOM.with(|l| l.set(Some(c.into())));
    }
    if let Page::Appearance(p) = w.page {
        p.refresh(now, APPEARANCE_TYPED.with(|t| t.get()).base().is_some());
    }
}

/// One edit on the 外观 page: applied by the app against the values the page showed, and the page shows the answer;
/// a stale or refused answer says why on the reason line.
fn appearance_edit(edit: AppearanceEdit) {
    let Some(shown) = SHOWN_APPEARANCE.with(|s| s.get()).or_else(appearance_now) else { return };
    let _ = appearance_apply(edit, shown.stored());
}

/// Hands one edit to the app, made on `base`, and shows the answer: the values as they stand after it, and on the
/// reason line why nothing was written. A custom colour applied becomes [`LAST_CUSTOM`]. True when it was applied.
fn appearance_apply(edit: AppearanceEdit, base: appearance::Stored) -> bool {
    let Some(hooks) = APPEARANCE.with(|a| a.get()) else { return false };
    let done = (hooks.apply)(edit, base);
    let (now, line) = match &done {
        AppearanceDone::Applied(now) => (now, None),
        AppearanceDone::Stale(now) => (now, Some(general::text::FILE_CHANGED.to_string())),
        AppearanceDone::Refused { reason, now } => (now, Some(reason.clone())),
    };
    let applied = matches!(done, AppearanceDone::Applied(_));
    if let (true, AppearanceEdit::Accent(ft_prefs_core::prefs::Accent::Custom(c))) = (applied, edit) {
        LAST_CUSTOM.with(|l| l.set(Some(c.into())));
    }
    appearance_changed(now);
    if let Some(w) = slot() {
        if let Page::Appearance(p) = w.page {
            match &line {
                Some(text) => {
                    log(&format!("settings: 外观 edit not written: {text}"));
                    p.say(text);
                    // The field and the reason under it, both in view (as a refused number field's).
                    ensure_visible(&[p.custom, p.reason]);
                }
                // The reason line speaks for the colour: a colour applied clears it, a theme leaves it.
                None if matches!(edit, AppearanceEdit::Accent(_)) => p.say(""),
                None => {}
            }
        }
    }
    applied
}

/// The field's typed text, at Enter, at the commit posted when it loses the focus, at a page switch, a list choice,
/// 选择颜色… and close; nothing when no text was typed (R12). The decision is [`appearance::commit`]'s: a colour equal
/// to the shown one stays; another colour becomes `Custom` and [`LAST_CUSTOM`]. Anything else is refused (REQ-405):
/// nothing is saved, the field shows the value in effect and the reason line says why, both scrolled into view (R11,
/// as PR 2's field); at a close or a page switch the refusal sets [`APPEARANCE_REFUSED`]. True when nothing was
/// refused.
fn appearance_commit_typed() -> bool {
    let page = slot().and_then(|w| match w.page {
        Page::Appearance(p) => Some(p),
        _ => None,
    });
    let text = page.map(|p| p.typed()).unwrap_or_default();
    let shown = SHOWN_APPEARANCE.with(|s| s.get()).or_else(appearance_now);
    let decision = APPEARANCE_TYPED.with(|t| appearance::commit(t, &text, shown.as_ref()));
    let Some(p) = page else { return true };
    match decision {
        appearance::Commit::Nothing => true,
        appearance::Commit::Refuse(reason) => {
            // REQ-405: nothing saved; the field shows the value in effect and the line says why. No user text is logged.
            log("settings: 自定义颜色 refused: not a colour");
            if let Some(now) = shown {
                p.refresh(&now, false);
            }
            p.say(&reason);
            ensure_visible(&[p.custom, p.reason]);
            false
        }
        appearance::Commit::Keep => {
            // The colour shown already, on the values the text was typed on: the preset (or the custom colour) stays.
            if let Some(now) = shown {
                p.refresh(&now, false);
            }
            p.say("");
            true
        }
        appearance::Commit::Apply(c, base) => {
            let _ = appearance_apply(AppearanceEdit::Accent(ft_prefs_core::prefs::Accent::Custom(c)), base);
            true
        }
    }
}

/// The commit posted when the field lost the focus (as PR 2's number fields): the typed text it was posted for, if
/// it still waits. While the left mouse button is down, the click that took the focus is still going on: its own
/// notification (a page, a list row, 选择颜色…) commits the text first and takes its own decision, in whichever order
/// the field's focus loss and that notification come; the button's release posts the commit again for a click that
/// has none.
fn appearance_commit_left() {
    if !APPEARANCE_TYPED.with(|t| t.get().is_left()) {
        return;
    }
    // SAFETY: a plain query of this thread's input state.
    if unsafe { GetKeyState(i32::from(VK_LBUTTON.0)) } < 0 {
        return;
    }
    let _ = appearance_commit_typed();
}

/// A row chosen in 主题模式 or 主题色: text typed in the field and not yet committed goes first, as at a page switch,
/// so the commit posted at its focus loss cannot come after this edit and undo it. A refusal holds the choice: the
/// rows show the values in effect again beside the reason, and the next choice goes through. Choosing 自定义 commits
/// the last custom colour of this opening when there is one (R12).
fn appearance_choose(edit: AppearanceEdit) {
    if !appearance_commit_typed() {
        return;
    }
    let edit = match edit {
        AppearanceEdit::Accent(ft_prefs_core::prefs::Accent::Custom(c)) => {
            AppearanceEdit::Accent(ft_prefs_core::prefs::Accent::Custom(LAST_CUSTOM.with(|l| l.get()).map_or(c, Into::into)))
        }
        e => e,
    };
    appearance_edit(edit);
}

/// Esc in the field: with typed text, the text goes and the field shows the colour in effect; the reason line stays
/// (R11, as PR 2's `revert`). Without typed text, nothing.
fn appearance_revert() {
    let typed = APPEARANCE_TYPED.with(appearance::TypedEdit::take);
    if typed.base().is_none() {
        return;
    }
    let Some(w) = slot() else { return };
    let Page::Appearance(p) = w.page else { return };
    if let Some(now) = SHOWN_APPEARANCE.with(|s| s.get()).or_else(appearance_now) {
        p.refresh(&now, false);
    }
    // SAFETY: a message to our own field.
    unsafe {
        SendMessageW(p.custom, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
    }
}

/// 选择颜色…: the colour dialog over this window, starting at the colour the field shows; OK commits the colour picked
/// against the values shown when the dialog opened. Only a change of the stored theme or accent meanwhile makes the
/// answer stale (R13); a change of the system's mode or of high contrast does not.
fn appearance_pick() {
    // Text typed and not yet committed goes first, as at a page switch.
    if !appearance_commit_typed() {
        return;
    }
    let Some(w) = slot() else { return };
    let Page::Appearance(p) = w.page else { return };
    let Some(opened) = SHOWN_APPEARANCE.with(|s| s.get()).or_else(appearance_now) else { return };
    let start = ft_prefs_core::palette::parse_colour_text(&p.typed()).unwrap_or_else(|_| opened.accent_use().chosen);
    let Some(c) = crate::dialogs::pick_colour(w.hwnd, start.into()) else {
        log("settings: the colour dialog was closed with no colour");
        return;
    };
    if slot().is_none() {
        return;
    }
    let _ = appearance_apply(AppearanceEdit::Accent(ft_prefs_core::prefs::Accent::Custom(c.into())), opened.stored());
}

/// The app's publish after any accepted change of what 常规 shows (a click, a hand edit of `preferences.json`, a
/// change the system made): the page shows `now`.
pub fn general_changed(now: &GeneralNow) {
    SHOWN_GENERAL.with(|g| *g.borrow_mut() = Some(now.clone()));
    if let Some(w) = slot() {
        w.page.refresh_general(now);
    }
}

/// A click on one of the 常规 page's switches: applied by the app against the values the page showed, after a fresh
/// read of the entry (an entry the system has switched off is refused there with its note, Q6 a), and the page shows
/// the answer.
fn general_click(edit: GeneralEdit) {
    let Some(hooks) = GENERAL.with(|g| g.get()) else { return };
    let shown = SHOWN_GENERAL.with(|g| g.borrow().clone()).or_else(|| (hooks.current)());
    let Some(shown) = shown else { return };
    let done = (hooks.apply)(edit, &shown);
    let (now, line) = match &done {
        GeneralDone::Applied(now) => (now, None),
        GeneralDone::Stale(now) => (now, Some(general::text::FILE_CHANGED.to_string())),
        GeneralDone::Refused { reason, now } => (now, Some(reason.clone())),
    };
    general_changed(now);
    if let (Some(text), Some(w)) = (line, slot()) {
        log(&format!("settings: 常规 click refused: {text}"));
        if let Page::General(p) = w.page {
            p.say(&text);
        }
    }
}

fn slot() -> Option<Window> {
    SLOT.with(|s| s.get())
}

/// Changes the window's state in its cell, only if `hwnd` is still the window there.
fn modify(hwnd: HWND, f: impl FnOnce(&mut Window)) {
    SLOT.with(|s| {
        if let Some(mut w) = s.get().filter(|w| w.hwnd == hwnd) {
            f(&mut w);
            s.set(Some(w));
        }
    });
}

fn pending<R>(f: impl FnOnce(&mut Pending) -> R) -> R {
    PENDING.with(|p| f(&mut p.borrow_mut()))
}

fn current() -> Option<Current> {
    HOOKS.with(|h| h.get()).and_then(|h| (h.current)())
}

fn run_hub() {
    if let Some(h) = HOOKS.with(|h| h.get()) {
        (h.run)();
    }
}

struct Opening;

impl Opening {
    fn enter() -> Opening {
        OPENING.with(|o| o.set(true));
        Opening
    }
}

impl Drop for Opening {
    fn drop(&mut self) {
        OPENING.with(|o| o.set(false));
    }
}

fn monitor_of(hwnd: HWND) -> Option<(RECT, u32)> {
    // SAFETY: plain queries; the structure is sized and outlives the call.
    unsafe {
        let m = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(m, &mut mi).as_bool() {
            return None;
        }
        Some((mi.rcWork, GetDpiForWindow(hwnd).max(96)))
    }
}

const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_OVERLAPPEDWINDOW.0 | WS_CLIPCHILDREN.0);
const EX_STYLE: WINDOW_EX_STYLE = WS_EX_CONTROLPARENT;

/// The window rectangle that holds client rectangle `r` at `dpi`.
fn frame(r: RECT, dpi: u32) -> RECT {
    let mut out = r;
    // SAFETY: adjusts a local rectangle.
    let _ = unsafe { AdjustWindowRectExForDpi(&mut out, STYLE, false, EX_STYLE, dpi) };
    out
}

fn make_font(dpi: u32) -> HFONT {
    // SAFETY: a font this window owns and deletes.
    unsafe {
        CreateFontW(
            -layout::scale(FONT_DIP, dpi),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            FONT,
        )
    }
}

/// Whether a background is dark: its luminance below the middle.
fn is_dark(c: Rgb) -> bool {
    299 * u32::from(c.0) + 587 * u32::from(c.1) + 114 * u32::from(c.2) < 128_000
}

/// The title bar follows the palette: dark when the background is dark and high contrast is off. R1: the bit is the
/// one the app resolved in `theme.rs` and handed over ([`palette_changed`]); with no app, as in the window's own
/// tests, it is `false`. This file reads no system state.
fn set_title_bar(hwnd: HWND, p: &Palette, high_contrast: bool) {
    let dark = BOOL::from(is_dark(p.background) && !high_contrast);
    // SAFETY: a documented attribute of our own window, from a local value.
    let _ = unsafe {
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as *const _, std::mem::size_of::<BOOL>() as u32)
    };
}

/// Registers the window's class and the page host's, each until it has been: one that failed is tried again at the
/// next open.
fn register() -> bool {
    let [top_done, host_done] = REGISTERED.with(|r| r.get());
    if top_done && host_done {
        return true;
    }
    // SAFETY: registering classes of this module for this thread; the strings outlive the calls.
    let done = unsafe {
        let Ok(module) = GetModuleHandleW(None) else { return false };
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let top = HSTRING::from(CLASS);
        // The program's own icon, drawn once at the program's start (04's REQ-411), the small one too, so the class
        // makes no copy of its own (K-431's object counts). When the pair was not made (a test with no program start),
        // the system's shared icons as before, with the small one given, for the same reason.
        let (icon, icon_small) = crate::tray_icon::made().unwrap_or_else(|| {
            (
                LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
                LoadImageW(None, IDI_APPLICATION, IMAGE_ICON, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), LR_SHARED)
                    .map(|h| HICON(h.0))
                    .unwrap_or_default(),
            )
        });
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(settings_proc),
            hInstance: module.into(),
            hCursor: cursor,
            hIcon: icon,
            hIconSm: icon_small,
            lpszClassName: PCWSTR(top.as_ptr()),
            ..Default::default()
        };
        let host = HSTRING::from(HOST_CLASS);
        let hc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(host_proc),
            hInstance: module.into(),
            hCursor: cursor,
            lpszClassName: PCWSTR(host.as_ptr()),
            ..Default::default()
        };
        [top_done || RegisterClassExW(&wc) != 0, host_done || RegisterClassExW(&hc) != 0]
    };
    REGISTERED.with(|r| r.set(done));
    done == [true, true]
}

/// Opens the window, or brings the open one forward, while `entry`'s window holds the foreground. `opened` runs
/// once the window holds the foreground and the focus. A first open that does not come up destroys its window.
pub fn open(entry: Entry, page: Option<PageId>, look: Look, hooks: Hooks, opened: impl FnOnce()) -> Started {
    let launcher = match entry {
        Entry::Action { launcher } => launcher,
        Entry::Tray { .. } => return open_from_tray(page, look, hooks),
    };
    // SAFETY: a plain query.
    if unsafe { GetForegroundWindow() } != launcher {
        return Started::WentElsewhere;
    }
    let _opening = Opening::enter();
    LOST.with(|l| l.set(Lost::Nothing));
    if let Some(w) = slot() {
        // SAFETY: a plain query.
        if unsafe { IsWindow(Some(w.hwnd)).as_bool() } {
            return bring_forward(w, page, opened);
        }
        SLOT.with(|s| s.set(None));
    }
    let w = match start_inner(page, look, hooks) {
        Ok(w) => w,
        Err(s) => return s,
    };
    let focus = w.page.first_focus();
    if let Err(s) = check(w.hwnd, focus, LOST.with(|l| l.get())) {
        destroy_now();
        return s;
    }
    opened();
    finish_first_open(check(w.hwnd, focus, LOST.with(|l| l.get())))
}

/// The tray menu's 设置 (04's REQ-411): the input window is hidden already, so there is no foreground precondition and
/// no check after. An existing window is restored, given the foreground and switched to the asked page; a new one is
/// made through [`start_inner`]. `Up` unless the window could not be made.
fn open_from_tray(page: Option<PageId>, look: Look, hooks: Hooks) -> Started {
    let _opening = Opening::enter();
    LOST.with(|l| l.set(Lost::Nothing));
    if let Some(w) = slot() {
        // SAFETY: plain queries, then restoring and activating our own window.
        unsafe {
            if IsWindow(Some(w.hwnd)).as_bool() {
                if IsIconic(w.hwnd).as_bool() {
                    let _ = ShowWindow(w.hwnd, SW_RESTORE);
                }
                let _ = SetForegroundWindow(w.hwnd);
                if let Some(id) = page {
                    if id != w.page.id() {
                        switch_to(id);
                    }
                }
                return Started::Up;
            }
        }
        SLOT.with(|s| s.set(None));
    }
    match start_inner(page, look, hooks) {
        Ok(_) => Started::Up,
        Err(s) => s,
    }
}

/// The end of a first open once `opened` ran and the launcher hid: up, or the window goes. What was lost is read
/// before the window goes, whose own destruction would otherwise record itself as the loss (sketch 1.2).
fn finish_first_open(found: Result<(), Started>) -> Started {
    match found {
        Ok(()) => Started::Up,
        Err(s) => {
            let ended = after_hide(s, LOST.with(|l| l.get()));
            destroy_now();
            ended
        }
    }
}

/// Test builds of the window itself: the end of a first open on the window [`start`] made, as [`open`] ends it when
/// its check after the hide found `found` with `lost` recorded meanwhile. The private desktop the window tests run
/// on has no foreground window, so `open` itself never gets that far there.
#[doc(hidden)]
pub fn finish_first_open_as_tested(found: Started, lost: Lost) -> Started {
    let _opening = Opening::enter();
    LOST.with(|l| l.set(lost));
    finish_first_open(if found == Started::Up { Ok(()) } else { Err(found) })
}

/// Test builds of the window itself: creates and shows the window with no entry and no foreground check, and returns
/// how its start ended. Not for the program, which opens through [`open`].
#[doc(hidden)]
pub fn start(look: Look, hooks: Hooks) -> Started {
    let _opening = Opening::enter();
    LOST.with(|l| l.set(Lost::Nothing));
    match start_inner(None, look, hooks) {
        Ok(_) => Started::Up,
        Err(s) => s,
    }
}

/// A second run: the window keeps its place and size, is restored if minimized, and comes forward; activation gives
/// the focus back to the control that last had it.
fn bring_forward(w: Window, page: Option<PageId>, opened: impl FnOnce()) -> Started {
    // SAFETY: restoring and activating our own window.
    unsafe {
        if IsIconic(w.hwnd).as_bool() {
            let _ = ShowWindow(w.hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(w.hwnd);
    }
    if let Some(id) = page {
        if id != w.page.id() {
            switch_to(id);
        }
    }
    let focus = slot().map_or(HWND::default(), |w| focus_target(&w));
    if let Err(s) = check(w.hwnd, focus, LOST.with(|l| l.get())) {
        return s;
    }
    opened();
    if let Err(s) = check(w.hwnd, focus, LOST.with(|l| l.get())) {
        return after_hide(s, LOST.with(|l| l.get()));
    }
    Started::Up
}

/// Creates the window on the look's monitor, shows it, gives it the foreground and the focus.
fn start_inner(page: Option<PageId>, look: Look, hooks: Hooks) -> Result<Window, Started> {
    let refused = Started::Failed(ft_actions_core::action::Failure::Refused);
    if !register() {
        return Err(refused);
    }
    HOOKS.with(|h| h.set(Some(hooks)));
    let Some(now) = (hooks.current)() else { return Err(refused) };
    CLOSING.with(|c| c.set(false));
    CLOSE_WAITS.with(|c| c.set(false));
    REFUSED.with(|r| r.borrow_mut().clear());
    pending(|p| *p = Pending::default());
    let general = general_now();
    let appearance = appearance_now();
    let w = create(page.unwrap_or(pages_shown()[0]), look, &now, general.as_ref(), appearance.as_ref()).ok_or(refused)?;
    SHOWN.with(|s| *s.borrow_mut() = Some(now));
    SHOWN_GENERAL.with(|s| *s.borrow_mut() = general);
    SHOWN_APPEARANCE.with(|s| s.set(appearance));
    let _ = APPEARANCE_TYPED.with(appearance::TypedEdit::take);
    APPEARANCE_REFUSED.with(|r| r.set(false));
    LAST_CUSTOM.with(|l| {
        l.set(match appearance.map(|a| a.accent) {
            Some(ft_prefs_core::prefs::Accent::Custom(c)) => Some(c.into()),
            _ => None,
        })
    });
    SLOT.with(|s| s.set(Some(w)));
    layout_all(w.hwnd);
    // SAFETY: showing, activating and focusing our own window.
    unsafe {
        let _ = ShowWindow(w.hwnd, SW_SHOW);
        let _ = SetForegroundWindow(w.hwnd);
        let _ = SetFocus(Some(w.page.first_focus()));
    }
    Ok(w)
}

/// Creates the window, the page list, the page host and the page, hidden. A partial creation is destroyed.
fn create(id: PageId, look: Look, now: &Current, general: Option<&GeneralNow>, appearance: Option<&AppearanceNow>) -> Option<Window> {
    let r = layout::place(look.work, look.dpi, |c| frame(c, look.dpi));
    // SAFETY: creating our own windows; a failure destroys what was made.
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        let hwnd = CreateWindowExW(
            EX_STYLE,
            &HSTRING::from(CLASS),
            &HSTRING::from(TITLE),
            STYLE,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            None,
            None,
            Some(module.into()),
            None,
        )
        .ok()?;
        let made = (|| {
            let titles: Vec<&str> = pages_shown().iter().map(|p| p.title()).collect();
            let pages = controls::choice_list(hwnd, &titles, ID_PAGES)?;
            let host = CreateWindowExW(
                WS_EX_CONTROLPARENT,
                &HSTRING::from(HOST_CLASS),
                w!(""),
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_VSCROLL,
                0,
                0,
                0,
                0,
                Some(hwnd),
                None,
                Some(module.into()),
                None,
            )
            .ok()?;
            let page = Page::create(id, host, now, general, appearance)?;
            Some((pages, host, page))
        })();
        let Some((pages, host, page)) = made else {
            CLOSING.with(|c| c.set(true));
            let _ = DestroyWindow(hwnd);
            return None;
        };
        // The window's own DPI: on the look's monitor it is the look's.
        let dpi = GetDpiForWindow(hwnd).max(96);
        let font = make_font(dpi);
        let brush = CreateSolidBrush(look.palette.background.colorref());
        let w = Window { hwnd, pages, host, page, font, brush, palette: look.palette, dpi, scroll: 0, content: 0, focus: page.first_focus() };
        apply_font(&w);
        controls::select_row(pages, pages_shown().iter().position(|p| *p == id));
        set_title_bar(hwnd, &look.palette, HIGH_CONTRAST.with(|h| h.get()));
        Some(w)
    }
}

fn apply_font(w: &Window) {
    controls::set_font(w.pages, w.font);
    controls::set_row_height(w.pages, layout::scale(PAGE_ROW_DIP, w.dpi));
    w.page.set_font(w.font, w.dpi);
}

/// Places the page list and the page host in the client area, then the page.
fn layout_all(hwnd: HWND) {
    let Some(w) = slot().filter(|w| w.hwnd == hwnd) else { return };
    let mut c = RECT::default();
    // SAFETY: plain queries and moves of our own windows.
    unsafe {
        let _ = GetClientRect(hwnd, &mut c);
        let a = layout::areas(c.right, c.bottom, w.dpi);
        let l = a.list;
        let _ = SetWindowPos(w.pages, None, l.left + 1, l.top + 1, (l.right - l.left - 2).max(0), (l.bottom - l.top - 2).max(0), SWP_NOZORDER | SWP_NOACTIVATE);
        let p = a.page;
        let _ = SetWindowPos(w.host, None, p.left, p.top, p.right - p.left, p.bottom - p.top, SWP_NOZORDER | SWP_NOACTIVATE);
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
    layout_page();
}

/// Lays the page out at the host's width and scroll position, and sets the scroll bar to match.
fn layout_page() {
    let Some(w) = slot() else { return };
    let mut c = RECT::default();
    // SAFETY: a plain query.
    let _ = unsafe { GetClientRect(w.host, &mut c) };
    let mut content = w.page.layout(w.dpi, c.right, w.scroll);
    let most = (content - c.bottom).max(0);
    let scroll = w.scroll.clamp(0, most);
    if scroll != w.scroll {
        content = w.page.layout(w.dpi, c.right, scroll);
    }
    modify(w.hwnd, |s| {
        s.scroll = scroll;
        s.content = content;
    });
    let si = SCROLLINFO {
        cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
        fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
        nMin: 0,
        nMax: (content - 1).max(0),
        nPage: c.bottom.max(0) as u32,
        nPos: scroll,
        nTrackPos: 0,
    };
    // SAFETY: our own window's scroll bar; a change of the bar's visibility sizes the host, which lays out again.
    unsafe {
        SetScrollInfo(w.host, SB_VERT, &si, true);
        let _ = InvalidateRect(Some(w.host), None, true);
    }
}

fn scroll_to(y: i32) {
    let Some(w) = slot() else { return };
    modify(w.hwnd, |s| s.scroll = y.max(0));
    layout_page();
}

/// Scrolls the page so controls `ctls`, from the top one to the bottom one, are in view; if they are taller than the
/// page, their top is.
fn ensure_visible(ctls: &[HWND]) {
    let Some(w) = slot() else { return };
    let (mut top, mut bottom) = (i32::MAX, i32::MIN);
    let mut c = RECT::default();
    // SAFETY: plain queries on our own windows.
    unsafe {
        for ctl in ctls {
            let mut r = RECT::default();
            if !IsChild(w.host, *ctl).as_bool() || GetWindowRect(*ctl, &mut r).is_err() {
                continue;
            }
            let mut pts = [POINT { x: r.left, y: r.top }, POINT { x: r.right, y: r.bottom }];
            MapWindowPoints(None, Some(w.host), &mut pts);
            top = top.min(pts[0].y);
            bottom = bottom.max(pts[1].y);
        }
        if top > bottom {
            return;
        }
        let _ = GetClientRect(w.host, &mut c);
    }
    let m = layout::scale(layout::INSET_DIP, w.dpi);
    if top < m {
        scroll_to(w.scroll + top - m);
    } else if bottom > c.bottom - m {
        scroll_to(w.scroll + (bottom - c.bottom + m).min(top - m));
    }
}

/// The control with the focus now, kept so activation gives it back: at a minimize the focus is gone before the
/// window hears it is inactive.
fn remember_focus(ctl: HWND) {
    if let Some(w) = slot() {
        modify(w.hwnd, |s| s.focus = ctl);
    }
}

/// The control the focus goes to on activation: the one that had it, or the page's first.
fn focus_target(w: &Window) -> HWND {
    // SAFETY: plain queries.
    let alive = unsafe { IsWindow(Some(w.focus)).as_bool() && IsChild(w.hwnd, w.focus).as_bool() };
    if alive {
        w.focus
    } else {
        w.page.first_focus()
    }
}

/// Destroys the window now, as the end of a start that did not come up or the exit.
fn destroy_now() {
    CLOSING.with(|c| c.set(true));
    if let Some(w) = slot() {
        // SAFETY: destroying our own window.
        unsafe {
            let _ = DestroyWindow(w.hwnd);
        }
    }
}

fn post_commit(hwnd: HWND) {
    // SAFETY: posting to our own window.
    if let Err(e) = unsafe { PostMessageW(Some(hwnd), WM_SETTINGS_COMMIT, WPARAM(0), LPARAM(0)) } {
        log(&format!("settings: a commit could not be posted ({})", e.code().0));
    }
}

/// The window's keys, before the message is translated: Enter in a number field commits it and selects its text;
/// Esc in a number field with typed text puts the value in effect back; neither does anything elsewhere. The rest go
/// through the dialog manager, so Tab and the arrows move as the controls say. Only messages for the window or its
/// controls are taken.
pub fn pre_translate(msg: &MSG) -> bool {
    let Some(w) = slot() else { return false };
    // SAFETY: plain queries on our own window.
    let mine = msg.hwnd == w.hwnd || unsafe { IsChild(w.hwnd, msg.hwnd).as_bool() };
    if !mine {
        return false;
    }
    // The release of the click that took the focus from 自定义颜色 posts its commit again, for a click whose control
    // had nothing to commit it (see `appearance_commit_left`).
    if matches!(msg.message, WM_LBUTTONUP | WM_NCLBUTTONUP) && APPEARANCE_TYPED.with(|t| t.get().is_left()) {
        post_commit(w.hwnd);
    }
    if let Page::Appearance(p) = w.page {
        if msg.message == WM_KEYDOWN && msg.hwnd == p.custom && msg.wParam.0 == usize::from(VK_RETURN.0) {
            let _ = appearance_commit_typed();
            return true;
        }
        if msg.message == WM_KEYDOWN && msg.hwnd == p.custom && msg.wParam.0 == usize::from(VK_ESCAPE.0) {
            appearance_revert();
            return true;
        }
        if msg.message == WM_KEYDOWN && msg.hwnd == p.pick && msg.wParam.0 == usize::from(VK_RETURN.0) {
            appearance_pick();
            return true;
        }
    }
    if msg.message == WM_KEYDOWN && msg.wParam.0 == usize::from(VK_RETURN.0) {
        if let Some(f) = w.page.number_field(msg.hwnd) {
            pending(|p| p.left());
            run_hub();
            // SAFETY: a message to our own field.
            unsafe {
                SendMessageW(w.page.field_control(f), EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
            }
        }
        return true;
    }
    if msg.message == WM_KEYDOWN && msg.wParam.0 == usize::from(VK_ESCAPE.0) {
        if let Some(f) = w.page.number_field(msg.hwnd) {
            revert(f);
        }
        return true;
    }
    // SAFETY: the dialog manager on our own window with a message of this thread.
    unsafe { IsDialogMessageW(w.hwnd, msg).as_bool() }
}

/// Esc in number field `f`: its typed text goes, and it shows the value in effect unless a change of it still waits.
fn revert(f: LimitField) {
    let reverted = pending(|p| if p.typed.as_ref().is_some_and(|t| t.field == f) { p.revert() } else { None });
    if reverted.is_none() || pending(|p| p.protects(f.field())) {
        return;
    }
    if let (Some(w), Some(now)) = (slot(), current()) {
        w.page.show(f.field(), &now, Reason::Keep);
        // SAFETY: a message to our own field.
        unsafe {
            SendMessageW(w.page.field_control(f), EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
    }
}

/// The hub's side of the waiting changes: the front change, which stays queued (and its field protected) until
/// [`finish_front`].
pub fn front_change() -> Option<Change> {
    pending(|p| p.front().cloned())
}

/// Pops the front change. The field shows the value in effect, and its reason line the refusal or nothing, only if
/// no text typed since and no later change of it waits.
pub fn finish_front(done: Done) {
    let popped = pending(|p| {
        let field = p.front().map(Change::field)?;
        Some((field, p.pop_front()?))
    });
    let Some((field, may_write)) = popped else { return };
    if !may_write {
        return;
    }
    let (Some(w), Some(now)) = (slot(), current()) else { return };
    match &done {
        Done::Refused { text, .. } => {
            w.page.show(field, &now, Reason::Say(text));
            REFUSED.with(|r| r.borrow_mut().push(field));
            // REQ-405: the field and the reason beside it, both in view.
            ensure_visible(&[w.page.control(field), w.page.reason_line(field)]);
        }
        Done::Applied | Done::Unchanged => w.page.show(field, &now, Reason::Clear),
    }
}

/// Whether a value refused since the close or the page switch was asked still shows its reason: a later commit of
/// the same field, or a change of it from outside, has cleared it otherwise.
fn refusal_shown() -> bool {
    let Some(w) = slot() else { return false };
    let refused = REFUSED.with(|r| r.borrow().clone());
    refused.iter().any(|f| w.page.shows_reason(*f)) || APPEARANCE_REFUSED.with(|r| r.get())
}

/// The hub: the waiting changes in order, front first, each resolved over the values in effect when its turn comes.
/// `drain` takes what arrived from outside first; `settings` reads the values in effect (`None` if the app state is
/// in use: the change then stays queued and protected); `apply` makes a value the one in effect and asks its one
/// save. A run inside a run returns at once: the outer run takes the new change at its next turn.
pub fn run_queue(mut drain: impl FnMut(), mut settings: impl FnMut() -> Option<Settings>, mut apply: impl FnMut(Settings)) {
    if RUNNING.with(|r| r.replace(true)) {
        return;
    }
    struct Ran;
    impl Drop for Ran {
        fn drop(&mut self) {
            RUNNING.with(|r| r.set(false));
        }
    }
    let _ran = Ran;
    loop {
        drain();
        let Some(change) = front_change() else { break };
        let Some(now) = settings() else {
            log("settings: a change waits; the app state is in use");
            break;
        };
        let (done, next) = fields::decide(&change, &now);
        if let Some(next) = next {
            apply(next);
        }
        finish_front(done);
    }
    if CLOSE_WAITS.with(|c| c.replace(false)) {
        if let Some(w) = slot() {
            close_if_done(w.hwnd);
        }
    }
}

/// The window or one of its controls.
pub fn holds(hwnd: HWND) -> bool {
    let Some(w) = slot() else { return false };
    // SAFETY: a plain query.
    !hwnd.is_invalid() && (hwnd == w.hwnd || unsafe { IsChild(w.hwnd, hwnd).as_bool() })
}

/// [`holds`] once the window is up: false for the whole of an open (D9). Reads cells, never borrows.
pub fn is_other(hwnd: HWND) -> bool {
    !OPENING.with(|o| o.get()) && holds(hwnd)
}

/// The values in effect changed (a commit, a hand edit): every field with no typed text and no waiting change shows
/// them, and every field whose value changed loses its reason, its typed text kept.
pub fn changed(now: &Current) {
    let Some(w) = slot() else { return };
    let before = SHOWN.with(|s| s.borrow_mut().replace(now.clone()));
    let Some(before) = before else { return };
    w.page.refresh(&before, now, |f| pending(|p| p.protects(f)));
}

/// The palette changed: the window repaints in it, title bar included. `high_contrast` is the app's resolved bit
/// (R1); it is kept for the next window's title bar too.
pub fn palette_changed(p: Palette, high_contrast: bool) {
    HIGH_CONTRAST.with(|h| h.set(high_contrast));
    let Some(w) = slot() else { return };
    // SAFETY: a brush this window owns; the old one is deleted once the new one is in place.
    let brush = unsafe { CreateSolidBrush(p.background.colorref()) };
    modify(w.hwnd, |s| {
        s.palette = p;
        s.brush = brush;
    });
    // SAFETY: deleting the brush no longer in use, and repainting our own window.
    unsafe {
        let _ = DeleteObject(w.brush.into());
        set_title_bar(w.hwnd, &p, high_contrast);
        let _ = RedrawWindow(Some(w.hwnd), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME);
    }
}

/// At exit: the window goes. Text typed and not committed is dropped, with one log line.
pub fn close_exit() {
    destroy_now();
}

/// A close (the close button, Alt+F4, the test seam): the typed text becomes a change and the hub runs; a refusal or
/// a change still waiting keeps the window open, with the reason beside the field. A close that comes inside a hub
/// run (a message one of its calls dispatched) is carried out by that run when it ends.
fn close_asked(hwnd: HWND) {
    REFUSED.with(|r| r.borrow_mut().clear());
    APPEARANCE_REFUSED.with(|r| r.set(!appearance_commit_typed()));
    pending(|p| p.left());
    if RUNNING.with(|r| r.get()) {
        CLOSE_WAITS.with(|c| c.set(true));
        close_handled();
        return;
    }
    run_hub();
    close_if_done(hwnd);
    close_handled();
}

/// Closes the window unless a refusal shows or a change still waits.
fn close_if_done(hwnd: HWND) {
    if refusal_shown() || !pending(|p| p.is_empty()) {
        return;
    }
    CLOSING.with(|c| c.set(true));
    // SAFETY: destroying our own window.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

/// Shows page `id`, once the waiting changes ran with no refusal and none waits. Otherwise the list selects the
/// shown page again.
fn switch_to(id: PageId) {
    REFUSED.with(|r| r.borrow_mut().clear());
    APPEARANCE_REFUSED.with(|r| r.set(!appearance_commit_typed()));
    pending(|p| p.left());
    run_hub();
    let Some(w) = slot() else { return };
    let row = |p: PageId| pages_shown().iter().position(|q| *q == p);
    let now = current();
    let (Some(now), false, true) = (now, refusal_shown(), pending(|p| p.is_empty())) else {
        controls::select_row(w.pages, row(w.page.id()));
        return;
    };
    // The 常规 page is read again on entering it (REQ-410).
    let general = general_now();
    let appearance = appearance_now();
    w.page.destroy();
    let page = match Page::create(id, w.host, &now, general.as_ref(), appearance.as_ref()) {
        Some(p) => p,
        None => {
            log("settings: a page could not be created");
            match Page::create(w.page.id(), w.host, &now, general.as_ref(), appearance.as_ref()) {
                Some(p) => p,
                None => return,
            }
        }
    };
    modify(w.hwnd, |s| {
        s.page = page;
        s.scroll = 0;
        s.focus = page.first_focus();
    });
    page.set_font(w.font, w.dpi);
    controls::select_row(w.pages, row(page.id()));
    SHOWN.with(|s| *s.borrow_mut() = Some(now));
    SHOWN_GENERAL.with(|s| *s.borrow_mut() = general);
    SHOWN_APPEARANCE.with(|s| s.set(appearance));
    let _ = APPEARANCE_TYPED.with(appearance::TypedEdit::take);
    layout_page();
}

fn names(fields: &[LauncherField]) -> String {
    fields.iter().map(|f| format!("{f:?}")).collect::<Vec<_>>().join(", ")
}

/// R5: the exit diagnostic's names: the 输入窗 fields left, then `CustomColour` when 自定义颜色 holds typed text.
/// Names only, never the text; empty when nothing is left.
fn names_left(fields: &[LauncherField], custom_typed: bool) -> String {
    let mut out = names(fields);
    if custom_typed {
        if !out.is_empty() {
            out.push_str(", ");
        }
        out.push_str("CustomColour");
    }
    out
}

/// What a control's notification asks of the waiting changes.
fn on_command(id: u16, code: u32, ctl: HWND) {
    if matches!(code, EN_SETFOCUS | LBN_SETFOCUS | BN_SETFOCUS) {
        ensure_visible(&[ctl]);
        remember_focus(ctl);
    }
    if CLOSING.with(|c| c.get()) {
        return;
    }
    let Some(w) = slot() else { return };
    if let Some(edit) = w.page.general_command(id, code) {
        general_click(edit);
        return;
    }
    if let Some(now) = SHOWN_APPEARANCE.with(|s| s.get()) {
        match w.page.appearance_command(id, code, &now) {
            None | Some(appearance::AppearanceSaid::Nothing) => {}
            Some(appearance::AppearanceSaid::Edit(e)) => return appearance_choose(e),
            Some(appearance::AppearanceSaid::Typed) => {
                return APPEARANCE_TYPED.with(|t| {
                    let mut e = t.get();
                    e.typed(&now);
                    t.set(e);
                })
            }
            Some(appearance::AppearanceSaid::Cut) => {
                return APPEARANCE_TYPED.with(|t| {
                    let mut e = t.get();
                    e.cut();
                    t.set(e);
                })
            }
            Some(appearance::AppearanceSaid::Left) => {
                // As PR 2's `launcher::Said::Left`: the text is marked and its commit posted.
                if APPEARANCE_TYPED.with(|t| {
                    let mut e = t.get();
                    let left = e.leave();
                    t.set(e);
                    left
                }) {
                    post_commit(w.hwnd);
                }
                return;
            }
            Some(appearance::AppearanceSaid::Pick) => return appearance_pick(),
        }
    }
    match w.page.command(id, code) {
        launcher::Said::Nothing => {}
        launcher::Said::Typed(f) => {
            let text = w.page.text(f);
            pending(|p| p.user_text(f, &text));
        }
        launcher::Said::Cut(f) => pending(|p| p.cut(f)),
        launcher::Said::Left => {
            if pending(|p| p.left()) {
                post_commit(w.hwnd);
            }
        }
        launcher::Said::Picked(c) => {
            pending(|p| p.push(c));
            run_hub();
        }
    }
}

/// Text and background colours for a control's `WM_CTLCOLOR*`.
fn colour(w: &Window, hdc: HDC, ctl: HWND) -> LRESULT {
    let fore = match w.page.role(ctl) {
        launcher::Role::Text => w.palette.text,
        launcher::Role::Secondary => w.palette.secondary,
        launcher::Role::Warning => w.palette.warning,
    };
    // SAFETY: colours on the device context we were handed.
    unsafe {
        SetTextColor(hdc, fore.colorref());
        SetBkColor(hdc, w.palette.background.colorref());
    }
    LRESULT(w.brush.0 as isize)
}

fn draw_list_row(w: &Window, d: &DRAWITEMSTRUCT) {
    let text = if d.itemID == u32::MAX { String::new() } else { controls::row_text(d.hwndItem, d.itemID as usize) };
    controls::draw_row(d, &text, &w.palette, w.font, layout::scale(ROW_PAD_DIP, w.dpi));
}

fn erase(w: &Window, hwnd: HWND, hdc: HDC) -> LRESULT {
    let mut r = RECT::default();
    // SAFETY: filling our own window's client area on the device context we were handed.
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
        FillRect(hdc, &r, w.brush);
    }
    LRESULT(1)
}

/// Paints a frame one pixel outside each of `framed`, children of `hwnd`.
fn paint_frames(w: &Window, hwnd: HWND, framed: &[HWND]) {
    let mut ps = PAINTSTRUCT::default();
    // SAFETY: painting our own window between BeginPaint and EndPaint.
    unsafe {
        let hdc = BeginPaint(hwnd, &mut ps);
        for c in framed {
            let mut r = RECT::default();
            if GetWindowRect(*c, &mut r).is_err() {
                continue;
            }
            let mut pts = [POINT { x: r.left, y: r.top }, POINT { x: r.right, y: r.bottom }];
            MapWindowPoints(None, Some(hwnd), &mut pts);
            let f = RECT { left: pts[0].x - 1, top: pts[0].y - 1, right: pts[1].x + 1, bottom: pts[1].y + 1 };
            // Q2 (a): 3:1 for what identifies a control, so the frames take `secondary`, not `border`.
            controls::frame(hdc, &f, w.palette.secondary);
        }
        let _ = EndPaint(hwnd, &ps);
    }
}

fn measure(hwnd: HWND, lp: LPARAM, row_dip: i32) -> LRESULT {
    // SAFETY: the structure the list handed us for this message.
    unsafe {
        let m = &mut *(lp.0 as *mut MEASUREITEMSTRUCT);
        m.itemHeight = layout::scale(row_dip, GetDpiForWindow(hwnd).max(96)) as u32;
    }
    LRESULT(1)
}

unsafe extern "system" fn settings_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match guarded("settings message", || on_message(hwnd, msg, wp, lp)).flatten() {
        Some(r) => r,
        // SAFETY: default handling of a message for our window.
        None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match guarded("settings page message", || on_host_message(hwnd, msg, wp, lp)).flatten() {
        Some(r) => r,
        // SAFETY: default handling of a message for our window.
        None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn low(v: usize) -> u32 {
    (v & 0xFFFF) as u32
}

fn high(v: usize) -> u32 {
    ((v >> 16) & 0xFFFF) as u32
}

fn on_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    let w = slot().filter(|w| w.hwnd == hwnd);
    match msg {
        WM_COMMAND if low(wp.0) as u16 == ID_PAGES && high(wp.0) == LBN_SELCHANGE => {
            let w = w?;
            if !CLOSING.with(|c| c.get()) {
                if let Some(id) = controls::selected_row(w.pages).and_then(|r| pages_shown().get(r)) {
                    if *id != w.page.id() {
                        switch_to(*id);
                    }
                }
            }
            Some(LRESULT(0))
        }
        WM_COMMAND if lp.0 != 0 && high(wp.0) == LBN_SETFOCUS => {
            remember_focus(HWND(lp.0 as *mut _));
            None
        }
        WM_CTLCOLORLISTBOX => w.map(|w| colour(&w, HDC(wp.0 as *mut _), HWND(lp.0 as *mut _))),
        WM_MEASUREITEM => Some(measure(hwnd, lp, PAGE_ROW_DIP)),
        WM_DRAWITEM => {
            let w = w?;
            // SAFETY: the structure the list handed us for this message.
            let d = unsafe { &*(lp.0 as *const DRAWITEMSTRUCT) };
            draw_list_row(&w, d);
            Some(LRESULT(1))
        }
        WM_ERASEBKGND => w.map(|w| erase(&w, hwnd, HDC(wp.0 as *mut _))),
        WM_PAINT => {
            let w = w?;
            paint_frames(&w, hwnd, &[w.pages]);
            Some(LRESULT(0))
        }
        WM_SIZE => {
            layout_all(hwnd);
            None
        }
        WM_GETMINMAXINFO => {
            let (work, monitor_dpi) = monitor_of(hwnd)?;
            // The DPI the window holds: after `WM_DPICHANGED` the system's answer for the window can still be the
            // old one (1.5).
            let dpi = w.map_or(monitor_dpi, |w| w.dpi);
            let (x, y) = layout::min_track(work, dpi, |c| frame(c, dpi));
            // SAFETY: the structure the system handed us for this message.
            unsafe {
                let mm = &mut *(lp.0 as *mut MINMAXINFO);
                mm.ptMinTrackSize = POINT { x, y };
            }
            Some(LRESULT(0))
        }
        WM_DPICHANGED => {
            dpi_changed(hwnd, low(wp.0), lp);
            Some(LRESULT(0))
        }
        WM_MOUSEWHEEL => {
            let w = w?;
            // SAFETY: forwarding to our own page host.
            Some(unsafe { SendMessageW(w.host, msg, Some(wp), Some(lp)) })
        }
        WM_ACTIVATE => {
            let state = low(wp.0);
            if state == WA_INACTIVE {
                if OPENING.with(|o| o.get()) {
                    Lost::record(&LOST, Lost::Inactive);
                }
                // SAFETY: a plain query.
                let f = unsafe { GetFocus() };
                if w.is_some() && unsafe { IsChild(hwnd, f).as_bool() } {
                    modify(hwnd, |s| s.focus = f);
                }
                return None;
            }
            let w = w?;
            if high(wp.0) != 0 {
                return None;
            }
            // SAFETY: focusing our own control.
            unsafe {
                let _ = SetFocus(Some(focus_target(&w)));
            }
            // Back from elsewhere (Task Manager, say): the 常规 page is read again (REQ-410).
            if let Some(now) = general_now() {
                general_changed(&now);
            }
            Some(LRESULT(0))
        }
        WM_CLOSE => {
            if w.is_some() {
                close_asked(hwnd);
            }
            Some(LRESULT(0))
        }
        WM_SETTINGS_COMMIT => {
            if !CLOSING.with(|c| c.get()) {
                appearance_commit_left();
                run_hub();
            }
            Some(LRESULT(0))
        }
        WM_ENDSESSION => {
            if wp.0 != 0 {
                let left = names_left(&pending(|p| p.fields()), APPEARANCE_TYPED.with(|t| t.get().base().is_some()));
                if !left.is_empty() {
                    log(&format!("settings: not committed at close: {left}"));
                }
            }
            Some(LRESULT(0))
        }
        WM_DESTROY => {
            CLOSING.with(|c| c.set(true));
            if OPENING.with(|o| o.get()) {
                Lost::record(&LOST, Lost::Destroyed);
            }
            let typed = APPEARANCE_TYPED.with(appearance::TypedEdit::take).base().is_some();
            let left = names_left(&pending(std::mem::take).fields(), typed);
            if !left.is_empty() {
                log(&format!("settings: not committed at close: {left}"));
            }
            LAST_CUSTOM.with(|c| c.set(None));
            SHOWN.with(|s| *s.borrow_mut() = None);
            None
        }
        WM_NCDESTROY => {
            let gone = SLOT.with(|s| {
                let w = s.get().filter(|w| w.hwnd == hwnd);
                if w.is_some() {
                    s.set(None);
                }
                w
            });
            if let Some(w) = gone {
                // SAFETY: the window and its children are gone; nothing selects these any more.
                unsafe {
                    let _ = DeleteObject(w.font.into());
                    let _ = DeleteObject(w.brush.into());
                }
            }
            None
        }
        _ => None,
    }
}

/// 1.5: the suggested rectangle, a font at the new DPI, and the layout again with the scroll kept in proportion.
fn dpi_changed(hwnd: HWND, dpi: u32, lp: LPARAM) {
    let Some(w) = slot().filter(|w| w.hwnd == hwnd) else { return };
    let dpi = dpi.max(96);
    let font = make_font(dpi);
    let scroll = (i64::from(w.scroll) * i64::from(dpi) / i64::from(w.dpi.max(1))) as i32;
    modify(hwnd, |s| {
        s.font = font;
        s.dpi = dpi;
        s.scroll = scroll;
    });
    if let Some(n) = slot() {
        apply_font(&n);
    }
    // SAFETY: the rectangle the message carries, read during the message; then the old font, no longer selected.
    unsafe {
        let r = *(lp.0 as *const RECT);
        let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
        let _ = DeleteObject(w.font.into());
    }
    layout_all(hwnd);
}

fn on_host_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    let w = slot().filter(|w| w.host == hwnd);
    match msg {
        WM_COMMAND if lp.0 != 0 => {
            // An own text write reports nothing and needs no state.
            if high(wp.0) == EN_CHANGE && controls::own_text() {
                return Some(LRESULT(0));
            }
            on_command(low(wp.0) as u16, high(wp.0), HWND(lp.0 as *mut _));
            Some(LRESULT(0))
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
            w.map(|w| colour(&w, HDC(wp.0 as *mut _), HWND(lp.0 as *mut _)))
        }
        WM_MEASUREITEM => Some(measure(hwnd, lp, CHOICE_ROW_DIP)),
        WM_DRAWITEM => {
            let w = w?;
            // SAFETY: the structure the control handed us for this message.
            let d = unsafe { &*(lp.0 as *const DRAWITEMSTRUCT) };
            match w.page {
                Page::Appearance(p) if d.hwndItem == p.pick => {
                    controls::draw_button(d, appearance::text::PICK, &w.palette, w.font, w.dpi);
                }
                Page::Appearance(p) if d.hwndItem == p.accent => {
                    let now = SHOWN_APPEARANCE.with(|s| s.get());
                    let last = LAST_CUSTOM.with(|l| l.get()).map(Into::into);
                    let swatch = now.and_then(|n| appearance::swatch(d.itemID as usize, &n, last));
                    let text = if d.itemID == u32::MAX { String::new() } else { controls::row_text(d.hwndItem, d.itemID as usize) };
                    controls::draw_swatch_row(d, &text, swatch, &w.palette, w.font, layout::scale(ROW_PAD_DIP, w.dpi), w.dpi);
                }
                _ if d.CtlType == ODT_BUTTON => {
                    let text = crate::dialogs::text_of(d.hwndItem);
                    controls::draw_switch(d, &text, controls::checked(d.hwndItem), &w.palette, w.font, w.dpi);
                }
                _ => draw_list_row(&w, d),
            }
            Some(LRESULT(1))
        }
        WM_ERASEBKGND => w.map(|w| erase(&w, hwnd, HDC(wp.0 as *mut _))),
        WM_PAINT => {
            let w = w?;
            paint_frames(&w, hwnd, &w.page.framed());
            Some(LRESULT(0))
        }
        WM_SIZE => {
            if w.is_some() {
                layout_page();
            }
            None
        }
        WM_VSCROLL => {
            let w = w?;
            let mut c = RECT::default();
            // SAFETY: a plain query.
            let _ = unsafe { GetClientRect(hwnd, &mut c) };
            let line = layout::scale(CHOICE_ROW_DIP, w.dpi);
            let y = match SCROLLBAR_COMMAND(low(wp.0) as i32) {
                SB_LINEUP => w.scroll - line,
                SB_LINEDOWN => w.scroll + line,
                SB_PAGEUP => w.scroll - c.bottom,
                SB_PAGEDOWN => w.scroll + c.bottom,
                SB_TOP => 0,
                SB_BOTTOM => w.content,
                SB_THUMBTRACK | SB_THUMBPOSITION => high(wp.0) as i32,
                _ => return Some(LRESULT(0)),
            };
            scroll_to(y);
            Some(LRESULT(0))
        }
        WM_MOUSEWHEEL => {
            let w = w?;
            let delta = i32::from(high(wp.0) as u16 as i16);
            scroll_to(w.scroll - delta * layout::scale(WHEEL_DIP, w.dpi) / 120);
            Some(LRESULT(0))
        }
        _ => None,
    }
}

/// Test builds only: what the window shows, for the state file: its handle, the page, each field as shown, the
/// reason lines, the DPI and font size, the rectangle of the last DPI command, whether it is minimized, and which of
/// its controls has the focus (`none` when none of them has it).
#[cfg(feature = "desktop-tests")]
pub fn test_lines() -> String {
    let Some(s) = snapshot() else { return String::new() };
    let esc = |v: &str| v.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r");
    let mut out = String::new();
    out.push_str(&format!("settings_hwnd\t{}\n", s.hwnd.0 as usize));
    out.push_str(&format!("settings_page\t{}\n", s.page.title()));
    out.push_str(&format!("settings_position\t{}\n", s.position.map_or(-1, |r| r as i64)));
    out.push_str(&format!("settings_retention\t{}\n", s.retention.map_or(-1, |r| r as i64)));
    out.push_str(&format!("settings_search_apps\t{}\n", s.search_apps));
    out.push_str(&format!("settings_show_recents\t{}\n", s.show_recents));
    out.push_str(&format!("settings_pinned_text\t{}\n", esc(&s.pinned_text)));
    out.push_str(&format!("settings_recents_text\t{}\n", esc(&s.recents_text)));
    out.push_str(&format!("settings_refusal\t{}\t{}\n", esc(&s.reasons[0]), esc(&s.reasons[1])));
    out.push_str(&format!("settings_dpi\t{}\n", s.dpi));
    out.push_str(&format!("settings_font_px\t{}\n", s.font_px));
    if let Some(r) = DPI_RECT.with(|d| d.get()) {
        out.push_str(&format!("settings_dpi_rect\t{}\t{}\t{}\t{}\n", r.left, r.top, r.right, r.bottom));
    }
    out.push_str(&format!("settings_iconic\t{}\n", s.iconic));
    if let Some((autostart, tray)) = s.general {
        let on_off = |b: bool| if b { "on" } else { "off" };
        let (entry, approval) = match SHOWN_GENERAL.with(|g| g.borrow().clone()).map(|g| g.startup) {
            Some(Ok(st)) => match st.entry {
                Some(e) => (
                    format!("{}\t{}", if e.matches_this { "this" } else { "other" }, e.exe.display()),
                    match e.approval {
                        ft_prefs_core::startup::Approval::Absent => "absent".to_string(),
                        ft_prefs_core::startup::Approval::Enabled => "enabled".to_string(),
                        ft_prefs_core::startup::Approval::Disabled => "disabled".to_string(),
                        ft_prefs_core::startup::Approval::Unknown(b) => format!("unknown:{}", ft_prefs_core::startup::hex(&b)),
                    },
                ),
                None => ("none".to_string(), "-".to_string()),
            },
            Some(Err(e)) => ("error".to_string(), format!("{e:?}")),
            None => ("-".to_string(), "-".to_string()),
        };
        out.push_str(&format!("settings_autostart\t{}\t{entry}\t{approval}\n", on_off(autostart)));
        out.push_str(&format!("settings_tray\t{}\n", on_off(tray)));
        out.push_str(&format!("settings_general_line\t{}\n", esc(&s.general_line)));
    }
    if let Some(a) = &s.appearance {
        let row = |r: Option<usize>| r.map_or(-1, |r| r as i64);
        out.push_str(&format!("settings_theme\t{}\n", row(a.theme)));
        out.push_str(&format!("settings_accent\t{}\n", row(a.accent)));
        out.push_str(&format!("settings_custom_text\t{}\n", esc(&a.custom_text)));
        out.push_str(&format!("settings_appearance_reason\t{}\n", esc(&a.reason)));
        out.push_str(&format!("settings_appearance_note\t{}\n", esc(&a.note)));
        out.push_str(&format!("settings_high_contrast_line\t{}\n", esc(&a.high_contrast_line)));
    }
    out.push_str(&palette_line());
    out.push_str(&format!("settings_close_seq\t{}\n", CLOSE_SEQ.with(|c| c.get())));
    // SAFETY: a plain query of this thread's focus.
    let focus = unsafe { GetFocus() };
    let named = [
        (s.pages, "pages"),
        (s.position_list, "position"),
        (s.retention_list, "retention"),
        (s.search_check, "search_apps"),
        (s.recents_check, "show_recents"),
        (s.pinned_field, "pinned"),
        (s.recents_field, "recents"),
        (s.autostart_check, "autostart"),
        (s.tray_check, "tray"),
        (s.appearance.as_ref().map_or(HWND::default(), |a| a.theme_list), "theme"),
        (s.appearance.as_ref().map_or(HWND::default(), |a| a.accent_list), "accent"),
        (s.appearance.as_ref().map_or(HWND::default(), |a| a.custom_field), "custom"),
        (s.appearance.as_ref().map_or(HWND::default(), |a| a.pick_button), "pick"),
    ];
    // No focus is `none` before the comparison: a page control that does not exist is a null handle too.
    let name = if focus.is_invalid() { "none" } else { named.iter().find(|(h, _)| *h == focus).map_or("none", |(_, n)| n) };
    out.push_str(&format!("settings_focus\t{name}\n"));
    out
}

/// Test builds only: `settings_palette\t<background>\t<text>\t<mark>\t<selected background>\t<selected text>`, the
/// palette the window paints in now, each `#RRGGBB`.
#[cfg(feature = "desktop-tests")]
fn palette_line() -> String {
    let Some(w) = slot() else { return String::new() };
    let hex = |c: Rgb| format!("#{:02X}{:02X}{:02X}", c.0, c.1, c.2);
    let p = w.palette;
    format!(
        "settings_palette\t{}\t{}\t{}\t{}\t{}\n",
        hex(p.background),
        hex(p.text),
        hex(p.mark),
        hex(p.selected_background),
        hex(p.selected_text)
    )
}

/// Test builds only: what the desktop tests ask of the live window, through the launcher's own window (10.2).
#[cfg(feature = "desktop-tests")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestCommand {
    /// Gives it the foreground, as a click on it would.
    Front,
    /// Posts the minimize button's message.
    Minimize,
    /// Posts `WM_CLOSE`, so its own close runs.
    Close,
    /// Sends `WM_DPICHANGED` for this DPI, with its rectangle scaled to it.
    Dpi(u32),
    /// Does nothing: the launcher writes its state after every command, so this asks for the controls as they are.
    Query,
    /// Shows this page, if it is not the one shown, and puts the focus on its first control.
    Page(PageId),
    Unknown,
}

#[cfg(feature = "desktop-tests")]
impl TestCommand {
    /// The low word names the command; for [`TestCommand::Dpi`] the high word is the DPI, 144 if zero.
    pub fn from_wparam(wp: usize) -> TestCommand {
        match wp & 0xFFFF {
            1 => TestCommand::Front,
            2 => TestCommand::Minimize,
            3 => TestCommand::Close,
            4 => TestCommand::Dpi(match (wp >> 16) as u32 & 0xFFFF {
                0 => 144,
                d => d,
            }),
            5 => TestCommand::Query,
            6 => match pages_shown().get((wp >> 16) & 0xFFFF) {
                Some(id) => TestCommand::Page(*id),
                None => TestCommand::Unknown,
            },
            _ => TestCommand::Unknown,
        }
    }
}

/// Test builds only: carries out `c` on the live window. 1 if done (or posted), 0 otherwise.
#[cfg(feature = "desktop-tests")]
pub fn test_command(c: TestCommand) -> isize {
    if c == TestCommand::Query {
        return 1;
    }
    let Some(w) = slot() else { return 0 };
    let posted = |m: u32, wp: usize| {
        // SAFETY: posting to our own window.
        match unsafe { PostMessageW(Some(w.hwnd), m, WPARAM(wp), LPARAM(0)) } {
            Ok(()) => 1,
            Err(e) => {
                log(&format!("settings: a test command could not be posted ({})", e.code().0));
                0
            }
        }
    };
    match c {
        // SAFETY: activating our own window while one of ours is in front.
        TestCommand::Front => isize::from(unsafe { SetForegroundWindow(w.hwnd).as_bool() }),
        TestCommand::Minimize => posted(WM_SYSCOMMAND, SC_MINIMIZE as usize),
        TestCommand::Close => posted(WM_CLOSE, 0),
        TestCommand::Dpi(dpi) => {
            let mut r = RECT::default();
            // SAFETY: a plain query; the rectangle lives on this stack for the whole send.
            unsafe {
                if GetWindowRect(w.hwnd, &mut r).is_err() {
                    return 0;
                }
                let scale = |v: i32| (i64::from(v) * i64::from(dpi) / i64::from(w.dpi.max(1))) as i32;
                let rect = RECT { left: r.left, top: r.top, right: r.left + scale(r.right - r.left), bottom: r.top + scale(r.bottom - r.top) };
                let wp = (dpi as usize & 0xFFFF) | ((dpi as usize & 0xFFFF) << 16);
                SendMessageW(w.hwnd, WM_DPICHANGED, Some(WPARAM(wp)), Some(LPARAM(&rect as *const RECT as isize)));
                DPI_RECT.with(|d| d.set(Some(rect)));
            }
            1
        }
        TestCommand::Page(id) => {
            if id != w.page.id() {
                switch_to(id);
                if let Some(n) = slot() {
                    let first = n.page.first_focus();
                    // SAFETY: focusing our own control.
                    unsafe {
                        let _ = SetFocus(Some(first));
                    }
                    modify(n.hwnd, |s| s.focus = first);
                }
            }
            1
        }
        TestCommand::Query | TestCommand::Unknown => 0,
    }
}

/// What the window shows now, for tests of the window itself and the state file.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub hwnd: HWND,
    pub pages: HWND,
    pub host: HWND,
    pub page: PageId,
    /// The page's controls, in tab order after the page list: the two lists, the two check boxes, the two fields.
    pub position_list: HWND,
    pub retention_list: HWND,
    pub search_check: HWND,
    pub recents_check: HWND,
    pub pinned_field: HWND,
    pub recents_field: HWND,
    pub position: Option<usize>,
    pub retention: Option<usize>,
    pub search_apps: bool,
    pub show_recents: bool,
    pub pinned_text: String,
    pub recents_text: String,
    pub reasons: [String; 2],
    /// The 常规 page's switches, 开机启动 then 托盘图标, when it is the page shown.
    pub general: Option<(bool, bool)>,
    pub autostart_check: HWND,
    pub tray_check: HWND,
    /// The line under 开机启动.
    pub general_line: String,
    /// The 外观 page's controls and what they show, when it is the page shown.
    pub appearance: Option<AppearanceShown>,
    /// Text typed and changes waiting, by field.
    pub waiting: Vec<LauncherField>,
    pub dpi: u32,
    /// The height of the font the controls hold, read from them; 0 if they do not all hold one font.
    pub font_px: i32,
    pub scroll: i32,
    pub content: i32,
    pub iconic: bool,
}

/// The 外观 page as shown: its controls in tab order, the rows selected, the field's text and the three lines.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct AppearanceShown {
    pub theme_list: HWND,
    pub accent_list: HWND,
    pub custom_field: HWND,
    pub pick_button: HWND,
    pub theme: Option<usize>,
    pub accent: Option<usize>,
    pub custom_text: String,
    pub reason: String,
    pub note: String,
    pub high_contrast_line: String,
}

fn appearance_shown(p: &appearance::Page) -> AppearanceShown {
    AppearanceShown {
        theme_list: p.theme,
        accent_list: p.accent,
        custom_field: p.custom,
        pick_button: p.pick,
        theme: controls::selected_row(p.theme),
        accent: controls::selected_row(p.accent),
        custom_text: p.typed(),
        reason: p.reason_text(),
        note: controls::label_text(p.note),
        high_contrast_line: controls::label_text(p.high_contrast),
    }
}

/// The height in pixels of the font the window's controls hold, read from the controls; 0 unless all hold one font.
fn font_px_held(w: &Window) -> i32 {
    let mut held = vec![w.pages];
    held.extend(w.page.all());
    // SAFETY: questions to our own controls, and a read of a font they hold into a local structure.
    unsafe {
        let fonts: Vec<isize> = held.iter().map(|c| SendMessageW(*c, WM_GETFONT, None, None).0).collect();
        if fonts.is_empty() || fonts[0] == 0 || fonts.iter().any(|f| *f != fonts[0]) {
            return 0;
        }
        let mut lf = LOGFONTW::default();
        let size = std::mem::size_of::<LOGFONTW>() as i32;
        if GetObjectW(HGDIOBJ(fonts[0] as *mut _), size, Some(&mut lf as *mut LOGFONTW as *mut _)) != size {
            return 0;
        }
        lf.lfHeight.abs()
    }
}

#[doc(hidden)]
pub fn snapshot() -> Option<Snapshot> {
    let w = slot()?;
    let Page::Launcher(p) = w.page else {
        let none = HWND::default();
        let (general, autostart_check, tray_check, general_line, appearance) = match w.page {
            Page::General(g) => (Some((controls::checked(g.autostart), controls::checked(g.tray))), g.autostart, g.tray, g.line(), None),
            Page::Appearance(a) => (None, none, none, String::new(), Some(appearance_shown(&a))),
            Page::Launcher(_) => return None,
        };
        return Some(Snapshot {
            hwnd: w.hwnd,
            pages: w.pages,
            host: w.host,
            page: w.page.id(),
            position_list: HWND::default(),
            retention_list: HWND::default(),
            search_check: HWND::default(),
            recents_check: HWND::default(),
            pinned_field: HWND::default(),
            recents_field: HWND::default(),
            position: None,
            retention: None,
            search_apps: false,
            show_recents: false,
            pinned_text: String::new(),
            recents_text: String::new(),
            reasons: [String::new(), String::new()],
            general,
            autostart_check,
            tray_check,
            general_line,
            appearance,
            waiting: pending(|q| q.fields()),
            dpi: w.dpi,
            font_px: font_px_held(&w),
            scroll: w.scroll,
            content: w.content,
            // SAFETY: a plain query.
            iconic: unsafe { IsIconic(w.hwnd).as_bool() },
        });
    };
    Some(Snapshot {
        hwnd: w.hwnd,
        pages: w.pages,
        host: w.host,
        page: w.page.id(),
        position_list: p.position,
        retention_list: p.retention,
        search_check: p.search,
        recents_check: p.recents,
        pinned_field: p.pinned,
        recents_field: p.recents_limit,
        position: controls::selected_row(p.position),
        retention: controls::selected_row(p.retention),
        search_apps: controls::checked(p.search),
        show_recents: controls::checked(p.recents),
        pinned_text: crate::dialogs::text_of(p.pinned),
        recents_text: crate::dialogs::text_of(p.recents_limit),
        reasons: p.reasons(),
        general: None,
        autostart_check: HWND::default(),
        tray_check: HWND::default(),
        general_line: String::new(),
        appearance: None,
        waiting: pending(|q| q.fields()),
        dpi: w.dpi,
        font_px: font_px_held(&w),
        scroll: w.scroll,
        content: w.content,
        // SAFETY: a plain query.
        iconic: unsafe { IsIconic(w.hwnd).as_bool() },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_is_read_from_the_background() {
        assert!(is_dark(Rgb(0x20, 0x20, 0x20)));
        assert!(!is_dark(Rgb(0xFF, 0xFF, 0xFF)));
        assert!(!is_dark(Rgb(0xF3, 0xF3, 0xF3)));
        assert!(is_dark(Rgb(0, 0, 0)));
    }

    #[test]
    fn nothing_is_held_with_no_window() {
        assert!(!holds(HWND(std::ptr::dangling_mut())));
        assert!(!is_other(HWND::default()));
        assert!(front_change().is_none());
    }
}
