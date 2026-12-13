//! The notification-area icon (04-preferences' REQ-411): one icon on the launcher window, its menu, and the rule that
//! turns a click into a show or a hide. The shell is reached from this module alone: [`sync`], [`resync`], [`close`]
//! and [`refresh_icon`] send `Shell_NotifyIconW`; [`anchor`] asks `Shell_NotifyIconGetRect`. The start, the switch, a
//! hand edit of `preferences.json`, the retry timer, `TaskbarCreated`, a display change and the close path all go
//! through them, so one idempotent rule decides every call.
//!
//! The shell's call is a cross-process send. Whether it lets sent messages into the window procedure while it waits is
//! not stated on the `Shell_NotifyIconW` page and is treated as possible. So the tray's state is never borrowed across
//! a call: the data the call needs is copied out first, the call is made with the cell free, and the outcome is applied
//! after. A request made while a call is in flight only sets a flag; when the outermost call returns, the flags are
//! carried out against the state then (the last 托盘图标 asked, whether the icon is shown), never against arguments
//! recorded earlier, and a close wins over the rest. A close is terminal: from its first moment until a new install,
//! every request is ignored. A state read answers at any time.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use ft_launcher_core::surface::Mode;
use windows::core::{w, GUID};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconGetRect, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIM_SETVERSION, NINF_KEY, NIN_SELECT, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, NOTIFYICON_VERSION_4, NOTIFY_ICON_MESSAGE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetCursorPos, RegisterWindowMessageW, HICON, WM_CONTEXTMENU, WM_LBUTTONDOWN, WM_MOUSEMOVE,
};

use crate::dialogs::MenuEntry;
use crate::tray_icon;
use crate::util::log;

pub const UID: u32 = 1;
pub const TIP: &str = "FinalTools";
/// `NIN_KEYSELECT` is a macro in the SDK (`NIN_SELECT | NINF_KEY`) with no binding in `windows` 0.101.
pub const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
/// How long a failed add is kept out of the log after one was written (sketch 1.3: once a minute at most).
const FAIL_LOG_GAP: Duration = Duration::from_secs(60);

/// The shell's notification call, as a function a unit test can replace.
type Notify = fn(NOTIFY_ICON_MESSAGE, &NOTIFYICONDATAW) -> bool;
/// The shell's rectangle query for the icon of a window, as a function a unit test can replace.
type RectQuery = fn(HWND) -> Option<RECT>;

thread_local! {
    /// The tray, outside the app state: a shell call may let sent messages in, and none of them finds a cell borrowed.
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
    /// The registered `TaskbarCreated` id, read by the window procedure for every message without borrowing the tray;
    /// 0 before [`install`] or when registration failed: then no message matches.
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    /// What [`notify`] calls: the shell, or a unit test's stand-in.
    static NOTIFY: Cell<Notify> = Cell::new(shell_notify);
    /// What [`anchor`] asks: the shell, or a unit test's stand-in.
    static RECT_QUERY: Cell<RectQuery> = Cell::new(shell_rect);
}

fn shell_rect(hwnd: HWND) -> Option<RECT> {
    let id = NOTIFYICONIDENTIFIER { cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: hwnd, uID: UID, guidItem: GUID::zeroed() };
    // SAFETY: a plain query with a sized identifier.
    unsafe { Shell_NotifyIconGetRect(&id) }.ok()
}

fn shell_notify(action: NOTIFY_ICON_MESSAGE, nid: &NOTIFYICONDATAW) -> bool {
    // SAFETY: the structure is sized and filled; the window is ours.
    unsafe { Shell_NotifyIconW(action, nid) }.as_bool()
}

/// One shell call. Made with the tray's cell free: the caller has copied `nid` out and set `in_flight`.
fn notify(action: NOTIFY_ICON_MESSAGE, nid: &NOTIFYICONDATAW) -> bool {
    NOTIFY.with(|n| n.get())(action, nid)
}

pub struct Tray {
    hwnd: HWND,
    /// The message the icon's events arrive as (`uCallbackMessage`).
    callback: u32,
    /// The icon the shell holds now: one of `tray_icon`'s process-life icons, or a remake after a DPI change.
    icon: HICON,
    /// `icon` is a remake, this module's to destroy once the shell has let go of it.
    icon_is_remake: bool,
    /// The side the icon was drawn for.
    px: i32,
    /// Remade icons the shell has been told to drop; destroyed on the close path after `NIM_DELETE`.
    retired: Vec<HICON>,
    shown: bool,
    adds: u32,
    resyncs: u32,
    /// Shell calls that were refused: an add the modify did not rescue, or a delete.
    fails: u32,
    /// What the icon's last press saw.
    mark: Option<ClickMark>,
    last_fail_log: Option<Instant>,
    /// The last 托盘图标 asked (every change of the preference asks a sync); what a carried-out request acts on.
    wanted: bool,
    /// A shell call is in flight with the cell free; what is asked meanwhile is flagged in `deferred`.
    in_flight: bool,
    deferred: Deferred,
    /// A close has started: every later request is ignored until a new install.
    closing: bool,
    /// A request ignored while closing was logged already.
    closing_noted: bool,
}

/// What was asked while a shell call was in flight, as flags only, carried out once it has returned.
#[derive(Default)]
struct Deferred {
    /// The close path's rest, run once the icon is deleted.
    close: Option<fn()>,
    resync: bool,
    sync: bool,
    refresh: bool,
}

impl Deferred {
    fn is_empty(&self) -> bool {
        self.close.is_none() && !self.resync && !self.sync && !self.refresh
    }

    fn describe(&self) -> String {
        let mut parts = Vec::new();
        if self.close.is_some() {
            parts.push("close".to_string());
        }
        if self.resync {
            parts.push("resync".to_string());
        }
        if self.sync {
            parts.push("sync".to_string());
        }
        if self.refresh {
            parts.push("refresh".to_string());
        }
        parts.join(", ")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncOutcome {
    Added,
    Modified,
    Removed,
    Unchanged,
    Failed,
}

/// How a request to this module ended: run now, recorded for the end of the shell call in flight, ignored because a
/// close has started, or no tray installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    Done(SyncOutcome),
    Deferred,
    Ignored,
    NoTray,
}

/// The counters and the mark, for the test state line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counts {
    pub shown: bool,
    pub adds: u32,
    pub resyncs: u32,
    pub fails: u32,
    pub mark: Option<ClickMark>,
}

/// The event a `WM_TRAY` message carries, decoded from version 4's packing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    /// `WM_MOUSEMOVE` over the icon.
    Hover,
    /// `WM_LBUTTONDOWN` on the icon.
    Press,
    /// `NIN_SELECT`, or `NIN_KEYSELECT` from the keyboard.
    Select { at: POINT, keyboard: bool },
    /// `WM_CONTEXTMENU`; from the keyboard when the point is (-1, -1).
    ContextMenu { at: POINT, keyboard: bool },
    Other(u32),
}

/// What the input window was doing when the pointer last pressed on the icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClickMark {
    pub shown_at_press: Option<Mode>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectAction {
    Summon,
    Hide(Mode),
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayCommand {
    ShowInput,
    ClipboardHistory,
    Settings,
    Quit,
}

impl Tray {
    fn new(hwnd: HWND, callback: u32) -> Tray {
        Tray {
            hwnd,
            callback,
            icon: HICON::default(),
            icon_is_remake: false,
            px: 0,
            retired: Vec::new(),
            shown: false,
            adds: 0,
            resyncs: 0,
            fails: 0,
            mark: None,
            last_fail_log: None,
            wanted: false,
            in_flight: false,
            deferred: Deferred::default(),
            closing: false,
            closing_noted: false,
        }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: UID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: self.callback,
            hIcon: self.icon,
            ..Default::default()
        };
        for (i, u) in TIP.encode_utf16().take(nid.szTip.len() - 1).enumerate() {
            nid.szTip[i] = u;
        }
        nid
    }

    /// The icon for the primary DPI now: the process-life small icon while its side is the one asked, else a remake.
    /// The process-life icon keeps the side it was drawn at, so a first reveal after a DPI change while hidden is
    /// remade too.
    fn ensure_icon(&mut self) {
        let px = tray_icon::small_px();
        if self.icon.is_invalid() {
            let (icon, side) = tray_icon::small_with_side();
            self.icon = icon;
            self.icon_is_remake = false;
            self.px = side;
        }
        if self.icon.is_invalid() || px != self.px {
            if let Some(h) = tray_icon::draw(px, tray_icon::FILL, tray_icon::GLYPH) {
                if self.icon_is_remake {
                    self.retired.push(self.icon);
                }
                self.icon = h;
                self.icon_is_remake = true;
                self.px = px;
            }
        }
    }

    fn log_failure(&mut self, what: &str) {
        let now = Instant::now();
        if self.last_fail_log.is_none_or(|t| now.duration_since(t) >= FAIL_LOG_GAP) {
            log(&format!("tray: {what}"));
            self.last_fail_log = Some(now);
        }
    }
}

// ------------------------------------------------------------------------------------------------ the cell

/// Registers `TaskbarCreated` and installs the tray for this window; the shell is not called until [`sync`].
pub fn install(hwnd: HWND, callback: u32) {
    // SAFETY: registering a well-known message name.
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    TASKBAR_CREATED.with(|c| c.set(taskbar_created));
    TRAY.with(|t| *t.borrow_mut() = Some(Tray::new(hwnd, callback)));
}

/// Whether `msg` is the shell's `TaskbarCreated`, read without the tray borrowed. A failed registration is 0, and so
/// is `WM_NULL`, which every tracked menu posts: without the first test every menu would count as a shell restart.
pub fn is_taskbar_created(msg: u32) -> bool {
    let id = TASKBAR_CREATED.with(|c| c.get());
    id != 0 && msg == id
}

/// A borrow for the step before or after a shell call, never across one.
fn with<R>(f: impl FnOnce(&mut Tray) -> R) -> Option<R> {
    TRAY.with(|t| t.borrow_mut().as_mut().map(f))
}

/// Whether the shell holds the icon (as this module last saw it).
pub fn shown() -> bool {
    with(|t| t.shown).unwrap_or(false)
}

/// Whether the icon may act on a click, a select or a menu: shown, wanted and no close started. During a hide's or a
/// close's own delete the icon is still shown (the delete relies on that) but may not act.
pub fn may_act() -> bool {
    with(|t| acts(t)).unwrap_or(false)
}

fn acts(t: &Tray) -> bool {
    t.shown && t.wanted && !t.closing
}

/// The counters and the mark; `None` with no tray, or while the cell is borrowed, which no shell call makes it.
pub fn state() -> Option<Counts> {
    TRAY.with(|t| {
        let t = t.try_borrow().ok()?;
        let t = t.as_ref()?;
        Some(Counts { shown: t.shown, adds: t.adds, resyncs: t.resyncs, fails: t.fails, mark: t.mark })
    })
}

/// A press records what the input window was doing; a hover changes nothing, so the pointer moving inside the icon
/// between the press and the select cannot overwrite what the press saw.
pub fn note(ev: TrayEvent, shown_now: Option<Mode>) {
    if ev == TrayEvent::Press {
        with(|t| t.mark = Some(ClickMark { shown_at_press: shown_now }));
    }
}

/// Every select consumes the mark.
pub fn take_mark() -> Option<ClickMark> {
    with(|t| t.mark.take()).flatten()
}

// ------------------------------------------------------------------------------------------- the shell

/// What one shell call does, decided under the borrow and run with the cell free.
enum Plan {
    Nothing,
    Add(NOTIFYICONDATAW),
    Delete(NOTIFYICONDATAW),
}

/// The front every request passes: ignored while closing (logged once), flagged with `mark` while a call is in
/// flight; `None` lets it run now.
fn admit(t: &mut Tray, what: &str, mark: impl FnOnce(&mut Deferred)) -> Option<Asked> {
    if t.closing {
        if !t.closing_noted {
            t.closing_noted = true;
            log(&format!("tray: {what} asked while closing; ignored, as is every later request"));
        }
        return Some(Asked::Ignored);
    }
    if t.in_flight {
        mark(&mut t.deferred);
        return Some(Asked::Deferred);
    }
    None
}

/// The icon as 托盘图标 says: added (or modified, when a previous process of ours left it) while wanted and not shown,
/// deleted while shown and not wanted, else nothing. Flagged while a shell call is in flight; ignored while closing.
pub fn sync(wanted: bool) -> Asked {
    match with(|t| {
        t.wanted = wanted;
        admit(t, "a sync", |d| d.sync = true)
    }) {
        None => Asked::NoTray,
        Some(Some(a)) => a,
        Some(None) => Asked::Done(run_sync()),
    }
}

/// After `TaskbarCreated`: the shell lost the icon, so while it is wanted it is added again (the icon remade if the
/// primary DPI changed). Counted once; flagged while a shell call is in flight; ignored while closing.
pub fn resync(wanted: bool) -> Asked {
    match with(|t| {
        t.wanted = wanted;
        admit(t, "a resync", |d| d.resync = true)
    }) {
        None => Asked::NoTray,
        Some(Some(a)) => a,
        Some(None) => Asked::Done(run_resync()),
    }
}

/// After a display change while shown: a remake for the new primary DPI goes to the shell with `NIM_MODIFY`.
/// Flagged while a shell call is in flight; ignored while closing.
pub fn refresh_icon() -> Asked {
    let plan = with(|t| {
        if let Some(a) = admit(t, "a refresh", |d| d.refresh = true) {
            return Err(a);
        }
        if !t.shown {
            return Ok(None);
        }
        let before = t.icon;
        t.ensure_icon();
        if t.icon == before {
            return Ok(None);
        }
        t.in_flight = true;
        Ok(Some(t.data()))
    });
    match plan {
        None => Asked::NoTray,
        Some(Err(a)) => a,
        Some(Ok(None)) => Asked::Done(SyncOutcome::Unchanged),
        Some(Ok(Some(nid))) => {
            let ok = notify(NIM_MODIFY, &nid);
            with(|t| t.in_flight = false);
            if !ok {
                log("tray: NIM_MODIFY refused after a display change");
            }
            carry_out();
            Asked::Done(if ok { SyncOutcome::Modified } else { SyncOutcome::Failed })
        }
    }
}

/// The close path's start, terminal: from here on every request is ignored. The icon is deleted, the remakes are
/// destroyed, then `after` runs the rest of the close, exactly once. With no tray `after` runs at once; while a shell
/// call is in flight the whole of it waits for the call's return.
pub fn close(after: fn()) -> Asked {
    match with(|t| {
        let a = admit(t, "a close", |d| d.close = Some(after));
        if a != Some(Asked::Ignored) {
            t.closing = true;
        }
        a
    }) {
        None => {
            after();
            Asked::NoTray
        }
        Some(Some(a)) => a,
        Some(None) => Asked::Done(finish_close(after)),
    }
}

fn finish_close(after: fn()) -> SyncOutcome {
    with(|t| t.wanted = false);
    let outcome = run_call();
    with(destroy_retired);
    after();
    outcome
}

/// Whether the retry timer should run, asked by the outermost caller once its call has drained: `None` while a shell
/// call is in flight (the caller of that call decides once it has returned), once a close has started, or with no
/// tray; else whether the icon is wanted and not shown.
pub fn retry() -> Option<bool> {
    with(|t| (!t.in_flight && !t.closing).then_some(t.wanted && !t.shown)).flatten()
}

/// One sync against the state now, then whatever was flagged while its call was in flight.
fn run_sync() -> SyncOutcome {
    let outcome = run_call();
    carry_out();
    outcome
}

/// A resync, counted: while the icon is wanted it is taken as lost and added again; while it is not, the icon is left
/// as the tray last saw it, so one the shell just took is deleted, best effort.
fn run_resync() -> SyncOutcome {
    with(|t| {
        t.resyncs += 1;
        if t.wanted {
            t.shown = false;
        }
    });
    run_sync()
}

/// The shell call for the last 托盘图标 asked against the state now, in three steps: the plan under the borrow, the
/// call with the cell free, the outcome under the borrow again. Logs every change and, throttled, every failed add.
fn run_call() -> SyncOutcome {
    let Some((wanted, plan)) = with(|t| {
        let plan = match (t.wanted, t.shown) {
            (true, false) => {
                t.ensure_icon();
                t.in_flight = true;
                Plan::Add(t.data())
            }
            (false, true) => {
                t.in_flight = true;
                Plan::Delete(t.data())
            }
            _ => Plan::Nothing,
        };
        (t.wanted, plan)
    }) else {
        return SyncOutcome::Unchanged;
    };
    match plan {
        Plan::Nothing => SyncOutcome::Unchanged,
        Plan::Add(mut nid) => {
            let outcome = if notify(NIM_ADD, &nid) {
                SyncOutcome::Added
            } else if notify(NIM_MODIFY, &nid) {
                // The icon may still exist from a previous process of ours.
                SyncOutcome::Modified
            } else {
                SyncOutcome::Failed
            };
            let version_ok = outcome == SyncOutcome::Failed || {
                nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                notify(NIM_SETVERSION, &nid)
            };
            with(|t| {
                t.in_flight = false;
                match outcome {
                    SyncOutcome::Failed => {
                        t.fails += 1;
                        t.log_failure("the icon could not be added; it is tried again");
                    }
                    _ => {
                        t.shown = true;
                        if outcome == SyncOutcome::Added {
                            t.adds += 1;
                        }
                        log(&format!("tray: {outcome:?} (wanted {wanted})"));
                        if !version_ok {
                            log("tray: NIM_SETVERSION refused; the icon's events keep the old packing");
                        }
                    }
                }
            });
            outcome
        }
        Plan::Delete(nid) => {
            let ok = notify(NIM_DELETE, &nid);
            with(|t| {
                t.in_flight = false;
                // Best effort: the icon counts as gone either way, and a refused delete is counted.
                t.shown = false;
                if !ok {
                    t.fails += 1;
                    log("tray: NIM_DELETE refused; a stale icon vanishes when hovered");
                }
                log(&format!("tray: Removed (wanted {wanted})"));
            });
            SyncOutcome::Removed
        }
    }
}

/// What was flagged while the last call was in flight, against the state now: a close ends it; else a resync or a
/// sync, then a refresh. Each of these may flag more, which the call it makes carries out.
fn carry_out() {
    let Some(d) = with(|t| std::mem::take(&mut t.deferred)) else { return };
    if d.is_empty() {
        return;
    }
    log(&format!("tray: asked during a shell call, run after it: {}", d.describe()));
    if let Some(after) = d.close {
        finish_close(after);
        return;
    }
    if d.resync {
        run_resync();
    } else if d.sync {
        run_sync();
    }
    if d.refresh {
        refresh_icon();
    }
}

/// The close path's end for the icons: every retired remake, and the current remake, are destroyed once the shell
/// holds none of them (after `NIM_DELETE`).
fn destroy_retired(t: &mut Tray) {
    debug_assert!(!t.shown);
    if t.icon_is_remake {
        t.retired.push(t.icon);
        t.icon = HICON::default();
        t.icon_is_remake = false;
    }
    for h in t.retired.drain(..) {
        // SAFETY: an icon this module made and the shell no longer holds.
        let _ = unsafe { DestroyIcon(h) };
    }
}

/// One anchor for mouse and keyboard: the icon's rectangle from the shell, else the pointer. The query is a shell call
/// like the others: made with the cell free and under the in-flight flag (an outer call's flag kept), and what it let
/// in is carried out when the outermost call returns. `None` when the icon may not act then (`may_act`: a close has
/// started, or the icon went or is being hidden): the caller then shows no menu.
pub fn anchor() -> Option<POINT> {
    let (hwnd, outer) = with(|t| {
        if t.closing {
            return None;
        }
        let outer = t.in_flight;
        t.in_flight = true;
        Some((t.hwnd, outer))
    })
    .flatten()?;
    let rect = RECT_QUERY.with(|q| q.get())(hwnd);
    if !outer {
        with(|t| t.in_flight = false);
        carry_out();
    }
    if !with(|t| acts(t)).unwrap_or(false) {
        return None;
    }
    Some(rect.map_or_else(
        || {
            let mut p = POINT::default();
            // SAFETY: a plain query into a local.
            let _ = unsafe { GetCursorPos(&mut p) };
            p
        },
        |r| POINT { x: r.left, y: r.top },
    ))
}

// ------------------------------------------------------------------------------------------- pure rules

/// Version 4's packing: `LOWORD(lParam)` the event, `HIWORD(lParam)` the icon id, `wParam` the anchor point.
pub fn decode(wp: WPARAM, lp: LPARAM) -> TrayEvent {
    let event = (lp.0 as usize & 0xFFFF) as u32;
    let x = i32::from((wp.0 & 0xFFFF) as u16 as i16);
    let y = i32::from(((wp.0 >> 16) & 0xFFFF) as u16 as i16);
    let at = POINT { x, y };
    match event {
        WM_MOUSEMOVE => TrayEvent::Hover,
        WM_LBUTTONDOWN => TrayEvent::Press,
        NIN_SELECT => TrayEvent::Select { at, keyboard: false },
        NIN_KEYSELECT => TrayEvent::Select { at, keyboard: true },
        WM_CONTEXTMENU => TrayEvent::ContextMenu { at, keyboard: x == -1 && y == -1 },
        other => TrayEvent::Other(other),
    }
}

/// The toggle: a mouse select acts on what its press saw (the deactivation a click on the taskbar may cause can hide
/// the window before the select arrives); a keyboard select, or a mouse select with no mark, acts on the state now.
pub fn on_select(mark: Option<ClickMark>, keyboard: bool, shown_now: Option<Mode>) -> SelectAction {
    let seen = match (keyboard, mark) {
        (false, Some(m)) => m.shown_at_press,
        _ => shown_now,
    };
    match seen {
        Some(mode) => SelectAction::Hide(mode),
        None => SelectAction::Summon,
    }
}

/// The menu: 显示输入窗 (default), 剪贴板历史, a separator, 设置, 退出.
pub fn menu_items() -> Vec<MenuEntry> {
    vec![
        MenuEntry::Item { label: "显示输入窗".to_string(), default: true },
        MenuEntry::Item { label: "剪贴板历史".to_string(), default: false },
        MenuEntry::Separator,
        MenuEntry::Item { label: "设置".to_string(), default: false },
        MenuEntry::Item { label: "退出".to_string(), default: false },
    ]
}

/// The command of the entry at `index` of [`menu_items`]; the separator has none.
pub fn command_of(index: usize) -> Option<TrayCommand> {
    match index {
        0 => Some(TrayCommand::ShowInput),
        1 => Some(TrayCommand::ClipboardHistory),
        3 => Some(TrayCommand::Settings),
        4 => Some(TrayCommand::Quit),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{WM_APP, WM_LBUTTONUP, WM_RBUTTONUP};

    #[test]
    fn menu_items_texts_and_order() {
        let items = menu_items();
        let labels: Vec<Option<(&str, bool)>> = items
            .iter()
            .map(|e| match e {
                MenuEntry::Item { label, default } => Some((label.as_str(), *default)),
                MenuEntry::Separator => None,
            })
            .collect();
        assert_eq!(labels, [Some(("显示输入窗", true)), Some(("剪贴板历史", false)), None, Some(("设置", false)), Some(("退出", false))]);
        let commands: Vec<Option<TrayCommand>> = (0..items.len()).map(command_of).collect();
        assert_eq!(commands, [Some(TrayCommand::ShowInput), Some(TrayCommand::ClipboardHistory), None, Some(TrayCommand::Settings), Some(TrayCommand::Quit)]);
        assert_eq!(command_of(5), None);
    }

    fn packed(event: u32, x: i32, y: i32) -> (WPARAM, LPARAM) {
        let wp = ((x as i16 as u16) as usize) | (((y as i16 as u16) as usize) << 16);
        (WPARAM(wp), LPARAM((event as isize) | ((UID as isize) << 16)))
    }

    #[test]
    fn decode_version4_events() {
        let (wp, lp) = packed(WM_MOUSEMOVE, 10, 20);
        assert_eq!(decode(wp, lp), TrayEvent::Hover);
        let (wp, lp) = packed(WM_LBUTTONDOWN, 10, 20);
        assert_eq!(decode(wp, lp), TrayEvent::Press);
        let (wp, lp) = packed(NIN_SELECT, 1900, 1050);
        assert_eq!(decode(wp, lp), TrayEvent::Select { at: POINT { x: 1900, y: 1050 }, keyboard: false });
        let (wp, lp) = packed(NIN_KEYSELECT, 1900, 1050);
        assert_eq!(decode(wp, lp), TrayEvent::Select { at: POINT { x: 1900, y: 1050 }, keyboard: true });
        let (wp, lp) = packed(WM_CONTEXTMENU, 1900, 1050);
        assert_eq!(decode(wp, lp), TrayEvent::ContextMenu { at: POINT { x: 1900, y: 1050 }, keyboard: false });
        let (wp, lp) = packed(WM_CONTEXTMENU, -1, -1);
        assert_eq!(decode(wp, lp), TrayEvent::ContextMenu { at: POINT { x: -1, y: -1 }, keyboard: true });
        // A negative coordinate on a monitor left of the primary survives the packing.
        let (wp, lp) = packed(NIN_SELECT, -300, 40);
        assert_eq!(decode(wp, lp), TrayEvent::Select { at: POINT { x: -300, y: 40 }, keyboard: false });
        let (wp, lp) = packed(WM_LBUTTONUP, 0, 0);
        assert_eq!(decode(wp, lp), TrayEvent::Other(WM_LBUTTONUP));
        let (wp, lp) = packed(WM_RBUTTONUP, 0, 0);
        assert_eq!(decode(wp, lp), TrayEvent::Other(WM_RBUTTONUP));
    }

    #[test]
    fn the_select_rule() {
        let shown = Some(ClickMark { shown_at_press: Some(Mode::Launcher) });
        let hidden = Some(ClickMark { shown_at_press: None });
        assert_eq!(on_select(shown, false, Some(Mode::Launcher)), SelectAction::Hide(Mode::Launcher));
        assert_eq!(on_select(shown, false, None), SelectAction::Hide(Mode::Launcher), "the deactivation hid it already: the hide is idempotent");
        assert_eq!(on_select(hidden, false, None), SelectAction::Summon);
        assert_eq!(on_select(hidden, false, Some(Mode::History)), SelectAction::Summon);
        assert_eq!(on_select(None, false, Some(Mode::History)), SelectAction::Hide(Mode::History), "no mark: the state now");
        assert_eq!(on_select(None, false, None), SelectAction::Summon);
        assert_eq!(on_select(shown, true, None), SelectAction::Summon, "the keyboard ignores the mark");
        assert_eq!(on_select(hidden, true, Some(Mode::Launcher)), SelectAction::Hide(Mode::Launcher));

        assert!(!is_taskbar_created(0), "before the install nothing matches");
        assert_eq!(state(), None);
        assert_eq!(take_mark(), None, "no tray: no mark");
        install(HWND::default(), WM_APP + 23);
        assert!(!is_taskbar_created(0), "0 never matches: WM_NULL follows every menu");
        assert_eq!(state().unwrap().mark, None);
        note(TrayEvent::Hover, Some(Mode::Launcher));
        assert_eq!(state().unwrap().mark, None, "a hover writes no mark");
        note(TrayEvent::Press, Some(Mode::Launcher));
        note(TrayEvent::Hover, None);
        assert_eq!(state().unwrap().mark, shown, "a hover after a press leaves the mark");
        note(TrayEvent::Press, None);
        assert_eq!(state().unwrap().mark, hidden, "a second press replaces it");
        assert_eq!(take_mark(), hidden);
        assert_eq!(take_mark(), None, "consumed");
        note(TrayEvent::Select { at: POINT::default(), keyboard: false }, Some(Mode::Launcher));
        note(TrayEvent::Other(WM_LBUTTONUP), Some(Mode::Launcher));
        assert_eq!(state().unwrap().mark, None, "only a press writes");
    }

    // ------------------------------------------------------------------- the shell's re-entry, with a stand-in

    thread_local! {
        /// Every action the stand-in was called with, in order.
        static CALLS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
        /// What the stand-in saw when it called back into the module from inside the call.
        static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        static AFTER_RAN: Cell<u32> = const { Cell::new(0) };
    }

    fn calls() -> Vec<u32> {
        CALLS.with(|c| std::mem::take(&mut *c.borrow_mut()))
    }

    fn seen() -> Vec<String> {
        SEEN.with(|s| std::mem::take(&mut *s.borrow_mut()))
    }

    fn after() {
        AFTER_RAN.with(|a| a.set(a.get() + 1));
    }

    /// A shell that takes every call and asks nothing back.
    fn quiet(action: NOTIFY_ICON_MESSAGE, _: &NOTIFYICONDATAW) -> bool {
        CALLS.with(|c| c.borrow_mut().push(action.0));
        true
    }

    /// A shell that, during the add, asks a sync, reads the state and asks the close: the three entry points the
    /// window procedure reaches for a sent message.
    fn closes_during_add(action: NOTIFY_ICON_MESSAGE, nid: &NOTIFYICONDATAW) -> bool {
        CALLS.with(|c| c.borrow_mut().push(action.0));
        if action == NIM_ADD {
            let s = sync(true);
            let st = state();
            let c = close(after);
            SEEN.with(|v| v.borrow_mut().push(format!("sync {s:?}; state {st:?}; close {c:?}")));
        }
        assert_eq!(nid.uID, UID);
        true
    }

    /// A shell that takes the delete and, during it, asks a sync back on, reads the timer's decision and the state;
    /// then it refuses the add and the modify that sync makes.
    fn syncs_during_delete(action: NOTIFY_ICON_MESSAGE, _: &NOTIFYICONDATAW) -> bool {
        CALLS.with(|c| c.borrow_mut().push(action.0));
        if action == NIM_DELETE {
            let s = sync(true);
            let r = retry();
            let st = state();
            SEEN.with(|v| v.borrow_mut().push(format!("sync {s:?}; retry {r:?}; state {st:?}")));
            return true;
        }
        false
    }

    /// A shell that refuses the add and the modify.
    fn refuses(action: NOTIFY_ICON_MESSAGE, _: &NOTIFYICONDATAW) -> bool {
        CALLS.with(|c| c.borrow_mut().push(action.0));
        action == NIM_DELETE || action == NIM_SETVERSION
    }

    fn counts() -> Counts {
        state().expect("the tray is installed and not borrowed")
    }

    /// A close asked from inside the add's call: nothing panics, the state read answers, the add completes, then the
    /// close deletes the icon and runs the rest of the close; the sync asked meanwhile is dropped by the close.
    #[test]
    fn a_close_asked_during_a_shell_call_runs_after_it_and_deletes_the_icon() {
        install(HWND::default(), WM_APP + 23);
        NOTIFY.with(|n| n.set(closes_during_add));
        assert_eq!(sync(true), Asked::Done(SyncOutcome::Added));
        assert_eq!(calls(), [NIM_ADD.0, NIM_SETVERSION.0, NIM_DELETE.0], "the add completes before the close's delete");
        assert_eq!(seen(), ["sync Deferred; state Some(Counts { shown: false, adds: 0, resyncs: 0, fails: 0, mark: None }); close Deferred"]);
        let c = counts();
        assert_eq!((c.shown, c.adds, c.fails), (false, 1, 0), "{c:?}");
        assert_eq!(AFTER_RAN.with(|a| a.get()), 1, "the rest of the close ran once, after the delete");
        // Nothing is left waiting, and the closed tray takes no more requests.
        NOTIFY.with(|n| n.set(quiet));
        assert_eq!(sync(false), Asked::Ignored);
        assert_eq!(retry(), None, "no timer decision after a close");
        assert!(calls().is_empty());
    }

    /// A sync asked from inside the delete's call runs once the delete has returned: one more add. That add fails, and
    /// the timer's decision, taken once by the outermost caller after the drain, is to retry: the outer hide's own
    /// `wanted` (false) no longer decides it (F1). Inside the call there is no decision.
    #[test]
    fn a_sync_asked_during_a_shell_call_runs_once_after_it() {
        install(HWND::default(), WM_APP + 23);
        NOTIFY.with(|n| n.set(quiet));
        assert_eq!(sync(true), Asked::Done(SyncOutcome::Added));
        assert_eq!(calls(), [NIM_ADD.0, NIM_SETVERSION.0]);
        assert_eq!(retry(), Some(false));
        NOTIFY.with(|n| n.set(syncs_during_delete));
        assert_eq!(sync(false), Asked::Done(SyncOutcome::Removed));
        assert_eq!(calls(), [NIM_DELETE.0, NIM_ADD.0, NIM_MODIFY.0], "the deferred sync tries to add once the delete has returned");
        assert_eq!(seen(), ["sync Deferred; retry None; state Some(Counts { shown: true, adds: 1, resyncs: 0, fails: 0, mark: None })"]);
        let c = counts();
        assert_eq!((c.shown, c.adds, c.resyncs, c.fails), (false, 1, 0, 1), "{c:?}");
        assert_eq!(retry(), Some(true), "the icon is wanted and missing: the timer retries");
        // The retry, with a shell that takes it.
        NOTIFY.with(|n| n.set(quiet));
        assert_eq!(sync(true), Asked::Done(SyncOutcome::Added));
        assert_eq!(calls(), [NIM_ADD.0, NIM_SETVERSION.0]);
        assert_eq!(retry(), Some(false));
    }

    /// The counters: a refused add is a failure and the icon stays unshown; each resync is counted and adds again; a
    /// refused delete is a failure too, and the icon counts as gone.
    #[test]
    fn the_counters_follow_the_shells_answers() {
        install(HWND::default(), WM_APP + 23);
        NOTIFY.with(|n| n.set(refuses));
        assert_eq!(sync(true), Asked::Done(SyncOutcome::Failed));
        assert_eq!(calls(), [NIM_ADD.0, NIM_MODIFY.0], "no version is set on a failed add");
        let c = counts();
        assert_eq!((c.shown, c.adds, c.fails), (false, 0, 1), "{c:?}");
        NOTIFY.with(|n| n.set(quiet));
        assert_eq!(resync(true), Asked::Done(SyncOutcome::Added));
        assert_eq!(resync(true), Asked::Done(SyncOutcome::Added), "a resync adds again whatever the state said");
        assert_eq!(calls(), [NIM_ADD.0, NIM_SETVERSION.0, NIM_ADD.0, NIM_SETVERSION.0]);
        let c = counts();
        assert_eq!((c.shown, c.adds, c.resyncs, c.fails), (true, 2, 2, 1), "{c:?}");
        NOTIFY.with(|n| n.set(|a, _| {
            CALLS.with(|c| c.borrow_mut().push(a.0));
            a != NIM_DELETE
        }));
        assert_eq!(sync(false), Asked::Done(SyncOutcome::Removed), "a refused delete still counts the icon as gone");
        assert_eq!(calls(), [NIM_DELETE.0]);
        let c = counts();
        assert_eq!((c.shown, c.fails), (false, 2), "{c:?}");
        assert_eq!(close(after), Asked::Done(SyncOutcome::Unchanged), "nothing to delete at the close");
        assert_eq!(AFTER_RAN.with(|a| a.get()), 1);
    }

    thread_local! {
        static ASKED_ONCE: Cell<bool> = const { Cell::new(false) };
    }

    /// A shell that, during the first add only, asks a resync, a refresh and then a hide: what `TaskbarCreated`, a
    /// display change and 托盘图标 switched off ask when they arrive inside a call.
    fn resyncs_during_add(action: NOTIFY_ICON_MESSAGE, _: &NOTIFYICONDATAW) -> bool {
        CALLS.with(|c| c.borrow_mut().push(action.0));
        if action == NIM_ADD && !ASKED_ONCE.with(|a| a.replace(true)) {
            let r = resync(true);
            let f = refresh_icon();
            let h = sync(false);
            let st = state().map(|c| (c.shown, c.adds, c.resyncs));
            SEEN.with(|v| v.borrow_mut().push(format!("resync {r:?}; refresh {f:?}; hide {h:?}; state {st:?}")));
        }
        true
    }

    /// A resync and a hide asked from inside an add that the shell then takes: the resync is counted once, and since
    /// the preference is off by then the registration the shell just took is deleted, once (F3), not forgotten; the
    /// refresh asked there runs after it and asks the shell nothing for a hidden icon.
    #[test]
    fn a_resync_asked_during_a_shell_call_runs_once_after_it() {
        install(HWND::default(), WM_APP + 23);
        NOTIFY.with(|n| n.set(resyncs_during_add));
        assert_eq!(sync(true), Asked::Done(SyncOutcome::Added));
        assert_eq!(seen(), ["resync Deferred; refresh Deferred; hide Deferred; state Some((false, 0, 0))"]);
        assert_eq!(calls(), [NIM_ADD.0, NIM_SETVERSION.0, NIM_DELETE.0], "the icon the shell took is deleted once");
        let c = counts();
        assert_eq!((c.shown, c.adds, c.resyncs, c.fails), (false, 1, 1, 0), "{c:?}");
        assert_eq!(retry(), Some(false), "unwanted: no retry");
        assert_eq!(refresh_icon(), Asked::Done(SyncOutcome::Unchanged), "hidden: nothing to remake");
        assert!(calls().is_empty());
    }

    /// The rest of a close that asks a second close and a resync: what a message sent while the windows are destroyed
    /// can ask.
    fn after_asking_more() {
        let n = AFTER_RAN.with(|a| {
            a.set(a.get() + 1);
            a.get()
        });
        if n == 1 {
            let c = close(after_asking_more);
            let r = resync(true);
            SEEN.with(|v| v.borrow_mut().push(format!("close {c:?}; resync {r:?}")));
        }
    }

    /// A close is terminal (F4): a second close and a resync asked from inside its rest are ignored, so the rest runs
    /// once and nothing is added again; so are requests after it.
    #[test]
    fn a_close_is_terminal_and_its_rest_runs_once() {
        install(HWND::default(), WM_APP + 23);
        NOTIFY.with(|n| n.set(quiet));
        assert_eq!(sync(true), Asked::Done(SyncOutcome::Added));
        calls();
        assert_eq!(close(after_asking_more), Asked::Done(SyncOutcome::Removed));
        assert_eq!(AFTER_RAN.with(|a| a.get()), 1, "the rest of the close ran once");
        assert_eq!(seen(), ["close Ignored; resync Ignored"]);
        assert_eq!(calls(), [NIM_DELETE.0], "nothing is added again");
        assert_eq!(close(after), Asked::Ignored);
        assert_eq!(sync(true), Asked::Ignored);
        assert_eq!(refresh_icon(), Asked::Ignored);
        assert_eq!(anchor(), None);
        assert_eq!(AFTER_RAN.with(|a| a.get()), 1);
        assert!(calls().is_empty());
        assert_eq!(retry(), None);
    }

    /// A rectangle query that asks the close from inside: what a close sent while the shell answers can do.
    fn closes_during_rect(_: HWND) -> Option<RECT> {
        let c = close(after);
        SEEN.with(|v| v.borrow_mut().push(format!("close {c:?}")));
        Some(RECT { left: 5, top: 6, right: 7, bottom: 8 })
    }

    /// The anchor's query is a shell call like the others (F2): a close asked inside it waits for its return, then
    /// deletes the icon and runs the rest once, and the anchor answers `None`, so no menu is tracked on a closed owner.
    #[test]
    fn a_close_asked_during_the_rectangle_query_runs_after_it_and_no_menu_follows() {
        install(HWND::default(), WM_APP + 23);
        NOTIFY.with(|n| n.set(quiet));
        assert_eq!(sync(true), Asked::Done(SyncOutcome::Added));
        calls();
        RECT_QUERY.with(|q| q.set(|_| Some(RECT { left: 5, top: 6, right: 7, bottom: 8 })));
        assert_eq!(anchor(), Some(POINT { x: 5, y: 6 }), "the icon's corner");
        RECT_QUERY.with(|q| q.set(closes_during_rect));
        assert_eq!(anchor(), None, "the owner closed meanwhile: no menu");
        assert_eq!(seen(), ["close Deferred"], "the close waited for the query");
        assert_eq!(calls(), [NIM_DELETE.0]);
        assert_eq!(AFTER_RAN.with(|a| a.get()), 1);
        assert!(!shown());
    }

    /// A shell that, during a delete, asks for the anchor and for the event predicate: what a click or a select that
    /// arrives inside a hide's or a close's own delete asks first.
    fn asks_during_delete(action: NOTIFY_ICON_MESSAGE, _: &NOTIFYICONDATAW) -> bool {
        CALLS.with(|c| c.borrow_mut().push(action.0));
        if action == NIM_DELETE {
            let a = anchor();
            let m = may_act();
            SEEN.with(|v| v.borrow_mut().push(format!("anchor {a:?}; may act {m}")));
        }
        true
    }

    /// During a hide's or a close's own delete the icon is still shown but may not act (T1): the anchor answers `None`
    /// (no menu) and the event predicate refuses (no select summons); the delete itself still runs.
    #[test]
    fn during_a_hides_or_a_closes_delete_the_icon_does_not_act() {
        install(HWND::default(), WM_APP + 23);
        NOTIFY.with(|n| n.set(quiet));
        RECT_QUERY.with(|q| q.set(|_| Some(RECT { left: 5, top: 6, right: 7, bottom: 8 })));
        assert_eq!(sync(true), Asked::Done(SyncOutcome::Added));
        assert!(may_act());
        calls();
        NOTIFY.with(|n| n.set(asks_during_delete));
        assert_eq!(sync(false), Asked::Done(SyncOutcome::Removed));
        assert_eq!(seen(), ["anchor None; may act false"], "inside the hide's delete");
        assert_eq!(calls(), [NIM_DELETE.0]);
        assert!(!may_act());
        NOTIFY.with(|n| n.set(quiet));
        assert_eq!(sync(true), Asked::Done(SyncOutcome::Added));
        calls();
        NOTIFY.with(|n| n.set(asks_during_delete));
        assert_eq!(close(after), Asked::Done(SyncOutcome::Removed));
        assert_eq!(seen(), ["anchor None; may act false"], "inside the close's delete");
        assert_eq!(calls(), [NIM_DELETE.0]);
        assert_eq!(AFTER_RAN.with(|a| a.get()), 1);
        assert!(!may_act());
    }

    /// With no tray installed the close still runs the rest of the close path.
    #[test]
    fn a_close_with_no_tray_runs_the_rest() {
        assert_eq!(close(after), Asked::NoTray);
        assert_eq!(AFTER_RAN.with(|a| a.get()), 1);
        assert_eq!(sync(true), Asked::NoTray);
        assert!(!shown());
    }
}
