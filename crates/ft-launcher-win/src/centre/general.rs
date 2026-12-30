//! The 常规 page (04-preferences' REQ-403, REQ-410, REQ-411, REQ-442): two switches, 开机启动 with a line under it and
//! 托盘图标, and the language of the interface.
//! The page holds no value of its own: what it shows comes from the app through [`GeneralHooks`], and a click goes
//! back through them and is answered with the values as they stand after it.
//!
//! The update's two switches (the owner's decisions 5, 6 and 10 of 2026-12-18) come after them through
//! [`UpdateHooks`] of their own: 自动检查更新, 自动安装更新（闲置或退出时）, a note on what a check does, and a line that says
//! why a click did nothing. They exist only when the app installed those hooks; the window's own tests see the page
//! as it was. The plug-in store's two (允许连接扩展商店, plug-ins PR 3, and 自动更新扩展) follow them the
//! same way, through [`StoreHooks`].


use ft_common::tr;
use std::cell::{Cell, RefCell};

use ft_prefs_core::prefs::UiLanguage;
use ft_prefs_core::startup::{Approval, StartupState};
use ft_update_core::record::Switches;
use ft_update_core::text as update_text;

use super::kit::{self, Event, Group, Id, Item, Says, Set};
use crate::startup::StartupError;

pub const ID_AUTOSTART: Id = 120;
pub const ID_TRAY: Id = 122;
/// The update's two switches.
pub const ID_AUTO_CHECK: Id = 123;
pub const ID_AUTO_INSTALL: Id = 124;
/// The plug-in store's two switches.
pub const ID_STORE: Id = 125;
pub const ID_PLUGIN_UPDATE: Id = 126;
pub const ID_LANGUAGE: Id = 127;


/// What the page shows: 托盘图标 and the language as the preferences hold them, and the startup entry as the system holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneralNow {
    pub tray: bool,
    pub language: UiLanguage,
    pub startup: Result<StartupState, StartupError>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeneralEdit {
    Autostart(bool),
    Tray(bool),
    Language(UiLanguage),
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

/// The store's switches, as they stand or as a click asks for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreSwitches {
    pub allowed: bool,
    pub auto_update: bool,
}

/// What the store's switches need from the app: the switches as `plugins.json` holds them, and one click applied; `Err`
/// is the line to show when nothing was written.
#[derive(Clone, Copy)]
pub struct StoreHooks {
    pub current: fn() -> Option<StoreSwitches>,
    pub apply: fn(StoreSwitches) -> Result<StoreSwitches, String>,
}

#[derive(Default)]
struct State {
    /// Why a click did nothing, shown over the note of the state until the page shows new values.
    line: Option<String>,
    /// The update switches as last read; `None` when the app installed no [`UpdateHooks`].
    switches: Option<Switches>,
    update_line: String,
    /// The store's switches as last read; `None` when the app installed no [`StoreHooks`].
    store: Option<StoreSwitches>,
    store_line: String,
}

thread_local! {
    static UPDATE: Cell<Option<UpdateHooks>> = const { Cell::new(None) };
    static STORE: Cell<Option<StoreHooks>> = const { Cell::new(None) };
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Installs the update switches' hooks; from then on the page shows them. Called once, before the message loop.
pub fn install_update(hooks: UpdateHooks) {
    UPDATE.with(|u| u.set(Some(hooks)));
}

fn update_hooks() -> Option<UpdateHooks> {
    UPDATE.with(|u| u.get())
}

/// Installs the hooks of the store's switches; from then on the page shows them. Called once, before the message loop.
pub fn install_store(hooks: StoreHooks) {
    STORE.with(|s| s.set(Some(hooks)));
}

fn store_hooks() -> Option<StoreHooks> {
    STORE.with(|s| s.get())
}

fn store_now() -> Option<StoreSwitches> {
    store_hooks().and_then(|h| (h.current)())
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
    use ft_common::lang::Text;
    use ft_common::trf;

    /// Both languages in either, for who cannot read the one in use.
    pub const LANGUAGE: Text = Text::new("界面语言 / Language", "Language / 界面语言");
    /// Each in its own.
    pub const CHINESE: &str = "简体中文";
    pub const ENGLISH: &str = "English";
    pub const AUTOSTART_NOTE: Text = Text::new("登录 Windows 后在后台运行，不显示窗口。", "Runs in the background after you sign in, without showing a window.");
    pub const TRAY_NOTE: Text = Text::new("左键单击图标显示输入窗，右键打开菜单。", "Click the icon to show the launcher, or right-click it for a menu.");
    /// Over the switches of the program's own updates.
    pub const UPDATES: Text = Text::new("软件更新", "Software updates");
    pub const DISABLED: Text = Text::new("已被系统禁用。请在任务管理器的「启动应用」中启用。", "Turned off by Windows. To turn it on, go to Startup apps in Task Manager.");
    pub const OTHER_PATH: Text = Text::new("开机启动的是另一个位置的 FinalTools。", "A copy of FinalTools in another location starts with Windows.");
    pub const DISABLED_OTHER_PATH: Text = Text::new("已被系统禁用，请在任务管理器的「启动应用」中启用。开机启动的是另一个位置的 FinalTools。", "Turned off by Windows. To turn it on, go to Startup apps in Task Manager. The copy of FinalTools set to start with Windows is in another location.");
    pub const UNKNOWN: Text = Text::new("无法识别系统的启动开关状态，按已启用显示。", "FinalTools can’t tell whether this is turned on in Windows, so it’s shown as on.");
    pub const READ_FAILED: Text = Text::new("无法读取开机启动状态。", "FinalTools can’t tell whether it starts with Windows.");
    pub const NOT_PROVIDED: Text = Text::new("此版本不提供开机启动。", "This version can’t start with Windows.");
    pub const DEVELOPMENT_BUILD: Text = Text::new("开发版本不能设置开机启动。", "Development versions can’t start with Windows.");
    pub const TOO_LONG: Text = Text::new("程序路径太长，无法设置开机启动。", "The path to FinalTools is too long for it to start with Windows.");
    pub const NOT_SAVED: Text = Text::new("设置未保存。", "Your change wasn’t saved.");
    pub const FILE_CHANGED: Text = Text::new("设置已被文件更改，请重试。", "The settings file was changed elsewhere. Try again.");
    /// `设置开机启动失败（错误 n）。`
    pub fn write_refused(code: u32) -> String {
        trf!("设置开机启动失败（错误 {code}）。", "Couldn’t change whether FinalTools starts with Windows (error {code}).")
    }
}

/// The state table (the sketch's 5.3): the switch and the line under it for what the system holds.
pub fn note(now: &GeneralNow) -> (bool, &'static str) {
    match &now.startup {
        Err(StartupError::NotProvided) => (false, text::NOT_PROVIDED.s()),
        Err(_) => (false, text::READ_FAILED.s()),
        Ok(StartupState { entry: None }) => (false, ""),
        Ok(StartupState { entry: Some(e) }) => match (&e.approval, e.matches_this) {
            (Approval::Absent | Approval::Enabled, true) => (true, ""),
            (Approval::Absent | Approval::Enabled, false) => (true, text::OTHER_PATH.s()),
            (Approval::Disabled, true) => (false, text::DISABLED.s()),
            (Approval::Disabled, false) => (false, text::DISABLED_OTHER_PATH.s()),
            (Approval::Unknown(_), _) => (true, text::UNKNOWN.s()),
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
    let store = store_now();
    STATE.with(|s| *s.borrow_mut() = State { line: None, switches, update_line: String::new(), store, store_line: String::new() });
}

/// The page shows new values: the line says what the state table says again, and the update switches what is stored.
pub fn refresh() {
    let switches = update_now();
    let store = store_now();
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.line = None;
        if switches.is_some() {
            s.switches = switches;
        }
        if store.is_some() {
            s.store = store;
        }
    });
}

/// What was said is in the language from before: it goes.
pub fn language_changed() {
    refresh();
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.update_line.clear();
        s.store_line.clear();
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
        Event::Choose(ID_LANGUAGE, i) => UiLanguage::ALL.get(*i).filter(|l| **l != now.language).map(|l| GeneralEdit::Language(*l)),
        Event::Click(id @ (ID_AUTO_CHECK | ID_AUTO_INSTALL)) => {
            if let Some(switches) = STATE.with(|s| s.borrow().switches) {
                update_click(if *id == ID_AUTO_CHECK { UpdateEdit::AutoCheck(!switches.auto_check) } else { UpdateEdit::InstallOnExit(!switches.install_on_exit) });
            }
            None
        }
        Event::Click(id @ (ID_STORE | ID_PLUGIN_UPDATE)) => {
            if let Some(s) = STATE.with(|s| s.borrow().store) {
                store_click(if *id == ID_STORE { StoreSwitches { allowed: !s.allowed, ..s } } else { StoreSwitches { auto_update: !s.auto_update, ..s } });
            }
            None
        }
        _ => None,
    }
}

/// One of the store's switches clicked: applied through the hooks; both then show what is stored, and the line says why
/// when nothing was written.
fn store_click(asked: StoreSwitches) {
    let Some(hooks) = store_hooks() else { return };
    let (store, line) = match (hooks.apply)(asked) {
        Ok(switches) => (Some(switches), String::new()),
        Err(line) => {
            crate::util::log(&format!("settings: a store switch click was refused: {line}"));
            ((hooks.current)(), line)
        }
    };
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if store.is_some() {
            s.store = store;
        }
        s.store_line = line;
    });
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
    let languages = UiLanguage::ALL.map(|l| match l {
        UiLanguage::System => tr!("跟随系统", "Same as Windows"),
        UiLanguage::Chinese => text::CHINESE,
        UiLanguage::English => text::ENGLISH,
    });
    let program = [
        kit::row(ID_AUTOSTART, tr!("开机启动", "Start with Windows"), Set::Switch(note(now).0)).detail(text::AUTOSTART_NOTE.s()).warns(&line(now)),
        kit::row(ID_TRAY, tr!("托盘图标", "Tray icon"), Set::Switch(now.tray)).detail(text::TRAY_NOTE.s()),
        kit::row(ID_LANGUAGE, text::LANGUAGE.s(), kit::pick(&languages, UiLanguage::ALL.iter().position(|l| *l == now.language))),
    ];
    out.push(Item::Group(kit::group("", program)));
    STATE.with(|s| {
        let s = s.borrow();
        if let Some(switches) = s.switches {
            let rows = [
                kit::row(ID_AUTO_CHECK, update_text::AUTO_CHECK.s(), Set::Switch(switches.auto_check)),
                kit::row(ID_AUTO_INSTALL, update_text::INSTALL_ON_EXIT.s(), Set::Switch(switches.install_on_exit)),
            ];
            out.push(Item::Group(Group { warns: s.update_line.clone(), note: update_text::SWITCHES_NOTE.to_string(), ..kit::group(text::UPDATES.s(), rows) }));
        }
        if let Some(switches) = s.store {
            let mut rows = vec![kit::row(ID_STORE, ft_plugin_store::text::SWITCH.s(), Set::Switch(switches.allowed))];
            let mut note = ft_plugin_store::text::SWITCH_NOTE.to_string();
            if switches.allowed {
                rows.push(kit::row(ID_PLUGIN_UPDATE, ft_plugin_store::text::AUTO_UPDATE.s(), Set::Switch(switches.auto_update)));
                note = format!("{note}\n{}", ft_plugin_store::text::AUTO_UPDATE_NOTE.s());
            }
            out.push(Item::Group(Group { warns: s.store_line.clone(), note, ..kit::group(ft_plugin_store::text::STORE_TITLE.s(), rows) }));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_prefs_core::startup::Entry;
    use std::path::PathBuf;

    fn with(entry: Option<Entry>) -> GeneralNow {
        GeneralNow { tray: true, language: UiLanguage::System, startup: Ok(StartupState { entry }) }
    }

    fn entry(matches_this: bool, approval: Approval) -> Option<Entry> {
        Some(Entry { exe: PathBuf::from(r"C:\FT\finaltools.exe"), matches_this, approval })
    }

    #[test]
    fn the_stores_switches_show_what_is_stored_and_the_second_goes_with_the_first() {
        thread_local! {
            static STORED: Cell<StoreSwitches> = const { Cell::new(StoreSwitches { allowed: true, auto_update: true }) };
        }
        install_store(StoreHooks {
            current: || Some(STORED.with(|s| s.get())),
            apply: |asked| {
                if !asked.allowed && !asked.auto_update {
                    return Err("no".into());
                }
                STORED.with(|s| s.set(asked));
                Ok(asked)
            },
        });
        enter();
        let now = with(None);
        let click = |id| assert_eq!(clicked(&Event::Click(id), &now), None);
        let shown = || {
            let mut out = Vec::new();
            items(&now, &mut out);
            let out = kit::plain(out);
            [ID_STORE, ID_PLUGIN_UPDATE].map(|want| out.iter().find_map(|i| matches!(i, Item::Switch { id, .. } if *id == want).then(|| matches!(i, Item::Switch { on: true, .. }))))
        };
        assert_eq!(shown(), [Some(true), Some(true)]);
        click(ID_PLUGIN_UPDATE);
        assert_eq!(shown(), [Some(true), Some(false)]);
        click(ID_STORE);
        assert_eq!((shown(), STATE.with(|s| s.borrow().store_line.clone())), ([Some(true), Some(false)], "no".into()), "refused: as stored");
        click(ID_PLUGIN_UPDATE);
        click(ID_STORE);
        assert_eq!(shown(), [Some(false), None], "nothing to update from");
    }

    #[test]
    fn the_language_is_named_in_both_and_each_in_its_own_script() {
        use ft_common::lang::{with as speaking, Lang};
        let row = |now: &GeneralNow| {
            let mut out = Vec::new();
            items(now, &mut out);
            kit::plain(out).into_iter().find(|i| matches!(i, Item::Choice { id: ID_LANGUAGE, .. })).expect("the row")
        };
        let mut now = with(None);
        for (lang, title, first) in [(Lang::Zh, "界面语言 / Language", "跟随系统"), (Lang::En, "Language / 界面语言", "Same as Windows")] {
            let shown = format!("{:?}", speaking(lang, || row(&now)));
            for word in [title, first, "简体中文", "English"] {
                assert!(shown.contains(word), "{word} in {shown}");
            }
        }
        for (i, to) in UiLanguage::ALL.into_iter().enumerate() {
            let edit = clicked(&Event::Choose(ID_LANGUAGE, i), &now);
            assert_eq!(edit, (to != now.language).then_some(GeneralEdit::Language(to)), "the one in use changes nothing");
            now.language = to;
        }
        assert_eq!(clicked(&Event::Choose(ID_LANGUAGE, 9), &now), None);
    }

    #[test]
    fn note_follows_the_state_table() {
        assert_eq!(note(&with(None)), (false, ""));
        assert_eq!(note(&with(entry(true, Approval::Absent))), (true, ""));
        assert_eq!(note(&with(entry(true, Approval::Enabled))), (true, ""));
        assert_eq!(note(&with(entry(true, Approval::Disabled))), (false, text::DISABLED.s()));
        assert_eq!(note(&with(entry(false, Approval::Absent))), (true, text::OTHER_PATH.s()));
        assert_eq!(note(&with(entry(false, Approval::Enabled))), (true, text::OTHER_PATH.s()));
        assert_eq!(note(&with(entry(false, Approval::Disabled))), (false, text::DISABLED_OTHER_PATH.s()));
        assert_eq!(note(&with(entry(true, Approval::Unknown(vec![2])))), (true, text::UNKNOWN.s()));
        assert_eq!(note(&with(entry(false, Approval::Unknown(vec![2])))), (true, text::UNKNOWN.s()));
        assert_eq!(note(&GeneralNow { tray: false, language: UiLanguage::System, startup: Err(StartupError::Unavailable) }), (false, text::READ_FAILED.s()));
        assert_eq!(note(&GeneralNow { tray: false, language: UiLanguage::System, startup: Err(StartupError::Refused(5)) }), (false, text::READ_FAILED.s()));
        assert_eq!(note(&GeneralNow { tray: false, language: UiLanguage::System, startup: Err(StartupError::NotProvided) }), (false, text::NOT_PROVIDED.s()));
        assert!(system_disabled(&with(entry(true, Approval::Disabled))));
        assert!(system_disabled(&with(entry(false, Approval::Disabled))));
        assert!(!system_disabled(&with(entry(true, Approval::Unknown(vec![3])))));
        assert!(!system_disabled(&with(None)));
    }
}
