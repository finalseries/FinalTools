//! The 常规 page (04-preferences' REQ-403, REQ-410, REQ-411): two switches, 开机启动 with a line under it and 托盘图标.
//! The page holds no value of its own: what it shows comes from the app through [`GeneralHooks`], and a click goes
//! back through them and is answered with the values as they stand after it.
//!
//! The update's two switches (the owner's decisions 5, 6 and 10 of 2026-12-18) come after them through
//! [`UpdateHooks`] of their own: 自动检查更新, 退出时自动安装更新, a note on what a check does, and a line that says
//! why a click did nothing. They exist only when the app installed those hooks; the window's own tests see the page
//! as it was.

use std::cell::Cell;

use ft_prefs_core::startup::{Approval, StartupState};
use ft_update_core::record::Switches;
use ft_update_core::text as update_text;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::HFONT;
use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, SetWindowPos, BN_CLICKED, BN_DOUBLECLICKED, SWP_NOACTIVATE, SWP_NOZORDER};

use super::controls;
use super::launcher::Role;
use super::layout::{flow, scale as s};
use crate::startup::StartupError;

const ID_AUTOSTART: u16 = 120;
const ID_AUTOSTART_LINE: u16 = 121;
const ID_TRAY: u16 = 122;
/// PR B: the update's switches, the note under them and their line.
pub const ID_AUTO_CHECK: u16 = 123;
pub const ID_AUTO_INSTALL: u16 = 124;
pub const ID_UPDATE_NOTE: u16 = 125;
pub const ID_UPDATE_LINE: u16 = 126;

const CHECK_DIP: i32 = 22;
/// Two lines, as the 输入窗 page's reason lines: the longest note fits a narrow column.
const LINE_DIP: i32 = 40;
/// Three lines: the note on what a check does, in a narrow column.
const NOTE_DIP: i32 = 60;

/// What the page shows: 托盘图标 as the preferences hold it, and the startup entry as the system holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneralNow {
    pub tray: bool,
    pub startup: Result<StartupState, StartupError>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeneralEdit {
    Autostart(bool),
    Tray(bool),
}

/// How the app answered a click.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GeneralDone {
    Applied(GeneralNow),
    /// The click was made on values that had changed meanwhile, or an outside edit overtook the save twice: nothing
    /// was written; the page shows the values as they stand.
    Stale(GeneralNow),
    Refused { reason: String, now: GeneralNow },
}

#[derive(Clone, Copy)]
pub struct GeneralHooks {
    /// The values the page shows now; `None` if the app state is in use.
    pub current: fn() -> Option<GeneralNow>,
    /// The hub for the page: applies one edit against the values the page showed.
    pub apply: fn(GeneralEdit, &GeneralNow) -> GeneralDone,
}

/// One click on an update switch: the state asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateEdit {
    AutoCheck(bool),
    InstallOnExit(bool),
}

/// What the update switches need from the app: the switches as `update.json` holds them, and one edit applied; `Err`
/// is the line to show when nothing was written.
#[derive(Clone, Copy)]
pub struct UpdateHooks {
    pub current: fn() -> Option<Switches>,
    pub apply: fn(UpdateEdit) -> Result<Switches, String>,
}

thread_local! {
    static UPDATE: Cell<Option<UpdateHooks>> = const { Cell::new(None) };
    /// The page while it exists, for the test seam.
    static LIVE: Cell<Option<Page>> = const { Cell::new(None) };
}

/// Installs the update switches' hooks; from then on the page shows them. Called once, before the message loop.
pub fn install_update(hooks: UpdateHooks) {
    UPDATE.with(|u| u.set(Some(hooks)));
}

fn update_hooks() -> Option<UpdateHooks> {
    UPDATE.with(|u| u.get())
}

fn update_now() -> Option<Switches> {
    update_hooks().and_then(|h| (h.current)())
}

/// Test builds only: a click on update switch `id`, as the person's would be handled; false for any other id or
/// when the page is not shown.
#[cfg(feature = "desktop-tests")]
pub fn test_click(id: u16) -> bool {
    let Some(page) = LIVE.with(|l| l.get()) else { return false };
    if page.update.is_none() || !matches!(id, ID_AUTO_CHECK | ID_AUTO_INSTALL) {
        return false;
    }
    let _ = page.command(id, BN_CLICKED);
    true
}

/// Test builds only: the line under the update switches, while the page is shown.
#[cfg(feature = "desktop-tests")]
pub fn test_update_line() -> Option<String> {
    LIVE.with(|l| l.get()).and_then(|p| p.update).map(|u| controls::label_text(u.line))
}

/// The texts of the sketch's 5.5.
pub mod text {
    pub const DISABLED: &str = "已被系统禁用。请在任务管理器的「启动应用」中启用。";
    pub const OTHER_PATH: &str = "开机启动的是另一个位置的 FinalTools。";
    pub const DISABLED_OTHER_PATH: &str = "已被系统禁用。开机启动的是另一个位置的 FinalTools。";
    pub const UNKNOWN: &str = "无法识别系统的启动开关状态，按已启用显示。";
    pub const READ_FAILED: &str = "无法读取开机启动状态。";
    pub const NOT_PROVIDED: &str = "此版本不提供开机启动。";
    pub const DEVELOPMENT_BUILD: &str = "开发版本不能设置开机启动。";
    pub const TOO_LONG: &str = "程序路径太长，无法设置开机启动。";
    pub const NOT_SAVED: &str = "设置未保存。";
    pub const FILE_CHANGED: &str = "设置已被文件更改，请重试。";
    /// `设置开机启动失败（错误 n）。`
    pub fn write_refused(code: u32) -> String {
        format!("设置开机启动失败（错误 {code}）。")
    }
}

/// The state table (the sketch's 5.3): the switch and the line under it for what the system holds.
pub fn note(now: &GeneralNow) -> (bool, &'static str) {
    match &now.startup {
        Err(StartupError::NotProvided) => (false, text::NOT_PROVIDED),
        Err(_) => (false, text::READ_FAILED),
        Ok(StartupState { entry: None }) => (false, ""),
        Ok(StartupState { entry: Some(e) }) => match (&e.approval, e.matches_this) {
            (Approval::Absent | Approval::Enabled, true) => (true, ""),
            (Approval::Absent | Approval::Enabled, false) => (true, text::OTHER_PATH),
            (Approval::Disabled, true) => (false, text::DISABLED),
            (Approval::Disabled, false) => (false, text::DISABLED_OTHER_PATH),
            (Approval::Unknown(_), _) => (true, text::UNKNOWN),
        },
    }
}

/// Whether the system has switched the entry off: a click to switch it on is refused with the note (Q6 a).
pub fn system_disabled(now: &GeneralNow) -> bool {
    matches!(&now.startup, Ok(StartupState { entry: Some(e) }) if e.approval == Approval::Disabled)
}

/// The page's controls, in tab order after the page list.
#[derive(Clone, Copy, Debug)]
pub struct Page {
    pub autostart: HWND,
    pub autostart_line: HWND,
    pub tray: HWND,
    /// The update's switches; `None` when the app installed no [`UpdateHooks`].
    pub update: Option<UpdateControls>,
}

/// The update's two switches, the note under them and the line that says why a click did nothing.
#[derive(Clone, Copy, Debug)]
pub struct UpdateControls {
    pub auto_check: HWND,
    pub auto_install: HWND,
    pub note: HWND,
    pub line: HWND,
}

impl UpdateControls {
    fn all(&self) -> [HWND; 4] {
        [self.auto_check, self.auto_install, self.note, self.line]
    }
}

impl Page {
    pub fn create(host: HWND, now: &GeneralNow) -> Option<Page> {
        let autostart = controls::check_box(host, "开机启动", ID_AUTOSTART)?;
        let Some(autostart_line) = controls::label(host, "", ID_AUTOSTART_LINE) else {
            destroy_all(&[autostart]);
            return None;
        };
        let Some(tray) = controls::check_box(host, "托盘图标", ID_TRAY) else {
            destroy_all(&[autostart, autostart_line]);
            return None;
        };
        let mut page = Page { autostart, autostart_line, tray, update: None };
        if let Some(switches) = update_now() {
            let made = (
                controls::check_box(host, update_text::AUTO_CHECK, ID_AUTO_CHECK),
                controls::check_box(host, update_text::INSTALL_ON_EXIT, ID_AUTO_INSTALL),
                controls::label(host, update_text::SWITCHES_NOTE, ID_UPDATE_NOTE),
                controls::label(host, "", ID_UPDATE_LINE),
            );
            match made {
                (Some(auto_check), Some(auto_install), Some(note), Some(line)) => {
                    let u = UpdateControls { auto_check, auto_install, note, line };
                    controls::set_checked(auto_check, switches.auto_check);
                    controls::set_checked(auto_install, switches.install_on_exit);
                    page.update = Some(u);
                }
                (a, b, c, d) => {
                    destroy_all(&[autostart, autostart_line, tray]);
                    destroy_all(&[a, b, c, d].into_iter().flatten().collect::<Vec<_>>());
                    return None;
                }
            }
        }
        page.refresh(now);
        LIVE.with(|l| l.set(Some(page)));
        Some(page)
    }

    pub fn all(&self) -> Vec<HWND> {
        let mut v = vec![self.autostart, self.autostart_line, self.tray];
        if let Some(u) = &self.update {
            v.extend(u.all());
        }
        v
    }

    pub fn set_font(&self, font: HFONT) {
        for c in self.all() {
            controls::set_font(c, font);
        }
    }

    pub fn layout(&self, dpi: u32, width: i32, scroll: i32) -> i32 {
        let check = s(CHECK_DIP, dpi);
        let line = s(LINE_DIP, dpi);
        let note = s(NOTE_DIP, dpi);
        let update_block: &[i32] = &[check, check, note, line];
        let pairs: &[(&[i32], &[i32])] = if self.update.is_some() { &[(&[check, line], &[check]), (update_block, &[])] } else { &[(&[check, line], &[check])] };
        let f = flow(width, dpi, pairs);
        let at = |r: RECT| RECT { left: r.left, top: r.top - scroll, right: r.right, bottom: r.bottom - scroll };
        let items: Vec<RECT> = f.items.iter().map(|r| at(*r)).collect();
        if items.len() < 3 {
            return f.height;
        }
        place(self.autostart, items[0]);
        place(self.autostart_line, items[1]);
        place(self.tray, items[2]);
        if let (Some(u), [c, i, n, m]) = (&self.update, &items[3..]) {
            place(u.auto_check, *c);
            place(u.auto_install, *i);
            place(u.note, *n);
            place(u.line, *m);
        }
        f.height
    }

    /// A click on a switch asks for the other state; the switch itself moves only with the answer. A click on an
    /// update switch is applied here through its own hooks and gives the window nothing to do.
    pub fn command(&self, id: u16, code: u32) -> Option<GeneralEdit> {
        match (id, code) {
            (ID_AUTOSTART, BN_CLICKED | BN_DOUBLECLICKED) => Some(GeneralEdit::Autostart(!controls::checked(self.autostart))),
            (ID_TRAY, BN_CLICKED | BN_DOUBLECLICKED) => Some(GeneralEdit::Tray(!controls::checked(self.tray))),
            (ID_AUTO_CHECK | ID_AUTO_INSTALL, BN_CLICKED | BN_DOUBLECLICKED) => {
                if let Some(u) = &self.update {
                    let edit = if id == ID_AUTO_CHECK { UpdateEdit::AutoCheck(!controls::checked(u.auto_check)) } else { UpdateEdit::InstallOnExit(!controls::checked(u.auto_install)) };
                    self.update_click(edit);
                }
                None
            }
            _ => None,
        }
    }

    /// One update switch clicked: applied through the hooks; both switches then show what is stored, and the line
    /// says why when nothing was written.
    fn update_click(&self, edit: UpdateEdit) {
        let (Some(u), Some(hooks)) = (&self.update, update_hooks()) else { return };
        match (hooks.apply)(edit) {
            Ok(switches) => {
                controls::set_checked(u.auto_check, switches.auto_check);
                controls::set_checked(u.auto_install, switches.install_on_exit);
                controls::set_label(u.line, "");
            }
            Err(line) => {
                crate::util::log(&format!("settings: an update switch click was refused: {line}"));
                if let Some(switches) = (hooks.current)() {
                    controls::set_checked(u.auto_check, switches.auto_check);
                    controls::set_checked(u.auto_install, switches.install_on_exit);
                }
                controls::set_label(u.line, &line);
            }
        }
    }

    pub fn role(&self, h: HWND) -> Role {
        if h == self.autostart_line || self.update.is_some_and(|u| h == u.line) {
            Role::Warning
        } else if self.update.is_some_and(|u| h == u.note) {
            Role::Secondary
        } else {
            Role::Text
        }
    }

    pub fn first_focus(&self) -> HWND {
        self.autostart
    }

    /// Both switches and the line show `now`; the update switches show what is stored.
    pub fn refresh(&self, now: &GeneralNow) {
        let (on, line) = note(now);
        controls::set_checked(self.autostart, on);
        controls::set_label(self.autostart_line, line);
        controls::set_checked(self.tray, now.tray);
        if let (Some(u), Some(switches)) = (&self.update, update_now()) {
            controls::set_checked(u.auto_check, switches.auto_check);
            controls::set_checked(u.auto_install, switches.install_on_exit);
        }
    }

    /// The line says why a click did nothing, over the note of the state.
    pub fn say(&self, text: &str) {
        controls::set_label(self.autostart_line, text);
    }

    pub fn line(&self) -> String {
        controls::label_text(self.autostart_line)
    }

    pub fn destroy(&self) {
        LIVE.with(|l| l.set(None));
        destroy_all(&self.all());
    }
}

fn place(h: HWND, r: RECT) {
    // SAFETY: moving our own control.
    unsafe {
        let _ = SetWindowPos(h, None, r.left, r.top, (r.right - r.left).max(0), (r.bottom - r.top).max(0), SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

fn destroy_all(controls: &[HWND]) {
    for c in controls {
        // SAFETY: destroying our own controls.
        unsafe {
            let _ = DestroyWindow(*c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_prefs_core::startup::Entry;
    use std::path::PathBuf;

    fn with(entry: Option<Entry>) -> GeneralNow {
        GeneralNow { tray: true, startup: Ok(StartupState { entry }) }
    }

    fn entry(matches_this: bool, approval: Approval) -> Option<Entry> {
        Some(Entry { exe: PathBuf::from(r"C:\FT\finaltools.exe"), matches_this, approval })
    }

    #[test]
    fn note_follows_the_state_table() {
        assert_eq!(note(&with(None)), (false, ""));
        assert_eq!(note(&with(entry(true, Approval::Absent))), (true, ""));
        assert_eq!(note(&with(entry(true, Approval::Enabled))), (true, ""));
        assert_eq!(note(&with(entry(true, Approval::Disabled))), (false, text::DISABLED));
        assert_eq!(note(&with(entry(false, Approval::Absent))), (true, text::OTHER_PATH));
        assert_eq!(note(&with(entry(false, Approval::Enabled))), (true, text::OTHER_PATH));
        assert_eq!(note(&with(entry(false, Approval::Disabled))), (false, text::DISABLED_OTHER_PATH));
        assert_eq!(note(&with(entry(true, Approval::Unknown(vec![2])))), (true, text::UNKNOWN));
        assert_eq!(note(&with(entry(false, Approval::Unknown(vec![2])))), (true, text::UNKNOWN));
        assert_eq!(note(&GeneralNow { tray: false, startup: Err(StartupError::Unavailable) }), (false, text::READ_FAILED));
        assert_eq!(note(&GeneralNow { tray: false, startup: Err(StartupError::Refused(5)) }), (false, text::READ_FAILED));
        assert_eq!(note(&GeneralNow { tray: false, startup: Err(StartupError::NotProvided) }), (false, text::NOT_PROVIDED));
        assert!(system_disabled(&with(entry(true, Approval::Disabled))));
        assert!(system_disabled(&with(entry(false, Approval::Disabled))));
        assert!(!system_disabled(&with(entry(true, Approval::Unknown(vec![3])))));
        assert!(!system_disabled(&with(None)));
    }
}
