//! The 快捷键 page (REQ-414, REQ-415, REQ-416, REQ-440, REQ-441): the summon and history hotkeys, each a row that records
//! and says why it was not taken, and what brings the input window up besides. The page records; the app's table registers,
//! saves and releases. The command hotkeys have a page of their own ([`super::command_hotkeys`]).

use std::cell::RefCell;

use ft_common::trf;
use ft_common::summon::Hotkey;
use ft_prefs_core::hotkey::FormError;
use ft_prefs_core::prefs::{FullscreenWinTap, Prefs};
use ft_prefs_core::recorder::{Recorder, Refused};
use ft_prefs_core::table::{Refusal, Row, SaveRefused, Slot, Status, Why};

use super::command_hotkeys;
use super::general::text::{FILE_CHANGED, NOT_SAVED};
use super::kit::{self, Event, Id, Item, Says, Set, Setting};

pub const ID_SUMMON: Id = 162;
pub const ID_SUMMON_DEFAULT: Id = 163;
pub const ID_TAKE_BACK: Id = 164;
pub const ID_HISTORY: Id = 166;
pub const ID_HISTORY_DEFAULT: Id = 167;
pub const ID_COMMANDS: Id = 168;
pub const ID_WIN_TAP: Id = 169;
pub const ID_FULLSCREEN_WIN_TAP: Id = 165;


/// What the page shows: each slot's row from the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotkeysNow {
    pub summon: Row,
    pub history: Row,
    /// 抢回呼出快捷键, as the preferences have it.
    pub take_back: bool,
    /// The hook behind it is in: the summon works although its row says another program holds it.
    pub taking: bool,
    /// The keyboard hook was to go in and could not.
    pub failed: bool,
    /// 单按 Win 键呼出 (REQ-440), as the preferences have it.
    pub win_tap: bool,
    /// 全屏时单按 Win 键 (REQ-441).
    pub fullscreen_win_tap: FullscreenWinTap,
    /// 全屏免打扰: without it 全屏时单按 Win 键 has nothing to say.
    pub fullscreen_dnd: bool,
}

/// One setting of the page that is no hotkey, and what it is to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeysSwitch {
    TakeBack(bool),
    WinTap(bool),
    FullscreenWinTap(FullscreenWinTap),
}

thread_local! {
    /// Why the last of these was not switched, with its row.
    static REFUSED: RefCell<Option<(Id, String)>> = const { RefCell::new(None) };
}

/// What row `id` says of a switch that was refused.
pub fn refused(id: Id) -> Option<String> {
    REFUSED.with(|r| r.borrow().as_ref().filter(|(of, _)| *of == id).map(|(_, why)| why.clone()))
}

pub fn refuse(why: Option<(Id, String)>) {
    REFUSED.with(|r| *r.borrow_mut() = why);
}

impl HotkeysSwitch {
    pub fn row(self) -> Id {
        match self {
            HotkeysSwitch::TakeBack(_) => ID_TAKE_BACK,
            HotkeysSwitch::WinTap(_) => ID_WIN_TAP,
            HotkeysSwitch::FullscreenWinTap(_) => ID_FULLSCREEN_WIN_TAP,
        }
    }

    /// `prefs` with it changed. The full-screen choice stays as it is unless `prefs` has both of its switches on (REQ-441): one may
    /// have gone off after the page was drawn.
    pub fn on(self, prefs: &Prefs) -> Prefs {
        let mut p = prefs.clone();
        match self {
            HotkeysSwitch::TakeBack(on) => p.take_back_summon = on,
            HotkeysSwitch::WinTap(on) => p.win_tap_summon = on,
            HotkeysSwitch::FullscreenWinTap(to) if p.win_tap_summon && p.fullscreen_dnd => p.fullscreen_win_tap = to,
            HotkeysSwitch::FullscreenWinTap(_) => {}
        }
        p
    }
}

impl HotkeysNow {
    /// These rows, and every switch as it is at first.
    pub fn plain(summon: Row, history: Row) -> HotkeysNow {
        HotkeysNow { summon, history, take_back: false, taking: false, failed: false, win_tap: false, fullscreen_win_tap: FullscreenWinTap::StartMenu, fullscreen_dnd: true }
    }

    /// Whether 全屏时单按 Win 键 can be changed now (REQ-441).
    pub fn asks_fullscreen_win_tap(&self) -> bool {
        self.win_tap && self.fullscreen_dnd
    }

    /// A slot's row; a command row's as the app published it last, and the 新增 row (which has none) as nothing held.
    pub fn row(&self, slot: Slot) -> Row {
        match slot {
            Slot::Summon => self.summon,
            Slot::History => self.history,
            Slot::Plugin(i) => super::screenshot::row(i).unwrap_or(Row {
                stored: Hotkey { ctrl: false, alt: false, shift: false, win: false, virtual_key: 0 },
                status: Status::Unavailable(ft_prefs_core::table::Why::Taken),
            }),
            Slot::Command(b) => command_hotkeys::row_of(b).unwrap_or(Row {
                stored: Hotkey { ctrl: false, alt: false, shift: false, win: false, virtual_key: 0 },
                status: Status::Unavailable(ft_prefs_core::table::Why::Taken),
            }),
        }
    }

    /// A row holds `hk` now (T1): the recorder's `ours`, read at each key-down. Command rows count (PR 8): their
    /// combination comes as WM_HOTKEY.
    pub fn holds(&self, hk: Hotkey) -> bool {
        self.summon.holds(hk) || self.history.holds(hk) || command_hotkeys::holds(hk) || super::screenshot::holds(hk)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeysEdit {
    Record(Slot, Hotkey),
    /// 恢复默认.
    Default(Slot),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeysDone {
    /// Held, saved, the old one released; or held again (a row the system had refused).
    Applied(HotkeysNow),
    /// The slot already has and holds it.
    Same(HotkeysNow),
    /// Nothing changed; the reason goes on the slot's line.
    Refused { reason: String, now: HotkeysNow },
    /// A Record dropped because a row changed by hand during the apply (V2): nothing saved, registered or armed. Its
    /// own case, not a refusal, so the page's rule that arms a refused recording again cannot reach it (W3); the line
    /// shows the file-changed text, as `GeneralDone::Stale` does.
    Dropped(HotkeysNow),
}

#[derive(Clone, Copy)]
pub struct HotkeysHooks {
    /// The rows the page shows now; `None` if the app state is in use.
    pub current: fn() -> Option<HotkeysNow>,
    /// Applies one edit against the stored value the page showed for its slot (the table's `change`).
    pub apply: fn(HotkeysEdit, Hotkey) -> HotkeysDone,
    /// Page entry, or the window active again on the page: rows the system refused are tried again.
    pub retry: fn() -> Option<HotkeysNow>,
    /// A switch of the page: saved and in force, or why it is not.
    pub switch: fn(HotkeysSwitch) -> Result<HotkeysNow, String>,
}

/// What a notification on the page means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeysSaid {
    Nothing,
    /// A click on a field (or Enter or Space on it): record, or start the attempt over if it records.
    Arm(Slot),
    Default(Slot),
    TakeBack,
    WinTap,
    FullscreenWinTap(FullscreenWinTap),
    /// To the hotkeys of 应用与动作.
    ToCommands,
}

/// The page's texts (section 15).
pub mod text {
    use ft_common::lang::Text;
    use ft_common::trf;

    /// On a row that records.
    pub const HINT: Text = Text::new("按下组合键后松开即录入；按 Esc 取消。", "Press the keys, then release them. To cancel, press Esc.");
    pub const LAUNCHER: Text = Text::new("呼出输入窗", "Open the launcher");
    pub const CHANGE: Text = Text::new("点击后按下新的组合键即可更改。", "To change it, click here, then press the new shortcut.");
    pub const CLIPBOARD: Text = Text::new("剪贴板历史", "Clipboard history");
    /// The history's row under [`CLIPBOARD`]; elsewhere it is [`HISTORY`].
    pub const HISTORY_ROW: Text = Text::new("历史快捷键", "History shortcut");
    pub const OTHERS: Text = Text::new("其他快捷键", "Other shortcuts");
    pub const SUMMON: Text = Text::new("呼出快捷键", "Launcher shortcut");
    pub const HISTORY: Text = Text::new("剪贴板历史快捷键", "Clipboard history shortcut");
    pub const COMMANDS: Text = Text::new("应用、文件和动作的快捷键", "Shortcuts for apps, files, and actions");
    pub const DEFAULT: Text = Text::new("恢复默认", "Restore Default");
    pub const TAKE_BACK: Text = Text::new("被其他程序占用时抢回", "Priority over other apps");
    pub const TAKE_BACK_NOTE: Text = Text::new("其他程序也在用呼出快捷键时，由 FinalTools 先收到。", "FinalTools gets the launcher shortcut first, even if another app uses it too.");
    pub const TAKE_BACK_FAILED: Text = Text::new("无法启用抢回功能，呼出快捷键仍按原来的方式工作。", "This couldn’t be turned on. The launcher shortcut still works as before.");
    pub const WIN_TAP: Text = Text::new("单按 Win 键呼出", "Press Win alone to open the launcher");
    pub const WIN_TAP_NOTE: Text = Text::new("不再打开开始菜单，它仍可从任务栏的开始按钮打开。Win+E 等组合照旧。", "Win no longer opens the Start menu, but you can still open it from the taskbar. Combinations such as Win+E still work.");
    pub const WIN_TAP_FAILED: Text = Text::new("无法启用，Win 键仍打开开始菜单。", "This couldn’t be turned on. Win still opens the Start menu.");
    pub const FULLSCREEN_WIN_TAP: Text = Text::new("全屏时单按 Win 键", "Win key in full screen");
    /// In the order of [`super::FULLSCREEN_WIN_TAPS`].
    pub const FULLSCREEN_WIN_TAPS: [Text; 2] = [Text::new("打开开始菜单", "Open Start menu"), Text::new("不起作用", "Do nothing")];
    pub const FULLSCREEN_WIN_TAP_NOTE: Text = Text::new("前台是全屏程序、全屏免打扰不让输入窗出现时，Win 键怎样。", "What Win does when Do Not Disturb keeps the launcher closed.");
    /// The two that use the hook, and what it sees (REQ-440, REQ-441).
    pub const HOOK_NOTE: Text = Text::new("「被其他程序占用时抢回」或「单按 Win 键呼出」开启时，以及录制快捷键时，会使用系统的键盘钩子。它只比对呼出快捷键和单按 Win 键，不记录、不保存任何按键。前台是以管理员身份运行的程序时，这些设置可能不起作用，Win 键照常打开开始菜单。", "FinalTools uses a Windows keyboard hook while “Priority over other apps” or “Press Win alone to open the launcher” is on, and while you record a shortcut. It only looks for the launcher shortcut and Win pressed alone, and doesn’t record or save any keys. These settings may not work when an app running as administrator is in front; Win then opens the Start menu as usual.");
    pub const FULLSCREEN_WIN_TAP_OFF: Text = Text::new("「全屏时单按 Win 键」要在「单按 Win 键呼出」和免打扰页的「全屏免打扰」都开启时才能修改。", "To change “Win key in full screen”, turn on both “Press Win alone to open the launcher” and, on the Do Not Disturb page, “Do Not Disturb in full screen”.");
    /// REQ-414: the summon's field, with Win alone pressed.
    pub const WIN_ALONE: Text = Text::new("只按了 Win 键，它不能录制为快捷键。想单按 Win 键呼出，请开启下面的「单按 Win 键呼出」。", "Win can’t be recorded as a shortcut by itself. To open the launcher with Win, turn on “Press Win alone to open the launcher” below.");
    /// The summon's line while another program holds it and the hook takes it back.
    pub fn taken_back(hotkey: &str) -> String {
        trf!("{hotkey} 已被其他程序占用，现由 FinalTools 抢回使用。", "Another app is also using {hotkey}. FinalTools has priority.")
    }
    pub const RECORDING: Text = Text::new("请按下新的快捷键…", "Press the new shortcut…");
    pub const MODIFIERS_ONLY: Text = Text::new("只按了修饰键。请再按一个主键，例如 Ctrl+Alt+K。若已按了主键仍看到这句，该组合可能已被系统或其他程序占用。", "Only modifier keys were pressed. Press another key with them, such as Ctrl+Alt+K. If you did, Windows or another app may be using this combination.");
    pub const F12_ALONE: Text = Text::new("F12 保留给调试器，不能单独使用。", "F12 is reserved for debuggers and can’t be used by itself.");
    pub const NOT_A_KEY: Text = Text::new("这个按键不能用作快捷键。", "This key can’t be used in a shortcut.");
    /// Q8 (a): a second main key went down before any key-up.
    pub const TWO_MAIN_KEYS: Text = Text::new("只能有一个主键。", "Use only one key in addition to the modifier keys.");

    /// `「K」需要配合 Ctrl、Alt、Shift 或 Win 使用；只有 F1～F24（F12 除外）可以单独使用。`
    pub fn no_modifier(key: &str) -> String {
        trf!("「{key}」需要配合 Ctrl、Alt、Shift 或 Win 使用；只有 F1～F24（F12 除外）可以单独使用。", "Use “{key}” with Ctrl, Alt, Shift, or Win. Only F1 to F24 (except F12) can be used alone.")
    }

    /// The label of a slot, as the other texts name it: a command row is 「target」的快捷键 (PR 8).
    pub fn label(slot: ft_prefs_core::table::Slot) -> String {
        match slot {
            ft_prefs_core::table::Slot::Summon => SUMMON.to_string(),
            ft_prefs_core::table::Slot::History => HISTORY.to_string(),
            ft_prefs_core::table::Slot::Plugin(i) => super::super::screenshot::label(i).to_string(),
            ft_prefs_core::table::Slot::Command(b) => super::command_hotkeys::label_of(b),
        }
    }
    /// `X 已被呼出快捷键占用。` and the history's.
    pub fn same_as(hotkey: &str, other: ft_prefs_core::table::Slot) -> String {
        trf!("{hotkey} 已被{}占用。", "{hotkey} is already in use: {}.", label(other))
    }
    /// `X 已被系统或其他程序占用，未更改。`
    pub fn taken(hotkey: &str) -> String {
        trf!("{hotkey} 已被系统或其他程序占用，未更改。", "Windows or another app is already using {hotkey}. No changes were made.")
    }
    /// The row's line when its stored hotkey is not held (REQ-416 ③).
    pub fn unavailable(hotkey: &str, why: ft_prefs_core::table::Why) -> String {
        use ft_prefs_core::table::Why;
        match why {
            Why::Taken => trf!("{hotkey} 已被系统或其他程序占用，现在不可用。请录制另一个快捷键。", "{hotkey} doesn’t work right now because Windows or another app is using it. Record another shortcut."),
            Why::Form(_) => trf!("{hotkey} 不是可用的组合，现在不可用。请录制新的快捷键。", "{hotkey} can’t be used as a shortcut. Record another one."),
            Why::SameAs(other) => trf!("与{}相同，现在不可用。请录制另一个快捷键。", "This shortcut doesn’t work right now because it’s already in use ({}). Record another one.", label(other)),
            Why::Lost => trf!("{hotkey} 暂时无法重新启用。打开快捷键页时会重试，也可以录制其他快捷键。", "{hotkey} can’t be turned on again right now. FinalTools will try again when you open the Shortcuts page, or you can record another shortcut."),
        }
    }
}

/// The 恢复默认 target: Alt+Space and Alt+Shift+V (`Hotkey::DEFAULT`, `ClipSettings::HOTKEY`).
#[cfg(not(feature = "desktop-tests"))]
pub fn default_of(slot: Slot) -> Hotkey {
    match slot {
        // A command row has no 恢复默认; the app never asks for its default.
        Slot::Summon | Slot::Command(_) | Slot::Plugin(_) => Hotkey::DEFAULT,
        Slot::History => ft_clip_core::settings::ClipSettings::HOTKEY,
    }
}

/// Desktop-test builds: Ctrl+Alt+Shift+F16 and F17, so no test can register Alt+Space or Alt+Shift+V (R13). Product
/// code that differs by build; section 0 says so.
#[cfg(feature = "desktop-tests")]
pub fn default_of(slot: Slot) -> Hotkey {
    let key = match slot {
        Slot::Summon | Slot::Command(_) | Slot::Plugin(_) => 0x7F, // F16
        Slot::History => 0x80,                   // F17
    };
    Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: key }
}

/// The options of 全屏时单按 Win 键, as they stand.
pub const FULLSCREEN_WIN_TAPS: [FullscreenWinTap; 2] = [FullscreenWinTap::StartMenu, FullscreenWinTap::Nothing];

/// Whether the keys a recording field got are a tap of the Win key, after one more key message: `vk` went down or up. The hook, which
/// sees also a main key that another program registered and that never comes here, puts [`crate::wintap::MASK`] in before the
/// release of a tap, and of nothing else; so it comes here before that release, and any key-down after it is of another press.
pub fn win_alone(before: bool, vk: usize, down: bool) -> bool {
    if down {
        vk == usize::from(crate::wintap::MASK)
    } else {
        before
    }
}

/// What the recorder's refusal says on the slot's line: modifiers only (`win_alone`, for the summon: that has a switch of its own,
/// REQ-414), a form refusal (which carries the combination as pressed, so the text names the key the person pressed), or two main
/// keys. Nothing else is refused (S1).
pub fn refused_text(slot: Slot, r: Refused, win_alone: bool) -> String {
    match r {
        Refused::ModifiersOnly if win_alone && slot == Slot::Summon => text::WIN_ALONE.to_string(),
        Refused::ModifiersOnly => text::MODIFIERS_ONLY.to_string(),
        Refused::Form { error, pressed } => form_text(error, pressed),
        Refused::TwoMainKeys => text::TWO_MAIN_KEYS.to_string(),
    }
}

/// A form refusal's text, naming the main key of `pressed` where the text names one.
fn form_text(error: FormError, pressed: Hotkey) -> String {
    match error {
        // The key alone: the name of the combination with no modifier.
        FormError::NoModifier => text::no_modifier(&crate::hotkeys::text(Hotkey { ctrl: false, alt: false, shift: false, win: false, ..pressed })),
        FormError::F12Alone => text::F12_ALONE.to_string(),
        // The recorder never takes a modifier as the main key; a value from elsewhere that does is not a key either.
        FormError::NotAKey | FormError::ModifierAsMainKey => text::NOT_A_KEY.to_string(),
    }
}

/// What the table's refusal says on the slot's line.
pub fn refusal_text(r: Refusal, hotkey_name: &str) -> String {
    match r {
        Refusal::Form(FormError::NoModifier) => text::no_modifier(hotkey_name),
        Refusal::Form(FormError::F12Alone) => text::F12_ALONE.to_string(),
        Refusal::Form(FormError::NotAKey | FormError::ModifierAsMainKey) => text::NOT_A_KEY.to_string(),
        Refusal::SameAs(other) => text::same_as(hotkey_name, other),
        Refusal::Taken(_) => text::taken(hotkey_name),
        Refusal::FileChanged | Refusal::NotSaved(SaveRefused::Stale { .. }) => FILE_CHANGED.to_string(),
        Refusal::NotSaved(SaveRefused::Refused) => NOT_SAVED.to_string(),
        Refusal::Full => command_hotkeys::text::full(),
    }
}

/// The field's window text, which a screen reader reads as the button's name: the system sends
/// EVENT_OBJECT_NAMECHANGE for a push button, not for the static reason line (R4). Section 15's four forms:
/// `呼出快捷键：Ctrl+Alt+K`; `呼出快捷键：Ctrl+Alt+K。<unavailable line>`; `呼出快捷键：请按下新的快捷键…`;
/// `呼出快捷键：请按下新的快捷键…<reason>`.
pub fn field_text(label: &str, row: Row, recording: bool, said: Option<&str>, name: &str) -> String {
    if recording {
        return trf!("{label}：{}", "{label}: {}", ft_common::lang::sentences([text::RECORDING.s(), said.unwrap_or("")]));
    }
    let line = line_for(row, said, name);
    if line.is_empty() { trf!("{label}：{name}", "{label}: {name}") } else { trf!("{label}：{name}。{line}", "{label}: {name}. {line}") }
}

/// What the field draws: the prompt while recording, else the stored name. The window text adds the label and the
/// line for a screen reader; the paint never parses it back.
pub fn field_part(row: Row, recording: bool, name: &str) -> String {
    let _ = row;
    if recording { text::RECORDING.to_string() } else { name.to_string() }
}

/// The line under a row: a refusal said now, else whether the stored hotkey is unavailable.
pub fn line_for(row: Row, said: Option<&str>, name: &str) -> String {
    match (said, row.status) {
        (Some(said), _) => said.to_string(),
        (None, Status::Unavailable(why)) => text::unavailable(name, why),
        (None, Status::Registered(_)) => String::new(),
        // PR 6: handed to the foreground program for now; the page shows it as held.
        (None, Status::Yielded) => String::new(),
    }
}

/// The recorder of the field being recorded; at most one at a time.
#[derive(Clone, Copy, Debug, Default)]
pub struct Recording {
    pub slot: Option<Slot>,
    pub recorder: Recorder,
}


/// What `event` means on the page.
pub fn said(event: &Event) -> HotkeysSaid {
    match event {
        Event::Click(ID_SUMMON) => HotkeysSaid::Arm(Slot::Summon),
        Event::Click(ID_HISTORY) => HotkeysSaid::Arm(Slot::History),
        Event::Press(ID_SUMMON, 1) | Event::Click(ID_SUMMON_DEFAULT) => HotkeysSaid::Default(Slot::Summon),
        Event::Click(ID_TAKE_BACK) => HotkeysSaid::TakeBack,
        Event::Click(ID_WIN_TAP) => HotkeysSaid::WinTap,
        Event::Choose(ID_FULLSCREEN_WIN_TAP, at) => FULLSCREEN_WIN_TAPS.get(*at).map_or(HotkeysSaid::Nothing, |to| HotkeysSaid::FullscreenWinTap(*to)),
        Event::Click(ID_COMMANDS) => HotkeysSaid::ToCommands,
        Event::Press(ID_HISTORY, 1) | Event::Click(ID_HISTORY_DEFAULT) => HotkeysSaid::Default(Slot::History),
        _ => HotkeysSaid::Nothing,
    }
}

/// The keys of `name`, whose last may be a plus itself (`Ctrl+Num +`).
fn keys(name: &str, recording: bool) -> Set {
    let mut set = kit::keys(name, text::RECORDING.s(), recording, false);
    if let (Set::Hotkey { keys, .. }, Some(rest)) = (&mut set, name.strip_suffix('+')) {
        *keys = rest.split('+').map(str::to_string).collect();
        if let Some(last) = keys.last_mut() {
            last.push('+');
        }
    }
    set
}

/// The page as `now`, with the recording prompt in `recording`'s row and `said` on its slot's.
pub fn items(now: &HotkeysNow, recording: Option<Slot>, said: Option<(Slot, &str)>, out: &mut Vec<Item>) {
    let slot = |slot: Slot, id: Id, title: &str| -> Setting {
        let row = now.row(slot);
        let name = crate::hotkeys::text(row.stored);
        let said = said.filter(|(s, _)| *s == slot).map(|(_, t)| t);
        let records = recording == Some(slot);
        let taken_back = slot == Slot::Summon && now.taking && said.is_none() && matches!(row.status, Status::Unavailable(Why::Taken | Why::Lost));
        let (back, line) = if taken_back { (text::taken_back(&name), String::new()) } else { (String::new(), line_for(row, said, &name)) };
        let detail = if records { text::HINT.s() } else if taken_back { &back } else { text::CHANGE.s() };
        kit::row(id, title, keys(&name, records)).detail(detail).warns(&line).undo_if(row.stored != default_of(slot), text::DEFAULT.s())
    };
    let warns = |id: Id, failed: bool, why: &str| refused(id).unwrap_or_else(|| if failed { why.to_string() } else { String::new() });
    let chosen = FULLSCREEN_WIN_TAPS.iter().position(|t| *t == now.fullscreen_win_tap);
    let launcher = [
        slot(Slot::Summon, ID_SUMMON, text::SUMMON.s()),
        kit::row(ID_TAKE_BACK, text::TAKE_BACK.s(), Set::Switch(now.take_back)).detail(text::TAKE_BACK_NOTE.s()).warns(&warns(ID_TAKE_BACK, now.take_back && now.failed, text::TAKE_BACK_FAILED.s())),
        kit::row(ID_WIN_TAP, text::WIN_TAP.s(), Set::Switch(now.win_tap)).detail(text::WIN_TAP_NOTE.s()).warns(&warns(ID_WIN_TAP, now.win_tap && now.failed, text::WIN_TAP_FAILED.s())),
        kit::row(ID_FULLSCREEN_WIN_TAP, text::FULLSCREEN_WIN_TAP.s(), kit::pick(&text::FULLSCREEN_WIN_TAPS.map(|t| t.s()), chosen))
            .detail(text::FULLSCREEN_WIN_TAP_NOTE.s())
            .warns(&warns(ID_FULLSCREEN_WIN_TAP, false, ""))
            .enabled(now.asks_fullscreen_win_tap()),
    ];
    let note = if now.asks_fullscreen_win_tap() { text::HOOK_NOTE.to_string() } else { format!("{}\n{}", text::FULLSCREEN_WIN_TAP_OFF, text::HOOK_NOTE) };
    out.push(Item::Group(kit::noted(kit::group(text::LAUNCHER.s(), launcher), &note)));
    out.push(Item::Group(kit::group(text::CLIPBOARD.s(), [slot(Slot::History, ID_HISTORY, text::HISTORY_ROW.s())])));
    out.push(Item::Group(kit::group(text::OTHERS.s(), [kit::row(ID_COMMANDS, text::COMMANDS.s(), kit::link(super::PageId::Commands.title()))])));
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_prefs_core::table::{HotkeyId, RegisterError};

    const K: Hotkey = Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: 0x4B };

    fn held() -> Row {
        Row { stored: K, status: Status::Registered(HotkeyId::from_message(1).expect("an id")) }
    }

    fn unavailable(why: Why) -> Row {
        Row { stored: K, status: Status::Unavailable(why) }
    }

    /// Section 15's page texts, verbatim.
    #[test]
    fn the_page_texts_are_section_15s() {
        assert_eq!(text::HINT, "按下组合键后松开即录入；按 Esc 取消。");
        assert_eq!((text::SUMMON.s(), text::HISTORY.s(), text::DEFAULT.s()), ("呼出快捷键", "剪贴板历史快捷键", "恢复默认"));
        assert_eq!(text::RECORDING, "请按下新的快捷键…");
        assert_eq!(text::same_as("Ctrl+Alt+K", Slot::Summon), "Ctrl+Alt+K 已被呼出快捷键占用。");
        assert_eq!(text::same_as("Ctrl+Alt+K", Slot::History), "Ctrl+Alt+K 已被剪贴板历史快捷键占用。");
        assert_eq!(text::taken("Ctrl+Alt+K"), "Ctrl+Alt+K 已被系统或其他程序占用，未更改。");
        assert_eq!(text::unavailable("Ctrl+Alt+K", Why::Taken), "Ctrl+Alt+K 已被系统或其他程序占用，现在不可用。请录制另一个快捷键。");
        assert_eq!(
            text::unavailable("Ctrl+Alt+Shift+0x07", Why::Form(FormError::NotAKey)),
            "Ctrl+Alt+Shift+0x07 不是可用的组合，现在不可用。请录制新的快捷键。"
        );
        assert_eq!(text::unavailable("Ctrl+Alt+K", Why::SameAs(Slot::Summon)), "与呼出快捷键相同，现在不可用。请录制另一个快捷键。");
    }

    /// The recorder's three refusals, and the no-modifier text naming the key as pressed, without its modifiers
    /// (X-C1).
    #[test]
    fn refused_text_says_each_recorder_refusal() {
        assert_eq!(
            refused_text(Slot::Summon, Refused::ModifiersOnly, false),
            "只按了修饰键。请再按一个主键，例如 Ctrl+Alt+K。若已按了主键仍看到这句，该组合可能已被系统或其他程序占用。"
        );
        assert_eq!(refused_text(Slot::Summon, Refused::TwoMainKeys, false), "只能有一个主键。");
        let bare_k = Hotkey { ctrl: false, alt: false, shift: false, win: false, virtual_key: 0x4B };
        assert_eq!(
            refused_text(Slot::Summon, Refused::Form { error: FormError::NoModifier, pressed: bare_k }, false),
            "「K」需要配合 Ctrl、Alt、Shift 或 Win 使用；只有 F1～F24（F12 除外）可以单独使用。"
        );
        let f12 = Hotkey { virtual_key: 0x7B, ..bare_k };
        assert_eq!(refused_text(Slot::Summon, Refused::Form { error: FormError::F12Alone, pressed: f12 }, false), "F12 保留给调试器，不能单独使用。");
        for e in [FormError::NotAKey, FormError::ModifierAsMainKey] {
            assert_eq!(refused_text(Slot::Summon, Refused::Form { error: e, pressed: bare_k }, false), "这个按键不能用作快捷键。");
        }
    }

    /// Every refusal of the table has its line: form, equal, taken, file changed and not saved.
    #[test]
    fn refusal_text_says_each_table_refusal() {
        assert_eq!(refusal_text(Refusal::SameAs(Slot::History), "Ctrl+Alt+K"), "Ctrl+Alt+K 已被剪贴板历史快捷键占用。");
        assert_eq!(refusal_text(Refusal::Taken(RegisterError { code: 1409 }), "Ctrl+Alt+K"), "Ctrl+Alt+K 已被系统或其他程序占用，未更改。");
        assert_eq!(refusal_text(Refusal::FileChanged, "Ctrl+Alt+K"), FILE_CHANGED);
        assert_eq!(refusal_text(Refusal::NotSaved(SaveRefused::Stale { now: 3 }), "Ctrl+Alt+K"), FILE_CHANGED);
        assert_eq!(refusal_text(Refusal::NotSaved(SaveRefused::Refused), "Ctrl+Alt+K"), NOT_SAVED);
        assert_eq!(refusal_text(Refusal::Form(FormError::F12Alone), "F12"), text::F12_ALONE);
        assert_eq!(refusal_text(Refusal::Form(FormError::NotAKey), "0x07"), text::NOT_A_KEY);
        assert_eq!(refusal_text(Refusal::Form(FormError::NoModifier), "K"), text::no_modifier("K"));
    }

    /// Section 15's four window-text forms (R4), and what the field draws in each.
    #[test]
    fn the_field_has_section_15s_four_window_texts() {
        let name = "Ctrl+Alt+K";
        assert_eq!(field_text(text::SUMMON.s(), held(), false, None, name), "呼出快捷键：Ctrl+Alt+K");
        assert_eq!(
            field_text(text::SUMMON.s(), unavailable(Why::Taken), false, None, name),
            "呼出快捷键：Ctrl+Alt+K。Ctrl+Alt+K 已被系统或其他程序占用，现在不可用。请录制另一个快捷键。"
        );
        assert_eq!(field_text(text::SUMMON.s(), held(), true, None, name), "呼出快捷键：请按下新的快捷键…");
        assert_eq!(
            field_text(text::SUMMON.s(), held(), true, Some(text::MODIFIERS_ONLY.s()), name),
            format!("呼出快捷键：请按下新的快捷键…{}", text::MODIFIERS_ONLY)
        );
        ft_common::lang::with(ft_common::lang::Lang::En, || {
            let said = field_text(text::SUMMON.s(), held(), true, Some(text::MODIFIERS_ONLY.s()), name);
            assert!(said.contains(": Press the new shortcut… Only modifier keys were pressed."), "{said}");
        });
        // A refused 恢复默认's reason, said on an idle field, goes after the name.
        assert_eq!(field_text(text::HISTORY.s(), held(), false, Some("Ctrl+Alt+Shift+F17 已被系统或其他程序占用，未更改。"), name), "剪贴板历史快捷键：Ctrl+Alt+K。Ctrl+Alt+Shift+F17 已被系统或其他程序占用，未更改。");
        assert_eq!(field_part(held(), false, name), name);
        assert_eq!(field_part(unavailable(Why::Taken), false, name), name, "the line is not drawn in the field");
        assert_eq!(field_part(held(), true, name), text::RECORDING);
    }

    /// PR 6 (B12): the Lost line names the combination and says what will happen; a Yielded row has no line.
    #[test]
    fn the_lost_line_names_the_combination() {
        let text = "Ctrl+Alt+K 暂时无法重新启用。打开快捷键页时会重试，也可以录制其他快捷键。";
        assert_eq!(text::unavailable("Ctrl+Alt+K", Why::Lost), text);
        assert_eq!(line_for(unavailable(Why::Lost), None, "Ctrl+Alt+K"), text);
        assert_eq!(field_text(text::SUMMON.s(), unavailable(Why::Lost), false, None, "Ctrl+Alt+K"), format!("呼出快捷键：Ctrl+Alt+K。{text}"));
        assert_eq!(line_for(Row { stored: K, status: Status::Yielded }, None, "Ctrl+Alt+K"), "", "handed to the program in front: shown as held");
    }

    /// The line under a row: a said reason first, else the unavailable line, else nothing.
    #[test]
    fn the_line_is_the_said_reason_then_the_unavailable_state() {
        assert_eq!(line_for(held(), None, "Ctrl+Alt+K"), "");
        assert_eq!(line_for(unavailable(Why::SameAs(Slot::Summon)), None, "Ctrl+Alt+K"), "与呼出快捷键相同，现在不可用。请录制另一个快捷键。");
        assert_eq!(line_for(unavailable(Why::Taken), Some("x"), "Ctrl+Alt+K"), "x");
    }

    /// 抢回呼出快捷键: the summon's row says it is taken back instead of asking for another combination, only while the
    /// hook is in; a hook that did not go in is said.
    #[test]
    fn a_summon_taken_back_is_said_on_its_line() {
        let page = |take_back, taking, failed, said: Option<(Slot, &str)>| {
            let mut out = Vec::new();
            items(&HotkeysNow { take_back, taking, failed, ..HotkeysNow::plain(unavailable(Why::Taken), held()) }, None, said, &mut out);
            kit::plain(out)
        };
        let name = crate::hotkeys::text(K);
        let taken = kit::warn(&text::unavailable(&name, Why::Taken));
        let back = kit::note(&text::taken_back(&name));
        let failed = kit::warn(text::TAKE_BACK_FAILED.s());
        // The third: refused for a cause other than another program, so no hook was tried.
        for (take_back, taking, line, has_failed) in
            [(false, false, &taken, false), (true, true, &back, false), (true, false, &taken, false), (true, false, &taken, true)]
        {
            let out = page(take_back, taking, has_failed, None);
            assert!(out.contains(line) && out.contains(&kit::switch(ID_TAKE_BACK, text::TAKE_BACK.s(), take_back)));
            assert_eq!(out.contains(&failed), has_failed);
        }
        assert!(page(true, true, false, Some((Slot::Summon, "x"))).contains(&kit::warn("x")), "a refusal said now comes first");
        assert_eq!(said(&Event::Click(ID_TAKE_BACK)), HotkeysSaid::TakeBack);
    }

    /// REQ-414: only the summon's field names the switch for Win alone.
    #[test]
    fn win_alone_names_the_switch_on_the_summons_field_only() {
        assert_eq!(refused_text(Slot::Summon, Refused::ModifiersOnly, true), text::WIN_ALONE);
        assert!(text::WIN_ALONE.contains(text::WIN_TAP.s()));
        assert_eq!(refused_text(Slot::History, Refused::ModifiersOnly, true), text::MODIFIERS_ONLY);
        assert_eq!(refused_text(Slot::Summon, Refused::TwoMainKeys, true), text::TWO_MAIN_KEYS);
    }

    /// Each press is judged by its own keys: a combination whose main key another program holds (only Win comes here), a tap right
    /// after it, and the combination once more.
    #[test]
    fn win_alone_is_told_by_the_key_the_hook_put_in() {
        let (win, mask) = (0x5B, usize::from(crate::wintap::MASK));
        let taken = [(win, true), (win, false)];
        let tap = [(win, true), (mask, true), (mask, false), (win, false)];
        let mut alone = false;
        for (keys, is) in [(&taken[..], false), (&tap[..], true), (&taken[..], false), (&tap[..], true), (&tap[..], true)] {
            for &(vk, down) in keys {
                alone = win_alone(alone, vk, down);
            }
            assert_eq!(alone, is, "{keys:?}");
        }
    }

    /// REQ-440, REQ-441: the switch, what is said when the hook is not in, and the choice, which can be changed only while
    /// both switches are on and shows its value all the same.
    #[test]
    fn the_win_key_has_a_switch_and_a_choice_for_full_screen() {
        let page = |now: HotkeysNow| {
            let mut out = Vec::new();
            items(&now, None, None, &mut out);
            kit::plain(out)
        };
        for (win_tap, fullscreen_dnd, failed) in [(false, false, false), (false, true, true), (true, false, false), (true, true, true)] {
            for (at, to) in FULLSCREEN_WIN_TAPS.into_iter().enumerate() {
                let out = page(HotkeysNow { win_tap, fullscreen_dnd, failed, fullscreen_win_tap: to, ..HotkeysNow::plain(held(), held()) });
                assert!(out.contains(&kit::switch(ID_WIN_TAP, text::WIN_TAP.s(), win_tap)));
                assert!(out.contains(&kit::choice_if(ID_FULLSCREEN_WIN_TAP, text::FULLSCREEN_WIN_TAP.s(), &text::FULLSCREEN_WIN_TAPS.map(|t| t.s()), Some(at), win_tap && fullscreen_dnd)));
                assert_eq!(out.contains(&kit::warn(text::WIN_TAP_FAILED.s())), win_tap && failed);
                assert!(!out.contains(&kit::warn(text::TAKE_BACK_FAILED.s())), "the other switch is off");
                let says = out.iter().any(|i| matches!(i, Item::Text { text, .. } if text.contains(text::FULLSCREEN_WIN_TAP_OFF.s())));
                assert_eq!(says, !(win_tap && fullscreen_dnd), "what turns it on is said while it is off");
                assert_eq!(said(&Event::Choose(ID_FULLSCREEN_WIN_TAP, at)), HotkeysSaid::FullscreenWinTap(to));
            }
        }
        assert_eq!(said(&Event::Click(ID_WIN_TAP)), HotkeysSaid::WinTap);
        assert_eq!(said(&Event::Choose(ID_FULLSCREEN_WIN_TAP, 2)), HotkeysSaid::Nothing);
    }

    fn rows(now: &HotkeysNow, recording: Option<Slot>, said: Option<(Slot, &str)>) -> Vec<Setting> {
        let mut out = Vec::new();
        items(now, recording, said, &mut out);
        out.into_iter().flat_map(|i| if let Item::Group(g) = i { g.rows } else { panic!("{i:?}") }).collect()
    }

    /// REQ-415: 恢复默认 on each row while it has another combination, and no way to have none.
    #[test]
    fn a_hotkey_can_be_put_back_and_never_taken_away() {
        for (slot, id, old) in [(Slot::Summon, ID_SUMMON, ID_SUMMON_DEFAULT), (Slot::History, ID_HISTORY, ID_HISTORY_DEFAULT)] {
            let row = |stored| {
                let row = Row { stored, ..held() };
                rows(&HotkeysNow::plain(row, row), None, None).into_iter().find(|r| r.id == id).expect("the row")
            };
            assert_eq!(row(K).undo, text::DEFAULT.s());
            assert_eq!(row(default_of(slot)).undo, "");
            assert!(matches!(row(K).set, Set::Hotkey { clears: false, .. }));
            assert_eq!((said(&Event::Press(id, 1)), said(&Event::Click(old))), (HotkeysSaid::Default(slot), HotkeysSaid::Default(slot)));
            assert_eq!(said(&Event::Press(id, 0)), HotkeysSaid::Nothing);
        }
    }

    /// REQ-414: only the row that records says so, how it ends, and what was wrong with the last attempt.
    #[test]
    fn the_row_that_records_says_how() {
        let shown = rows(&HotkeysNow::plain(held(), held()), Some(Slot::History), Some((Slot::History, "x")));
        let row = |id| shown.iter().find(|r| r.id == id).expect("the row");
        assert!(matches!(&row(ID_HISTORY).set, Set::Hotkey { says, recording: true, .. } if *says == text::RECORDING.s()));
        assert_eq!((row(ID_HISTORY).detail.as_str(), row(ID_HISTORY).warns.as_str()), (text::HINT.s(), "x"));
        assert!(matches!(row(ID_SUMMON).set, Set::Hotkey { recording: false, .. }));
        assert_eq!((row(ID_SUMMON).detail.as_str(), row(ID_SUMMON).warns.as_str()), (text::CHANGE.s(), ""));
    }

    /// REQ-405: a switch that was refused says so on its own row.
    #[test]
    fn a_refused_switch_says_so_on_its_row() {
        let now = HotkeysNow::plain(held(), held());
        for switch in [HotkeysSwitch::TakeBack(true), HotkeysSwitch::WinTap(true), HotkeysSwitch::FullscreenWinTap(FullscreenWinTap::Nothing)] {
            refuse(Some((switch.row(), NOT_SAVED.to_string())));
            let said: Vec<Id> = rows(&now, None, None).into_iter().filter(|r| r.warns == NOT_SAVED.s()).map(|r| r.id).collect();
            assert_eq!(said, [switch.row()]);
        }
        refuse(None);
        assert!(rows(&now, None, None).iter().all(|r| r.warns.is_empty()));
    }

    #[test]
    fn a_plus_is_a_key_too() {
        for (name, are) in [("Ctrl+Num +", vec!["Ctrl", "Num +"]), ("Ctrl+Alt++", vec!["Ctrl", "Alt", "+"]), ("Alt+Space", vec!["Alt", "Space"]), ("F9", vec!["F9"])] {
            assert!(matches!(keys(name, false), Set::Hotkey { keys, .. } if keys == are), "{name}");
        }
    }

    /// Each switch changes its own setting alone.
    #[test]
    fn a_switch_changes_one_setting() {
        let d = Prefs::default();
        assert_eq!(HotkeysSwitch::TakeBack(true).on(&d), Prefs { take_back_summon: true, ..d.clone() });
        assert_eq!(HotkeysSwitch::WinTap(true).on(&d), Prefs { win_tap_summon: true, ..d.clone() });
        for (win_tap_summon, fullscreen_dnd) in [(false, false), (false, true), (true, false), (true, true)] {
            let p = Prefs { win_tap_summon, fullscreen_dnd, ..d.clone() };
            let to = if win_tap_summon && fullscreen_dnd { FullscreenWinTap::Nothing } else { p.fullscreen_win_tap };
            assert_eq!(HotkeysSwitch::FullscreenWinTap(FullscreenWinTap::Nothing).on(&p), Prefs { fullscreen_win_tap: to, ..p });
        }
    }

    /// The release build's 恢复默认 targets are Alt+Space and Alt+Shift+V (R13). Listed (`--list`), not run, by `release-proof-pr5.ps1`.
    #[cfg(not(feature = "desktop-tests"))]
    #[test]
    fn the_release_build_restores_alt_space_and_alt_shift_v() {
        let alt_space = Hotkey { ctrl: false, alt: true, shift: false, win: false, virtual_key: 0x20 };
        let alt_shift_v = Hotkey { ctrl: false, alt: true, shift: true, win: false, virtual_key: 0x56 };
        assert_eq!(default_of(Slot::Summon), Hotkey::DEFAULT);
        assert_eq!(default_of(Slot::History), ft_clip_core::settings::ClipSettings::HOTKEY);
        assert_eq!((default_of(Slot::Summon), default_of(Slot::History)), (alt_space, alt_shift_v));
    }

    /// Desktop-test builds restore Ctrl+Alt+Shift+F16 and F17, so no test registers the release defaults (R13).
    #[cfg(feature = "desktop-tests")]
    #[test]
    fn the_desktop_test_build_restores_f16_and_f17() {
        let f = |vk| Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: vk };
        assert_eq!((default_of(Slot::Summon), default_of(Slot::History)), (f(0x7F), f(0x80)));
    }
}
