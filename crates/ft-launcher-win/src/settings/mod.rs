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
pub mod command_hotkeys;
pub mod commands;
mod controls;
mod form;
pub mod general;
pub mod hotkeys;
mod launcher;
pub mod layout;
pub mod more;
pub mod page;
pub mod quiet;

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
use windows::Win32::UI::Input::Ime::{ImmAssociateContextEx, HIMC, IACE_CHILDREN};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::render::FONT;
use crate::theme::{Palette, Rgb};
use crate::tool::{after_hide, check, Lost, Started};
use crate::util::{guarded, log};

pub use fields::{Change, Done};
pub use appearance::{AppearanceDone, AppearanceEdit, AppearanceHooks, AppearanceNow};
pub use commands::{CommandsDone, CommandsEdit, CommandsHooks, CommandsNow, UserItemsNow};
pub use general::{GeneralDone, GeneralEdit, GeneralHooks, GeneralNow};
pub use hotkeys::{HotkeysDone, HotkeysEdit, HotkeysHooks, HotkeysNow};
pub use page::{Current, PageId};
pub use quiet::{QuietDone, QuietEdit, QuietHooks, QuietNow};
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
/// PR 9's pages take the app's values again (the engine was attached after the page opened, G2-10).
const WM_SETTINGS_MORE_REFRESH: u32 = WM_APP + 26;
/// PR 8: the 指令 page's 绑定快捷键 was clicked; posted, so the page switch runs after the click's own message.
const WM_SETTINGS_BIND: u32 = WM_APP + 25;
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
    /// A click on a hotkey notice (REQ-401 ③): input to our own process, so the window may take the foreground;
    /// otherwise as `Tray`.
    Notice { launcher: HWND },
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
    /// PR 9's pages: a commit of typed text refused, or its confirm cancelled, at the close or page switch asked.
    static MORE_REFUSED: Cell<bool> = const { Cell::new(false) };
    /// R12: the last custom colour of this opening of the window, which the 自定义 row commits; cleared when the
    /// window is destroyed.
    static LAST_CUSTOM: Cell<Option<Rgb>> = const { Cell::new(None) };
    /// R1: high contrast as the app resolved it, for the title bar; `false` until the app says otherwise.
    static HIGH_CONTRAST: Cell<bool> = const { Cell::new(false) };
    /// The 快捷键 page's hooks, installed once by the app; without them the page is not listed.
    static HOTKEYS: Cell<Option<HotkeysHooks>> = const { Cell::new(None) };
    /// The rows the 快捷键 page last took from the app: what a recording is applied against.
    static SHOWN_HOTKEYS: Cell<Option<HotkeysNow>> = const { Cell::new(None) };
    /// The field being recorded and its recorder; ended by a result, Esc, Tab, a focus loss, a page switch, a close.
    static RECORDING: Cell<hotkeys::Recording> = const { Cell::new(hotkeys::Recording { slot: None, recorder: ft_prefs_core::recorder::Recorder::OFF }) };
    /// A key message for the field was retrieved and `record_key` has not yet handed it to the recorder (V2): set by
    /// [`key_retrieved`], cleared when `record_key` takes the message.
    static IN_HAND: Cell<bool> = const { Cell::new(false) };
    /// The refusal said on a slot's line, with the field it was said for, until the next recording of that slot or a
    /// page switch: a page made again has another field, so a stale line is not shown there.
    static HOTKEY_SAID: RefCell<Option<(HWND, ft_prefs_core::table::Slot, String)>> = const { RefCell::new(None) };
    #[cfg(feature = "desktop-tests")]
    static SEEN: Cell<Seen> = const { Cell::new(Seen { downs: 0, hotkeys: 0, ups: 0, modifier_ups: 0 }) };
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
pub fn pages_shown() -> Vec<PageId> {
    PageId::ALL
        .iter()
        .copied()
        .filter(|p| match p {
            PageId::Launcher => true,
            PageId::General => GENERAL.with(|g| g.get().is_some()),
            PageId::Appearance => APPEARANCE.with(|a| a.get().is_some()),
            PageId::Hotkeys => HOTKEYS.with(|h| h.get().is_some()),
            PageId::Commands => commands::installed(),
            PageId::Quiet => QUIET.with(|q| q.get().is_some()),
            PageId::Clipboard | PageId::Actions | PageId::Data | PageId::About => more::installed(),
        })
        .collect()
}

/// Installs the 指令 page's hooks; from then on the window lists 指令. Called once, before the message loop.
pub fn install_commands(hooks: CommandsHooks) {
    commands::install(hooks);
}

/// The app's command data changed (04's REQ-424): the 指令 page shows it, if it is shown.
pub fn commands_changed() {
    commands::changed();
}

/// The page laid out again, after a control of it was shown or hidden.
fn relayout() {
    layout_page();
}

/// Scrolls `ctls` into view.
fn reveal(ctls: &[HWND]) {
    ensure_visible(ctls);
}

/// The settings window, if it is open: the owner of a dialog a page opens.
fn window() -> Option<HWND> {
    slot().map(|w| w.hwnd)
}

/// Installs the 免打扰 page's hooks; from then on the window lists 免打扰, last, after 指令 (decisions.md, page
/// order). Called once, before the message loop.
pub fn install_quiet(hooks: QuietHooks) {
    QUIET.with(|q| q.set(Some(hooks)));
}

/// The 免打扰 page's hooks, once installed.
pub fn quiet_hooks() -> Option<QuietHooks> {
    QUIET.with(|q| q.get())
}

fn quiet_now() -> Option<QuietNow> {
    QUIET.with(|q| q.get()).and_then(|h| (h.current)())
}

thread_local! {
    static QUIET: Cell<Option<QuietHooks>> = const { Cell::new(None) };
    /// Each add the 免打扰 page sent to the hub since start (8.3): session-wide, kept outside the page, so a test can
    /// read it across a page change and with the window closed.
    static QUIET_COMMITS: Cell<u64> = const { Cell::new(0) };
}

/// The adds the 免打扰 page sent to the hub since start (`quiet_commits` in the test state).
pub fn quiet_commits() -> u64 {
    QUIET_COMMITS.with(|c| c.get())
}

/// Installs the 快捷键 page's hooks; from then on the window lists 快捷键. Called once, before the message loop.
pub fn install_hotkeys(hooks: HotkeysHooks) {
    HOTKEYS.with(|h| h.set(Some(hooks)));
}

/// Installs the 快捷键 page's command block hooks (PR 8). Called once, before the message loop.
pub fn install_command_hotkeys(hooks: command_hotkeys::CommandHooks) {
    command_hotkeys::install(hooks);
}

/// Whether the 快捷键 page shows now: the app publishes the command rows to it after each event (REQ-419's marks).
pub fn shows_hotkeys() -> bool {
    slot_page_hotkeys().is_some()
}

/// The app's publish of the command rows after any change of one (an edit, a hand edit, a retry, a target that went
/// or came back): the page shows them, the selected row kept; a field being recorded keeps its prompt.
pub fn command_hotkeys_changed(lines: Vec<command_hotkeys::CommandLine>) {
    let same = command_hotkeys::shown_rows_are(&lines);
    command_hotkeys::set_shown(lines);
    if same {
        return;
    }
    if let Some(p) = slot_page_hotkeys() {
        p.cmd.refresh_list();
        hotkeys_show();
    }
}

thread_local! {
    /// PR 8: the target a 绑定快捷键 click hands to 快捷键, until its posted message runs.
    static BIND: RefCell<Option<command_hotkeys::Pick>> = const { RefCell::new(None) };
}

/// REQ-425's 绑定快捷键 on the 指令 page: 快捷键 opens with `pick` chosen as the target and its 新增 starts, once the
/// click's message is done (the page it came from goes with the switch).
fn bind_command_hotkey(pick: command_hotkeys::Pick) {
    let Some(w) = slot() else { return };
    BIND.with(|b| *b.borrow_mut() = Some(pick));
    // SAFETY: posting to our own window.
    if let Err(e) = unsafe { PostMessageW(Some(w.hwnd), WM_SETTINGS_BIND, WPARAM(0), LPARAM(0)) } {
        log(&format!("settings: 绑定快捷键 could not be handed over ({e})"));
        BIND.with(|b| b.borrow_mut().take());
    }
}

/// The hand-over: the page switch, the target chosen in the picker, then 新增… as if clicked.
fn bind_on_hotkeys(pick: command_hotkeys::Pick) {
    if slot().is_none_or(|w| w.page.id() != PageId::Hotkeys) {
        switch_to(PageId::Hotkeys);
    }
    let Some(p) = slot_page_hotkeys() else { return };
    log(&format!("settings: 绑定快捷键 for {}", pick.name));
    p.cmd.choose(pick);
    command_said(command_hotkeys::CommandSaid::Add);
}

/// The command rows taken from the app now and shown, if the app answers (it does not while its state is in use).
fn command_hotkeys_pull() {
    if let Some(lines) = command_hotkeys::hooks().and_then(|h| (h.current)()) {
        command_hotkeys_changed(lines);
    }
}

fn hotkeys_now() -> Option<HotkeysNow> {
    HOTKEYS.with(|h| h.get()).and_then(|h| (h.current)())
}

/// The app's publish after any change of a hotkey row (a recording, 恢复默认, a hand edit, a retry): the page shows
/// `now`; a field being recorded keeps its prompt.
pub fn hotkeys_changed(now: &HotkeysNow) {
    // G2-1: the command rows as they stand, with every change of the fixed rows (a recovery, a retry, a reconcile, a
    // change that freed or took a value); the recorder's view of what is held is the shown rows.
    command_hotkeys_pull();
    // PR 6 (B12): a row that has just become Lost shows its own line, never an older refusal said for that slot.
    let before = SHOWN_HOTKEYS.with(|s| s.get());
    for slot in ft_prefs_core::table::Slot::ALL {
        let lost = |n: &HotkeysNow| n.row(slot).status == ft_prefs_core::table::Status::Unavailable(ft_prefs_core::table::Why::Lost);
        if lost(now) && !before.as_ref().is_some_and(lost) {
            hotkeys_say(slot, None);
        }
    }
    SHOWN_HOTKEYS.with(|s| s.set(Some(*now)));
    hotkeys_show();
}

/// The 快捷键 page, if shown, as the rows last taken: the prompt in the recording field and the said line.
fn hotkeys_show() {
    let Some(w) = slot() else { return };
    let Page::Hotkeys(p) = w.page else { return };
    let Some(now) = SHOWN_HOTKEYS.with(|s| s.get()).or_else(hotkeys_now) else { return };
    let rec = RECORDING.with(|r| r.get());
    let recording = rec.slot.filter(|_| rec.recorder.recording());
    // Cloned first, so no borrow of HOTKEY_SAID is held while `refresh` sets the controls' texts.
    let said = HOTKEY_SAID.with(|said| said.borrow().as_ref().filter(|(field, slot, _)| p.field(*slot) == *field).map(|(_, slot, text)| (*slot, text.clone())));
    p.refresh(&now, recording, said.as_ref().map(|(slot, text)| (*slot, text.as_str())));
}

/// The slot's line says `text`, or nothing, until the next recording of that slot or a page switch.
fn hotkeys_say(slot: ft_prefs_core::table::Slot, text: Option<String>) {
    let field = match slot_page_hotkeys() {
        Some(p) => p.field(slot),
        None => HWND::default(),
    };
    HOTKEY_SAID.with(|said| {
        let mut said = said.borrow_mut();
        match text {
            Some(t) => *said = Some((field, slot, t)),
            None => {
                if said.as_ref().is_some_and(|(_, s, _)| *s == slot) {
                    *said = None;
                }
            }
        }
    });
}

fn slot_page_hotkeys() -> Option<hotkeys::Page> {
    match slot()?.page {
        Page::Hotkeys(p) => Some(p),
        _ => None,
    }
}

/// A hand edit changed a row (`adopt` saw `Adopted::Held`, V2): a recording ends first, with no key state read
/// (`Input::Edited` with `IN_HAND`: the key message in hand, if any, is consumed; what follows drains while a modifier
/// is held), with `settings: recording ended (hotkeys changed by the file)`; then the page shows `now` as
/// [`hotkeys_changed`] does.
pub fn hotkeys_edited(now: &HotkeysNow) {
    let in_hand = IN_HAND.with(|i| i.get());
    let mut rec = RECORDING.with(|r| r.get());
    if rec.slot.is_some() && rec.recorder.step(ft_prefs_core::recorder::Input::Edited { in_hand }) == ft_prefs_core::recorder::Step::Cancelled {
        log("settings: recording ended (hotkeys changed by the file)");
    }
    if !rec.recorder.swallowing() {
        rec.slot = None;
    }
    RECORDING.with(|r| r.set(rec));
    // G2-2: a 新增 waiting for its combination ends with the hand edit; a later chord adds nothing without a new 新增.
    if command_hotkeys::pending().is_some() {
        command_hotkeys::set_pending(None);
        hotkeys_say(ft_prefs_core::table::Slot::Command(ft_prefs_core::table::Binding::NEW), None);
        command_say(general::text::FILE_CHANGED);
    }
    hotkeys_changed(now);
}

/// The app loop's call after `GetMessageW`, before the mailboxes are drained: `IN_HAND` says whether `msg` is a key
/// message `record_key` would hand to the recorder, so a hand edit applied in that drain consumes it (V2).
pub fn key_retrieved(msg: &MSG) {
    let key = matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP);
    // SAFETY: plain queries on our own window.
    let mine = slot().is_some_and(|w| msg.hwnd == w.hwnd || unsafe { IsChild(w.hwnd, msg.hwnd).as_bool() });
    IN_HAND.with(|i| i.set(key && mine && swallowing()));
}

/// Whether a hotkey field is recording (it shows the prompt): the launcher's WM_HOTKEY, once checked against the
/// table, then goes to [`hotkey_pressed`]. Not the same as [`swallowing`]: after a result the key-ups still drain.
pub fn recording() -> bool {
    let rec = RECORDING.with(|r| r.get());
    rec.slot.is_some() && rec.recorder.recording()
}

/// Whether key messages still go to the recorder: recording, or draining the key-ups after a result.
pub fn swallowing() -> bool {
    let rec = RECORDING.with(|r| r.get());
    rec.slot.is_some() && rec.recorder.swallowing()
}

/// WM_HOTKEY while a field records, after `on_hotkey` checked its id and combination against the table: the
/// combination is that field's result (a combination this program holds). With a modifier, the key messages that
/// follow drain until its modifiers are let go (V1). `false` if nothing records.
pub fn hotkey_pressed(hk: ft_common::summon::Hotkey) -> bool {
    if !recording() {
        return false;
    }
    #[cfg(feature = "desktop-tests")]
    SEEN.with(|s| s.set(Seen { hotkeys: s.get().hotkeys + 1, ..s.get() }));
    let _ = recorder_step(ft_prefs_core::recorder::Input::Hotkey(hk));
    true
}

/// One input to the recorder of the field being recorded, and what its step means for the page: `Some(true)`
/// swallowed, `Some(false)` for the dialog manager (Leave), `None` passed on as if the recorder were not there.
fn recorder_step(input: ft_prefs_core::recorder::Input) -> Option<bool> {
    use ft_prefs_core::recorder::Step;
    let mut rec = RECORDING.with(|r| r.get());
    let slot = rec.slot?;
    let step = rec.recorder.step(input);
    if !rec.recorder.swallowing() {
        rec.slot = None;
    }
    // Written back before anything below can reach the recorder again (the hub's drains, a hand edit).
    RECORDING.with(|r| r.set(rec));
    match step {
        Step::Pass => None,
        Step::Swallow => Some(true),
        Step::Armed => {
            hotkeys_armed(slot);
            Some(true)
        }
        Step::Leave => {
            log("settings: recording ended (tab)");
            command_add_ended(slot);
            hotkeys_show();
            Some(false)
        }
        Step::Cancelled => {
            log("settings: recording ended (esc)");
            command_add_ended(slot);
            // Esc clears the line (K-408's third step).
            hotkeys_say(slot, None);
            hotkeys_show();
            Some(true)
        }
        Step::Refused(r) => {
            let text = hotkeys::refused_text(r);
            log(&format!("settings: recording refused: {text}"));
            hotkeys_say(slot, Some(text));
            hotkeys_show();
            hotkeys_in_view(slot);
            Some(true)
        }
        Step::Recorded(hk) => {
            hotkeys_apply(HotkeysEdit::Record(slot, hk));
            Some(true)
        }
    }
}

/// A recording of `slot` starts, or starts over: its line clears and the test count restarts.
fn hotkeys_armed(slot: ft_prefs_core::table::Slot) {
    hotkeys_say(slot, None);
    #[cfg(feature = "desktop-tests")]
    SEEN.with(|s| s.set(Seen::default()));
    hotkeys_show();
}

/// A click, Space or Enter on `slot`'s field: it records, or starts the attempt over.
fn hotkeys_arm(slot: ft_prefs_core::table::Slot) {
    if slot == ft_prefs_core::table::Slot::Command(ft_prefs_core::table::Binding::NEW) && command_hotkeys::pending().is_none() {
        // The field with no row selected and no 新增 waiting: nothing to record for.
        command_say(command_hotkeys::text::SELECT_ROW);
        return;
    }
    let mut recorder = ft_prefs_core::recorder::Recorder::OFF;
    let _ = recorder.step(ft_prefs_core::recorder::Input::Arm);
    RECORDING.with(|r| r.set(hotkeys::Recording { slot: Some(slot), recorder }));
    hotkeys_armed(slot);
}

/// The field and the line under it, both in view.
fn hotkeys_in_view(slot: ft_prefs_core::table::Slot) {
    if let Some(p) = slot_page_hotkeys() {
        ensure_visible(&[p.field(slot), p.reason(slot)]);
    }
}

/// One key message while [`swallowing`], before the dialog manager, through `hotkeys::recorder_input` (the message's
/// own modifier state, and `ours` from [`hotkeys_now`] read at this message, T1; `IN_HAND` cleared): `Some(true)`
/// swallowed, `Some(false)` for the dialog manager (Tab), `None` not the recorder's, which includes a key passed on
/// when a drain ends: it goes on through the rest of `pre_translate` as any key. Enter on a field that is not
/// recording arms it.
fn record_key(w: &Window, msg: &MSG) -> Option<bool> {
    if !matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP) {
        return None;
    }
    IN_HAND.with(|i| i.set(false));
    let Page::Hotkeys(p) = w.page else { return None };
    let answer = if swallowing() {
        let holds = |hk| hotkeys_now().is_some_and(|n| n.holds(hk));
        let input = crate::hotkeys::recorder_input(msg, holds)?;
        #[cfg(feature = "desktop-tests")]
        seen_key(input);
        Some(recorder_step(input))
    } else {
        None
    };
    let enter_on = if msg.message == WM_KEYDOWN && msg.wParam.0 == usize::from(VK_RETURN.0) { p.field_slot(msg.hwnd) } else { None };
    match key_route(answer, enter_on) {
        KeyRoute::Answer(handled) => Some(handled),
        KeyRoute::Arm(slot) => {
            hotkeys_arm(slot);
            Some(true)
        }
        KeyRoute::Pass => None,
    }
}

/// Where a key message on 快捷键 goes once the recorder has had it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyRoute {
    /// The recorder's own answer: handled or swallowed.
    Answer(bool),
    /// Enter on a field: it starts recording.
    Arm(ft_prefs_core::table::Slot),
    Pass,
}

/// `recorder`: `None` when the recorder takes no key messages, else its answer. A recorder that passes the message
/// (a quiet recorder going off, its message not in hand) lets Enter on a field arm it, as Enter does when nothing
/// records (fix 1, R5); an answer of its own is final.
fn key_route(recorder: Option<Option<bool>>, enter_on: Option<ft_prefs_core::table::Slot>) -> KeyRoute {
    match (recorder, enter_on) {
        (Some(Some(handled)), _) => KeyRoute::Answer(handled),
        (_, Some(slot)) => KeyRoute::Arm(slot),
        (_, None) => KeyRoute::Pass,
    }
}

/// Test builds only: one key message the recorder took, counted in the current attempt.
#[cfg(feature = "desktop-tests")]
fn seen_key(input: ft_prefs_core::recorder::Input) {
    use ft_prefs_core::recorder::{is_modifier, Input};
    let mut s = SEEN.with(|s| s.get());
    match input {
        Input::KeyDown { vk, repeat: false, .. } if !is_modifier(vk) => s.downs += 1,
        Input::KeyUp { vk, .. } if is_modifier(vk) => s.modifier_ups += 1,
        Input::KeyUp { .. } => s.ups += 1,
        _ => {}
    }
    SEEN.with(|c| c.set(s));
}

/// What a hotkey field draws now: `hotkeys::field_part` for its slot's row, and whether it records (the accent frame).
fn hotkeys_field_part(field: HWND) -> (String, bool) {
    let Some(p) = slot_page_hotkeys() else { return (String::new(), false) };
    let Some(slot) = p.field_slot(field) else { return (String::new(), false) };
    let rec = RECORDING.with(|r| r.get());
    let recording = rec.slot == Some(slot) && rec.recorder.recording();
    if let ft_prefs_core::table::Slot::Command(_) = slot {
        return (command_hotkeys::Block::field_part(recording), recording);
    }
    let Some(now) = SHOWN_HOTKEYS.with(|s| s.get()).or_else(hotkeys_now) else { return (String::new(), false) };
    let row = now.row(slot);
    (hotkeys::field_part(row, recording, &crate::hotkeys::text(row.stored)), recording)
}

/// Enter on 恢复默认 (R16): handled here, as PR 4's 选择颜色, because the window-wide Enter swallow below would eat it.
fn hotkeys_enter(w: &Window, msg: &MSG) -> bool {
    let Page::Hotkeys(p) = w.page else { return false };
    if msg.message != WM_KEYDOWN || msg.wParam.0 != usize::from(VK_RETURN.0) {
        return false;
    }
    let Some(slot) = p.default_slot(msg.hwnd) else { return false };
    hotkeys_apply(HotkeysEdit::Default(slot));
    true
}

/// Test builds only: what the recorder saw in the current attempt (reset on each arm), printed and used as a barrier
/// by the desktop tests, never as a pass condition for what no page settles.
#[cfg(feature = "desktop-tests")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// Key-downs of a main key (not a modifier, not a repeat).
    pub downs: u32,
    pub hotkeys: u32,
    /// Key-ups of keys that are not modifiers.
    pub ups: u32,
    /// Key-ups of modifiers, counted apart (S8): a test waits for the last one before it reads the menu state.
    pub modifier_ups: u32,
}

/// A notification on the 快捷键 page.
fn hotkeys_command(said: hotkeys::HotkeysSaid) {
    use hotkeys::HotkeysSaid;
    match said {
        HotkeysSaid::Nothing => {}
        HotkeysSaid::Arm(slot) => hotkeys_arm(slot),
        HotkeysSaid::Default(slot) => hotkeys_apply(HotkeysEdit::Default(slot)),
        HotkeysSaid::LostFocus(slot) => {
            if RECORDING.with(|r| r.get()).slot == Some(slot) {
                cancel_recording("focus lost");
            }
        }
        HotkeysSaid::Command(said) => command_said(said),
    }
}

/// The command block's status line says `text`.
fn command_say(text: &str) {
    if let Some(p) = slot_page_hotkeys() {
        p.cmd.say(text);
        ensure_visible(&[p.cmd.status]);
    }
}

/// A recording of `slot` ended with no result: a 新增 waiting for its hotkey ends with it, and nothing is added.
fn command_add_ended(slot: ft_prefs_core::table::Slot) {
    if slot == ft_prefs_core::table::Slot::Command(ft_prefs_core::table::Binding::NEW) && command_hotkeys::pending().is_some() {
        command_hotkeys::set_pending(None);
        hotkeys_say(slot, None);
        command_say("");
    }
}

/// A notification of the command block (REQ-417).
fn command_said(said: command_hotkeys::CommandSaid) {
    use command_hotkeys::{CommandEdit, CommandSaid};
    let Some(p) = slot_page_hotkeys() else { return };
    let Some(hooks) = command_hotkeys::hooks() else { return };
    match said {
        CommandSaid::Find => p.cmd.refresh_picks(),
        CommandSaid::Selected => {
            if RECORDING.with(|r| r.get()).slot.is_some_and(|s| matches!(s, ft_prefs_core::table::Slot::Command(_))) {
                cancel_recording("selection changed");
            }
            p.cmd.selection_changed();
            command_say("");
            hotkeys_show();
        }
        CommandSaid::Add => {
            let Some(pick) = p.cmd.picked() else { return command_say(command_hotkeys::text::SELECT_PICK) };
            if command_hotkeys::shown_count() >= ft_prefs_core::prefs::COMMAND_HOTKEY_CAP {
                return command_say(&command_hotkeys::text::full());
            }
            cancel_recording("新增");
            let name = pick.name.clone();
            command_hotkeys::set_pending(Some(pick));
            command_say(&command_hotkeys::text::press_for(&name));
            let slot = command_hotkeys::field_slot();
            hotkeys_arm(slot);
            // SAFETY: focusing our own control: the keys go to the field that records.
            unsafe {
                let _ = SetFocus(Some(p.cmd.field));
            }
            hotkeys_in_view(slot);
        }
        CommandSaid::Retarget | CommandSaid::Remove => {
            let Some(b) = command_hotkeys::selected() else { return command_say(command_hotkeys::text::SELECT_ROW) };
            let edit = if said == CommandSaid::Remove {
                CommandEdit::Remove(b)
            } else {
                let Some(pick) = p.cmd.picked() else { return command_say(command_hotkeys::text::SELECT_PICK) };
                CommandEdit::Retarget(b, pick.key)
            };
            cancel_recording("指令快捷键 edit");
            match (hooks.apply)(edit) {
                command_hotkeys::CommandDone::Done { said, .. } => {
                    log(&format!("settings: {said}"));
                    command_say(&said);
                }
                command_hotkeys::CommandDone::Refused(reason) | command_hotkeys::CommandDone::Dropped(reason) => {
                    log(&format!("settings: 指令快捷键 change not made: {reason}"));
                    command_say(&reason);
                }
            }
            if let Some(p) = slot_page_hotkeys() {
                p.cmd.refresh_list();
            }
            hotkeys_show();
        }
    }
}

/// 新增's recorded hotkey (REQ-417): the app registers it, saves the list with the new row, and the row is selected.
/// A refusal keeps the field recording, as PR 5's refused recording does, with the reason on its line.
fn command_add(hk: ft_common::summon::Hotkey) {
    let slot = ft_prefs_core::table::Slot::Command(ft_prefs_core::table::Binding::NEW);
    let (Some(hooks), Some(pick)) = (command_hotkeys::hooks(), command_hotkeys::pending()) else { return };
    match (hooks.apply)(command_hotkeys::CommandEdit::Add(pick.key, hk)) {
        command_hotkeys::CommandDone::Done { said, added } => {
            command_hotkeys::set_pending(None);
            hotkeys_say(slot, None);
            if let (Some(p), Some(b)) = (slot_page_hotkeys(), added) {
                p.cmd.select(b);
            }
            log(&format!("settings: {said}"));
            command_say(&said);
        }
        // G2-2: a dropped add ends the 新增, with no rearm.
        command_hotkeys::CommandDone::Dropped(reason) => {
            command_hotkeys::set_pending(None);
            hotkeys_say(slot, None);
            log(&format!("settings: 指令快捷键 not added: {reason}"));
            command_say(&reason);
        }
        command_hotkeys::CommandDone::Refused(reason) => {
            RECORDING.with(|r| {
                let mut rec = r.get();
                if rec.slot.is_none() || rec.slot == Some(slot) {
                    rec.slot = Some(slot);
                    rec.recorder.rearm();
                    r.set(rec);
                }
            });
            log(&format!("settings: 指令快捷键 change not made: {reason}"));
            hotkeys_say(slot, Some(reason));
            hotkeys_in_view(slot);
        }
    }
    hotkeys_show();
}

/// Hands a recorded combination or 恢复默认 to the app and shows the answer. A refused recording keeps the field
/// recording (`Recorder::rearm`); a refused 恢复默认 shows its reason and arms nothing. `Dropped` shows
/// `general::text::FILE_CHANGED` on the slot's line and arms nothing (W3). The match names every case, with no
/// wildcard.
fn hotkeys_apply(edit: HotkeysEdit) {
    // PR 8: the 新增 row's recording adds a row.
    if let HotkeysEdit::Record(ft_prefs_core::table::Slot::Command(ft_prefs_core::table::Binding::NEW), hk) = edit {
        return command_add(hk);
    }
    let Some(hooks) = HOTKEYS.with(|h| h.get()) else { return };
    let slot = match edit {
        HotkeysEdit::Record(slot, _) | HotkeysEdit::Default(slot) => slot,
    };
    let Some(shown) = SHOWN_HOTKEYS.with(|s| s.get()).or_else(hotkeys_now) else { return };
    let done = (hooks.apply)(edit, shown.row(slot).stored);
    let (now, said, rearm) = match &done {
        HotkeysDone::Applied(now) | HotkeysDone::Same(now) => (now, None, false),
        // Q1 (a): a refused recording keeps the field recording; a refused 恢复默认 arms nothing (R16).
        HotkeysDone::Refused { reason, now } => (now, Some(reason.clone()), matches!(edit, HotkeysEdit::Record(..))),
        // W3: a Record dropped under a hand edit is no refusal; nothing is armed.
        HotkeysDone::Dropped(now) => (now, Some(general::text::FILE_CHANGED.to_string()), false),
    };
    if rearm {
        RECORDING.with(|r| {
            let mut rec = r.get();
            if rec.slot.is_none() || rec.slot == Some(slot) {
                rec.slot = Some(slot);
                rec.recorder.rearm();
                r.set(rec);
            }
        });
    }
    if let Some(text) = &said {
        log(&format!("settings: 快捷键 change not made: {text}"));
    }
    let shown_said = said.is_some();
    hotkeys_say(slot, said);
    hotkeys_changed(now);
    if shown_said {
        hotkeys_in_view(slot);
    }
}

/// Page entry, or the window active again on the page: rows the system refused are tried again.
fn hotkeys_retry() {
    let Some(hooks) = HOTKEYS.with(|h| h.get()) else { return };
    if let Some(now) = (hooks.retry)() {
        hotkeys_changed(&now);
    }
}

/// Recording ends without a word (focus lost, page switch, close).
fn cancel_recording(why: &str) {
    let mut rec = RECORDING.with(|r| r.get());
    if rec.slot.is_none() {
        return;
    }
    if rec.recorder.step(ft_prefs_core::recorder::Input::Cancel) == ft_prefs_core::recorder::Step::Cancelled {
        log(&format!("settings: recording ended ({why})"));
    }
    let ended = rec.slot;
    rec.slot = None;
    RECORDING.with(|r| r.set(rec));
    if let Some(slot) = ended {
        command_add_ended(slot);
    }
    hotkeys_show();
}

/// The window is going (fix 1, R7): the recording ends without a repaint, and the 快捷键 page's state is cleared, so
/// nothing of a window that no longer exists routes a key or WM_HOTKEY or names a field. True if a recording ended.
fn end_hotkeys_page() -> bool {
    let mut rec = RECORDING.with(|r| r.replace(hotkeys::Recording { slot: None, recorder: ft_prefs_core::recorder::Recorder::OFF }));
    let ended = rec.slot.is_some() && rec.recorder.step(ft_prefs_core::recorder::Input::Cancel) == ft_prefs_core::recorder::Step::Cancelled;
    IN_HAND.with(|i| i.set(false));
    SHOWN_HOTKEYS.with(|s| s.set(None));
    HOTKEY_SAID.with(|s| *s.borrow_mut() = None);
    command_hotkeys::forget();
    ended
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

/// Hands one edit to the app, made on `base`, and shows the answer: the values as they stand after it, and on the
/// reason line why nothing was written. A custom colour applied becomes [`LAST_CUSTOM`]. The stored pair after it when
/// it was applied, `None` otherwise.
fn appearance_apply(edit: AppearanceEdit, base: appearance::Stored) -> Option<appearance::Stored> {
    let hooks = APPEARANCE.with(|a| a.get())?;
    let done = (hooks.apply)(edit, base);
    let (now, line) = match &done {
        AppearanceDone::Applied(now) => (now, None),
        AppearanceDone::Stale(now) => (now, Some(general::text::FILE_CHANGED.to_string())),
        AppearanceDone::Refused { reason, now } => (now, Some(reason.clone())),
    };
    let applied = match &done {
        AppearanceDone::Applied(now) => Some(now.stored()),
        _ => None,
    };
    if let (Some(_), AppearanceEdit::Accent(ft_prefs_core::prefs::Accent::Custom(c))) = (applied, edit) {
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

/// Ends the field's typed edit and decides its commit ([`appearance::commit`]), then shows a refusal or a kept colour;
/// the decision, or `None` when 外观 is not shown (the edit still ends). A refusal
/// (REQ-405) saves nothing: the field shows the value in effect and the reason line says why, both scrolled into view
/// (R11, as PR 2's field); no user text is logged. A colour equal to the shown one, on the values the text was typed
/// on, leaves the preset (or the custom colour) and clears the line. An `Apply` is left to the caller.
fn appearance_typed_decision() -> Option<appearance::Commit> {
    let page = slot().and_then(|w| match w.page {
        Page::Appearance(p) => Some(p),
        _ => None,
    });
    let text = page.map(|p| p.typed()).unwrap_or_default();
    let shown = SHOWN_APPEARANCE.with(|s| s.get()).or_else(appearance_now);
    let decision = APPEARANCE_TYPED.with(|t| appearance::commit(t, &text, shown.as_ref()));
    let p = page?;
    match &decision {
        appearance::Commit::Refuse(reason) => {
            log("settings: 自定义颜色 refused: not a colour");
            if let Some(now) = shown {
                p.refresh(&now, false);
            }
            p.say(reason);
            ensure_visible(&[p.custom, p.reason]);
        }
        appearance::Commit::Keep => {
            if let Some(now) = shown {
                p.refresh(&now, false);
            }
            p.say("");
        }
        appearance::Commit::Nothing | appearance::Commit::Apply(..) => {}
    }
    Some(decision)
}

/// The field's typed text, at Enter, at the commit posted when it loses the focus, at a page switch, 选择颜色… and
/// close; nothing when no text was typed (R12). Another colour than the shown one becomes `Custom` and
/// [`LAST_CUSTOM`]; at a close or a page switch a refusal sets [`APPEARANCE_REFUSED`]. True when nothing was refused.
fn appearance_commit_typed() -> bool {
    let Some(decision) = appearance_typed_decision() else { return true };
    match decision {
        appearance::Commit::Refuse(_) => false,
        appearance::Commit::Nothing | appearance::Commit::Keep => true,
        appearance::Commit::Apply(c, base) => {
            let _ = appearance_apply(AppearanceEdit::Accent(ft_prefs_core::prefs::Accent::Custom(c)), base);
            true
        }
    }
}

/// The commit posted when the field lost the focus, as PR 2's number fields: the typed text it was posted for, if it
/// is still marked. A control that acted first (a list notifying inside its button-down message, a page switch) took
/// the text already; one that notifies later (选择颜色… at its release) finds it committed.
fn appearance_commit_left() {
    if APPEARANCE_TYPED.with(|t| t.get().is_left()) {
        let _ = appearance_commit_typed();
    }
}

/// A row chosen in 主题模式 or 主题色 (`edit`, worked out against `shown`, the values shown when it was chosen). The
/// field's typed text goes first; [`appearance::choose`] decides the rest: a refusal holds the choice (the rows show
/// the values in effect again beside the reason, the next choice goes through), a typed colour not applied stops it
/// with its reason shown, and an edit equal to the value then stored is skipped. Each apply shows its own answer.
fn appearance_choose(edit: AppearanceEdit, shown: AppearanceNow) {
    let Some(decision) = appearance_typed_decision() else { return };
    let last = LAST_CUSTOM.with(|l| l.get()).map(Into::into);
    let _ = appearance::choose(decision, edit, shown.stored(), last, &mut appearance_apply);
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

/// The 免打扰 page's values after a save or an outside edit (REQ-406): the page keeps the last values it was told, as
/// the 常规 page does, and shows them with the selected name kept if it is still listed. The box's text is left alone.
pub fn quiet_changed(now: &QuietNow) {
    let before = SHOWN_QUIET.with(|q| q.borrow_mut().replace(now.clone()));
    if let Some(Window { page: Page::Quiet(p), .. }) = slot() {
        let keep = before.as_ref().and_then(|b| p.selected(b));
        p.refresh(now, keep.as_ref());
    }
}

fn shown_quiet() -> Option<QuietNow> {
    SHOWN_QUIET.with(|q| q.borrow().clone()).or_else(quiet_now)
}

/// One edit of the 免打扰 page through the app's hub, against the values the page showed; the page shows the answer.
/// Returns the answer, or `None` when the hooks or the values are not to be had.
fn quiet_apply(edit: QuietEdit) -> Option<QuietDone> {
    let hooks = QUIET.with(|q| q.get())?;
    let shown = shown_quiet()?;
    let done = (hooks.apply)(edit, &shown);
    let now = match &done {
        QuietDone::Applied(n) | QuietDone::Already(n) | QuietDone::Stale(n) | QuietDone::Refused { now: n, .. } => n.clone(),
    };
    quiet_changed(&now);
    Some(done)
}

/// The page's result line, if the page is shown.
fn quiet_say(text: &str) {
    if let Some(Window { page: Page::Quiet(p), .. }) = slot() {
        if !text.is_empty() {
            log(&format!("settings: 免打扰: {text}"));
        }
        p.say(text);
    }
}

/// What a refused or overtaken edit says; `None` for an applied or already-listed one, whose line the caller writes.
fn quiet_refusal(done: &QuietDone) -> Option<String> {
    match done {
        QuietDone::Applied(_) | QuietDone::Already(_) => None,
        QuietDone::Stale(_) => Some(quiet::text::FILE_CHANGED.to_string()),
        QuietDone::Refused { reason, .. } => Some(reason.clone()),
    }
}

/// 加入 with the box's text (Enter in the box, or 加入 by a click, Space or Enter): `typed`'s check first, whose
/// refusal writes nothing and keeps the text; then one add. The box empties on `Applied` and `Already`.
fn quiet_add_typed() {
    let Some(Window { page: Page::Quiet(p), .. }) = slot() else { return };
    match quiet::typed(&p.typed()) {
        Err(why) => quiet_say(why),
        Ok(name) => {
            if quiet_add(name) {
                p.set_typed("");
            }
        }
    }
}

/// One add sent to the hub, from the box or the menu, and its result line. `true` if the name is listed after it.
fn quiet_add(name: ft_prefs_core::prefs::ProgramName) -> bool {
    QUIET_COMMITS.with(|c| c.set(c.get() + 1));
    let short = name.short();
    let Some(done) = quiet_apply(QuietEdit::Add(name)) else { return false };
    match quiet_refusal(&done) {
        Some(why) => {
            quiet_say(&why);
            false
        }
        None => {
            quiet_say(&if matches!(done, QuietDone::Already(_)) { quiet::text::already(&short) } else { quiet::text::added(&short) });
            true
        }
    }
}

/// 移除 on the selected row.
fn quiet_remove() {
    let Some(Window { page: Page::Quiet(p), .. }) = slot() else { return };
    let Some(shown) = shown_quiet() else { return };
    let Some(name) = p.selected(&shown) else { return };
    let short = name.short();
    let Some(done) = quiet_apply(QuietEdit::Remove(name)) else { return };
    match quiet_refusal(&done) {
        Some(why) => quiet_say(&why),
        None => {
            quiet_say(&quiet::text::removed(&short));
            // 移除 is disabled with no row selected: the focus goes to the list rather than nowhere.
            if !p.remove_enabled() {
                // SAFETY: focusing our own control.
                unsafe {
                    let _ = SetFocus(Some(p.list));
                }
            }
        }
    }
}

/// The 全屏免打扰 switch: the other state asked for; the switch moves only with the answer.
fn quiet_fullscreen(on: bool) {
    let Some(done) = quiet_apply(QuietEdit::Fullscreen(on)) else { return };
    quiet_say(&quiet_refusal(&done).unwrap_or_default());
}

/// The pick menu's entries now: the programs with a window, each once, listed ones and FinalTools left out.
fn quiet_menu() -> Vec<ft_prefs_core::prefs::ProgramName> {
    let (Some(hooks), Some(shown)) = (QUIET.with(|q| q.get()), shown_quiet()) else { return Vec::new() };
    quiet::menu((hooks.candidates)(), &shown.list)
}

/// 从当前有窗口的程序中选择…: the menu under the button; choosing an entry adds it. An empty menu shows its one line
/// and adds nothing.
fn quiet_pick() {
    let Some(w) = slot() else { return };
    let Page::Quiet(p) = w.page else { return };
    let entries = quiet_menu();
    let mut r = RECT::default();
    // SAFETY: a plain query of our own control.
    let _ = unsafe { GetWindowRect(p.pick, &mut r) };
    let at = POINT { x: r.left, y: r.bottom };
    if entries.is_empty() {
        empty_pick_menu(w.hwnd, at);
        return;
    }
    let chosen = crate::dialogs::track_menu(w.hwnd, &quiet::labels(&entries), at);
    if slot().is_none() {
        return;
    }
    if let Some(name) = chosen.and_then(|i| entries.get(i).cloned()) {
        let _ = quiet_add(name);
    }
}

/// The pick menu with nothing to offer (8.1): its one row 没有可加入的程序。, disabled, so it cannot be chosen. A plain
/// system menu: the owner-drawn menus of `dialogs` have no disabled item. While it is open the thread is in popup-menu
/// mode, which the tray's and 退出's nested-loop check reads (`app.rs` `gui_thread_in_loop`).
fn empty_pick_menu(owner: HWND, at: POINT) {
    let text: Vec<u16> = quiet::text::PICK_NONE.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: a menu created, shown and destroyed here; the owner is our window; the text outlives the append.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        if AppendMenuW(menu, MF_STRING | MF_GRAYED, 1, PCWSTR(text.as_ptr())).is_ok() {
            let _ = SetForegroundWindow(owner);
            let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_TOPALIGN;
            let _ = TrackPopupMenuEx(menu, flags.0, at.x, at.y, owner, None);
            let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
        }
        let _ = DestroyMenu(menu);
    }
}

/// An owner-drawn menu item of ours (the pick menu, shown by `dialogs::track_menu` with the settings window as owner):
/// measured by the menus' own helper. `wParam` is 0 for a menu; the helper answers false for anything else.
fn menu_measured(lp: LPARAM) -> bool {
    // SAFETY: the structure the system handed us for this message.
    let m = unsafe { &mut *(lp.0 as *mut MEASUREITEMSTRUCT) };
    let done = crate::dialogs::measure_menu_item(m);
    #[cfg(feature = "desktop-tests")]
    if done {
        MENU_SEEN.with(|s| s.borrow_mut().0 += 1);
    }
    done
}

/// The same for drawing.
fn menu_drawn(lp: LPARAM) -> bool {
    // SAFETY: the structure the system handed us for this message.
    let d = unsafe { &*(lp.0 as *const DRAWITEMSTRUCT) };
    let done = crate::dialogs::draw_menu_item(d);
    #[cfg(feature = "desktop-tests")]
    if done && d.itemData != 0 {
        // The item data begins with MSAAMENUINFO (the MSAA convention `dialogs` follows): its label, as drawn.
        // SAFETY: our own item data, alive while the menu is tracked; the label has `cchWText` units there.
        let label = unsafe {
            let info = &*(d.itemData as *const windows::Win32::UI::Accessibility::MSAAMENUINFO);
            (info.dwMSAASignature == windows::Win32::UI::Accessibility::MSAA_MENU_SIG as u32 && !info.pszWText.is_null())
                .then(|| String::from_utf16_lossy(std::slice::from_raw_parts(info.pszWText.0, info.cchWText as usize)))
        };
        if let Some(label) = label {
            MENU_SEEN.with(|s| {
                let mut s = s.borrow_mut();
                if !s.1.contains(&label) {
                    s.1.push(label);
                }
            });
        }
    }
    done
}

#[cfg(feature = "desktop-tests")]
thread_local! {
    /// Test builds only: menu items the settings window measured since start, and the labels it drew, each once.
    static MENU_SEEN: std::cell::RefCell<(u64, Vec<String>)> = const { std::cell::RefCell::new((0, Vec::new())) };
}

thread_local! {
    static SHOWN_QUIET: std::cell::RefCell<Option<QuietNow>> = const { std::cell::RefCell::new(None) };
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
        Entry::Tray { .. } | Entry::Notice { .. } => return open_from_tray(page, look, hooks),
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
                        // The switch only stores the new page's first control; a notice's click puts the focus on it.
                        if let Some(n) = slot().filter(|n| n.page.id() == id) {
                            let _ = SetFocus(Some(n.page.first_focus()));
                        }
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
    let hotkeys = hotkeys_now();
    let quiet = quiet_now();
    let w = create(page.unwrap_or(pages_shown()[0]), look, &now, general.as_ref(), appearance.as_ref(), hotkeys.as_ref(), quiet.as_ref()).ok_or(refused)?;
    SHOWN_HOTKEYS.with(|s| s.set(hotkeys));
    SHOWN_QUIET.with(|s| *s.borrow_mut() = quiet);
    SHOWN.with(|s| *s.borrow_mut() = Some(now));
    SHOWN_GENERAL.with(|s| *s.borrow_mut() = general);
    SHOWN_APPEARANCE.with(|s| s.set(appearance));
    let _ = APPEARANCE_TYPED.with(appearance::TypedEdit::take);
    APPEARANCE_REFUSED.with(|r| r.set(false));
    MORE_REFUSED.with(|r| r.set(false));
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
fn create(
    id: PageId,
    look: Look,
    now: &Current,
    general: Option<&GeneralNow>,
    appearance: Option<&AppearanceNow>,
    hotkeys: Option<&HotkeysNow>,
    quiet: Option<&QuietNow>,
) -> Option<Window> {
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
            let page = Page::create(id, host, now, general, appearance, hotkeys, quiet)?;
            detach_page_input_method(host);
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

/// The settings window, when it is open (PR 9's confirms are owned by it).
pub fn window() -> Option<HWND> {
    slot().map(|w| w.hwnd)
}

/// PR 9's pages: lays the page out again after a control showed or hid.
fn relayout() {
    layout_page();
}

/// PR 9's pages: scrolls `ctls` into view.
fn scroll_into_view(ctls: &[HWND]) {
    ensure_visible(ctls);
}

/// PR 9's pages: a commit of typed text after the focus left a field, posted so the focus change finishes first.
fn post_commit_now() {
    if let Some(w) = slot() {
        post_commit(w.hwnd);
    }
}

/// PR 9's pages refresh once the message in hand is done: the app's state is then whole.
pub fn post_more_refresh() {
    if let Some(w) = slot() {
        // SAFETY: posting to our own window.
        let _ = unsafe { PostMessageW(Some(w.hwnd), WM_SETTINGS_MORE_REFRESH, WPARAM(0), LPARAM(0)) };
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
    if let Some(swallowed) = record_key(&w, msg) {
        // SAFETY: the dialog manager on our own window with a message of this thread (Tab leaves the field).
        return swallowed || unsafe { IsDialogMessageW(w.hwnd, msg).as_bool() };
    }
    if hotkeys_enter(&w, msg) {
        return true;
    }
    if matches!(w.page, Page::Form(_)) && more::pre_translate(msg) {
        return true;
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
    if let Page::Hotkeys(p) = w.page {
        let key = |vk: u16| msg.message == WM_KEYDOWN && msg.wParam.0 == usize::from(vk);
        // Enter on a focused button of the command block is its click, as on the 免打扰 page.
        if key(VK_RETURN.0) {
            if let Some(id) = p.cmd.button_id(msg.hwnd) {
                on_command(id, BN_CLICKED, msg.hwnd);
                return true;
            }
        }
        // Esc in 查找指令 clears it and never closes the window.
        if key(VK_ESCAPE.0) && msg.hwnd == p.cmd.find {
            p.cmd.set_find("");
            p.cmd.refresh_picks();
            return true;
        }
    }
    if let Page::Commands(_) = w.page {
        if msg.message == WM_KEYDOWN && msg.wParam.0 == usize::from(VK_RETURN.0) && commands::enter(msg.hwnd) {
            return true;
        }
    }
    if let Page::Quiet(p) = w.page {
        // Enter in the 程序文件名 box is 加入; Esc clears it and never closes (Q11 a). Enter on a focused button of the
        // page is its click (finding 10): the generic arm below would take it and do nothing.
        let key = |vk: u16| msg.message == WM_KEYDOWN && msg.wParam.0 == usize::from(vk);
        if key(VK_RETURN.0) && msg.hwnd == p.name {
            quiet_add_typed();
            return true;
        }
        if key(VK_ESCAPE.0) && msg.hwnd == p.name {
            p.set_typed("");
            return true;
        }
        if key(VK_RETURN.0) {
            if let Some(id) = p.button_id(msg.hwnd) {
                on_command(id, BN_CLICKED, msg.hwnd);
                return true;
            }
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
    refused.iter().any(|f| w.page.shows_reason(*f)) || APPEARANCE_REFUSED.with(|r| r.get()) || MORE_REFUSED.with(|r| r.get())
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
    cancel_recording("close");
    REFUSED.with(|r| r.borrow_mut().clear());
    APPEARANCE_REFUSED.with(|r| r.set(!appearance_commit_typed()));
    MORE_REFUSED.with(|r| r.set(!more::commit_typed()));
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
    MORE_REFUSED.with(|r| r.set(!more::commit_typed()));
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
    let hotkeys = hotkeys_now();
    let quiet = quiet_now();
    cancel_recording("page switch");
    // Q11 (a): the 程序文件名 box's text is discarded with the page; nothing is added.
    w.page.destroy();
    let page = match Page::create(id, w.host, &now, general.as_ref(), appearance.as_ref(), hotkeys.as_ref(), quiet.as_ref()) {
        Some(p) => p,
        None => {
            log("settings: a page could not be created");
            match Page::create(w.page.id(), w.host, &now, general.as_ref(), appearance.as_ref(), hotkeys.as_ref(), quiet.as_ref()) {
                Some(p) => p,
                None => return,
            }
        }
    };
    detach_page_input_method(w.host);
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
    SHOWN_HOTKEYS.with(|s| s.set(hotkeys));
    SHOWN_QUIET.with(|s| *s.borrow_mut() = quiet);
    let _ = APPEARANCE_TYPED.with(appearance::TypedEdit::take);
    layout_page();
    if page.id() == PageId::Hotkeys {
        hotkeys_retry();
    }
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
    if let Some(said) = w.page.commands_command(id, code) {
        return commands::command(said);
    }
    if let Some(said) = w.page.hotkeys_command(id, code) {
        return hotkeys_command(said);
    }
    if let Some(edit) = w.page.general_command(id, code) {
        general_click(edit);
        return;
    }
    if let Some(said) = w.page.quiet_command(id, code) {
        match said {
            quiet::QuietSaid::Nothing => {}
            quiet::QuietSaid::Fullscreen(on) => quiet_fullscreen(on),
            quiet::QuietSaid::Add => quiet_add_typed(),
            quiet::QuietSaid::Remove => quiet_remove(),
            quiet::QuietSaid::Pick => quiet_pick(),
            quiet::QuietSaid::Selected => {
                if let (Page::Quiet(p), Some(now)) = (w.page, shown_quiet()) {
                    p.selection_changed(&now);
                }
            }
        }
        return;
    }
    if let Page::Form(_) = w.page {
        more::command(id, code);
        return;
    }
    if let Some(now) = SHOWN_APPEARANCE.with(|s| s.get()) {
        match w.page.appearance_command(id, code, &now) {
            None | Some(appearance::AppearanceSaid::Nothing) => {}
            Some(appearance::AppearanceSaid::Edit(e)) => return appearance_choose(e, now),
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
                if let Some(id) = controls::selected_row(w.pages).and_then(|r| pages_shown().get(r).copied()) {
                    if id != w.page.id() {
                        switch_to(id);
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
        WM_MEASUREITEM if wp.0 == 0 && menu_measured(lp) => Some(LRESULT(1)),
        WM_DRAWITEM if wp.0 == 0 && menu_drawn(lp) => Some(LRESULT(1)),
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
        // S3: the window's own move, size or menu loop runs with this window still active, so no deactivation
        // ends a recording; it ends as the loop starts. The default handling goes on.
        WM_ENTERSIZEMOVE | WM_ENTERMENULOOP => {
            cancel_recording(if msg == WM_ENTERSIZEMOVE { "move or size loop" } else { "menu loop" });
            None
        }
        WM_ACTIVATE => {
            let state = low(wp.0);
            if state == WA_INACTIVE {
                cancel_recording("deactivated");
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
            // And the 快捷键 page tries again what the system refused (section 5).
            if w.page.id() == PageId::Hotkeys {
                hotkeys_retry();
            }
            Some(LRESULT(0))
        }
        WM_CLOSE => {
            if w.is_some() {
                close_asked(hwnd);
            }
            Some(LRESULT(0))
        }
        WM_SETTINGS_MORE_REFRESH => {
            if !CLOSING.with(|c| c.get()) {
                more::refresh();
            }
            Some(LRESULT(0))
        }
        WM_SETTINGS_BIND => {
            if let Some(pick) = BIND.with(|b| b.borrow_mut().take()) {
                bind_on_hotkeys(pick);
            }
            Some(LRESULT(0))
        }
        WM_SETTINGS_COMMIT => {
            if !CLOSING.with(|c| c.get()) {
                appearance_commit_left();
                more::commit_left();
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
            // The 指令 page lets go of its rows, names and pending work before any later refresh could reach it.
            commands::dispose();
            // Sketch 3.2: the window's destruction ends a recording, on every path, a close in progress too.
            if end_hotkeys_page() {
                log("settings: recording ended (window destroyed)");
            }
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
                // PR 9's form: its controls went with the window (G2-3).
                more::forget();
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
        WM_MEASUREITEM if wp.0 == 0 && menu_measured(lp) => Some(LRESULT(1)),
        WM_DRAWITEM if wp.0 == 0 && menu_drawn(lp) => Some(LRESULT(1)),
        WM_MEASUREITEM => Some(measure(hwnd, lp, CHOICE_ROW_DIP)),
        WM_DRAWITEM => {
            let w = w?;
            // SAFETY: the structure the control handed us for this message.
            let d = unsafe { &*(lp.0 as *const DRAWITEMSTRUCT) };
            match w.page {
                Page::Hotkeys(p) if p.field_slot(d.hwndItem).is_some() => {
                    let (text, recording) = hotkeys_field_part(d.hwndItem);
                    controls::draw_hotkey_field(d, &text, recording, &w.palette, w.font, w.dpi);
                }
                Page::Hotkeys(p) if d.hwndItem == p.summon_default || d.hwndItem == p.history_default => {
                    controls::draw_button(d, hotkeys::text::DEFAULT, &w.palette, w.font, w.dpi);
                }
                Page::Form(_) if more::is_button(d.hwndItem) => {
                    controls::draw_button(d, &crate::dialogs::text_of(d.hwndItem), &w.palette, w.font, w.dpi);
                }
                // G2-4: a command row's marks are drawn whole after its main part.
                Page::Hotkeys(p) if d.hwndItem == p.cmd.list => {
                    command_hotkeys::draw_row(d, &w.palette, w.font, layout::scale(ROW_PAD_DIP, w.dpi));
                }
                Page::Hotkeys(p) if p.cmd.button_text(d.hwndItem).is_some() => {
                    controls::draw_button(d, p.cmd.button_text(d.hwndItem).unwrap_or_default(), &w.palette, w.font, w.dpi);
                }
                Page::Commands(p) if d.hwndItem == p.list => {
                    commands::draw_row(d, &w.palette, w.font, w.dpi);
                }
                Page::Commands(p) if p.is_button(d.hwndItem) => {
                    let text = crate::dialogs::text_of(d.hwndItem);
                    // PR 8: a disabled 绑定快捷键 draws its text in `secondary`, as 免打扰's 移除.
                    let mut palette = w.palette;
                    if d.itemState.0 & windows::Win32::UI::Controls::ODS_DISABLED.0 != 0 {
                        palette.text = palette.secondary;
                    }
                    controls::draw_button(d, &text, &palette, w.font, w.dpi);
                }
                Page::Quiet(p) if p.button_text(d.hwndItem).is_some() => {
                    // A disabled 移除 draws its text in `secondary`.
                    let mut palette = w.palette;
                    if d.itemState.0 & windows::Win32::UI::Controls::ODS_DISABLED.0 != 0 {
                        palette.text = palette.secondary;
                    }
                    controls::draw_button(d, p.button_text(d.hwndItem).unwrap_or_default(), &palette, w.font, w.dpi);
                }
                Page::Quiet(p) if d.hwndItem == p.list => {
                    let row = if d.itemID == u32::MAX { String::new() } else { controls::row_text(d.hwndItem, d.itemID as usize) };
                    quiet::draw_row(d, &row, &w.palette, w.font, w.dpi);
                }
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
        // REQ-426: files dropped on the 指令 page, the only page that takes them.
        WM_DROPFILES => {
            commands::dropped(windows::Win32::UI::Shell::HDROP(wp.0 as *mut _));
            Some(LRESULT(0))
        }
        commands::WM_COMMANDS_CHECKED => {
            commands::rechecked();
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
    // The 指令 page's hold is written with or without a window, so a test sees it let go after a close.
    let Some(s) = snapshot() else { return commands::kept_line() };
    let esc = |v: &str| v.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r");
    let mut out = String::new();
    out.push_str(&format!("settings_hwnd\t{}\n", s.hwnd.0 as usize));
    out.push_str(&format!("settings_page\t{}\n", s.page.title()));
    out.push_str(&format!("settings_pages\t{}\n", pages_shown().iter().map(|p| p.title()).collect::<Vec<_>>().join(",")));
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
    if let Some(h) = &s.hotkeys {
        out.push_str(&hotkeys_lines(h));
    }
    out.push_str(&commands::test_lines(esc));
    out.push_str(&commands::kept_line());
    if let Some(q) = &s.quiet {
        out.push_str(&format!("settings_quiet_line\t{}\n", esc(&q.line)));
        out.push_str(&format!("settings_quiet_selected\t{}\n", esc(&q.selected)));
        out.push_str(&format!("settings_quiet_remove\t{}\n", u8::from(q.remove_enabled)));
        out.push_str(&format!("settings_quiet_edit\t{}\n", esc(&q.edit)));
        // The entries 从当前有窗口的程序中选择… would offer now, in order, so a test chooses one by its index.
        let menu: Vec<String> = quiet_menu().iter().map(|n| esc(n.as_str())).collect();
        out.push_str(&format!("settings_quiet_menu\t{}\n", menu.join("\t")));
    }
    let (measured, drawn) = MENU_SEEN.with(|s| s.borrow().clone());
    out.push_str(&format!("settings_menu_measured\t{measured}\n"));
    let drawn: Vec<String> = drawn.iter().map(|l| esc(l)).collect();
    out.push_str(&format!("settings_menu_drawn\t{}\n", drawn.join("\t")));
    // Every open page (S8): the recorder's lines are not the 快捷键 page's, so a page switch reads `none` there.
    out.push_str(&recorder_lines());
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
        (s.hotkeys.as_ref().map_or(HWND::default(), |h| h.summon_field), "summon"),
        (s.hotkeys.as_ref().map_or(HWND::default(), |h| h.summon_default), "summon_default"),
        (s.hotkeys.as_ref().map_or(HWND::default(), |h| h.history_field), "history"),
        (s.hotkeys.as_ref().map_or(HWND::default(), |h| h.history_default), "history_default"),
        (s.hotkeys.as_ref().map_or(HWND::default(), |h| h.cmd.list), "cmd_list"),
        (s.hotkeys.as_ref().map_or(HWND::default(), |h| h.cmd.add), "cmd_add"),
        (s.hotkeys.as_ref().map_or(HWND::default(), |h| h.cmd.retarget), "cmd_retarget"),
        (s.hotkeys.as_ref().map_or(HWND::default(), |h| h.cmd.remove), "cmd_remove"),
        (s.hotkeys.as_ref().map_or(HWND::default(), |h| h.cmd.field), "cmd_field"),
        (s.hotkeys.as_ref().map_or(HWND::default(), |h| h.cmd.find), "cmd_find"),
        (s.hotkeys.as_ref().map_or(HWND::default(), |h| h.cmd.picks), "cmd_picks"),
        (commands::query_field(), "commands_query"),
        (s.quiet.as_ref().map_or(HWND::default(), |q| q.fullscreen), "fullscreen"),
        (s.quiet.as_ref().map_or(HWND::default(), |q| q.list), "list"),
        (s.quiet.as_ref().map_or(HWND::default(), |q| q.remove), "remove"),
        (s.quiet.as_ref().map_or(HWND::default(), |q| q.name), "name"),
        (s.quiet.as_ref().map_or(HWND::default(), |q| q.add), "add"),
        (s.quiet.as_ref().map_or(HWND::default(), |q| q.pick), "pick"),
    ];
    // No focus is `none` before the comparison: a page control that does not exist is a null handle too.
    let name = if focus.is_invalid() {
        "none"
    } else {
        named.iter().find(|(h, _)| *h == focus).map(|(_, n)| *n).or_else(|| more::focus_name(focus)).unwrap_or("none")
    };
    out.push_str(&format!("settings_focus\t{name}\n"));
    out.push_str(&more::test_lines());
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

/// Test builds only (WM_TEST_RECORD): the page's path for a combination recorded in a slot, or 恢复默认, without key
/// messages. `false` unless the 快捷键 page is shown.
#[cfg(feature = "desktop-tests")]
pub fn test_record(wp: usize) -> bool {
    if slot_page_hotkeys().is_none() {
        return false;
    }
    let slot = if wp & (1 << 16) != 0 { ft_prefs_core::table::Slot::History } else { ft_prefs_core::table::Slot::Summon };
    if wp & (1 << 31) != 0 {
        hotkeys_apply(HotkeysEdit::Default(slot));
        return true;
    }
    let bit = |n: u32| wp & (1 << n) != 0;
    let hk = ft_common::summon::Hotkey { ctrl: bit(8), alt: bit(9), shift: bit(10), win: bit(11), virtual_key: (wp & 0xFF) as u16 };
    // The page's path from a result: the field recorded, the recorder ended with it (a refusal arms it again).
    hotkeys_arm(slot);
    RECORDING.with(|r| r.set(hotkeys::Recording { slot: Some(slot), recorder: ft_prefs_core::recorder::Recorder::OFF }));
    hotkeys_apply(HotkeysEdit::Record(slot, hk));
    true
}

/// Test builds only (WM_TEST_QUIET, 8.3): the 免打扰 page's own handlers, as a click or a key would reach them. The
/// low word: 1 the switch clicked; 2 加入 clicked; 3 移除 clicked; 4 the menu's entry n (the high word) chosen; 5 the
/// focus to the 程序文件名 box; 6 the row n (the high word) selected, as a click on it; 7 the page shown, the focus on
/// its first control. 1 if done, 0 when the page is not shown (7 aside) or the entry or row does not exist.
#[cfg(feature = "desktop-tests")]
pub fn test_quiet(wp: usize) -> isize {
    let n = (wp >> 16) & 0xFFFF;
    if wp & 0xFFFF == 7 {
        return match pages_shown().iter().position(|p| *p == PageId::Quiet) {
            Some(i) => test_command(TestCommand::Page(pages_shown()[i])),
            None => 0,
        };
    }
    let Some(Window { page: Page::Quiet(p), host: w_host, .. }) = slot() else { return 0 };
    let click = |id: u16, ctl: HWND| {
        on_command(id, BN_CLICKED, ctl);
        1
    };
    match wp & 0xFFFF {
        1 => click(quiet::ID_FULLSCREEN_PUB, p.fullscreen),
        2 => click(quiet::ID_ADD_PUB, p.add),
        3 => click(quiet::ID_REMOVE_PUB, p.remove),
        4 => match quiet_menu().get(n).cloned() {
            Some(name) => {
                let _ = quiet_add(name);
                1
            }
            None => 0,
        },
        5 => {
            // SAFETY: focusing our own control.
            unsafe {
                let _ = SetFocus(Some(p.name));
            }
            remember_focus(p.name);
            1
        }
        // 从当前有窗口的程序中选择… clicked: posted, so the menu's own loop runs from the window's queue and this
        // command returns at once.
        8 => {
            // SAFETY: posting to our own window.
            let posted = unsafe { PostMessageW(Some(w_host), WM_COMMAND, WPARAM(((BN_CLICKED as usize) << 16) | usize::from(quiet::ID_PICK_PUB)), LPARAM(p.pick.0 as isize)) };
            isize::from(posted.is_ok())
        }
        6 => match shown_quiet() {
            Some(now) if n < now.list.iter().count() => {
                controls::select_row(p.list, Some(n));
                p.selection_changed(&now);
                1
            }
            _ => 0,
        },
        _ => 0,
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
                // Only a page reached takes the focus to its first control: a held switch leaves it where it was, so
                // the reason stays in view.
                if let Some(n) = slot().filter(|n| n.page.id() == id) {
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
    /// The 快捷键 page's controls and what they show, when it is the page shown. Test builds only (S7).
    #[cfg(feature = "desktop-tests")]
    pub hotkeys: Option<HotkeysShown>,
    /// The 免打扰 page's controls and what they show, when it is the page shown.
    pub quiet: Option<QuietShown>,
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

/// The 免打扰 page as shown: its controls in tab order, the switch, the selected name, whether 移除 is enabled, the box's
/// text and the result line.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct QuietShown {
    pub fullscreen: HWND,
    pub list: HWND,
    pub remove: HWND,
    pub name: HWND,
    pub add: HWND,
    pub pick: HWND,
    pub on: bool,
    /// The selected name in full, empty when none is.
    pub selected: String,
    pub remove_enabled: bool,
    pub edit: String,
    pub line: String,
}

fn quiet_shown(p: &quiet::Page) -> QuietShown {
    QuietShown {
        fullscreen: p.fullscreen,
        list: p.list,
        remove: p.remove,
        name: p.name,
        add: p.add,
        pick: p.pick,
        on: controls::checked(p.fullscreen),
        selected: shown_quiet().and_then(|n| p.selected(&n)).map(|n| n.as_str().to_string()).unwrap_or_default(),
        remove_enabled: p.remove_enabled(),
        edit: p.typed(),
        line: p.line_text(),
    }
}

/// The 快捷键 page as shown: its controls in tab order, the fields' texts and the two lines. Test builds only (S7).
#[cfg(feature = "desktop-tests")]
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct HotkeysShown {
    pub summon_field: HWND,
    pub summon_default: HWND,
    pub history_field: HWND,
    pub history_default: HWND,
    /// The stored names the fields draw.
    pub summon_text: String,
    pub history_text: String,
    /// The fields' window texts, which a screen reader reads (R4).
    pub windows: [String; 2],
    pub reasons: [String; 2],
    /// PR 8: the command block's rows, selected row, field window text, line and status line.
    pub cmd_rows: Vec<String>,
    pub cmd_selected: Option<u32>,
    pub cmd_window: String,
    pub cmd_reason: String,
    pub cmd_status: String,
    pub cmd_picks: Vec<String>,
    /// The match selected in the picker, by its name.
    pub cmd_picked: String,
    pub cmd: command_hotkeys::Block,
}

#[cfg(feature = "desktop-tests")]
fn hotkeys_shown(p: &hotkeys::Page) -> HotkeysShown {
    use ft_prefs_core::table::Slot;
    let part = |slot: Slot| hotkeys_field_part(p.field(slot)).0;
    HotkeysShown {
        summon_field: p.summon,
        summon_default: p.summon_default,
        history_field: p.history,
        history_default: p.history_default,
        summon_text: part(Slot::Summon),
        history_text: part(Slot::History),
        windows: [crate::dialogs::text_of(p.summon), crate::dialogs::text_of(p.history)],
        reasons: [p.reason_text(Slot::Summon), p.reason_text(Slot::History)],
        cmd_rows: (0..controls::rows(p.cmd.list)).map(|i| controls::row_text(p.cmd.list, i)).collect(),
        cmd_selected: command_hotkeys::selected().map(|b| b.get()),
        cmd_window: crate::dialogs::text_of(p.cmd.field),
        cmd_reason: p.cmd.reason_text(),
        cmd_status: p.cmd.status_text(),
        cmd_picks: (0..controls::rows(p.cmd.picks)).map(|i| controls::row_text(p.cmd.picks, i)).collect(),
        cmd_picked: p.cmd.picked().map(|k| k.name).unwrap_or_default(),
        cmd: p.cmd,
    }
}

/// Test builds only: `settings_summon`, `settings_history` (the stored names), `settings_summon_reason`,
/// `settings_history_reason`, `settings_summon_window` and `settings_history_window` (the fields' window texts). Each
/// key once, so a missing line is a failure in the test, not an empty value.
#[cfg(feature = "desktop-tests")]
fn hotkeys_lines(h: &HotkeysShown) -> String {
    // As `test_lines` writes its values.
    let esc = |v: &str| v.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r");
    let mut out = String::new();
    out.push_str(&format!("settings_summon\t{}\n", esc(&h.summon_text)));
    out.push_str(&format!("settings_history\t{}\n", esc(&h.history_text)));
    out.push_str(&format!("settings_summon_reason\t{}\n", esc(&h.reasons[0])));
    out.push_str(&format!("settings_history_reason\t{}\n", esc(&h.reasons[1])));
    out.push_str(&format!("settings_summon_window\t{}\n", esc(&h.windows[0])));
    out.push_str(&format!("settings_history_window\t{}\n", esc(&h.windows[1])));
    // PR 8: `settings_cmd_rows` (the list's rows, joined by ` | `), `settings_cmd_selected` (a binding or `none`),
    // `settings_cmd_window`, `settings_cmd_reason`, `settings_cmd_status` and `settings_cmd_picks`.
    out.push_str(&format!("settings_cmd_rows\t{}\n", esc(&h.cmd_rows.join(" | "))));
    out.push_str(&format!("settings_cmd_selected\t{}\n", h.cmd_selected.map_or_else(|| "none".to_string(), |b| b.to_string())));
    out.push_str(&format!("settings_cmd_window\t{}\n", esc(&h.cmd_window)));
    out.push_str(&format!("settings_cmd_reason\t{}\n", esc(&h.cmd_reason)));
    out.push_str(&format!("settings_cmd_status\t{}\n", esc(&h.cmd_status)));
    out.push_str(&format!("settings_cmd_picks\t{}\n", esc(&h.cmd_picks.join(" | "))));
    out.push_str(&format!("settings_cmd_picked\t{}\n", esc(&h.cmd_picked)));
    out
}

/// Test builds only, for every open page (S8): `settings_recording` (`none`, `summon`, `history`, from `RECORDING`),
/// `settings_recorder_seen` (main key-downs, WM_HOTKEY, other key-ups and modifier key-ups of the current attempt,
/// tab-separated, from `SEEN`) and `settings_menu_mode` (1 if GetGUIThreadInfo gives GUI_INMENUMODE or
/// GUI_SYSTEMMENUMODE).
#[cfg(feature = "desktop-tests")]
fn recorder_lines() -> String {
    let rec = RECORDING.with(|r| r.get());
    let recording = match rec.slot.filter(|_| rec.recorder.recording()) {
        None => "none",
        Some(ft_prefs_core::table::Slot::Summon) => "summon",
        Some(ft_prefs_core::table::Slot::History) => "history",
        Some(ft_prefs_core::table::Slot::Command(b)) if b == ft_prefs_core::table::Binding::NEW => "command new",
        Some(ft_prefs_core::table::Slot::Command(_)) => "command",
    };
    let s = SEEN.with(|s| s.get());
    let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // SAFETY: a plain query of this thread's state; the structure is sized and outlives the call.
    let menu = unsafe { GetGUIThreadInfo(windows::Win32::System::Threading::GetCurrentThreadId(), &mut info) }.is_ok()
        && (info.flags.0 & (GUI_INMENUMODE.0 | GUI_SYSTEMMENUMODE.0)) != 0;
    format!(
        "settings_recording\t{recording}\nsettings_recorder_seen\t{}\t{}\t{}\t{}\nsettings_menu_mode\t{}\n",
        s.downs,
        s.hotkeys,
        s.ups,
        s.modifier_ups,
        u8::from(menu)
    )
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
            Page::Hotkeys(_) | Page::Commands(_) | Page::Quiet(_) | Page::Form(_) => (None, none, none, String::new(), None),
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
            #[cfg(feature = "desktop-tests")]
            hotkeys: if let Page::Hotkeys(h) = w.page { Some(hotkeys_shown(&h)) } else { None },
            quiet: if let Page::Quiet(q) = w.page { Some(quiet_shown(&q)) } else { None },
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
        #[cfg(feature = "desktop-tests")]
        hotkeys: None,
        quiet: None,
        waiting: pending(|q| q.fields()),
        dpi: w.dpi,
        font_px: font_px_held(&w),
        scroll: w.scroll,
        content: w.content,
        // SAFETY: a plain query.
        iconic: unsafe { IsIconic(w.hwnd).as_bool() },
    })
}

/// The launcher's test-only `--no-ime` for the settings window (decisions.md item 26): set by `app.rs` only in a
/// desktop-tests build started with it, so a normal start never sets it and the window keeps its input method.
pub fn detach_input_method() {
    DETACH_IME.with(|d| d.set(true));
}

/// Under `--no-ime`, the page host's child windows get no input method, so a test's typed letters reach an edit as
/// typed. Called after each page is built: `IACE_CHILDREN` "associates the input method context only with child
/// windows" present at the call, and "any child window that is created after this function has been called will not
/// be affected" (Microsoft, ImmAssociateContextEx). The page's controls are the host's direct children.
fn detach_page_input_method(host: HWND) {
    if !DETACH_IME.with(|d| d.get()) {
        return;
    }
    IME_CALLS.with(|c| c.set(c.get() + 1));
    // SAFETY: our own window, on the thread that created it.
    unsafe {
        let _ = ImmAssociateContextEx(host, HIMC::default(), IACE_CHILDREN);
    }
}

thread_local! {
    /// `--no-ime` (see [`detach_input_method`]); false in a normal start.
    static DETACH_IME: Cell<bool> = const { Cell::new(false) };
    /// The `ImmAssociateContextEx` calls made, for the unit test that a normal start makes none.
    static IME_CALLS: Cell<u64> = const { Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_normal_start_detaches_no_input_method() {
        // A fresh thread is a normal start: the flag is unset, so building a page makes no call.
        std::thread::spawn(|| {
            detach_page_input_method(HWND::default());
            assert_eq!(IME_CALLS.with(|c| c.get()), 0, "no ImmAssociateContextEx call without --no-ime");
            detach_input_method();
            detach_page_input_method(HWND::default());
            assert_eq!(IME_CALLS.with(|c| c.get()), 1, "one call per page built under --no-ime");
        })
        .join()
        .unwrap();
    }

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

    #[test]
    fn fix1_enter_after_a_passing_recorder_arms_the_field() {
        use ft_prefs_core::table::Slot;
        // R5: a hand edit left the recorder quiet with nothing in hand; it passes the plain Enter and goes off. That
        // Enter arms the field, as when nothing records; ae7bdcc returned the recorder's pass and lost it.
        assert_eq!(key_route(Some(None), Some(Slot::Summon)), KeyRoute::Arm(Slot::Summon));
        assert_eq!(key_route(None, Some(Slot::History)), KeyRoute::Arm(Slot::History));
        // The recorder's own answer is final, Enter or not: the consumed message in hand stays swallowed.
        assert_eq!(key_route(Some(Some(true)), Some(Slot::Summon)), KeyRoute::Answer(true));
        assert_eq!(key_route(Some(Some(false)), None), KeyRoute::Answer(false));
        assert_eq!(key_route(Some(None), None), KeyRoute::Pass);
        assert_eq!(key_route(None, None), KeyRoute::Pass);
    }

    #[test]
    fn fix1_the_window_s_destruction_ends_the_recording_and_clears_the_page() {
        use ft_prefs_core::recorder::{Input, Recorder, Step};
        use ft_prefs_core::table::Slot;
        // R7, sketch 3.2: whatever path destroyed the window, nothing of its page is left.
        let mut recorder = Recorder::OFF;
        assert_eq!(recorder.step(Input::Arm), Step::Armed);
        RECORDING.with(|r| r.set(hotkeys::Recording { slot: Some(Slot::Summon), recorder }));
        IN_HAND.with(|i| i.set(true));
        HOTKEY_SAID.with(|s| *s.borrow_mut() = Some((HWND(std::ptr::dangling_mut()), Slot::Summon, "x".to_string())));
        // Fix 2, S6: the rows shown are set too, so the test fails when their reset is removed.
        let row = ft_prefs_core::table::Row { stored: ft_common::summon::Hotkey::DEFAULT, status: ft_prefs_core::table::Status::Unavailable(ft_prefs_core::table::Why::Taken) };
        SHOWN_HOTKEYS.with(|s| s.set(Some(hotkeys::HotkeysNow { summon: row, history: row })));
        assert!(SHOWN_HOTKEYS.with(|s| s.get()).is_some(), "the rows shown are set before the destruction");
        assert!(end_hotkeys_page(), "the recording ended");
        assert!(!recording() && !swallowing(), "nothing records or swallows after the window is gone");
        assert!(RECORDING.with(|r| r.get()).slot.is_none());
        assert!(!IN_HAND.with(|i| i.get()));
        assert!(SHOWN_HOTKEYS.with(|s| s.get()).is_none());
        assert!(HOTKEY_SAID.with(|s| s.borrow().is_none()));
        assert!(!end_hotkeys_page(), "a second end has nothing to end");
    }

    /// B12 (sketch v4 12.1): a row that has just become Lost shows its own line, never a refusal said earlier for that
    /// slot; the other slot's refusal stays.
    #[test]
    fn a_row_that_becomes_lost_drops_an_earlier_refusal_line() {
        use ft_prefs_core::table::{HotkeyId, Row, Slot, Status, Why};
        let k = ft_common::summon::Hotkey::DEFAULT;
        let held = Row { stored: k, status: Status::Registered(HotkeyId::from_message(1).expect("an id")) };
        let lost = Row { stored: k, status: Status::Unavailable(Why::Lost) };
        SHOWN_HOTKEYS.with(|s| s.set(Some(hotkeys::HotkeysNow { summon: held, history: held })));
        HOTKEY_SAID.with(|s| *s.borrow_mut() = Some((HWND::default(), Slot::Summon, "older refusal".to_string())));
        hotkeys_changed(&hotkeys::HotkeysNow { summon: lost, history: held });
        assert!(HOTKEY_SAID.with(|s| s.borrow().is_none()), "the summon's older refusal is dropped");
        // A row that was already Lost keeps a line said since.
        HOTKEY_SAID.with(|s| *s.borrow_mut() = Some((HWND::default(), Slot::Summon, "said since".to_string())));
        hotkeys_changed(&hotkeys::HotkeysNow { summon: lost, history: held });
        assert!(HOTKEY_SAID.with(|s| s.borrow().as_ref().is_some_and(|(_, _, t)| t == "said since")));
        // The history's refusal is not the summon's.
        HOTKEY_SAID.with(|s| *s.borrow_mut() = Some((HWND::default(), Slot::History, "history's".to_string())));
        SHOWN_HOTKEYS.with(|s| s.set(Some(hotkeys::HotkeysNow { summon: held, history: held })));
        hotkeys_changed(&hotkeys::HotkeysNow { summon: lost, history: held });
        assert!(HOTKEY_SAID.with(|s| s.borrow().as_ref().is_some_and(|(_, slot, _)| *slot == Slot::History)));
        SHOWN_HOTKEYS.with(|s| s.set(None));
        HOTKEY_SAID.with(|s| *s.borrow_mut() = None);
    }

    /// Q11 (a): the commit counter is session-wide; nothing but an add sent to the hub raises it, and with no page
    /// and no hooks nothing is sent.
    #[test]
    fn the_quiet_commit_count_is_raised_only_by_an_add_sent_to_the_hub() {
        let before = quiet_commits();
        quiet_add_typed();
        quiet_remove();
        assert_eq!(quiet_commits(), before, "no page shown: nothing sent");
    }
}
