//! The 指令快捷键 page (04-preferences' REQ-417 to REQ-419): every command hotkey with what it is bound to, and whether that
//! is gone or disabled or the hotkey unavailable. A press on the keys records others in their place, one on the name leads
//! to the command on 指令, and the menu at a row's end changes the command or deletes the hotkey. 添加… picks the
//! command first, by 01's own search (entries and named actions; content actions never appear), then records.
//!
//! The page holds no value of its own. The rows come from the app's table through [`CommandHooks::current`], each
//! edit goes back through [`CommandHooks::apply`], and a change of a row's hotkey goes through the 快捷键 page's own
//! `HotkeysHooks::apply` with `Slot::Command`. A new one is recorded under `Slot::Command(Binding::NEW)`; the row exists
//! once its hotkey is registered and saved. The 指令 page shows and records the hotkeys of one command through this module
//! too.

use std::cell::{Cell, RefCell};

use ft_common::summon::Hotkey;
use ft_launcher_core::catalog::EntryKey;
use ft_launcher_core::session::{TargetKind, TargetState};
use ft_prefs_core::table::{Binding, Row, Slot, Status};

use ft_ui::centre::{KeyRow, PickRow, Sheet, SHEET};

use super::kit::{self, Event, FieldText, Id, Item};
use super::row_icons;

pub const ID_LIST: Id = 202;
pub const ID_ADD: Id = 203;
pub const ID_CANCEL: Id = 204;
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
    /// 更换指令: the row's target becomes the picked one.
    Retarget(Binding, EntryKey),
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

/// What the person did on the page, where that is not the page's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandSaid {
    /// 添加…
    Add,
    /// The keys of a row: others are recorded.
    Record(Binding),
    /// To the row's command on 指令, by its target.
    Open(EntryKey),
    /// The row's menu, at a point of the window.
    Menu(Binding, (i32, i32)),
    /// What a new hotkey is for.
    Picked(Pick),
    Retarget(Binding, EntryKey),
}

/// The page's texts.
pub mod text {
    use ft_common::lang::Text;
    use ft_common::{tr, trf};
    use ft_launcher_core::session::TargetKind;

    pub const TITLE: Text = Text::new("指令快捷键", "Command Shortcuts");
    pub const NOTE: Text = Text::new("在任何窗口按下，直接打开或执行。", "Press the shortcut in any window to open or run its command.");
    pub const ADD: Text = Text::new("添加…", "Add…");
    pub const PRESS: Text = Text::new("按下快捷键，Esc 取消", "Press a shortcut, or Esc to cancel");
    pub const PICK_NEW: Text = Text::new("给哪个指令添加快捷键？", "Choose a command for the shortcut");
    pub const PICK_OTHER: Text = Text::new("换成哪个指令？", "Choose another command");
    pub const CANCEL: Text = Text::new("取消", "Cancel");
    pub const FIND: Text = Text::new("查找指令", "Search commands");
    pub const EMPTY: Text = Text::new("还没有快捷键", "No Shortcuts");
    pub const NO_MATCH: Text = Text::new("没有匹配的指令", "No matching commands");
    pub const MENU_RETARGET: Text = Text::new("更换指令…", "Change Command…");
    pub const MENU_REMOVE: Text = Text::new("删除快捷键", "Delete Shortcut");
    pub const GONE: Text = Text::new("已经不存在，按下时只会提示失败。可以更换指令，或删除这个快捷键。", "This item no longer exists, so its shortcut only shows an error. Change the command or delete the shortcut.");
    pub const DISABLED: Text = Text::new("已停用，按下时只会提示失败。", "This item is turned off, so its shortcut only shows an error.");

    /// The kind a match is, after its name in the picker.
    pub fn kind(k: TargetKind) -> &'static str {
        match k {
            TargetKind::System => tr!("应用", "Apps"),
            TargetKind::UserItem => tr!("我添加的", "Added by Me"),
            TargetKind::Named => tr!("动作", "Actions"),
        }
    }
    /// A command row as the other texts name it (REQ-416 ①'s refusal, REQ-416 ③'s line).
    pub fn label(target: &str) -> String {
        trf!("指令快捷键「{target}」", "Command shortcut for “{target}”")
    }
    /// `指令快捷键最多 100 个。`
    pub fn full() -> String {
        trf!("指令快捷键最多 {} 个。", "You can have up to {} command shortcuts.", ft_prefs_core::prefs::COMMAND_HOTKEY_CAP)
    }
    pub fn added(target: &str, hotkey: &str) -> String {
        trf!("已为「{target}」添加 {hotkey}。", "Added {hotkey} for “{target}”.")
    }
    pub fn removed(hotkey: &str) -> String {
        trf!("已删除 {hotkey}。", "Deleted {hotkey}.")
    }
    pub fn retargeted(hotkey: &str, target: &str) -> String {
        trf!("{hotkey} 现在对应「{target}」。", "{hotkey} is now assigned to “{target}”.")
    }
}

/// The choice of a command, over the window: for a new hotkey, or for the one of this row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choosing {
    New,
    For(Binding),
}

thread_local! {
    /// The page's hooks, installed once by the app; without them the page shows no row and finds nothing.
    static HOOKS: Cell<Option<CommandHooks>> = const { Cell::new(None) };
    /// The rows the page last took from the app, in the table's order.
    static SHOWN: RefCell<Vec<CommandLine>> = const { RefCell::new(Vec::new()) };
    /// The picker's matches now, in the list's order.
    static PICKS: RefCell<Vec<Pick>> = const { RefCell::new(Vec::new()) };
    /// The target a new hotkey is recorded for, from the choice until the answer, a cancel or a page switch.
    static PENDING: RefCell<Option<Pick>> = const { RefCell::new(None) };
    static CHOOSING: Cell<Option<Choosing>> = const { Cell::new(None) };
    /// 查找指令, the match marked among [`PICKS`], and why something was not done.
    static FIND: RefCell<FieldText> = const { RefCell::new(FieldText::new()) };
    static MARKED: Cell<usize> = const { Cell::new(0) };
    static STATUS: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Installs the page's hooks. Called once, before the message loop.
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

/// How many rows the list has (the cap is checked before a new one is recorded).
pub fn shown_count() -> usize {
    SHOWN.with(|s| s.borrow().len())
}

/// The row `b` as the page showed it last.
pub fn shown_command(b: Binding) -> Option<CommandLine> {
    SHOWN.with(|s| s.borrow().iter().find(|c| c.binding == b).cloned())
}

/// The row of `b`, as `HotkeysNow::row` gives it for a command slot. A new one has none.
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

/// The hotkeys of the command `key` names, in the table's order.
pub fn lines_of(key: &EntryKey) -> Vec<CommandLine> {
    SHOWN.with(|s| s.borrow().iter().filter(|c| c.target_key == *key).cloned().collect())
}

/// The keys of a hotkey by the name every text gives it (`Ctrl+Alt+K`), one by one.
pub fn keycaps(name: &str) -> Vec<String> {
    let (mut out, mut rest) = (Vec::new(), name);
    while let Some((key, after)) = ["Ctrl", "Alt", "Shift", "Win"].iter().find_map(|k| rest.strip_prefix(k)?.strip_prefix('+').map(|after| (*k, after))) {
        out.push(key.to_string());
        rest = after;
    }
    out.push(rest.to_string());
    out
}

pub fn pending() -> Option<Pick> {
    PENDING.with(|p| p.borrow().clone())
}

pub fn set_pending(p: Option<Pick>) {
    PENDING.with(|c| *c.borrow_mut() = p);
}

/// The page is gone: nothing of it is kept but the rows, which the app publishes again.
pub fn forget() {
    close();
    say("");
    set_pending(None);
}

/// Why the hotkey is unavailable (REQ-416 ③), or nothing.
pub fn hotkey_line(c: &CommandLine) -> String {
    match c.row.status {
        Status::Unavailable(why) => super::hotkeys::text::unavailable(&crate::hotkeys::text(c.row.stored), why),
        Status::Registered(_) | Status::Yielded => String::new(),
    }
}

/// That the target is gone or disabled (REQ-419), or nothing.
fn target_line(c: &CommandLine) -> &'static str {
    match c.state {
        TargetState::Gone => text::GONE.s(),
        TargetState::Disabled => text::DISABLED.s(),
        TargetState::Ready => "",
    }
}

/// The page is entered: nothing waiting from before, the rows as they stand.
pub fn enter() {
    forget();
    if let Some(lines) = hooks().and_then(|h| (h.current)()) {
        set_shown(lines);
    }
}

/// The matches for the text now, the first marked.
fn refresh_picks() {
    let text = FIND.with(|f| f.borrow().text().to_string());
    let picks = hooks().map(|h| (h.find)(&text)).unwrap_or_default();
    PICKS.with(|p| *p.borrow_mut() = picks);
    MARKED.with(|m| m.set(0));
}

/// The list to choose a command from comes up: for the row of `b`, or for a new hotkey.
pub fn choose(b: Option<Binding>) {
    CHOOSING.with(|c| c.set(Some(b.map_or(Choosing::New, Choosing::For))));
    FIND.with(|f| f.borrow_mut().show(""));
    refresh_picks();
    super::focus_on(ID_FIND);
}

fn close() {
    CHOOSING.with(|c| c.set(None));
    PICKS.with(|p| p.borrow_mut().clear());
    FIND.with(|f| f.borrow_mut().show(""));
}

/// What was said is in the language from before: it goes. The commands to choose from have their names in the new one.
pub fn language_changed() {
    say("");
    if CHOOSING.with(|c| c.get()).is_some() {
        let marked = MARKED.with(|m| m.get());
        refresh_picks();
        MARKED.with(|m| m.set(marked.min(PICKS.with(|p| p.borrow().len()).saturating_sub(1))));
    }
}

/// Why something was not done, on the page or beside the command's hotkeys on 指令.
pub fn say(t: &str) {
    STATUS.with(|s| *s.borrow_mut() = t.to_string());
}

pub fn status_text() -> String {
    STATUS.with(|s| s.borrow().clone())
}

/// Match `i` is chosen: the list closes.
fn picked(i: usize) -> Option<CommandSaid> {
    let pick = PICKS.with(|p| p.borrow().get(i).cloned())?;
    let choosing = CHOOSING.with(|c| c.get())?;
    close();
    Some(match choosing {
        Choosing::New => CommandSaid::Picked(pick),
        Choosing::For(b) => CommandSaid::Retarget(b, pick.key),
    })
}

/// What `event` means on the page; `None` when it was the page's own, or nothing.
pub fn said(event: &Event) -> Option<CommandSaid> {
    // The hotkey being recorded for a command just chosen stands first and is no row of the table yet.
    let row = |r: usize| SHOWN.with(|s| s.borrow().get(r.checked_sub(usize::from(pending().is_some()))?).cloned());
    match event {
        Event::Click(ID_ADD) => Some(CommandSaid::Add),
        Event::Select(ID_LIST, r) => {
            let c = row(*r)?;
            if c.state == TargetState::Gone {
                // There is no command to lead to: what is left is to choose another.
                choose(Some(c.binding));
                return None;
            }
            Some(CommandSaid::Open(c.target_key))
        }
        Event::Press(ID_LIST, r) => row(*r).map(|c| CommandSaid::Record(c.binding)),
        Event::Menu { id: ID_LIST, row: r, at } => row(*r).map(|c| CommandSaid::Menu(c.binding, *at)),
        Event::Typed(ID_FIND, text) => {
            FIND.with(|f| f.borrow_mut().typed(text.clone()));
            refresh_picks();
            None
        }
        Event::Escape(ID_FIND) => {
            if FIND.with(|f| f.borrow().text().is_empty()) {
                close();
            } else {
                FIND.with(|f| f.borrow_mut().show(""));
                refresh_picks();
            }
            None
        }
        Event::Choose(ID_PICKS, r) => {
            MARKED.with(|m| m.set(*r));
            None
        }
        Event::Select(ID_PICKS, r) => picked(*r),
        Event::Enter(ID_FIND) => picked(MARKED.with(|m| m.get())),
        Event::Click(ID_CANCEL) | Event::Escape(SHEET) => {
            close();
            None
        }
        _ => None,
    }
}

/// 添加…, at the end of the page's title.
pub fn lead() -> kit::Button {
    kit::strong_if(ID_ADD, text::ADD.s(), true)
}

/// The page: the hotkeys, the one being recorded in its place. `recording`: the slot whose keys are waited for; `said`: why
/// the last ones were refused, and for which slot.
pub fn items(recording: Option<Slot>, said: Option<(Slot, &str)>, out: &mut Vec<Item>) {
    let refused = |b: Binding| said.filter(|(s, _)| *s == Slot::Command(b)).map(|(_, t)| t.to_string());
    let waits = |b: Binding| (recording == Some(Slot::Command(b))).then(|| text::PRESS.to_string());
    let new = pending().map(|p| {
        let why = refused(Binding::NEW);
        KeyRow { icon: Some(row_icons::of(&p.key)), name: p.name, warns: why.is_some(), note: why.unwrap_or_default(), keys: Vec::new(), recording: Some(text::PRESS.to_string()) }
    });
    let row = |c: &CommandLine| {
        // Both, when both are so: another hotkey alone would not make the row work.
        let note = refused(c.binding).unwrap_or_else(|| hotkey_line(c)) + target_line(c);
        KeyRow { icon: Some(row_icons::of(&c.target_key)), name: c.target.clone(), warns: !note.is_empty(), note, keys: keycaps(&crate::hotkeys::text(c.row.stored)), recording: waits(c.binding) }
    };
    let rows = new.into_iter().chain(SHOWN.with(|s| s.borrow().iter().map(row).collect::<Vec<_>>())).collect();
    out.push(kit::note(text::NOTE.s()));
    out.push(kit::warn(&status_text()));
    out.push(Item::Keys { id: ID_LIST, rows, empty: text::EMPTY.to_string() });
}

/// The list a command is chosen from, while it is up.
pub fn sheet() -> Option<Sheet> {
    let choosing = CHOOSING.with(|c| c.get())?;
    let rows: Vec<PickRow> = PICKS.with(|p| p.borrow().iter().map(|p| PickRow { icon: Some(row_icons::of(&p.key)), name: p.name.clone(), note: text::kind(p.kind).to_string(), ..PickRow::default() }).collect());
    Some(Sheet::Pick {
        id: ID_PICKS,
        title: (if choosing == Choosing::New { text::PICK_NEW } else { text::PICK_OTHER }).to_string(),
        field: Some(FIND.with(|f| f.borrow().wide(ID_FIND, "", text::FIND.s()))),
        selected: (!rows.is_empty()).then(|| MARKED.with(|m| m.get())),
        rows: std::rc::Rc::new(rows),
        empty: text::NO_MATCH.to_string(),
        said: String::new(),
        buttons: vec![kit::button(ID_CANCEL, text::CANCEL.s())],
    })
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
    fn the_texts() {
        assert_eq!(text::full(), "指令快捷键最多 100 个。");
        assert_eq!(text::added("锁屏", "Ctrl+Alt+L"), "已为「锁屏」添加 Ctrl+Alt+L。");
        assert_eq!(text::retargeted("Ctrl+Alt+L", "睡眠"), "Ctrl+Alt+L 现在对应「睡眠」。");
        assert_eq!(keycaps("Ctrl+Alt+L"), ["Ctrl", "Alt", "L"]);
        assert_eq!(keycaps("F5"), ["F5"]);
        assert_eq!(keycaps("Shift+小键盘 +"), ["Shift", "小键盘 +"], "a key whose own name has a plus stays whole");
        assert_eq!(keycaps("Win++"), ["Win", "+"]);
    }

    /// What a row says: the hotkey's state (D11's clash names the summon), then the target's (REQ-419), both when both are
    /// so; a hotkey handed to the program in front is held.
    #[test]
    fn a_row_says_the_hotkey_then_the_target() {
        let says = |status, state| {
            set_shown(vec![line(status, state)]);
            let mut out = Vec::new();
            items(None, None, &mut out);
            out.into_iter().find_map(|i| if let Item::Keys { rows, .. } = i { Some((rows[0].note.clone(), rows[0].warns)) } else { None }).expect("the row")
        };
        let clash = Status::Unavailable(Why::SameAs(Slot::Summon));
        let why = "与呼出快捷键相同，现在不可用。请录制另一个快捷键。";
        assert_eq!(says(held(), TargetState::Ready), (String::new(), false));
        assert_eq!(says(Status::Yielded, TargetState::Ready), (String::new(), false));
        assert_eq!(says(clash, TargetState::Ready), (why.to_string(), true));
        assert_eq!(says(clash, TargetState::Gone), (format!("{why}{}", text::GONE), true));
        assert_eq!(says(clash, TargetState::Disabled), (format!("{why}{}", text::DISABLED), true));
        assert_eq!(says(held(), TargetState::Gone), (text::GONE.to_string(), true));
        assert_eq!(says(Status::Yielded, TargetState::Disabled), (text::DISABLED.to_string(), true));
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
        assert_eq!(lines_of(&c.target_key), [c.clone()]);
        assert!(lines_of(&EntryKey::new("action|sleep")).is_empty());

        // A press on a row's parts, with one being recorded for a new command before it.
        let rows = |out: &[Item]| out.iter().find_map(|i| if let Item::Keys { rows, .. } = i { Some(rows.clone()) } else { None }).expect("the hotkeys");
        let drawn = |recording, said| {
            let mut out = Vec::new();
            items(recording, said, &mut out);
            rows(&out)
        };
        assert_eq!(said(&Event::Press(ID_LIST, 0)), Some(CommandSaid::Record(c.binding)));
        assert_eq!(drawn(None, None).iter().map(|r| (r.name.as_str(), r.keys.len(), r.recording.is_some())).collect::<Vec<_>>(), [("锁屏", 3, false)]);
        assert!(drawn(Some(Slot::Command(c.binding)), None)[0].recording.is_some());
        set_pending(Some(Pick { key: EntryKey::new("action|sleep"), name: "睡眠".to_string(), kind: TargetKind::Named }));
        let two = drawn(Some(Slot::Command(Binding::NEW)), Some((Slot::Command(Binding::NEW), "x")));
        assert_eq!(two.iter().map(|r| (r.name.as_str(), r.note.as_str(), r.recording.is_some())).collect::<Vec<_>>(), [("睡眠", "x", true), ("锁屏", "", false)]);
        assert_eq!((said(&Event::Press(ID_LIST, 0)), said(&Event::Select(ID_LIST, 1))), (None, Some(CommandSaid::Open(c.target_key.clone()))));
        forget();
        set_shown(Vec::new());
        assert!(pending().is_none() && sheet().is_none());
    }

    /// REQ-417: the command is looked for and chosen in a list over the page: for a new hotkey, or in the place of a
    /// row's. Esc empties the box, then closes the list.
    #[test]
    fn a_command_is_chosen_for_a_new_hotkey_or_for_a_row_s() {
        fn find(text: &str) -> Vec<Pick> {
            let all = [(Named::Lock, "锁屏"), (Named::ShutDown, "关机")];
            all.iter().filter(|(_, n)| n.contains(text)).map(|(k, n)| Pick { key: EntryKey::for_named(*k), name: (*n).to_string(), kind: TargetKind::Named }).collect()
        }
        install(CommandHooks { current: || None, find, apply: |_| unreachable!(), detach_input_method: false });
        let shown = || sheet().map(|s| if let Sheet::Pick { rows, selected, .. } = s { (rows.iter().map(|r| r.name.clone()).collect::<Vec<_>>(), selected) } else { panic!() });
        let lock = Pick { key: EntryKey::for_named(Named::Lock), name: "锁屏".to_string(), kind: TargetKind::Named };
        assert_eq!(shown(), None);
        choose(None);
        assert_eq!(shown(), Some((vec!["锁屏".to_string(), "关机".to_string()], Some(0))));
        said(&Event::Choose(ID_PICKS, 1));
        said(&Event::Typed(ID_FIND, "锁".into()));
        assert_eq!(shown(), Some((vec!["锁屏".to_string()], Some(0))), "the first found is marked");
        assert_eq!(said(&Event::Enter(ID_FIND)), Some(CommandSaid::Picked(lock.clone())));
        assert_eq!(shown(), None);
        let b = row_binding();
        choose(Some(b));
        assert_eq!(said(&Event::Select(ID_PICKS, 0)), Some(CommandSaid::Retarget(b, lock.key)));
        choose(None);
        said(&Event::Typed(ID_FIND, "没有".into()));
        assert_eq!(shown(), Some((vec![], None)));
        assert_eq!(said(&Event::Enter(ID_FIND)), None, "nothing to choose");
        said(&Event::Escape(ID_FIND));
        assert_eq!(shown().map(|s| s.0.len()), Some(2));
        said(&Event::Escape(ID_FIND));
        assert_eq!(shown(), None);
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

    /// REQ-425's 绑定快捷键: what is recorded for a row is its key, name and kind; for a content action nothing is.
    #[test]
    fn a_hotkey_is_recorded_for_the_row_s_command() {
        use ft_prefs_core::commands::{rows, Inputs};
        let name = |hk: Hotkey| format!("vk{}", hk.virtual_key);
        let set = ft_launcher_core::search::SearchSet::default();
        let (user, actions, prefs) = (ft_launcher_core::user::UserData::default(), Default::default(), Default::default());
        let rows = rows(&Inputs { entries: &set, user: &user, actions: &actions, prefs: &prefs, runs: |_| true, hotkey_name: &name });
        let row = |n: &str| rows.iter().find(|r| r.name == n).unwrap_or_else(|| panic!("{n}"));
        let shut = super::super::commands::pick_of(row("关机")).expect("a named action can be bound");
        assert_eq!(shut, Pick { key: EntryKey::for_named(Named::ShutDown), name: "关机".to_string(), kind: TargetKind::Named });
        assert_eq!(super::super::commands::pick_of(row("打开网址")), None, "a content action cannot");
    }
}
