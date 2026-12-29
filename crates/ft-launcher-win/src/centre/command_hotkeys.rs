//! The command hotkeys (04-preferences' REQ-417 to REQ-419) as the 应用与动作 page shows them: each beside its command, and in
//! one list under 有快捷键. This module keeps the rows, why one is unavailable, the hotkey being recorded for a command, and
//! the list another command is chosen from for one (01's own search: entries and named actions; content actions never appear).
//!
//! It holds no value of its own. The rows come from the app's table through [`CommandHooks::current`], each
//! edit goes back through [`CommandHooks::apply`], and a change of a row's hotkey goes through the 快捷键 page's own
//! `HotkeysHooks::apply` with `Slot::Command`. A new one is recorded under `Slot::Command(Binding::NEW)`; the row exists
//! once its hotkey is registered and saved.

use std::cell::{Cell, RefCell};

use ft_common::summon::Hotkey;
use ft_launcher_core::catalog::EntryKey;
use ft_launcher_core::session::TargetKind;
use ft_prefs_core::table::{Binding, Row, Status};

use ft_ui::centre::{PickRow, Sheet, SHEET};

use super::kit::{self, Event, FieldText, Id};
use super::row_icons;

pub const ID_CANCEL: Id = 204;
pub const ID_FIND: Id = 211;
pub const ID_PICKS: Id = 212;

/// One command row as the page shows it: the table's row and its target's name, from its key when nothing is known by it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandLine {
    pub binding: Binding,
    pub row: Row,
    pub target_key: EntryKey,
    pub target: String,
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
    /// 换给其他应用或动作: the row's target becomes the picked one.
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
    /// The picker's matches for the text typed in 查找应用或动作.
    pub find: fn(&str) -> Vec<Pick>,
    /// Applies one edit: saved in `preferences.json` under the store's generation, registered before it is saved.
    pub apply: fn(CommandEdit) -> CommandDone,
    /// Test builds only, the launcher's `--no-ime`: 查找应用或动作 has no input method, as the input window has none, so
    /// letters a test types arrive as typed. Always `false` in a release build.
    pub detach_input_method: bool,
}

/// What an event means to the list a command is chosen from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Nothing more: the list has seen to it.
    Taken,
    /// These hotkeys are for this command from now on.
    Retarget(Vec<Binding>, EntryKey),
}

/// The texts.
pub mod text {
    use ft_common::lang::Text;
    use ft_common::{tr, trf};
    use ft_launcher_core::session::TargetKind;

    pub const PRESS: Text = Text::new("按下快捷键，Esc 取消", "Press a shortcut, or Esc to cancel");
    pub const PICK_OTHER: Text = Text::new("把快捷键换给哪个应用或动作？", "Choose another app or action for the shortcut");
    pub const CANCEL: Text = Text::new("取消", "Cancel");
    pub const FIND: Text = Text::new("查找应用或动作", "Search apps and actions");
    pub const NO_MATCH: Text = Text::new("没有匹配的应用或动作", "No matching apps or actions");
    pub const MENU_RETARGET: Text = Text::new("换给其他应用或动作…", "Assign to Another App or Action…");
    pub const MENU_REMOVE: Text = Text::new("删除快捷键", "Delete Shortcut");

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
        trf!("「{target}」的快捷键", "Shortcut for “{target}”")
    }
    /// `应用与动作的快捷键最多 100 个。`
    pub fn full() -> String {
        trf!("应用与动作的快捷键最多 {} 个。", "You can have up to {} shortcuts for apps and actions.", ft_prefs_core::prefs::COMMAND_HOTKEY_CAP)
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

thread_local! {
    /// The page's hooks, installed once by the app; without them the page shows no row and finds nothing.
    static HOOKS: Cell<Option<CommandHooks>> = const { Cell::new(None) };
    /// The rows the page last took from the app, in the table's order.
    static SHOWN: RefCell<Vec<CommandLine>> = const { RefCell::new(Vec::new()) };
    /// The picker's matches now, in the list's order.
    static PICKS: RefCell<Vec<Pick>> = const { RefCell::new(Vec::new()) };
    /// The target a new hotkey is recorded for, from the choice until the answer, a cancel or a page switch.
    static PENDING: RefCell<Option<Pick>> = const { RefCell::new(None) };
    /// The hotkeys another command is being chosen for; none while the list is not up.
    static CHOOSING: RefCell<Vec<Binding>> = const { RefCell::new(Vec::new()) };
    /// 查找应用或动作, the match marked among [`PICKS`], and why something was not done.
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

/// The name of the slot `b`, for `hotkeys::text::label`: 「target」的快捷键.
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

/// One of the hotkeys of the command `key` names is not in force.
pub fn unavailable(key: &EntryKey) -> bool {
    SHOWN.with(|s| s.borrow().iter().any(|c| c.target_key == *key && matches!(c.row.status, Status::Unavailable(_))))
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

/// The list to choose another command from comes up, for the hotkeys `of`.
pub fn choose(of: Vec<Binding>) {
    CHOOSING.with(|c| *c.borrow_mut() = of);
    FIND.with(|f| f.borrow_mut().show(""));
    refresh_picks();
    super::focus_on(ID_FIND);
}

fn choosing() -> bool {
    CHOOSING.with(|c| !c.borrow().is_empty())
}

/// Puts the list a command is chosen from away.
pub fn close() {
    CHOOSING.with(|c| c.borrow_mut().clear());
    PICKS.with(|p| p.borrow_mut().clear());
    FIND.with(|f| f.borrow_mut().show(""));
}

/// What was said is in the language from before: it goes. The commands to choose from have their names in the new one.
pub fn language_changed() {
    say("");
    if choosing() {
        let marked = MARKED.with(|m| m.get());
        refresh_picks();
        MARKED.with(|m| m.set(marked.min(PICKS.with(|p| p.borrow().len()).saturating_sub(1))));
    }
}

/// Why something was not done, beside the command's hotkeys.
pub fn say(t: &str) {
    STATUS.with(|s| *s.borrow_mut() = t.to_string());
}

pub fn status_text() -> String {
    STATUS.with(|s| s.borrow().clone())
}

/// Match `i` is chosen: the list closes.
fn picked(i: usize) -> Choice {
    let Some(pick) = PICKS.with(|p| p.borrow().get(i).cloned()) else { return Choice::Taken };
    let of = CHOOSING.with(|c| std::mem::take(&mut *c.borrow_mut()));
    close();
    Choice::Retarget(of, pick.key)
}

/// What `event` means to the list a command is chosen from; `None` when the list is not up or has no use for it.
pub fn choice(event: &Event) -> Option<Choice> {
    if !choosing() {
        return None;
    }
    match event {
        Event::Typed(ID_FIND, text) => {
            FIND.with(|f| f.borrow_mut().typed(text.clone()));
            refresh_picks();
        }
        Event::Escape(ID_FIND) => {
            if FIND.with(|f| f.borrow().text().is_empty()) {
                close();
            } else {
                FIND.with(|f| f.borrow_mut().show(""));
                refresh_picks();
            }
        }
        Event::Choose(ID_PICKS, r) => MARKED.with(|m| m.set(*r)),
        Event::Select(ID_PICKS, r) => return Some(picked(*r)),
        Event::Enter(ID_FIND) => return Some(picked(MARKED.with(|m| m.get()))),
        Event::Click(ID_CANCEL) | Event::Escape(SHEET) => close(),
        _ => return None,
    }
    Some(Choice::Taken)
}

/// The list a command is chosen from, while it is up.
pub fn sheet() -> Option<Sheet> {
    if !choosing() {
        return None;
    }
    let rows: Vec<PickRow> = PICKS.with(|p| p.borrow().iter().map(|p| PickRow { icon: Some(row_icons::of(&p.key)), name: p.name.clone(), note: text::kind(p.kind).to_string(), ..PickRow::default() }).collect());
    Some(Sheet::Pick {
        id: ID_PICKS,
        title: text::PICK_OTHER.to_string(),
        field: Some(FIND.with(|f| f.borrow().wide(ID_FIND, "", text::FIND.s()))),
        selected: (!rows.is_empty()).then(|| MARKED.with(|m| m.get())),
        rows: std::rc::Rc::new(rows),
        empty: text::NO_MATCH.to_string(),
        said: String::new(),
        buttons: vec![kit::button(ID_CANCEL, text::CANCEL.s())],
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use ft_actions_core::registry::Named;
    use ft_prefs_core::table::{HotkeyId, Slot, Why};

    const K: Hotkey = Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: 0x4C };

    fn line(status: Status) -> CommandLine {
        CommandLine { binding: Binding::NEW, row: Row { stored: K, status }, target_key: EntryKey::for_named(Named::Lock), target: "锁屏".to_string() }
    }

    fn held() -> Status {
        Status::Registered(HotkeyId::from_message(1).expect("an id"))
    }

    #[test]
    fn the_texts() {
        assert_eq!(text::full(), "应用与动作的快捷键最多 100 个。");
        assert_eq!(text::added("锁屏", "Ctrl+Alt+L"), "已为「锁屏」添加 Ctrl+Alt+L。");
        assert_eq!(text::retargeted("Ctrl+Alt+L", "睡眠"), "Ctrl+Alt+L 现在对应「睡眠」。");
        assert_eq!(keycaps("Ctrl+Alt+L"), ["Ctrl", "Alt", "L"]);
        assert_eq!(keycaps("F5"), ["F5"]);
        assert_eq!(keycaps("Shift+小键盘 +"), ["Shift", "小键盘 +"], "a key whose own name has a plus stays whole");
        assert_eq!(keycaps("Win++"), ["Win", "+"]);
    }

    /// What is said of a hotkey (D11's clash names the summon); one handed to the program in front is held. The command it
    /// is of is marked too.
    #[test]
    fn a_hotkey_says_why_it_is_unavailable() {
        let says = |status| {
            let c = line(status);
            set_shown(vec![c.clone()]);
            (hotkey_line(&c), unavailable(&c.target_key))
        };
        assert_eq!(says(held()), (String::new(), false));
        assert_eq!(says(Status::Yielded), (String::new(), false));
        assert_eq!(says(Status::Unavailable(Why::SameAs(Slot::Summon))), ("与呼出快捷键相同，现在不可用。请录制另一个快捷键。".to_string(), true));
        assert!(!unavailable(&EntryKey::new("action|sleep")));
    }

    /// The rows published name a command slot for the other texts, and the recorder's `ours` sees their hotkeys.
    #[test]
    fn the_rows_published_name_their_slot_and_hold_their_hotkey() {
        let mut c = line(held());
        c.binding = row_binding();
        set_shown(vec![c.clone()]);
        assert_eq!(label_of(c.binding), "「锁屏」的快捷键");
        assert!(holds(K));
        assert!(!holds(Hotkey { shift: true, ..K }));
        assert_eq!(row_of(c.binding), Some(c.row));
        assert_eq!(row_of(Binding::NEW), None);
        assert_eq!(lines_of(&c.target_key), [c.clone()]);
        assert!(lines_of(&EntryKey::new("action|sleep")).is_empty());
        forget();
        set_shown(Vec::new());
        assert!(pending().is_none() && sheet().is_none());
    }

    /// REQ-417: another command is looked for and chosen in a list over the page, for one hotkey or several. Esc empties the
    /// box, then closes the list.
    #[test]
    fn another_command_is_chosen_for_hotkeys() {
        fn find(text: &str) -> Vec<Pick> {
            let all = [(Named::Lock, "锁屏"), (Named::ShutDown, "关机")];
            all.iter().filter(|(_, n)| n.contains(text)).map(|(k, n)| Pick { key: EntryKey::for_named(*k), name: (*n).to_string(), kind: TargetKind::Named }).collect()
        }
        install(CommandHooks { current: || None, find, apply: |_| unreachable!(), detach_input_method: false });
        let shown = || sheet().map(|s| if let Sheet::Pick { rows, selected, .. } = s { (rows.iter().map(|r| r.name.clone()).collect::<Vec<_>>(), selected) } else { panic!() });
        let b = row_binding();
        assert_eq!((shown(), choice(&Event::Enter(ID_FIND))), (None, None));
        choose(vec![b]);
        assert_eq!(shown(), Some((vec!["锁屏".to_string(), "关机".to_string()], Some(0))));
        assert_eq!(choice(&Event::Choose(ID_PICKS, 1)), Some(Choice::Taken));
        choice(&Event::Typed(ID_FIND, "锁".into()));
        assert_eq!(shown(), Some((vec!["锁屏".to_string()], Some(0))), "the first found is marked");
        assert_eq!(choice(&Event::Enter(ID_FIND)), Some(Choice::Retarget(vec![b], EntryKey::for_named(Named::Lock))));
        assert_eq!(shown(), None);
        choose(vec![b, b]);
        assert_eq!(choice(&Event::Select(ID_PICKS, 1)), Some(Choice::Retarget(vec![b, b], EntryKey::for_named(Named::ShutDown))));
        choose(vec![b]);
        choice(&Event::Typed(ID_FIND, "没有".into()));
        assert_eq!(shown(), Some((vec![], None)));
        assert_eq!(choice(&Event::Enter(ID_FIND)), Some(Choice::Taken), "nothing to choose");
        choice(&Event::Escape(ID_FIND));
        assert_eq!(shown().map(|s| s.0.len()), Some(2));
        choice(&Event::Escape(ID_FIND));
        assert_eq!(shown(), None);
    }

    /// A binding the table gave: the first row of a table with one command row.
    fn row_binding() -> Binding {
        use ft_prefs_core::prefs::{CommandHotkey, CommandHotkeys, CommandTarget};
        let list = CommandHotkeys::new(vec![CommandHotkey { hotkey: K, target: CommandTarget::new(EntryKey::new("action|lock")).unwrap() }]).unwrap();
        bindings(&list)[0]
    }

    /// The bindings a table gives the rows of `list`.
    pub(in crate::centre) fn bindings(list: &ft_prefs_core::prefs::CommandHotkeys) -> Vec<Binding> {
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
        t.adopt_commands(list, &mut reg);
        t.commands().iter().map(|c| c.binding).collect()
    }

    /// REQ-425's 绑定快捷键: what is recorded for a row is its key, name and kind; for a content action nothing is.
    #[test]
    fn a_hotkey_is_recorded_for_the_row_s_command() {
        use ft_prefs_core::commands::{rows, Inputs};
        let name = |hk: Hotkey| format!("vk{}", hk.virtual_key);
        let set = ft_launcher_core::search::SearchSet::default();
        let (user, actions, prefs) = (ft_launcher_core::user::UserData::default(), Default::default(), Default::default());
        let rows = rows(&Inputs { entries: &set, user: &user, actions: &actions, prefs: &prefs, runs: |_| true, scanned: true, hotkey_name: &name });
        let row = |n: &str| rows.iter().find(|r| r.name == n).unwrap_or_else(|| panic!("{n}"));
        let shut = super::super::commands::pick_of(row("关机")).expect("a named action can be bound");
        assert_eq!(shut, Pick { key: EntryKey::for_named(Named::ShutDown), name: "关机".to_string(), kind: TargetKind::Named });
        assert_eq!(super::super::commands::pick_of(row("打开网址")), None, "a content action cannot");
    }
}
