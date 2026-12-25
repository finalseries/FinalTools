//! PR 8: the 快捷键 page's command hotkeys (04-preferences' REQ-417 to REQ-419), under the summon and the history. A
//! list of the rows (`{快捷键}　{目标}` and a mark when the target is gone or disabled or the hotkey unavailable), 新增…,
//! 更改目标 and 删除; one recording field for the selected row, which is PR 5's field and recorder; and the target
//! picker: 查找指令 and its matches, by 01's own search (entries and named actions; content actions never appear).
//!
//! The page holds no value of its own. The rows come from the app's table through [`CommandHooks::current`], each
//! edit goes back through [`CommandHooks::apply`], and a change of a row's hotkey goes through the 快捷键 page's own
//! `HotkeysHooks::apply` with `Slot::Command`. 新增… picks the target first, then records the hotkey under
//! `Slot::Command(Binding::NEW)`; the row exists once its hotkey is registered and saved.


use std::cell::{Cell, RefCell};

use ft_common::summon::Hotkey;
use ft_launcher_core::catalog::EntryKey;
use ft_launcher_core::session::{TargetKind, TargetState};
use ft_prefs_core::table::{Binding, Row, Slot, Status};

use super::kit::{self, Event, FieldText, Id, Item};
use super::row_icons;

pub const ID_LIST: Id = 202;
pub const ID_ADD: Id = 203;
pub const ID_RETARGET: Id = 204;
pub const ID_REMOVE: Id = 205;
pub const ID_FIELD: Id = 207;
pub const ID_FIND: Id = 211;
pub const ID_PICKS: Id = 212;

/// One command row as the page shows it: the table's row, its target's name and kind (`None`: the session does not
/// know the target, which is then named from its key), and whether the target is there and enabled now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandLine {
    pub binding: Binding,
    pub row: Row,
    pub target_key: EntryKey,
    pub target: String,
    pub kind: Option<TargetKind>,
    pub state: TargetState,
}

/// One match of the picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    pub key: EntryKey,
    pub name: String,
    pub kind: TargetKind,
}

/// An edit of the list (REQ-417).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandEdit {
    /// 新增: the target picked and the hotkey recorded for it.
    Add(EntryKey, Hotkey),
    /// 更改目标: the selected row's target becomes the picked one.
    Retarget(Binding, EntryKey),
    /// 删除: the selected row.
    Remove(Binding),
}

/// The app's answer to an edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandDone {
    /// Saved and in force: what the status line says, and the new row of a 新增.
    Done { said: String, added: Option<Binding> },
    /// Nothing changed; the reason.
    Refused(String),
    /// A 新增 dropped because a row changed by hand while it was recorded (V2): nothing changed, and the 新增 ends.
    Dropped(String),
}

#[derive(Clone, Copy)]
pub struct CommandHooks {
    /// The rows as they stand; `None` if the app state is in use.
    pub current: fn() -> Option<Vec<CommandLine>>,
    /// The picker's matches for the text typed in 查找指令.
    pub find: fn(&str) -> Vec<Pick>,
    /// Applies one edit: saved in `preferences.json` under the store's generation, registered before it is saved.
    pub apply: fn(CommandEdit) -> CommandDone,
    /// Test builds only, the launcher's `--no-ime`: 查找指令 has no input method, as the input window has none, so
    /// letters a test types arrive as typed. Always `false` in a release build.
    pub detach_input_method: bool,
}

/// What a notification in the block means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandSaid {
    Add,
    Retarget,
    Remove,
    /// The list's selection changed.
    Selected,
    /// The text in 查找指令 changed.
    Find,
    /// A match was selected in the picker.
    Picked,
}

/// The block's texts.
pub mod text {
    use ft_launcher_core::session::TargetKind;

    pub const TITLE: &str = "指令快捷键";
    pub const NOTE: &str = "给任何条目或命名动作绑定全局快捷键；一个快捷键只对应一个指令。";
    pub const ADD: &str = "新增…";
    pub const RETARGET: &str = "更改目标";
    pub const REMOVE: &str = "删除";
    pub const FIELD: &str = "所选指令的快捷键";
    pub const FIELD_NEW: &str = "新指令的快捷键";
    pub const FIND: &str = "查找指令";
    pub const EMPTY: &str = "还没有指令快捷键。";
    pub const NO_MATCH: &str = "没有匹配的指令。";
    pub const GONE_MARK: &str = "（目标已失效）";
    pub const DISABLED_MARK: &str = "（已停用）";
    pub const UNAVAILABLE_MARK: &str = "（不可用）";
    pub const SELECT_ROW: &str = "请先在清单里选择一个指令快捷键。";
    pub const SELECT_PICK: &str = "请先在查找结果里选择一个指令。";

    /// The kind a match is, after its name in the picker.
    pub fn kind(k: TargetKind) -> &'static str {
        match k {
            TargetKind::System => "条目",
            TargetKind::UserItem => "自添条目",
            TargetKind::Named => "命名动作",
        }
    }
    /// A command row as the other texts name it (REQ-416 ①'s refusal, REQ-416 ③'s line).
    pub fn label(target: &str) -> String {
        format!("指令快捷键「{target}」")
    }
    /// `指令快捷键最多 100 个。`
    pub fn full() -> String {
        format!("指令快捷键最多 {} 个。", ft_prefs_core::prefs::COMMAND_HOTKEY_CAP)
    }
    pub fn added(target: &str, hotkey: &str) -> String {
        format!("已为「{target}」新增 {hotkey}。")
    }
    pub fn removed(hotkey: &str) -> String {
        format!("已删除 {hotkey}。")
    }
    pub fn retargeted(hotkey: &str, target: &str) -> String {
        format!("已把 {hotkey} 的目标改为「{target}」。")
    }
    /// The status line while 新增 records.
    pub fn press_for(target: &str) -> String {
        format!("请按下「{target}」的快捷键…")
    }
    /// REQ-419: the selected row's line when its target is gone.
    pub fn gone(target: &str) -> String {
        format!("「{target}」已不存在：按下这个快捷键只会提示失败。可以更改目标或删除它。")
    }
    /// REQ-419 with REQ-425: the selected row's line when its target is disabled.
    pub fn disabled(target: &str) -> String {
        format!("「{target}」已停用：按下这个快捷键只会提示失败。")
    }
}

thread_local! {
    /// The block's hooks, installed once by the app; without them the block shows no row and finds nothing.
    static HOOKS: Cell<Option<CommandHooks>> = const { Cell::new(None) };
    /// The rows the page last took from the app, in the table's order.
    static SHOWN: RefCell<Vec<CommandLine>> = const { RefCell::new(Vec::new()) };
    /// The picker's matches now, in the list's order.
    static PICKS: RefCell<Vec<Pick>> = const { RefCell::new(Vec::new()) };
    /// The selected row, by binding, so a refresh keeps it.
    static SELECTED: Cell<Option<Binding>> = const { Cell::new(None) };
    /// The target a 新增 records for, from 新增… until its answer, a cancel or a page switch.
    static PENDING: RefCell<Option<Pick>> = const { RefCell::new(None) };
    /// 查找指令, the match selected among [`PICKS`], and the status line.
    static FIND: RefCell<FieldText> = const { RefCell::new(FieldText::new()) };
    static PICKED: Cell<Option<usize>> = const { Cell::new(None) };
    static STATUS: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Installs the block's hooks. Called once, before the message loop.
pub fn install(hooks: CommandHooks) {
    HOOKS.with(|h| h.set(Some(hooks)));
}

pub fn hooks() -> Option<CommandHooks> {
    HOOKS.with(|h| h.get())
}

/// The rows the app published last.
pub fn set_shown(lines: Vec<CommandLine>) {
    SHOWN.with(|s| *s.borrow_mut() = lines);
}

/// Whether `lines` are the rows shown already: the app publishes after every event, and an unchanged list is not
/// drawn again.
pub fn shown_rows_are(lines: &[CommandLine]) -> bool {
    SHOWN.with(|s| s.borrow().as_slice() == lines)
}

/// How many rows the list has (the cap is checked before a 新增 records).
pub fn shown_count() -> usize {
    SHOWN.with(|s| s.borrow().len())
}

/// The row `b` as the page showed it last.
pub fn shown_command(b: Binding) -> Option<CommandLine> {
    SHOWN.with(|s| s.borrow().iter().find(|c| c.binding == b).cloned())
}

/// The row of `b`, as `HotkeysNow::row` gives it for a command slot. The 新增 row has none.
pub fn row_of(b: Binding) -> Option<Row> {
    shown_command(b).map(|c| c.row)
}

/// A command row holds `hk` now (the recorder's `ours`, T1).
pub fn holds(hk: Hotkey) -> bool {
    SHOWN.with(|s| s.borrow().iter().any(|c| c.row.holds(hk)))
}

/// The name of the slot `b`, for `hotkeys::text::label`: 指令快捷键「target」.
pub fn label_of(b: Binding) -> String {
    text::label(&shown_command(b).map(|c| c.target).unwrap_or_default())
}

pub fn selected() -> Option<Binding> {
    SELECTED.with(|s| s.get())
}

pub fn pending() -> Option<Pick> {
    PENDING.with(|p| p.borrow().clone())
}

pub fn set_pending(p: Option<Pick>) {
    PENDING.with(|c| *c.borrow_mut() = p);
}

/// The slot the field records: the 新增 row while a target waits, else the selected row, else the 新增 row (which
/// records nothing without a target).
pub fn field_slot() -> Slot {
    match (pending(), selected()) {
        (None, Some(b)) => Slot::Command(b),
        _ => Slot::Command(Binding::NEW),
    }
}

/// The page is gone: nothing of it is kept but the rows, which the app publishes again.
pub fn forget() {
    PICKS.with(|p| p.borrow_mut().clear());
    PICKED.with(|p| p.set(None));
    FIND.with(|f| f.borrow_mut().show(""));
    STATUS.with(|s| s.borrow_mut().clear());
    SELECTED.with(|s| s.set(None));
    set_pending(None);
}

/// A row of the list: `{快捷键}　{目标}` and every mark that applies.
pub fn row_text(c: &CommandLine) -> String {
    let (main, marks) = row_parts(c);
    format!("{main}{marks}")
}

/// A row's two parts: `{快捷键}　{目标}`, and its marks: the target's (gone or disabled), then the hotkey's (不可用).
/// A clash is marked whatever the target's state.
pub fn row_parts(c: &CommandLine) -> (String, String) {
    let target = match c.state {
        TargetState::Gone => text::GONE_MARK,
        TargetState::Disabled => text::DISABLED_MARK,
        TargetState::Ready => "",
    };
    let hotkey = if matches!(c.row.status, Status::Unavailable(_)) { text::UNAVAILABLE_MARK } else { "" };
    (format!("{}\u{3000}{}", crate::hotkeys::text(c.row.stored), c.target), format!("{target}{hotkey}"))
}

/// Where `pick` is among the matches once chosen: its own place when the search lists it, else first.
pub fn chosen_at(picks: &mut Vec<Pick>, pick: Pick) -> usize {
    match picks.iter().position(|q| q.key == pick.key) {
        Some(i) => i,
        None => {
            picks.insert(0, pick);
            0
        }
    }
}

/// A match of the picker: `{name}　{kind}`.
pub fn pick_text(p: &Pick) -> String {
    format!("{}\u{3000}{}", p.name, text::kind(p.kind))
}

/// The line under the field when nothing was said: the hotkey unavailable (REQ-416 ③), else the target gone or
/// disabled (REQ-419), else nothing.
pub fn state_line(c: &CommandLine) -> String {
    match (c.row.status, c.state) {
        (Status::Unavailable(why), _) => super::hotkeys::text::unavailable(&crate::hotkeys::text(c.row.stored), why),
        (_, TargetState::Gone) => text::gone(&c.target),
        (_, TargetState::Disabled) => text::disabled(&c.target),
        (Status::Registered(_) | Status::Yielded, TargetState::Ready) => String::new(),
    }
}


/// The page is entered: nothing selected or waiting from before, the rows as they stand, every named action in the
/// picker (empty 查找指令).
pub fn enter() {
    forget();
    if let Some(lines) = hooks().and_then(|h| (h.current)()) {
        set_shown(lines);
    }
    refresh_picks();
}

/// The rows published last are shown: the selected one stays selected if it is still there.
pub fn refresh_list() {
    if selected().is_some_and(|b| shown_command(b).is_none()) {
        SELECTED.with(|s| s.set(None));
    }
}

/// Selects the row of `b`.
pub fn select(b: Binding) {
    SELECTED.with(|s| s.set(Some(b)));
    refresh_list();
}

/// The picker's matches for its text now; none is selected.
pub fn refresh_picks() {
    let text = FIND.with(|f| f.borrow().text().to_string());
    let picks = hooks().map(|h| (h.find)(&text)).unwrap_or_default();
    PICKS.with(|p| *p.borrow_mut() = picks);
    PICKED.with(|p| p.set(None));
}

/// The picker with `pick` chosen (REQ-425's 绑定快捷键): 查找指令 holds its name and the match is selected; a target the
/// search does not list (a disabled entry) is put first.
pub fn choose(pick: Pick) {
    set_find(&pick.name);
    refresh_picks();
    let at = PICKS.with(|p| chosen_at(&mut p.borrow_mut(), pick));
    PICKED.with(|p| p.set(Some(at)));
}

/// The match selected in the picker.
pub fn picked() -> Option<Pick> {
    PICKED.with(|p| p.get()).and_then(|i| PICKS.with(|p| p.borrow().get(i).cloned()))
}

pub fn say(t: &str) {
    STATUS.with(|s| *s.borrow_mut() = t.to_string());
}

pub fn status_text() -> String {
    STATUS.with(|s| s.borrow().clone())
}

pub fn set_find(t: &str) {
    FIND.with(|f| f.borrow_mut().show(t));
}

/// What `event` means in the block; `None` when it is not the block's. A match selected in the picker is the block's
/// own; Esc in 查找指令 clears it.
pub fn said(event: &Event) -> Option<CommandSaid> {
    match event {
        Event::Click(ID_ADD) => Some(CommandSaid::Add),
        Event::Click(ID_RETARGET) => Some(CommandSaid::Retarget),
        Event::Click(ID_REMOVE) => Some(CommandSaid::Remove),
        Event::Select(ID_LIST, row) => {
            let b = SHOWN.with(|s| s.borrow().get(*row).map(|c| c.binding));
            SELECTED.with(|s| s.set(b));
            Some(CommandSaid::Selected)
        }
        Event::Typed(ID_FIND, text) => {
            FIND.with(|f| f.borrow_mut().typed(text.clone()));
            Some(CommandSaid::Find)
        }
        Event::Escape(ID_FIND) => {
            set_find("");
            Some(CommandSaid::Find)
        }
        Event::Select(ID_PICKS, row) => {
            PICKED.with(|p| p.set(Some(*row)));
            Some(CommandSaid::Picked)
        }
        _ => None,
    }
}

/// The line under the field: a refusal said now, else the selected row's state.
pub fn reason_text(said: Option<&str>) -> String {
    match (field_slot(), said) {
        (_, Some(t)) => t.to_string(),
        (Slot::Command(b), None) if b != Binding::NEW => shown_command(b).as_ref().map(state_line).unwrap_or_default(),
        _ => String::new(),
    }
}

/// What the field shows: the prompt while recording, else the selected row's hotkey, else nothing.
pub fn field_part(recording: bool) -> String {
    if recording {
        return super::hotkeys::text::RECORDING.to_string();
    }
    match field_slot() {
        Slot::Command(b) if b != Binding::NEW => shown_command(b).map(|c| crate::hotkeys::text(c.row.stored)).unwrap_or_default(),
        _ => String::new(),
    }
}

/// The block: the rows with their buttons, the field for the selected row (or the 新增 that waits), the picker and
/// the status line. `recording`: the field records now; `said`: a refusal said on its line.
pub fn items(recording: bool, said: Option<&str>, out: &mut Vec<Item>) {
    out.push(kit::note(text::NOTE));
    let rows: Vec<kit::Row> = SHOWN.with(|s| {
        s.borrow()
            .iter()
            .map(|c| {
                let (first, mark) = row_parts(c);
                kit::Row { first, mark, icon: Some(row_icons::of(&c.target_key)), ..kit::Row::default() }
            })
            .collect()
    });
    let row = selected().and_then(|b| SHOWN.with(|s| s.borrow().iter().position(|c| c.binding == b)));
    out.push(kit::list(ID_LIST, rows, row, 5, text::EMPTY));
    out.push(Item::Hotkey { id: ID_FIELD, label: (if pending().is_some() { text::FIELD_NEW } else { text::FIELD }).to_string(), text: field_part(recording), recording });
    out.push(kit::warn(&reason_text(said)));
    FIND.with(|f| out.push(f.borrow().wide(ID_FIND, text::FIND, "")));
    let picks: Vec<kit::Row> = PICKS.with(|p| p.borrow().iter().map(|p| kit::Row { first: p.name.clone(), mark: text::kind(p.kind).to_string(), icon: Some(row_icons::of(&p.key)), ..kit::Row::default() }).collect());
    out.push(kit::list(ID_PICKS, picks, PICKED.with(|p| p.get()), 5, text::NO_MATCH));
    out.push(kit::buttons([kit::button(ID_ADD, text::ADD), kit::button_if(ID_RETARGET, text::RETARGET, row.is_some()), kit::button_if(ID_REMOVE, text::REMOVE, row.is_some())]));
    out.push(kit::warn(&status_text()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_actions_core::registry::Named;
    use ft_prefs_core::table::{HotkeyId, Why};

    const K: Hotkey = Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: 0x4C };

    fn line(status: Status, state: TargetState) -> CommandLine {
        CommandLine { binding: Binding::NEW, row: Row { stored: K, status }, target_key: EntryKey::for_named(Named::Lock), target: "锁屏".to_string(), kind: Some(TargetKind::Named), state }
    }

    fn held() -> Status {
        Status::Registered(HotkeyId::from_message(1).expect("an id"))
    }

    #[test]
    fn the_block_texts_are_the_designs() {
        assert_eq!((text::TITLE, text::ADD, text::RETARGET, text::REMOVE, text::FIND), ("指令快捷键", "新增…", "更改目标", "删除", "查找指令"));
        assert_eq!(text::NOTE, "给任何条目或命名动作绑定全局快捷键；一个快捷键只对应一个指令。");
        assert_eq!(text::full(), "指令快捷键最多 100 个。");
        assert_eq!(text::added("锁屏", "Ctrl+Alt+L"), "已为「锁屏」新增 Ctrl+Alt+L。");
        assert_eq!(text::removed("Ctrl+Alt+L"), "已删除 Ctrl+Alt+L。");
        assert_eq!(text::retargeted("Ctrl+Alt+L", "睡眠"), "已把 Ctrl+Alt+L 的目标改为「睡眠」。");
        assert_eq!(text::press_for("锁屏"), "请按下「锁屏」的快捷键…");
        assert_eq!(text::gone("X.EXE"), "「X.EXE」已不存在：按下这个快捷键只会提示失败。可以更改目标或删除它。");
        assert_eq!(text::disabled("X"), "「X」已停用：按下这个快捷键只会提示失败。");
        assert_eq!((text::kind(TargetKind::System), text::kind(TargetKind::UserItem), text::kind(TargetKind::Named)), ("条目", "自添条目", "命名动作"));
    }

    /// REQ-419: a row whose target is gone or disabled is marked and stays; an unavailable hotkey is marked too.
    #[test]
    fn each_row_says_its_target_and_its_mark() {
        assert_eq!(row_text(&line(held(), TargetState::Ready)), "Ctrl+Alt+L\u{3000}锁屏");
        assert_eq!(row_text(&line(held(), TargetState::Gone)), "Ctrl+Alt+L\u{3000}锁屏（目标已失效）");
        assert_eq!(row_text(&line(held(), TargetState::Disabled)), "Ctrl+Alt+L\u{3000}锁屏（已停用）");
        assert_eq!(row_text(&line(Status::Unavailable(Why::SameAs(Slot::Summon)), TargetState::Ready)), "Ctrl+Alt+L\u{3000}锁屏（不可用）");
        assert_eq!(row_text(&line(Status::Unavailable(Why::SameAs(Slot::Summon)), TargetState::Gone)), "Ctrl+Alt+L\u{3000}锁屏（目标已失效）（不可用）");
        assert_eq!(row_text(&line(Status::Yielded, TargetState::Ready)), "Ctrl+Alt+L\u{3000}锁屏", "handed to the program in front: held");
        let p = Pick { key: EntryKey::new("action|lock"), name: "锁屏".to_string(), kind: TargetKind::Named };
        assert_eq!(pick_text(&p), "锁屏\u{3000}命名动作");
    }

    /// The line under the field: the hotkey's state first (D11's clash names the summon), then the target's.
    #[test]
    fn the_line_says_the_hotkey_then_the_target() {
        assert_eq!(state_line(&line(held(), TargetState::Ready)), "");
        assert_eq!(state_line(&line(Status::Unavailable(Why::SameAs(Slot::Summon)), TargetState::Gone)), "与呼出快捷键相同，现在不可用。请录制另一个快捷键。");
        assert_eq!(state_line(&line(held(), TargetState::Gone)), text::gone("锁屏"));
        assert_eq!(state_line(&line(Status::Yielded, TargetState::Disabled)), text::disabled("锁屏"));
    }

    /// The rows published name a command slot for the other texts, and the recorder's `ours` sees their hotkeys.
    #[test]
    fn the_rows_published_name_their_slot_and_hold_their_hotkey() {
        let mut c = line(held(), TargetState::Ready);
        c.binding = row_binding();
        set_shown(vec![c.clone()]);
        assert_eq!(label_of(c.binding), "指令快捷键「锁屏」");
        assert!(holds(K));
        assert!(!holds(Hotkey { shift: true, ..K }));
        assert_eq!(row_of(c.binding), Some(c.row));
        assert_eq!(row_of(Binding::NEW), None);
        assert_eq!(field_slot(), Slot::Command(Binding::NEW), "nothing selected");
        SELECTED.with(|s| s.set(Some(c.binding)));
        assert_eq!(field_slot(), Slot::Command(c.binding));
        set_pending(Some(Pick { key: EntryKey::new("action|sleep"), name: "睡眠".to_string(), kind: TargetKind::Named }));
        assert_eq!(field_slot(), Slot::Command(Binding::NEW), "a 新增 records for its target");
        forget();
        set_shown(Vec::new());
        assert_eq!(field_slot(), Slot::Command(Binding::NEW));
    }

    /// A binding the table gave: the first row of a table with one command row.
    fn row_binding() -> Binding {
        use ft_prefs_core::prefs::{CommandHotkey, CommandHotkeys, CommandTarget};
        use ft_prefs_core::table::{HotkeyTable, RegisterError, Registrar};
        struct Yes(u16);
        impl Registrar for Yes {
            fn register(&mut self, _: HotkeyId, _: Hotkey) -> Result<(), RegisterError> {
                self.0 += 1;
                Ok(())
            }
            fn unregister(&mut self, _: HotkeyId) -> Result<(), RegisterError> {
                Ok(())
            }
        }
        let mut reg = Yes(0);
        let summon = Hotkey { virtual_key: 0x20, ..K };
        let history = Hotkey { virtual_key: 0x56, ..K };
        let mut t = HotkeyTable::start(summon, history, &mut reg);
        let list = CommandHotkeys::new(vec![CommandHotkey { hotkey: K, target: CommandTarget::new(EntryKey::new("action|lock")).unwrap() }]).unwrap();
        t.adopt_commands(&list, &mut reg);
        t.commands()[0].binding
    }

    /// A row's marks: the target's and the hotkey's both, each whole; the main part is cut first.
    #[test]
    fn every_mark_that_applies_is_drawn_whole() {
        let clash = Status::Unavailable(Why::SameAs(Slot::Summon));
        assert_eq!(row_parts(&line(clash, TargetState::Gone)).1, "（目标已失效）（不可用）", "a clash is not hidden by a gone target");
        assert_eq!(row_parts(&line(clash, TargetState::Disabled)).1, "（已停用）（不可用）");
        assert_eq!(row_parts(&line(held(), TargetState::Ready)).1, "");
        assert_eq!(row_parts(&line(held(), TargetState::Gone)).0, "Ctrl+Alt+L\u{3000}锁屏");
    }

    /// REQ-425's 绑定快捷键 hands 快捷键 the row's key, name and kind; a content action hands nothing. The target is
    /// chosen where the search lists it, else put first (a disabled entry, which the search leaves out).
    #[test]
    fn bind_hands_over_the_rows_target_and_the_picker_chooses_it() {
        use ft_prefs_core::commands::{rows, Inputs};
        let name = |hk: Hotkey| format!("vk{}", hk.virtual_key);
        let set = ft_launcher_core::search::SearchSet::default();
        let (user, actions, prefs) = (ft_launcher_core::user::UserData::default(), Default::default(), Default::default());
        let rows = rows(&Inputs { entries: &set, user: &user, actions: &actions, prefs: &prefs, runs: |_| true, hotkey_name: &name });
        let row = |n: &str| rows.iter().find(|r| r.name == n).unwrap_or_else(|| panic!("{n}"));
        let shut = super::super::commands::bind_pick(row("关机")).expect("a named action can be bound");
        assert_eq!(shut, Pick { key: EntryKey::for_named(Named::ShutDown), name: "关机".to_string(), kind: TargetKind::Named });
        assert_eq!(super::super::commands::bind_pick(row("打开网址")), None, "a content action cannot");
        let lock = Pick { key: EntryKey::for_named(Named::Lock), name: "锁屏".to_string(), kind: TargetKind::Named };
        let mut picks = vec![lock.clone(), shut.clone()];
        assert_eq!(chosen_at(&mut picks, shut.clone()), 1, "listed: its own place");
        assert_eq!(picks.len(), 2);
        let mut picks = vec![lock.clone()];
        assert_eq!(chosen_at(&mut picks, shut.clone()), 0, "not listed: first");
        assert_eq!(picks, vec![shut, lock]);
    }

}
