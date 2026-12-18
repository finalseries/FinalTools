//! The 常规 page (04-preferences' REQ-403, REQ-410, REQ-411): two switches, 开机启动 with a line under it and 托盘图标.
//! The page holds no value of its own: what it shows comes from the app through [`GeneralHooks`], and a click goes
//! back through them and is answered with the values as they stand after it.
//!
//! The update's two switches (the owner's decisions 5, 6 and 10 of 2026-12-18) come after them through
//! [`UpdateHooks`] of their own: 自动检查更新, 退出时自动安装更新, a note on what a check does, and a line that says
//! why a click did nothing. They exist only when the app installed those hooks; the window's own tests see the page
//! as it was.


use std::cell::{Cell, RefCell};

use ft_prefs_core::startup::{Approval, StartupState};
use ft_update_core::record::Switches;
use ft_update_core::text as update_text;

use super::kit::{self, Event, Id, Item};
use crate::startup::StartupError;

pub const ID_AUTOSTART: Id = 120;
pub const ID_TRAY: Id = 122;
/// The update's two switches.
pub const ID_AUTO_CHECK: Id = 123;
pub const ID_AUTO_INSTALL: Id = 124;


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

#[derive(Default)]
struct State {
    /// Why a click did nothing, shown over the note of the state until the page shows new values.
    line: Option<String>,
    /// The update switches as last read; `None` when the app installed no [`UpdateHooks`].
    switches: Option<Switches>,
    update_line: String,
}

thread_local! {
    static UPDATE: Cell<Option<UpdateHooks>> = const { Cell::new(None) };
    static STATE: RefCell<State> = RefCell::new(State::default());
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

/// Test builds only: the line under the update switches.
#[cfg(feature = "desktop-tests")]
pub fn test_update_line() -> Option<String> {
    STATE.with(|s| s.borrow().switches.map(|_| s.borrow().update_line.clone()))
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

/// The page is entered: no line of an earlier visit shows, and the update switches are read.
pub fn enter() {
    let switches = update_now();
    STATE.with(|s| *s.borrow_mut() = State { line: None, switches, update_line: String::new() });
}

/// The page shows new values: the line says what the state table says again, and the update switches what is stored.
pub fn refresh() {
    let switches = update_now();
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.line = None;
        if switches.is_some() {
            s.switches = switches;
        }
    });
}

/// The line says why a click did nothing, over the note of the state.
pub fn say(text: &str) {
    STATE.with(|s| s.borrow_mut().line = Some(text.to_string()));
}

/// The line under 开机启动 as it shows for `now`.
pub fn line(now: &GeneralNow) -> String {
    STATE.with(|s| s.borrow().line.clone()).unwrap_or_else(|| note(now).1.to_string())
}

/// A click on a switch asks for the other state; the switch itself moves only with the answer. A click on an update
/// switch is applied here through its own hooks and gives the window nothing to do.
pub fn clicked(event: &Event, now: &GeneralNow) -> Option<GeneralEdit> {
    match event {
        Event::Click(ID_AUTOSTART) => Some(GeneralEdit::Autostart(!note(now).0)),
        Event::Click(ID_TRAY) => Some(GeneralEdit::Tray(!now.tray)),
        Event::Click(id @ (ID_AUTO_CHECK | ID_AUTO_INSTALL)) => {
            if let Some(switches) = STATE.with(|s| s.borrow().switches) {
                update_click(if *id == ID_AUTO_CHECK { UpdateEdit::AutoCheck(!switches.auto_check) } else { UpdateEdit::InstallOnExit(!switches.install_on_exit) });
            }
            None
        }
        _ => None,
    }
}

/// One update switch clicked: applied through the hooks; both switches then show what is stored, and the line says
/// why when nothing was written.
fn update_click(edit: UpdateEdit) {
    let Some(hooks) = update_hooks() else { return };
    let (switches, line) = match (hooks.apply)(edit) {
        Ok(switches) => (Some(switches), String::new()),
        Err(line) => {
            crate::util::log(&format!("settings: an update switch click was refused: {line}"));
            ((hooks.current)(), line)
        }
    };
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if switches.is_some() {
            s.switches = switches;
        }
        s.update_line = line;
    });
}

pub fn items(now: &GeneralNow, out: &mut Vec<Item>) {
    out.push(kit::switch(ID_AUTOSTART, "开机启动", note(now).0));
    out.push(kit::warn(&line(now)));
    out.push(kit::switch(ID_TRAY, "托盘图标", now.tray));
    STATE.with(|s| {
        let s = s.borrow();
        if let Some(switches) = s.switches {
            out.push(Item::Gap);
            out.push(kit::switch(ID_AUTO_CHECK, update_text::AUTO_CHECK, switches.auto_check));
            out.push(kit::switch(ID_AUTO_INSTALL, update_text::INSTALL_ON_EXIT, switches.install_on_exit));
            out.push(kit::note(update_text::SWITCHES_NOTE));
            out.push(kit::warn(&s.update_line));
        }
    });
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
