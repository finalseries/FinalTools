//! The 指令 page (04-preferences' REQ-424 to REQ-427): every command the program knows, filtered by category and by
//! name; pin, disable, aliases and user items. The page holds no value of its own: the rows come from the app through
//! [`CommandsHooks`], an edit goes back through them, and the answer is the rows as they stand after it.
//!
//! A destructive edit (移除, 移除全部失效项) opens a confirm row under the buttons, with the focus on 取消, its default
//! (SAFE-404); no nested message loop is entered for it. The row is below the button that opened it, so one click
//! cannot open and confirm it, and a held Enter lands on 取消.


use std::cell::{Cell, RefCell};
use std::sync::mpsc;

use ft_common::matcher::Matcher;
use ft_launcher_core::catalog::EntryKey;
use ft_prefs_core::bulk::{Answer, Flow, Found, Live, Lost, Row as Confirm, Said, World};
use ft_prefs_core::commands::{self, filter_title, text, AliasRow, Category, CommandId, Op, Row, FILTERS};

use super::kit::{self, Event, FieldText, Id, Item};
use super::row_icons;
use crate::util::log;

pub const ID_QUERY: Id = 301;
pub const ID_FILTER: Id = 302;
pub const ID_LIST: Id = 303;
pub const ID_PIN: Id = 304;
pub const ID_DISABLE: Id = 305;
pub const ID_REMOVE: Id = 306;
pub const ID_ADD_FILE: Id = 307;
pub const ID_ADD_FOLDER: Id = 308;
pub const ID_REMOVE_BROKEN: Id = 309;
pub const ID_CONFIRM_CANCEL: Id = 312;
pub const ID_CONFIRM_OK: Id = 313;
pub const ID_ALIAS_LIST: Id = 315;
pub const ID_ALIAS_FIELD: Id = 316;
pub const ID_ALIAS_ADD: Id = 317;
pub const ID_ALIAS_RENAME: Id = 318;
pub const ID_ALIAS_DELETE: Id = 319;
/// PR 8: 绑定快捷键.
pub const ID_BIND: Id = 322;

/// What the page shows: every command, and every alias with its entry.
#[derive(Clone, Debug, Default)]
pub struct CommandsNow {
    pub rows: Vec<Row>,
    pub aliases: Vec<AliasRow>,
}

/// The user items as they are at the moment of the call: the app's revision of them (advanced in the same step as
/// every change to them or to their 已失效 marks), and each item's key, path and whether it is marked 已失效.
pub type UserItemsNow = (u64, Vec<(EntryKey, String, bool)>);

/// One edit of the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandsEdit {
    /// 固定 or 取消固定 an entry or a named action.
    Pin(EntryKey, bool),
    /// 停用 or 启用.
    Disable(CommandId, bool),
    /// Files or folders to add as user items: each path and whether it is a folder.
    Add(Vec<(String, bool)>),
    /// User items to remove, after the confirm row.
    Remove(Vec<EntryKey>),
    /// Whether each of these user items' paths exists now, as 01's own check reports it.
    Checked(Vec<(EntryKey, bool)>),
    AddAlias(EntryKey, String),
    RenameAlias { key: EntryKey, old: String, new: String },
    RemoveAlias(EntryKey, String),
}

/// How the app answered an edit: the line to show, if any, and the values as they stand after it.
#[derive(Clone, Debug)]
pub struct CommandsDone {
    pub line: Option<String>,
    pub now: Option<CommandsNow>,
}

#[derive(Clone, Copy)]
pub struct CommandsHooks {
    /// The values the page shows now; `None` if the app state is in use.
    pub current: fn() -> Option<CommandsNow>,
    /// The hub for the page: applies one edit.
    pub apply: fn(CommandsEdit) -> CommandsDone,
    /// The user items now, read live; `None` if the app state is in use.
    pub live: fn() -> Option<UserItemsNow>,
}

#[derive(Default)]
struct State {
    rows: Vec<Row>,
    /// The rows listed, by index into `rows`.
    shown: Vec<usize>,
    aliases: Vec<AliasRow>,
    filter: Option<Category>,
    query: FieldText,
    alias: FieldText,
    /// The command and the alias selected, by what they are, so a refresh keeps them where they still are.
    selected: Option<CommandId>,
    alias_selected: Option<(EntryKey, String)>,
    status: String,
    alias_status: String,
    /// The confirm row while it shows: its question and what its confirming button says.
    confirm: Option<(String, &'static str)>,
    /// Whether the flow has a check pending, as of its last step.
    checking: bool,
}

thread_local! {
    static HOOKS: Cell<Option<CommandsHooks>> = const { Cell::new(None) };
    static STATE: RefCell<State> = RefCell::new(State::default());
    static MATCHER: RefCell<Option<Matcher>> = const { RefCell::new(None) };
    /// The page shows now.
    static SHOWN: Cell<bool> = const { Cell::new(false) };
    /// Where the check's thread sends its answer; dropped with the page, so a late answer goes nowhere.
    static CHECKED: RefCell<Option<mpsc::Receiver<Answer>>> = const { RefCell::new(None) };
    /// The confirm row and the pending check: every handler of the page steps it, one step at a time.
    static FLOW: RefCell<Flow> = RefCell::new(Flow::default());
}

/// Lets go of everything the page holds: the rows, the names indexed for the search, the aliases, the confirm row, a
/// check it waits for and the matcher's scratch. Called when the page goes and when the window closes, before
/// anything could refresh it; from then on a refresh finds no page and does nothing.
pub fn dispose() {
    SHOWN.with(|p| p.set(false));
    STATE.with(|st| *st.borrow_mut() = State::default());
    MATCHER.with(|m| *m.borrow_mut() = None);
    CHECKED.with(|c| *c.borrow_mut() = None);
    // During a step of the flow it is in use; that step lets go of it when it finds the page gone (`flow_step`).
    FLOW.with(|f| {
        if let Ok(mut f) = f.try_borrow_mut() {
            f.dispose();
        }
    });
}

/// Installs the page's hooks; from then on the window lists 指令. Called once, before the message loop.
pub fn install(hooks: CommandsHooks) {
    HOOKS.with(|h| h.set(Some(hooks)));
}

pub fn installed() -> bool {
    HOOKS.with(|h| h.get().is_some())
}

fn hooks() -> Option<CommandsHooks> {
    HOOKS.with(|h| h.get())
}

fn shows() -> bool {
    SHOWN.with(|p| p.get())
}

/// The page is entered: every command, no query, nothing selected.
pub fn enter() {
    dispose();
    SHOWN.with(|p| p.set(true));
    if let Some(now) = hooks().and_then(|h| (h.current)()) {
        take(now, None, None);
    }
}

/// Takes `now`, keeping the query, the category and the selection where they still are; `status` and `alias_status`,
/// when given, replace the lines.
fn take(now: CommandsNow, status: Option<&str>, alias_status: Option<&str>) {
    STATE.with(|st| {
        let mut st = st.borrow_mut();
        let st = &mut *st;
        st.rows = now.rows;
        st.aliases = now.aliases;
        st.shown = MATCHER.with(|m| {
            let mut m = m.borrow_mut();
            commands::filter(&st.rows, st.filter, st.query.text(), m.get_or_insert_with(Matcher::new))
        });
        if st.selected.as_ref().is_some_and(|id| !st.shown.iter().any(|&i| st.rows[i].id == *id)) {
            st.selected = None;
        }
        if st.alias_selected.as_ref().is_some_and(|(k, a)| !st.aliases.iter().any(|r| r.key == *k && r.alias == *a)) {
            st.alias_selected = None;
        }
        if let Some(t) = status {
            st.status = t.to_string();
        }
        if let Some(t) = alias_status {
            st.alias_status = t.to_string();
        }
    });
}

/// The row selected in the overview.
fn selected_row() -> Option<Row> {
    STATE.with(|st| {
        let st = st.borrow();
        let id = st.selected.as_ref()?;
        st.shown.iter().map(|&i| &st.rows[i]).find(|r| r.id == *id).cloned()
    })
}

fn selected_alias() -> Option<(EntryKey, String)> {
    STATE.with(|st| st.borrow().alias_selected.clone())
}

fn say(t: &str) {
    STATE.with(|st| st.borrow_mut().status = t.to_string());
}

fn say_alias(t: &str) {
    STATE.with(|st| st.borrow_mut().alias_status = t.to_string());
}

fn row_open() -> bool {
    STATE.with(|st| st.borrow().confirm.is_some())
}

/// The app's values changed (the catalog, the user data, a settings file): the page shows them, if it is shown; then
/// the flow takes its step (a 移除 row whose item is gone closes, a waiting answer is taken).
pub fn changed() {
    if !shows() {
        return;
    }
    let Some(now) = hooks().and_then(|h| (h.current)()) else { return };
    take(now, None, None);
    flow_step(|f, w| f.refresh(w));
}

fn apply(edit: CommandsEdit, alias: bool) {
    let Some(h) = hooks() else { return };
    let done = (h.apply)(edit);
    // The page may have gone while the hub ran.
    if !shows() {
        return;
    }
    let line = done.line.as_deref();
    match done.now {
        Some(now) if alias => take(now, None, Some(line.unwrap_or(""))),
        Some(now) => take(now, Some(line.unwrap_or("")), None),
        None if alias => say_alias(line.unwrap_or(super::general::text::NOT_SAVED)),
        None => say(line.unwrap_or(super::general::text::NOT_SAVED)),
    }
}

/// The target 快捷键's picker is given for a row's 绑定快捷键: its key, its name and its kind. A content action has
/// none.
pub fn bind_pick(row: &Row) -> Option<super::command_hotkeys::Pick> {
    use ft_launcher_core::session::TargetKind;
    let kind = match row.category {
        Category::System => TargetKind::System,
        Category::UserItem => TargetKind::UserItem,
        Category::Named => TargetKind::Named,
        Category::Content => return None,
    };
    Some(super::command_hotkeys::Pick { key: row.id.key()?, name: row.name.clone(), kind })
}

/// What the page does with what the person did. `true` when the event was the page's.
pub fn event(event: &Event) -> bool {
    if !shows() {
        return false;
    }
    match event {
        Event::Typed(ID_QUERY, text) => {
            STATE.with(|st| st.borrow_mut().query.typed(text.clone()));
            changed();
        }
        Event::Escape(ID_QUERY) => {
            STATE.with(|st| st.borrow_mut().query.show(""));
            changed();
        }
        Event::Choose(ID_FILTER, r) => {
            let filter = FILTERS.get(*r).copied().flatten();
            STATE.with(|st| st.borrow_mut().filter = filter);
            changed();
        }
        Event::Select(ID_LIST, r) => {
            STATE.with(|st| {
                let mut st = st.borrow_mut();
                st.selected = st.shown.get(*r).map(|&i| st.rows[i].id.clone());
            });
            // The person chose another row: an open confirm row closes.
            if row_open() {
                flow_step(|f, w| f.close(w));
            } else {
                flow_step(|f, w| f.refresh(w));
            }
        }
        Event::Select(ID_ALIAS_LIST, r) => {
            STATE.with(|st| {
                let mut st = st.borrow_mut();
                let chosen = st.aliases.get(*r).map(|a| (a.key.clone(), a.alias.clone()));
                if let Some((_, a)) = &chosen {
                    st.alias.show(a);
                }
                st.alias_selected = chosen;
            });
            flow_step(|f, w| f.refresh(w));
        }
        Event::Typed(ID_ALIAS_FIELD, text) => STATE.with(|st| st.borrow_mut().alias.typed(text.clone())),
        // Enter in the alias field adds it.
        Event::Enter(ID_ALIAS_FIELD) => click(ID_ALIAS_ADD),
        Event::Click(id) if owns(*id) => click(*id),
        Event::Dropped(paths) => add_paths(paths.clone()),
        _ => return false,
    }
    true
}

fn owns(id: Id) -> bool {
    matches!(id, ID_PIN | ID_DISABLE | ID_REMOVE | ID_ADD_FILE | ID_ADD_FOLDER | ID_REMOVE_BROKEN | ID_CONFIRM_CANCEL | ID_CONFIRM_OK | ID_ALIAS_ADD | ID_ALIAS_RENAME | ID_ALIAS_DELETE | ID_BIND)
}

/// A click on the page. A click on the confirm row's buttons goes to the flow first, before any answer of a check is
/// taken, so it acts on the row the person saw; any other click closes an open row, does its work, and then the flow
/// takes its step.
fn click(id: Id) {
    match id {
        ID_CONFIRM_OK => return flow_step(|f, w| f.accept(w)),
        ID_CONFIRM_CANCEL => return flow_step(|f, w| f.close(w)),
        _ => {}
    }
    if row_open() {
        flow_step(|f, w| f.close(w));
    }
    act(id);
    flow_step(|f, w| f.refresh(w));
}

/// The work of a click on one of the page's buttons other than the confirm row's.
fn act(id: Id) {
    let row = selected_row();
    match id {
        ID_PIN | ID_DISABLE | ID_REMOVE => {
            let Some(row) = row else { return say(text::PICK_COMMAND) };
            let op = match id {
                ID_PIN => Op::Pin,
                ID_DISABLE => Op::Disable,
                _ => Op::Remove,
            };
            if let Err(why) = row.allows(op) {
                return say(why);
            }
            match (op, row.id.key()) {
                (Op::Pin, Some(key)) => apply(CommandsEdit::Pin(key, !row.pinned), false),
                (Op::Disable, _) => apply(CommandsEdit::Disable(row.id.clone(), !row.disabled), false),
                (Op::Remove, Some(key)) => {
                    say("");
                    let name = row.name.clone();
                    flow_step(|f, w| f.open_remove(w, key, name));
                }
                _ => {}
            }
        }
        // PR 8, REQ-425: 快捷键 opens with this command chosen as the target, and its 新增 starts.
        ID_BIND => {
            let Some(row) = row else { return say(text::PICK_COMMAND) };
            if let Err(why) = row.allows(Op::Bind) {
                return say(why);
            }
            let Some(pick) = bind_pick(&row) else { return };
            say("");
            super::bind_command_hotkey(pick);
        }
        // Several files at once (REQ-426); a folder one per pick.
        ID_ADD_FILE => {
            let Some(owner) = super::window() else { return };
            let picked = crate::dialogs::pick_files(owner);
            if picked.unreadable > 0 {
                log(&format!("settings: {} picked items had no file system path; left out", picked.unreadable));
            }
            if !shows() {
                return;
            }
            // The line starts empty, so a pick of only unreadable items does not repeat an earlier result.
            let mut line = String::new();
            if !picked.paths.is_empty() {
                apply(CommandsEdit::Add(picked.paths.into_iter().map(|path| (path, false)).collect()), false);
                line = STATE.with(|st| st.borrow().status.clone());
            }
            if picked.unreadable > 0 {
                say(&format!("{line}{}", text::unreadable(picked.unreadable)));
            }
        }
        ID_ADD_FOLDER => {
            let Some(owner) = super::window() else { return };
            if let Some(path) = crate::dialogs::pick_path(owner, true) {
                if shows() {
                    apply(CommandsEdit::Add(vec![(path, true)]), false);
                }
            }
        }
        ID_REMOVE_BROKEN => {
            say("");
            flow_step(|f, w| f.open_broken(w));
        }
        ID_ALIAS_ADD => {
            let Some(row) = row else { return say_alias(text::PICK_ENTRY) };
            if let Err(why) = row.allows(Op::Alias) {
                return say_alias(why);
            }
            let Some(key) = row.id.key() else { return };
            let alias = STATE.with(|st| st.borrow().alias.text().to_string());
            apply(CommandsEdit::AddAlias(key, alias), true);
        }
        ID_ALIAS_RENAME => {
            let Some((key, old)) = selected_alias() else { return say_alias(text::PICK_ALIAS) };
            let new = STATE.with(|st| st.borrow().alias.text().to_string());
            apply(CommandsEdit::RenameAlias { key, old, new }, true);
        }
        ID_ALIAS_DELETE => {
            let Some((key, alias)) = selected_alias() else { return say_alias(text::PICK_ALIAS) };
            apply(CommandsEdit::RemoveAlias(key, alias), true);
            STATE.with(|st| st.borrow_mut().alias.show(""));
        }
        _ => {}
    }
}

/// One step of the flow, while the page shows. A step that runs while another is running (the hub's own refresh of
/// the page during a removal) is not taken: the running step goes on, and a waiting answer is taken at the next one.
/// If the page went during the step, the flow lets go of its row and check.
fn flow_step(op: impl FnOnce(&mut Flow, &mut PageWorld)) {
    if !shows() {
        return;
    }
    FLOW.with(|f| {
        let Ok(mut f) = f.try_borrow_mut() else { return };
        op(&mut f, &mut PageWorld);
        if !shows() {
            f.dispose();
            CHECKED.with(|c| *c.borrow_mut() = None);
        }
        let pending = f.pending();
        STATE.with(|st| st.borrow_mut().checking = pending);
    });
}

/// The check's wake.
pub fn rechecked() {
    flow_step(|f, w| f.refresh(w));
}

/// The page as the flow sees it: the user items read live from the app, its edits through the hub, the check's thread
/// and channel, its lines and its confirm row.
struct PageWorld;

impl World for PageWorld {
    fn live(&self) -> Live {
        match hooks().and_then(|h| (h.live)()) {
            Some((revision, items)) => Live { revision: Some(revision), items: items.into_iter().map(|(k, _, broken)| (k, broken)).collect() },
            None => Live::default(),
        }
    }

    fn remove(&mut self, keys: Vec<EntryKey>) {
        if shows() {
            apply(CommandsEdit::Remove(keys), false);
        }
    }

    fn mark(&mut self, marks: Vec<(EntryKey, bool)>) {
        if shows() {
            apply(CommandsEdit::Checked(marks), false);
        }
    }

    fn take_answer(&mut self) -> Option<Result<Answer, Lost>> {
        CHECKED.with(|c| {
            let mut c = c.borrow_mut();
            let got = c.as_ref()?.try_recv();
            match got {
                Ok(a) => {
                    *c = None;
                    Some(Ok(a))
                }
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    *c = None;
                    log("settings: the check before 全部移除 ended without an answer; nothing removed");
                    Some(Err(Lost))
                }
            }
        })
    }

    /// Whether each path exists is asked again off this thread, since a path on a share may take long to answer; the
    /// thread only sends its answer and wakes the page, which decides.
    fn start(&mut self, ticket: u64, keys: &[EntryKey]) -> bool {
        if !shows() {
            return false;
        }
        let Some((_, items)) = hooks().and_then(|h| (h.live)()) else { return false };
        let items: Vec<(EntryKey, String)> = items.into_iter().filter(|(k, _, _)| keys.contains(k)).map(|(k, path, _)| (k, path)).collect();
        let (tx, rx) = mpsc::channel::<Answer>();
        CHECKED.with(|c| *c.borrow_mut() = Some(rx));
        let wake = super::waker();
        let spawned = std::thread::Builder::new().name("commands-check".into()).spawn(move || {
            // Only `Ok(false)` is absence; an error says nothing (B1).
            let answer: Vec<(EntryKey, Found)> = items.into_iter().map(|(k, path)| (k, Found::of(std::path::Path::new(&path).try_exists()))).collect();
            if tx.send((ticket, answer)).is_err() {
                return;
            }
            for _ in 0..3 {
                if wake.checked() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            // The answer waits in the channel: the page's next refresh or click takes it.
            log("settings: the check before 全部移除 could not wake the page; its next refresh or click takes the answer");
        });
        if spawned.is_err() {
            log("settings: the check before 全部移除 could not start; nothing removed");
            CHECKED.with(|c| *c.borrow_mut() = None);
            return false;
        }
        true
    }

    fn say(&mut self, line: Said) {
        if !shows() {
            return;
        }
        let unknown;
        let t = match line {
            Said::Checking => text::CHECKING,
            Said::CheckPending => text::CHECK_PENDING,
            Said::CheckLost => text::CHECK_LOST,
            Said::NoBroken => text::NO_BROKEN,
            Said::BrokenChanged => text::BROKEN_CHANGED,
            Said::ItemChanged => text::ITEM_CHANGED,
            Said::Gone => text::GONE,
            Said::ChangedDuringCheck => text::CHANGED_DURING_CHECK,
            Said::Unknown(n) => {
                unknown = text::unknown_paths(n);
                unknown.as_str()
            }
        };
        log(&format!("settings: 全部移除 flow: {line:?}"));
        say(t);
    }

    /// The confirm row `row`, as the flow gives it, or none. It stands under the buttons that open it, 取消 first
    /// (SAFE-404).
    fn show(&mut self, row: Option<&Confirm>) {
        let shown = row.map(|c| match c {
            Confirm::Remove { name, .. } => (text::confirm_remove(name), text::REMOVE),
            Confirm::Broken { keys, .. } => (text::confirm_remove_broken(keys.len()), text::REMOVE_ALL),
        });
        let shows = shown.is_some();
        STATE.with(|st| st.borrow_mut().confirm = shown);
        if shows {
            // 取消 is the default (SAFE-404): the keyboard goes to it, and the row is brought into view.
            super::focus_on(ID_CONFIRM_CANCEL);
        }
    }
}

/// Adds paths as user items (files dropped on the page, REQ-426), each a folder when it is one on disk.
pub fn add_paths(paths: Vec<String>) {
    if !shows() {
        log("settings: files dropped while the 指令 page is not shown; nothing added");
        return;
    }
    if paths.is_empty() {
        return;
    }
    let items = paths.into_iter().map(|path| {
        let dir = std::fs::metadata(&path).is_ok_and(|m| m.is_dir());
        (path, dir)
    });
    apply(CommandsEdit::Add(items.collect()), false);
}

pub fn items(out: &mut Vec<Item>) {
    STATE.with(|st| {
        let st = st.borrow();
        out.push(st.query.wide(ID_QUERY, text::QUERY, ""));
        let filters: Vec<&str> = FILTERS.iter().map(|f| filter_title(*f)).collect();
        out.push(kit::choice(ID_FILTER, "", &filters, FILTERS.iter().position(|f| *f == st.filter)));
        let rows: Vec<kit::Row> = st.shown.iter().map(|&i| kit::Row { first: st.rows[i].line1(), second: st.rows[i].line2(), icon: Some(row_icons::of_command(&st.rows[i].id)), ..kit::Row::default() }).collect();
        let selected = st.selected.as_ref().and_then(|id| st.shown.iter().position(|&i| st.rows[i].id == *id));
        out.push(Item::List { id: ID_LIST, rows, selected, visible: 7, two_lines: true, empty: String::new(), sortable: false });
        let row = selected.map(|n| &st.rows[st.shown[n]]);
        // 固定 / 取消固定 and 停用 / 启用 follow the selected row; 绑定快捷键 is offered only for a row that can be a
        // command hotkey's target (REQ-425).
        let pin = if row.is_some_and(|r| r.pinned) { text::UNPIN } else { text::PIN };
        let disable = if row.is_some_and(|r| r.disabled) { text::ENABLE } else { text::DISABLE };
        let bindable = row.is_none_or(|r| r.allows(Op::Bind).is_ok());
        out.push(kit::note(&row.map(Row::details).unwrap_or_default()));
        out.push(kit::buttons([
            kit::button(ID_PIN, pin),
            kit::button(ID_DISABLE, disable),
            kit::button_if(ID_BIND, text::BIND, bindable),
            kit::button(ID_REMOVE, text::REMOVE),
            kit::button(ID_ADD_FILE, text::ADD_FILE),
            kit::button(ID_ADD_FOLDER, text::ADD_FOLDER),
            kit::button(ID_REMOVE_BROKEN, text::REMOVE_BROKEN),
        ]));
        out.push(kit::warn(&st.status));
        if let Some((question, ok)) = &st.confirm {
            out.push(kit::text(question));
            out.push(kit::buttons([kit::button(ID_CONFIRM_CANCEL, text::CANCEL), kit::button(ID_CONFIRM_OK, ok)]));
        }
        out.push(Item::Gap);
        out.push(kit::heading(text::ALIASES_TITLE));
        let aliases: Vec<kit::Row> = st.aliases.iter().map(|a| kit::Row { icon: Some(row_icons::of(&a.key)), ..kit::Row::plain(a.line()) }).collect();
        let alias = st.alias_selected.as_ref().and_then(|(k, a)| st.aliases.iter().position(|r| r.key == *k && r.alias == *a));
        out.push(kit::list(ID_ALIAS_LIST, aliases, alias, 5, ""));
        out.push(st.alias.item(ID_ALIAS_FIELD, ""));
        out.push(kit::buttons([kit::button(ID_ALIAS_ADD, text::ADD_ALIAS), kit::button(ID_ALIAS_RENAME, text::RENAME_ALIAS), kit::button(ID_ALIAS_DELETE, text::DELETE_ALIAS)]));
        out.push(kit::warn(&st.alias_status));
    });
}

/// The overview's row count, for tests.
#[doc(hidden)]
pub fn row_count() -> usize {
    STATE.with(|st| st.borrow().shown.len())
}
