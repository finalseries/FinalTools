//! The 常规 page (04-preferences' REQ-403, REQ-410, REQ-411): two switches, 开机启动 with a line under it and 托盘图标.
//! The page holds no value of its own: what it shows comes from the app through [`GeneralHooks`], and a click goes
//! back through them and is answered with the values as they stand after it.

use ft_prefs_core::startup::{Approval, StartupState};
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

const CHECK_DIP: i32 = 22;
/// Two lines, as the 输入窗 page's reason lines: the longest note fits a narrow column.
const LINE_DIP: i32 = 40;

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
        let page = Page { autostart, autostart_line, tray };
        page.refresh(now);
        Some(page)
    }

    pub fn all(&self) -> [HWND; 3] {
        [self.autostart, self.autostart_line, self.tray]
    }

    pub fn set_font(&self, font: HFONT) {
        for c in self.all() {
            controls::set_font(c, font);
        }
    }

    pub fn layout(&self, dpi: u32, width: i32, scroll: i32) -> i32 {
        let check = s(CHECK_DIP, dpi);
        let line = s(LINE_DIP, dpi);
        let f = flow(width, dpi, &[(&[check, line], &[check])]);
        let at = |r: RECT| RECT { left: r.left, top: r.top - scroll, right: r.right, bottom: r.bottom - scroll };
        let items: Vec<RECT> = f.items.iter().map(|r| at(*r)).collect();
        let [a, l, t] = items[..] else { return f.height };
        place(self.autostart, a);
        place(self.autostart_line, l);
        place(self.tray, t);
        f.height
    }

    /// A click on a switch asks for the other state; the switch itself moves only with the answer.
    pub fn command(&self, id: u16, code: u32) -> Option<GeneralEdit> {
        match (id, code) {
            (ID_AUTOSTART, BN_CLICKED | BN_DOUBLECLICKED) => Some(GeneralEdit::Autostart(!controls::checked(self.autostart))),
            (ID_TRAY, BN_CLICKED | BN_DOUBLECLICKED) => Some(GeneralEdit::Tray(!controls::checked(self.tray))),
            _ => None,
        }
    }

    pub fn role(&self, h: HWND) -> Role {
        if h == self.autostart_line { Role::Warning } else { Role::Text }
    }

    pub fn first_focus(&self) -> HWND {
        self.autostart
    }

    /// Both switches and the line show `now`.
    pub fn refresh(&self, now: &GeneralNow) {
        let (on, line) = note(now);
        controls::set_checked(self.autostart, on);
        controls::set_label(self.autostart_line, line);
        controls::set_checked(self.tray, now.tray);
    }

    /// The line says why a click did nothing, over the note of the state.
    pub fn say(&self, text: &str) {
        controls::set_label(self.autostart_line, text);
    }

    pub fn line(&self) -> String {
        controls::label_text(self.autostart_line)
    }

    pub fn destroy(&self) {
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
