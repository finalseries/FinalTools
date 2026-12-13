//! The notification-area icon (04-preferences' REQ-411): one icon on the launcher window, its menu, and the rule that
//! turns a click into a show or a hide. The shell is called from [`sync`] alone, so the start, the switch, a hand edit
//! of `preferences.json`, the retry timer and `TaskbarCreated` all go through one idempotent function.

use std::time::{Duration, Instant};

use ft_launcher_core::surface::Mode;
use windows::core::{w, GUID};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconGetRect, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIM_SETVERSION, NINF_KEY, NIN_SELECT, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, NOTIFYICON_VERSION_4,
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
/// How long a failure is kept out of the log after one was written.
const FAIL_LOG_GAP: Duration = Duration::from_secs(60);

pub struct Tray {
    hwnd: HWND,
    /// The icon the shell holds now: one of `tray_icon`'s process-life icons, or a remake after a DPI change.
    icon: HICON,
    /// `icon` is a remake, this module's to destroy once the shell has let go of it.
    icon_is_remake: bool,
    /// The side the icon was drawn for.
    px: i32,
    /// Remade icons the shell has been told to drop; destroyed on the close path after `NIM_DELETE`.
    retired: Vec<HICON>,
    shown: bool,
    pub adds: u32,
    pub resyncs: u32,
    pub fails: u32,
    /// The registered `TaskbarCreated` id; 0 when registration failed: then no message matches.
    pub taskbar_created: u32,
    /// What the icon's last press saw.
    mark: Option<ClickMark>,
    last_fail_log: Option<Instant>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncOutcome {
    Added,
    Modified,
    Removed,
    Unchanged,
    Failed,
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
    /// Registers `TaskbarCreated`; the shell is not called until [`sync`].
    pub fn new(hwnd: HWND) -> Tray {
        // SAFETY: registering a well-known message name.
        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        Tray {
            hwnd,
            icon: HICON::default(),
            icon_is_remake: false,
            px: 0,
            retired: Vec::new(),
            shown: false,
            adds: 0,
            resyncs: 0,
            fails: 0,
            taskbar_created,
            mark: None,
            last_fail_log: None,
        }
    }

    pub fn shown(&self) -> bool {
        self.shown
    }

    pub fn mark(&self) -> Option<ClickMark> {
        self.mark
    }

    /// Whether `msg` is the shell's `TaskbarCreated`. A failed registration is 0, and so is `WM_NULL`, which every
    /// tracked menu posts: without the first test every menu would count as a shell restart.
    pub fn is_taskbar_created(&self, msg: u32) -> bool {
        self.taskbar_created != 0 && msg == self.taskbar_created
    }

    fn data(&self, msg: u32) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: UID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: msg,
            hIcon: self.icon,
            ..Default::default()
        };
        for (i, u) in TIP.encode_utf16().take(nid.szTip.len() - 1).enumerate() {
            nid.szTip[i] = u;
        }
        nid
    }

    /// The icon for the primary DPI now: the process-life small icon the first time, a remake when the side changed.
    fn ensure_icon(&mut self) {
        let px = tray_icon::small_px();
        if self.icon.is_invalid() {
            self.icon = tray_icon::small();
            self.icon_is_remake = false;
            self.px = px;
        } else if px != self.px {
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

/// The only function that calls the shell. `wanted` is 托盘图标; `msg` the callback message.
pub fn sync(t: &mut Tray, wanted: bool, msg: u32) -> SyncOutcome {
    match (wanted, t.shown) {
        (true, false) => {
            t.ensure_icon();
            let mut nid = t.data(msg);
            // SAFETY: the structure is sized and filled; the window is ours.
            let (ok, outcome) = unsafe {
                if Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                    (true, SyncOutcome::Added)
                } else if Shell_NotifyIconW(NIM_MODIFY, &nid).as_bool() {
                    // The icon may still exist from a previous process of ours.
                    (true, SyncOutcome::Modified)
                } else {
                    (false, SyncOutcome::Failed)
                }
            };
            if !ok {
                t.fails += 1;
                t.log_failure("the icon could not be added; it is tried again");
                return SyncOutcome::Failed;
            }
            nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            // SAFETY: as above.
            if !unsafe { Shell_NotifyIconW(NIM_SETVERSION, &nid) }.as_bool() {
                log("tray: NIM_SETVERSION refused; the icon's events keep the old packing");
            }
            t.shown = true;
            if outcome == SyncOutcome::Added {
                t.adds += 1;
            }
            outcome
        }
        (false, true) => {
            let nid = t.data(msg);
            // SAFETY: as above.
            if !unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) }.as_bool() {
                log("tray: NIM_DELETE refused; a stale icon vanishes when hovered");
            }
            t.shown = false;
            SyncOutcome::Removed
        }
        _ => SyncOutcome::Unchanged,
    }
}

/// After `TaskbarCreated`: the shell lost the icon, so it is added again (the icon remade if the primary DPI changed).
pub fn resync(t: &mut Tray, wanted: bool, msg: u32) -> SyncOutcome {
    t.shown = false;
    t.resyncs += 1;
    sync(t, wanted, msg)
}

/// After a display change while shown: a remake for the new primary DPI goes to the shell with `NIM_MODIFY`.
pub fn refresh_icon(t: &mut Tray, msg: u32) {
    if !t.shown {
        return;
    }
    let before = t.icon;
    t.ensure_icon();
    if t.icon != before {
        let nid = t.data(msg);
        // SAFETY: as above.
        if !unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) }.as_bool() {
            log("tray: NIM_MODIFY refused after a display change");
        }
    }
}

/// The close path's end for the icons: every retired remake, and the current remake, are destroyed once the shell
/// holds none of them (after `NIM_DELETE`).
pub fn destroy_retired(t: &mut Tray) {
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

/// A press records what the input window was doing; a hover changes nothing, so the pointer moving inside the icon
/// between the press and the select cannot overwrite what the press saw.
pub fn note(t: &mut Tray, ev: TrayEvent, shown_now: Option<Mode>) {
    if ev == TrayEvent::Press {
        t.mark = Some(ClickMark { shown_at_press: shown_now });
    }
}

/// Every select consumes the mark.
pub fn take_mark(t: &mut Tray) -> Option<ClickMark> {
    t.mark.take()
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

/// One anchor for mouse and keyboard: the icon's rectangle from the shell, else the pointer.
pub fn anchor(t: &Tray) -> POINT {
    let id = NOTIFYICONIDENTIFIER { cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: t.hwnd, uID: UID, guidItem: GUID::zeroed() };
    // SAFETY: plain queries.
    unsafe {
        if let Ok(r) = Shell_NotifyIconGetRect(&id) {
            return POINT { x: r.left, y: r.top };
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{WM_LBUTTONUP, WM_RBUTTONUP};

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

        let mut t = Tray::new(HWND::default());
        assert!(!t.is_taskbar_created(0), "0 never matches: WM_NULL follows every menu");
        assert_eq!(t.mark(), None);
        note(&mut t, TrayEvent::Hover, Some(Mode::Launcher));
        assert_eq!(t.mark(), None, "a hover writes no mark");
        note(&mut t, TrayEvent::Press, Some(Mode::Launcher));
        note(&mut t, TrayEvent::Hover, None);
        assert_eq!(t.mark(), shown, "a hover after a press leaves the mark");
        note(&mut t, TrayEvent::Press, None);
        assert_eq!(t.mark(), hidden, "a second press replaces it");
        assert_eq!(take_mark(&mut t), hidden);
        assert_eq!(take_mark(&mut t), None, "consumed");
        note(&mut t, TrayEvent::Select { at: POINT::default(), keyboard: false }, Some(Mode::Launcher));
        note(&mut t, TrayEvent::Other(WM_LBUTTONUP), Some(Mode::Launcher));
        assert_eq!(t.mark(), None, "only a press writes");
    }
}
