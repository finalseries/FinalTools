//! The 应用与动作 page (04-preferences' REQ-417 to REQ-419, REQ-424 to REQ-427): a column of every command the program knows,
//! searched by name and narrowed by kind or to those with a hotkey, and beside it the one chosen with all
//! that can be set for it: its hotkeys, its aliases, 固定, 启用, and 移除 for a user item. The page holds no value of its
//! own: the rows come from the app through [`CommandsHooks`], an edit goes back through them, and the answer is the rows as they stand after it.
//!
//! A destructive edit (移除, 全部移除) asks first, in a sheet over the window with the keyboard on 取消, its default
//! (SAFE-404); no nested message loop is entered for it.

use ft_common::tr;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::mpsc;

use ft_common::lang::Text;
use ft_common::matcher::Matcher;
use ft_launcher_core::catalog::EntryKey;
use ft_prefs_core::bulk::{Answer, Flow, Found, Live, Lost, Row as Confirm, Said, World};
use ft_prefs_core::commands::{self, text, Absent, AliasRow, Category, CommandId, Filter, Group, Op, Row, FILTERS};
use ft_prefs_core::table::{Binding, Slot};

use ft_ui::centre::{Entering, Hero, Member, PickRow, Roster, RosterLine, Sheet, Token, SHEET};

use super::command_hotkeys::{self, Pick};
use super::kit::{self, Event, FieldText, Id, Item};
use super::row_icons;
use crate::dialogs::MenuEntry;
use crate::util::log;

pub const ID_QUERY: Id = 301;
pub const ID_FILTER: Id = 302;
pub const ID_LIST: Id = 303;
pub const ID_PIN: Id = 304;
pub const ID_DISABLE: Id = 305;
pub const ID_REMOVE: Id = 306;
/// 添加文件… and 添加文件夹…, in a menu.
pub const ID_ADD: Id = 307;
pub const ID_BACK: Id = 308;
pub const ID_REMOVE_BROKEN: Id = 309;
pub const ID_CONFIRM_CANCEL: Id = 312;
pub const ID_CONFIRM_OK: Id = 313;
/// The chosen command's hotkeys and aliases.
pub const ID_KEYS: Id = 314;
pub const ID_ALIASES: Id = 315;
pub const ID_ALIAS_FIELD: Id = 316;
pub const ID_ALIAS_ADD: Id = 317;
pub const ID_RECORD: Id = 318;
/// 全部别名, and the choice of what a new one is for.
pub const ID_ALL_ALIASES: Id = 319;
pub const ID_ALIAS_LIST: Id = 320;
pub const ID_ALIAS_NEW: Id = 321;
pub const ID_DONE: Id = 322;
pub const ID_ENTRY_FIND: Id = 323;
pub const ID_ENTRIES: Id = 324;
/// The hotkeys of a command that is gone, given to another.
pub const ID_RETARGET: Id = 325;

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
    /// User items to remove, after the question.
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

/// The alias being typed for the chosen entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Typing {
    #[default]
    Nothing,
    New,
    /// In the place of this one.
    Rename(String),
}

/// What lies over the window, besides a question.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Over {
    #[default]
    Nothing,
    Aliases,
    /// The entry a new alias is for is chosen.
    Entries,
}

/// A question: what is to be removed.
enum Question {
    One { key: EntryKey, name: String },
    Broken(usize),
}

#[derive(Default)]
struct State {
    rows: Vec<Row>,
    /// The rows listed, by index into `rows`, in the column's order.
    groups: Vec<(Group, Vec<usize>)>,
    shown: Vec<usize>,
    aliases: Vec<AliasRow>,
    filter: Filter,
    query: FieldText,
    /// The command chosen, by what it is, so a refresh keeps it where it still is; and its place in the column, which the
    /// one after it takes when it goes.
    selected: Option<CommandId>,
    at: usize,
    /// In a window too narrow for both, the command shows and not the column.
    open: bool,
    /// Under the column: what was done to the list, or why it was not.
    status: String,
    /// Beside 启用: why it did not change.
    refused: String,
    typing: Typing,
    alias: FieldText,
    alias_refused: String,
    over: Over,
    /// In the list of the aliases: why one was not deleted.
    over_said: String,
    find: FieldText,
    /// The entries found, by index into `rows`, and the one marked.
    found: Vec<usize>,
    marked: usize,
    question: Option<Question>,
    /// Whether the flow has a check pending, as of its last step.
    checking: bool,
}

impl State {
    fn chosen(&self) -> Option<&Row> {
        let id = self.selected.as_ref()?;
        self.shown.iter().map(|&i| &self.rows[i]).find(|r| r.id == *id)
    }

    /// Another command is chosen, or none: nothing typed or said about the last one is left.
    fn choose(&mut self, id: Option<CommandId>) {
        if self.selected != id {
            self.selected = id;
            self.stop_typing();
            self.refused.clear();
        }
    }

    fn stop_typing(&mut self) {
        self.typing = Typing::Nothing;
        self.alias_refused.clear();
    }

    /// The column for the text and the kind asked for. What was chosen stays so while it is listed; else what now has
    /// its place is.
    fn list(&mut self) {
        let shown = matching(&self.rows, self.filter, self.query.text());
        self.groups = commands::grouped(&self.rows, &shown);
        self.shown = self.groups.iter().flat_map(|(_, rows)| rows.iter().copied()).collect();
        let place = self.shown.iter().position(|&i| Some(&self.rows[i].id) == self.selected.as_ref());
        self.at = place.unwrap_or(self.at.min(self.shown.len().saturating_sub(1)));
        let id = self.shown.get(self.at).map(|&i| self.rows[i].id.clone());
        self.choose(id);
    }

    /// The entries a new alias can be for.
    fn look_up(&mut self) {
        self.found = matching(&self.rows, Filter::All, self.find.text()).into_iter().filter(|&i| self.rows[i].allows(Op::Alias)).collect();
        self.marked = 0;
    }
}

fn matching(rows: &[Row], filter: Filter, query: &str) -> Vec<usize> {
    MATCHER.with(|m| commands::filter(rows, filter, query, m.borrow_mut().get_or_insert_with(Matcher::new)))
}

thread_local! {
    static HOOKS: Cell<Option<CommandsHooks>> = const { Cell::new(None) };
    static STATE: RefCell<State> = RefCell::new(State::default());
    static MATCHER: RefCell<Option<Matcher>> = const { RefCell::new(None) };
    /// The page shows now.
    static SHOWN: Cell<bool> = const { Cell::new(false) };
    /// Where the check's thread sends its answer; dropped with the page, so a late answer goes nowhere.
    static CHECKED: RefCell<Option<mpsc::Receiver<Answer>>> = const { RefCell::new(None) };
    /// The question and the pending check: every handler of the page steps it, one step at a time.
    static FLOW: RefCell<Flow> = RefCell::new(Flow::default());
}

/// Lets go of everything the page holds: the rows, the names indexed for the search, the aliases, the question, a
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

/// Installs the page's hooks; from then on the window lists 应用与动作. Called once, before the message loop.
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

/// The page is entered: every command, no query, the first of them chosen.
pub fn enter() {
    dispose();
    SHOWN.with(|p| p.set(true));
    if let Some(now) = hooks().and_then(|h| (h.current)()) {
        take(now);
    }
}

/// Takes `now`, keeping the query, the kind and what was chosen where they still are.
fn take(now: CommandsNow) {
    STATE.with(|st| {
        let st = &mut *st.borrow_mut();
        st.rows = now.rows;
        st.aliases = now.aliases;
        st.list();
        // The alias being changed may be gone.
        if matches!(&st.typing, Typing::Rename(old) if !st.chosen().is_some_and(|r| r.aliases.contains(old))) {
            st.stop_typing();
        }
        if st.over == Over::Entries {
            let marked = st.marked;
            st.look_up();
            st.marked = marked.min(st.found.len().saturating_sub(1));
        }
    });
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|st| f(&mut st.borrow_mut()))
}

/// The command the page shows.
fn chosen() -> Option<Row> {
    with_state(|st| st.chosen().cloned())
}

/// Shows the command `key` names, whatever the column listed; false when there is none.
pub fn show(key: &EntryKey) -> bool {
    with_state(|st| {
        let Some(id) = st.rows.iter().find(|r| r.id.key().as_ref() == Some(key)).map(|r| r.id.clone()) else { return false };
        if !st.shown.iter().any(|&i| st.rows[i].id == id) {
            st.query.show("");
            st.filter = Filter::All;
        }
        st.choose(Some(id));
        st.list();
        st.open = true;
        true
    })
}

/// Narrows the column to what has a hotkey, what waits for the person first. What lies over the window would cover the
/// column: a list goes, and a question is answered no.
pub fn show_hotkeys() {
    command_hotkeys::close();
    if asking() {
        flow_step(|f, w| f.close(w));
    }
    with_state(|st| {
        st.over = Over::Nothing;
        st.stop_typing();
        st.query.show("");
        st.filter = Filter::Bound;
        st.open = false;
        st.choose(None);
        st.at = 0;
        st.list();
    });
    recording_stays();
}

fn say(t: &str) {
    with_state(|st| st.status = t.to_string());
}

fn asking() -> bool {
    with_state(|st| st.question.is_some())
}

/// The app's values changed (the catalog, the user data, a settings file): the page shows them, if it is shown; then
/// the flow takes its step (a 移除 question whose item is gone closes, a waiting answer is taken).
pub fn changed() {
    if !shows() {
        return;
    }
    let Some(now) = hooks().and_then(|h| (h.current)()) else { return };
    take(now);
    recording_stays();
    flow_step(|f, w| f.refresh(w));
}

/// What was said is in the language from before: it goes. The rows have their names in the new one.
pub fn language_changed() {
    with_state(|st| {
        for said in [&mut st.status, &mut st.refused, &mut st.alias_refused, &mut st.over_said] {
            said.clear();
        }
    });
    changed();
}

/// A hotkey is recorded for the command shown and for no other: what was chosen may have gone, and its neighbour have its
/// place.
fn recording_stays() {
    super::command_recording_stays_with(chosen().and_then(|r| r.id.key()).as_ref());
}

/// One edit through the app, and the page as it is after it: the line to show, empty when there is nothing to say.
fn apply(edit: CommandsEdit) -> String {
    let Some(h) = hooks() else { return String::new() };
    let done = (h.apply)(edit);
    // The page may have gone while the hub ran.
    if !shows() {
        return String::new();
    }
    match done.now {
        Some(now) => {
            take(now);
            done.line.unwrap_or_default()
        }
        None => done.line.unwrap_or_else(|| super::general::text::NOT_SAVED.to_string()),
    }
}

/// What a hotkey is recorded for: the row's key, its name and its kind. A content action has none.
pub fn pick_of(row: &Row) -> Option<Pick> {
    use ft_launcher_core::session::TargetKind;
    let kind = match row.category {
        Category::System => TargetKind::System,
        Category::UserItem => TargetKind::UserItem,
        Category::Named => TargetKind::Named,
        Category::Content => return None,
    };
    Some(Pick { key: row.id.key()?, name: row.name.clone(), kind })
}

/// What the page does with what the person did. `true` when the event was the page's.
pub fn event(event: &Event) -> bool {
    if !shows() {
        return false;
    }
    match event {
        Event::Click(ID_CONFIRM_OK) => flow_step(|f, w| f.accept(w)),
        Event::Click(ID_CONFIRM_CANCEL) => flow_step(|f, w| f.close(w)),
        Event::Escape(SHEET) if asking() => flow_step(|f, w| f.close(w)),
        _ => {
            // A question lies over all else; something done under it (files dropped on the window) answers no to it.
            let does = !matches!(event, Event::Focus(_) | Event::Blur(_));
            if does && asking() {
                flow_step(|f, w| f.close(w));
            }
            if !act(event) {
                return false;
            }
            recording_stays();
            flow_step(|f, w| f.refresh(w));
        }
    }
    true
}

/// The work of an event other than the answer to a question. False when the page has no use for it.
fn act(event: &Event) -> bool {
    if let Some(choice) = command_hotkeys::choice(event) {
        if let command_hotkeys::Choice::Retarget(of, key) = choice {
            retarget(&of, &key);
        }
        return true;
    }
    match event {
        Event::Typed(ID_QUERY, text) => with_state(|st| {
            st.query.typed(text.clone());
            // What is looked for is the first found.
            if !text.trim().is_empty() {
                st.choose(None);
                st.at = 0;
            }
            st.list();
        }),
        Event::Escape(ID_QUERY) => {
            if with_state(|st| st.query.text().is_empty()) {
                return false;
            }
            with_state(|st| {
                st.query.show("");
                st.list();
            });
        }
        Event::Enter(ID_QUERY | ID_LIST) => with_state(|st| st.open = st.selected.is_some()),
        Event::Choose(ID_FILTER, r) => with_state(|st| {
            st.filter = FILTERS.get(*r).copied().unwrap_or_default();
            st.list();
        }),
        Event::Select(ID_LIST, r) => select(*r),
        Event::Press(ID_LIST, r) => {
            select(*r);
            remove();
        }
        Event::Menu { id: ID_LIST, row, at } => {
            select(*row);
            menu(*at);
        }
        Event::Menu { id: ID_ADD, at, .. } => add_menu(*at),
        Event::Click(ID_BACK) => with_state(|st| st.open = false),
        Event::Click(ID_REMOVE_BROKEN) => {
            say("");
            flow_step(|f, w| f.open_broken(w));
        }
        Event::Click(ID_REMOVE) => remove(),
        Event::Click(ID_PIN) => pin(),
        Event::Click(ID_DISABLE) => disable(),
        Event::Click(ID_RECORD) => record(),
        Event::Select(ID_KEYS, i) => {
            if let Some(line) = chosen_hotkeys().get(*i) {
                super::command_record_over(line.binding);
            }
        }
        Event::Press(ID_KEYS, i) => {
            if let Some(line) = chosen_hotkeys().get(*i) {
                let _ = super::command_edit(command_hotkeys::CommandEdit::Remove(line.binding));
            }
        }
        Event::Menu { id: ID_KEYS, row, at } => hotkey_menu(*row, *at),
        Event::Click(ID_RETARGET) => command_hotkeys::choose(chosen_hotkeys().iter().map(|l| l.binding).collect()),
        Event::Click(ID_ALIAS_ADD) => type_alias(Typing::New),
        Event::Select(ID_ALIASES, i) => {
            if let Some(old) = chosen().and_then(|r| r.aliases.get(*i).cloned()) {
                type_alias(Typing::Rename(old));
            }
        }
        Event::Press(ID_ALIASES, i) => {
            if let Some((key, alias)) = chosen().and_then(|r| r.id.key().zip(r.aliases.get(*i).cloned())) {
                with_state(State::stop_typing);
                let line = apply(CommandsEdit::RemoveAlias(key, alias));
                with_state(|st| st.alias_refused = line);
            }
        }
        Event::Typed(ID_ALIAS_FIELD, text) => with_state(|st| st.alias.typed(text.clone())),
        Event::Enter(ID_ALIAS_FIELD) => keep_alias(),
        Event::Escape(ID_ALIAS_FIELD) => {
            with_state(State::stop_typing);
            super::focus_on(ID_ALIAS_ADD);
        }
        Event::Click(ID_ALL_ALIASES) => with_state(|st| {
            st.over = Over::Aliases;
            st.over_said.clear();
        }),
        Event::Click(ID_DONE) => with_state(|st| st.over = Over::Nothing),
        Event::Escape(SHEET) => with_state(|st| st.over = if st.over == Over::Entries { Over::Aliases } else { Over::Nothing }),
        Event::Select(ID_ALIAS_LIST, r) => {
            let Some(row) = with_state(|st| st.aliases.get(*r).cloned()) else { return true };
            if show(&row.key) {
                with_state(|st| st.over = Over::Nothing);
                type_alias(Typing::Rename(row.alias));
            }
        }
        Event::Press(ID_ALIAS_LIST, r) => {
            if let Some(row) = with_state(|st| st.aliases.get(*r).cloned()) {
                let line = apply(CommandsEdit::RemoveAlias(row.key, row.alias));
                with_state(|st| st.over_said = line);
            }
        }
        Event::Click(ID_ALIAS_NEW) => {
            with_state(|st| {
                st.over = Over::Entries;
                st.over_said.clear();
                st.find.show("");
                st.look_up();
            });
            super::focus_on(ID_ENTRY_FIND);
        }
        Event::Typed(ID_ENTRY_FIND, text) => with_state(|st| {
            st.find.typed(text.clone());
            st.look_up();
        }),
        Event::Escape(ID_ENTRY_FIND) => with_state(|st| {
            if st.find.text().is_empty() {
                st.over = Over::Aliases;
            } else {
                st.find.show("");
                st.look_up();
            }
        }),
        Event::Choose(ID_ENTRIES, r) => with_state(|st| st.marked = *r),
        Event::Enter(ID_ENTRY_FIND) => alias_for(with_state(|st| st.marked)),
        Event::Select(ID_ENTRIES, r) => alias_for(*r),
        Event::Dropped(paths) => add_paths(paths.clone()),
        _ => return false,
    }
    true
}

/// Goes to row `r` of the column.
fn select(r: usize) {
    with_state(|st| {
        if let Some(id) = st.shown.get(r).map(|&i| st.rows[i].id.clone()) {
            st.at = r;
            st.choose(Some(id));
        }
    });
}

fn pin() {
    let Some((row, key)) = chosen().and_then(|r| r.id.key().map(|k| (r, k))) else { return };
    let line = apply(CommandsEdit::Pin(key, !row.pinned));
    with_state(|st| st.refused = line);
}

fn disable() {
    let Some(row) = chosen().filter(|r| r.allows(Op::Disable)) else { return };
    let line = apply(CommandsEdit::Disable(row.id, !row.disabled));
    with_state(|st| st.refused = line);
}

/// Asks whether the chosen user item is to be removed; nothing for any other command.
fn remove() {
    let Some((row, key)) = chosen().filter(|r| r.allows(Op::Remove)).and_then(|r| r.id.key().map(|k| (r, k))) else { return };
    say("");
    flow_step(|f, w| f.open_remove(w, key, row.name));
}

/// REQ-425's 绑定快捷键: a new hotkey for the command is recorded here.
fn record() {
    if let Some(pick) = chosen().as_ref().and_then(pick_of) {
        super::command_record(pick);
    }
}

/// The hotkeys of the command shown, as its tokens stand.
fn chosen_hotkeys() -> Vec<command_hotkeys::CommandLine> {
    chosen().and_then(|r| r.id.key()).map(|k| command_hotkeys::lines_of(&k)).unwrap_or_default()
}

/// What else can be done to hotkey `i` of the command shown: a menu.
fn hotkey_menu(i: usize, at: (i32, i32)) {
    let Some(line) = chosen_hotkeys().get(i).cloned() else { return };
    let picked = super::popup(&[command_hotkeys::text::MENU_RETARGET, command_hotkeys::text::MENU_REMOVE].map(MenuEntry::plain), at);
    if shows() {
        hotkey_menu_does(line.binding, picked);
    }
}

/// While a menu is up the program goes on: nothing is done to a hotkey the command shown no longer has.
fn hotkey_menu_does(b: Binding, picked: Option<usize>) {
    if !chosen_hotkeys().iter().any(|l| l.binding == b) {
        return;
    }
    match picked {
        Some(0) => command_hotkeys::choose(vec![b]),
        Some(_) => {
            let _ = super::command_edit(command_hotkeys::CommandEdit::Remove(b));
        }
        None => {}
    }
}

/// The hotkeys `of` are for the command `key` from now on, which is then shown; at the first that could not be, why is said.
fn retarget(of: &[Binding], key: &EntryKey) {
    if of.iter().all(|b| super::command_edit(command_hotkeys::CommandEdit::Retarget(*b, key.clone()))) {
        show(key);
    }
}

/// An alias of the command shown is typed from now on.
fn type_alias(typing: Typing) {
    if !chosen().is_some_and(|r| r.allows(Op::Alias)) {
        return;
    }
    with_state(|st| {
        st.stop_typing();
        st.alias.show(if let Typing::Rename(old) = &typing { old } else { "" });
        st.typing = typing;
    });
    super::focus_on(ID_ALIAS_FIELD);
}

/// The alias typed is kept, unless 01's rule refuses it, which is said, and it can be typed on.
fn keep_alias() {
    let Some(key) = chosen().and_then(|r| r.id.key()) else { return };
    let (typing, alias) = with_state(|st| (st.typing.clone(), st.alias.text().to_string()));
    let line = apply(match typing {
        Typing::Nothing => return,
        Typing::New => CommandsEdit::AddAlias(key, alias),
        Typing::Rename(old) => CommandsEdit::RenameAlias { key, old, new: alias },
    });
    if line.is_empty() {
        with_state(State::stop_typing);
        super::focus_on(ID_ALIAS_ADD);
    } else {
        with_state(|st| st.alias_refused = line);
    }
}

/// Entry `r` of those found is what the new alias is for: it is shown, and the alias typed there.
fn alias_for(r: usize) {
    let Some(key) = with_state(|st| st.found.get(r).and_then(|&i| st.rows[i].id.key())) else { return };
    if show(&key) {
        with_state(|st| st.over = Over::Nothing);
        type_alias(Typing::New);
    }
}

/// What can be done to the command chosen, in a menu.
fn menu(at: (i32, i32)) {
    let Some(row) = chosen() else { return };
    let entries = menu_of(&row);
    if entries.is_empty() {
        return;
    }
    let labels: Vec<MenuEntry> = entries.iter().map(|e| e.as_ref().map_or(MenuEntry::Separator, |(label, _)| MenuEntry::plain(*label))).collect();
    let picked = super::popup(&labels, at);
    if !shows() {
        return;
    }
    let Some(Some((_, id))) = picked.and_then(|i| entries.get(i)) else { return };
    menu_does(&row.id, *id);
}

/// The entry of button `id` was chosen in the menu of `of`. While a menu is up the program goes on: when the command is no
/// longer the one shown, nothing is done, least of all to the one in its place.
fn menu_does(of: &CommandId, id: Id) {
    if !chosen().is_some_and(|r| r.id == *of) {
        return log("settings: the command went while its menu was up; nothing done");
    }
    // What is recorded or typed is so on the command's own side.
    if matches!(id, ID_RECORD | ID_ALIAS_ADD) {
        with_state(|st| st.open = true);
    }
    act(&Event::Click(id));
}

/// The menu of `row`: what it allows, each with the button that does the same; `None` parts them.
fn menu_of(row: &Row) -> Vec<Option<(&'static str, Id)>> {
    let first = [
        (Op::Pin, if row.pinned { text::MENU_UNPIN } else { text::PIN }, ID_PIN),
        (Op::Bind, text::MENU_RECORD, ID_RECORD),
        (Op::Retarget, command_hotkeys::text::MENU_RETARGET, ID_RETARGET),
        (Op::Alias, text::MENU_ALIAS, ID_ALIAS_ADD),
    ];
    let last = [(Op::Disable, if row.disabled { text::ENABLE } else { text::MENU_DISABLE }, ID_DISABLE), (Op::Remove, text::REMOVE, ID_REMOVE)];
    let of = |all: &[(Op, Text, Id)]| all.iter().filter(|(op, ..)| row.allows(*op)).map(|&(_, label, id)| Some((label.s(), id))).collect::<Vec<_>>();
    let (mut out, last) = (of(&first), of(&last));
    if !out.is_empty() && !last.is_empty() {
        out.push(None);
    }
    out.extend(last);
    out
}

/// 添加文件… and 添加文件夹… (REQ-426): several files at once; a folder one per pick.
fn add_menu(at: (i32, i32)) {
    let entries = [text::ADD_FILE, text::ADD_FOLDER].map(MenuEntry::plain);
    let Some(which) = super::popup(&entries, at) else { return };
    let Some(owner) = super::window().filter(|_| shows()) else { return };
    if which == 1 {
        if let Some(path) = crate::dialogs::pick_path(owner, true).filter(|_| shows()) {
            add(vec![(path, true)]);
        }
        return;
    }
    let picked = crate::dialogs::pick_files(owner, tr!("添加文件", "Add Files"), None);
    if picked.unreadable > 0 {
        log(&format!("settings: {} picked items had no file system path; left out", picked.unreadable));
    }
    if !shows() {
        return;
    }
    // The line starts empty, so a pick of only unreadable items does not repeat an earlier result.
    say("");
    if !picked.paths.is_empty() {
        add(picked.paths.into_iter().map(|path| (path, false)).collect());
    }
    if picked.unreadable > 0 {
        with_state(|st| st.status = ft_common::lang::sentences([&*st.status, &text::unreadable(picked.unreadable)]));
    }
}

/// Adds user items; the last of them is shown.
fn add(items: Vec<(String, bool)>) {
    let last = items.last().map(|(path, _)| EntryKey::for_user_item(path));
    let line = apply(CommandsEdit::Add(items));
    say(&line);
    if let Some(key) = last {
        show(&key);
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

/// Index only the confirmed keys. The worker still checks every matching path in live order, including repeats.
fn paths_to_check(
    items: Vec<(EntryKey, String, bool)>,
    keys: &[EntryKey],
) -> Vec<(EntryKey, String)> {
    // A short scan avoids allocating and hashing for a handful of confirmed items.
    let index = (keys.len() > 16).then(|| keys.iter().collect::<HashSet<_>>());
    items
        .into_iter()
        .filter(|(key, _, _)| match &index {
            Some(set) => set.contains(key),
            None => keys.contains(key),
        })
        .map(|(key, path, _)| (key, path))
        .collect()
}

/// The page as the flow sees it: the user items read live from the app, its edits through the hub, the check's thread
/// and channel, its lines and its question.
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
            let line = apply(CommandsEdit::Remove(keys));
            // The command the page showed is gone, and with it, in a narrow window, the page.
            with_state(|st| {
                st.status = line;
                st.open = false;
            });
            super::focus_on(ID_LIST);
        }
    }

    fn mark(&mut self, marks: Vec<(EntryKey, bool)>) {
        if shows() {
            apply(CommandsEdit::Checked(marks));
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
        let items = paths_to_check(items, keys);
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
            Said::Checking => text::CHECKING.s(),
            Said::CheckPending => text::CHECK_PENDING.s(),
            Said::CheckLost => text::CHECK_LOST.s(),
            Said::NoBroken => text::NO_BROKEN.s(),
            Said::BrokenChanged => text::BROKEN_CHANGED.s(),
            Said::ItemChanged => text::ITEM_CHANGED.s(),
            Said::Gone => text::GONE.s(),
            Said::ChangedDuringCheck => text::CHANGED_DURING_CHECK.s(),
            Said::Unknown(n) => {
                unknown = text::unknown_paths(n);
                unknown.as_str()
            }
        };
        log(&format!("settings: 全部移除 flow: {line:?}"));
        say(t);
    }

    /// The question the flow asks, or none, 取消 first (SAFE-404).
    fn show(&mut self, row: Option<&Confirm>) {
        let question = row.map(|c| match c {
            Confirm::Remove { key, name, .. } => Question::One { key: key.clone(), name: name.clone() },
            Confirm::Broken { keys, .. } => Question::Broken(keys.len()),
        });
        let shows = question.is_some();
        with_state(|st| st.question = question);
        if shows {
            // 取消 is the default (SAFE-404): the keyboard goes to it.
            super::focus_on(ID_CONFIRM_CANCEL);
        }
    }
}

/// Adds paths as user items (files dropped on the page, REQ-426), each a folder when it is one on disk.
pub fn add_paths(paths: Vec<String>) {
    if !shows() {
        log("settings: files dropped while the 应用与动作 page is not shown; nothing added");
        return;
    }
    if paths.is_empty() {
        return;
    }
    let items = paths.into_iter().map(|path| {
        let dir = std::fs::metadata(&path).is_ok_and(|m| m.is_dir());
        (path, dir)
    });
    add(items.collect());
}

/// What the window draws of the page.
pub struct Drawn {
    pub roster: Roster,
    pub items: Vec<Item>,
    pub sheet: Option<Sheet>,
}

/// The page: `recording` the slot whose keys are waited for, `said` why the last ones were refused.
pub fn drawn(recording: Option<Slot>, said: Option<&str>) -> Drawn {
    STATE.with(|st| {
        let st = st.borrow();
        let mut items = Vec::new();
        if let Some(row) = st.chosen() {
            detail(&st, row, recording, said, &mut items);
        }
        Drawn { roster: roster(&st), items, sheet: sheet(&st) }
    })
}

fn roster(st: &State) -> Roster {
    let mut lines = Vec::with_capacity(st.shown.len() + st.groups.len());
    for (group, rows) in &st.groups {
        let files = *group == Group::Broken && rows.iter().any(|&i| st.rows[i].lost_file());
        let button = files.then(|| kit::button(ID_REMOVE_BROKEN, text::REMOVE_BROKEN.s()));
        lines.push(RosterLine::Group(group.title().to_string(), button));
        lines.extend(rows.iter().map(|&i| RosterLine::Row(member(&st.rows[i], st.filter))));
    }
    let empty = match st.filter {
        _ if !st.query.text().trim().is_empty() => text::NO_MATCH,
        Filter::Bound => text::NO_HOTKEYS,
        _ => text::NO_ITEMS,
    };
    // While a question stands, what the flow says is in it.
    let status = if st.question.is_some() { "" } else { &st.status };
    Roster {
        id: ID_LIST,
        field: Some(st.query.wide(ID_QUERY, "", text::QUERY.s())),
        // Add.
        add: Some(kit::button(ID_ADD, "\u{E710}")),
        kinds: Some((ID_FILTER, FILTERS.iter().map(|f| f.title().to_string()).collect(), FILTERS.iter().position(|f| *f == st.filter).unwrap_or(0))),
        lines,
        selected: st.selected.as_ref().and_then(|id| st.shown.iter().position(|&i| st.rows[i].id == *id)),
        empty: empty.to_string(),
        said: if status.is_empty() { Vec::new() } else { vec![kit::note(status)] },
        // Tag.
        foot: Some(('\u{E8EC}', kit::button(ID_ALL_ALIASES, text::ALIASES_TITLE.s()))),
        open: st.open && st.selected.is_some(),
        back: kit::button(ID_BACK, text::TITLE.s()),
    }
}

/// One row of the column. Under 有快捷键 it says every hotkey it has; elsewhere the first and how many more.
fn member(row: &Row, filter: Filter) -> Member {
    let shown = if filter == Filter::Bound { 2 } else { 1 };
    let keys = |at: usize| row.hotkeys.get(at).filter(|_| at < shown).map(|k| command_hotkeys::keycaps(k)).unwrap_or_default();
    let off = !row.hotkeys.is_empty() && row.id.key().is_some_and(|k| command_hotkeys::unavailable(&k));
    let mut notes = Vec::new();
    notes.extend(off.then(|| text::HOTKEY_OFF.to_string()));
    notes.extend(Some(row.note()).filter(|n| !n.is_empty()));
    Member {
        icon: Some(row_icons::of_command(&row.id)),
        name: row.name.clone(),
        note: notes.join(text::JOIN),
        warns: row.broken || off || row.absent == Some(Absent::Gone),
        dim: row.disabled,
        pinned: row.pinned,
        keys: keys(0),
        under: keys(1),
        more: row.hotkeys.len().saturating_sub(shown),
    }
}

/// All there is to set for `row`.
fn detail(st: &State, row: &Row, recording: Option<Slot>, said: Option<&str>, out: &mut Vec<Item>) {
    out.push(Item::Hero(Hero { icon: Some(row_icons::of_command(&row.id)), name: row.name.clone(), line: row.category.title().to_string(), ..Hero::default() }));
    if row.broken {
        out.extend([Item::Gap, kit::text(text::MISSING_FILE.s()), kit::buttons([kit::button(ID_REMOVE, text::REMOVE.s())]), kit::note(text::MISSING_NOTE.s())]);
    }
    if let Some(absent) = row.absent {
        out.extend([Item::Gap, kit::text(absent.title()), kit::buttons([kit::button(ID_RETARGET, command_hotkeys::text::MENU_RETARGET.s())])]);
        out.extend((absent == Absent::Gone).then(|| kit::note(text::ABSENT_NOTE.s())));
    }
    out.push(Item::Gap);
    let binds = row.allows(Op::Bind);
    if binds || row.absent.is_some() {
        let lines = row.id.key().map(|k| command_hotkeys::lines_of(&k)).unwrap_or_default();
        let at = match recording {
            Some(Slot::Command(Binding::NEW)) => command_hotkeys::pending().filter(|p| Some(&p.key) == row.id.key().as_ref()).map(|_| lines.len()),
            Some(Slot::Command(b)) => lines.iter().position(|l| l.binding == b),
            _ => None,
        };
        out.push(Item::Tokens {
            id: ID_KEYS,
            label: text::HOTKEY.to_string(),
            tokens: lines.iter().map(|l| Token::Keys(command_hotkeys::keycaps(&crate::hotkeys::text(l.row.stored)))).collect(),
            entering: at.map(|at| (at, Entering::Keys(command_hotkeys::text::PRESS.to_string()))),
            button: (binds && at.is_none()).then(|| kit::button(ID_RECORD, if lines.is_empty() { text::RECORD.s() } else { text::RECORD_MORE.s() })),
        });
        out.push(kit::warn(said.unwrap_or_default()));
        out.push(kit::warn(&command_hotkeys::status_text()));
        out.extend(lines.iter().map(|l| kit::warn(&command_hotkeys::hotkey_line(l))));
        if !binds {
            // Nothing else can be set for what is not there.
            return;
        }
        out.push(kit::note(text::HOTKEY_NOTE.s()));
    }
    if row.allows(Op::Alias) {
        let at = match &st.typing {
            Typing::Nothing => None,
            Typing::New => Some(row.aliases.len()),
            Typing::Rename(old) => row.aliases.iter().position(|a| a == old),
        };
        out.push(Item::Tokens {
            id: ID_ALIASES,
            label: text::ALIAS.to_string(),
            tokens: row.aliases.iter().map(|a| Token::Word(a.clone())).collect(),
            entering: at.map(|at| (at, Entering::Word(Box::new(st.alias.item(ID_ALIAS_FIELD, ""))))),
            button: at.is_none().then(|| kit::button(ID_ALIAS_ADD, text::ADD_ALIAS.s())),
        });
        out.push(kit::warn(&st.alias_refused));
        out.push(kit::note(text::ALIAS_NOTE.s()));
    }
    out.push(Item::Gap);
    if row.allows(Op::Pin) {
        out.extend([kit::switch(ID_PIN, text::PIN.s(), row.pinned), kit::note(text::PIN_NOTE.s())]);
    }
    let disables = row.allows(Op::Disable);
    out.push(kit::switch_if(ID_DISABLE, text::ENABLED.s(), !row.disabled, disables));
    out.push(kit::warn(&st.refused));
    out.push(kit::note(if disables { text::ENABLE_NOTE.s() } else { text::NO_DISABLE_SETTINGS.s() }));
    if let Some(location) = &row.location {
        out.extend([Item::Gap, Item::Fact { label: text::LOCATION.to_string(), text: location.clone() }]);
    }
    if row.allows(Op::Remove) && !row.broken {
        out.extend([Item::Gap, kit::buttons([kit::button(ID_REMOVE, text::REMOVE.s())])]);
    }
}

fn sheet(st: &State) -> Option<Sheet> {
    if let Some(q) = &st.question {
        let (icon, title, ok) = match q {
            Question::One { key, name } => (row_icons::of(key), text::confirm_remove(name), text::CONFIRM_REMOVE),
            Question::Broken(n) => (ft_ui::centre::RowIcon::Glyph('\u{E74D}'), text::confirm_remove_broken(*n), text::REMOVE_ALL),
        };
        return Some(Sheet::Ask {
            picture: None,
            icon: Some(icon),
            title,
            note: String::new(),
            texts: vec![kit::text(text::REMOVE_NOTE.s()), kit::warn(&st.status)],
            buttons: vec![kit::button(ID_CONFIRM_CANCEL, text::CANCEL.s()), kit::strong_if(ID_CONFIRM_OK, ok.s(), true)],
        });
    }
    let pick = |id, title: &str, field, rows: Vec<PickRow>, selected, empty: &str, buttons| {
        Some(Sheet::Pick { id, title: title.to_string(), field, rows: std::rc::Rc::new(rows), selected, empty: empty.to_string(), said: st.over_said.clone(), buttons })
    };
    match st.over {
        Over::Nothing => command_hotkeys::sheet(),
        Over::Aliases => {
            let rows = st.aliases.iter().map(|a| PickRow { icon: Some(row_icons::of(&a.key)), name: a.alias.clone(), note: a.owner_line(), warns: a.lost, edits: a.owner.is_some(), removes: true }).collect();
            pick(ID_ALIAS_LIST, text::ALIASES_TITLE.s(), None, rows, None, text::NO_ALIASES.s(), vec![kit::button(ID_ALIAS_NEW, text::NEW_ALIAS.s()), kit::strong_if(ID_DONE, text::DONE.s(), true)])
        }
        Over::Entries => {
            let rows: Vec<PickRow> = st.found.iter().map(|&i| &st.rows[i]).map(|r| PickRow { icon: Some(row_icons::of_command(&r.id)), name: r.name.clone(), note: r.note(), warns: r.broken, ..PickRow::default() }).collect();
            let marked = (!rows.is_empty()).then_some(st.marked);
            pick(ID_ENTRIES, text::PICK_ENTRY.s(), Some(st.find.wide(ID_ENTRY_FIND, "", text::QUERY.s())), rows, marked, text::NO_MATCH.s(), vec![kit::button(ID_DONE, text::CANCEL.s())])
        }
    }
}

/// The column's row count, for tests.
#[doc(hidden)]
pub fn row_count() -> usize {
    STATE.with(|st| st.borrow().shown.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_actions_core::registry::{ContentKind, Named};
    use ft_launcher_core::catalog::{CatalogBuilder, RawItem, RawTarget, ScanOutcome, SourceId, SOURCES};
    use ft_launcher_core::search::SearchSet;
    use ft_launcher_core::user::UserData;
    use ft_prefs_core::commands::{alias_rows, rows, Inputs};

    const GONE: [&str; 2] = [r"C:\gone1.txt", r"C:\gone2.txt"];

    #[test]
    fn confirmed_paths_match_a_scan_in_live_order_with_repeated_keys() {
        let key = |i| EntryKey::new(format!("item|{i}"));
        let items: Vec<_> = (0..600)
            .map(|i| (key(i % 300), format!("path-{i}"), i < 300))
            .collect();
        for count in [0, 1, 5, 15, 16, 17, 256] {
            let keys: Vec<_> = (0..count).rev().map(|i| key(i / 2)).collect();
            let expected: Vec<_> = items
                .iter()
                .filter(|(k, _, _)| keys.contains(k))
                .map(|(k, path, _)| (k.clone(), path.clone()))
                .collect();
            assert_eq!(
                paths_to_check(items.clone(), &keys),
                expected,
                "{count} confirmed keys"
            );
        }
    }

    thread_local! {
        static USER: RefCell<UserData> = RefCell::new(UserData::default());
        static REVISION: Cell<u64> = const { Cell::new(0) };
        static PREFS: RefCell<ft_prefs_core::prefs::Prefs> = RefCell::new(Default::default());
    }

    /// Two applications, and the user's items with the files of [`GONE`] missing.
    fn entries(user: &UserData) -> SearchSet {
        let app = |name: &str| RawItem {
            source: SourceId::StartMenuUser,
            file: Some(format!(r"C:\Menu\{name}.lnk")),
            display_name: name.into(),
            target: RawTarget::File { path: format!(r"C:\Apps\{name}.exe"), arguments: String::new(), working_dir: String::new() },
        };
        let mut b = CatalogBuilder::new();
        for src in SOURCES {
            b.apply(src, ScanOutcome::Ok(if src == SourceId::StartMenuUser { vec![app("Alpha"), app("Bravo")] } else { Vec::new() }));
        }
        SearchSet::new(&b.build(), user, &GONE.map(EntryKey::for_user_item).into_iter().collect::<HashSet<_>>())
    }

    fn current() -> Option<CommandsNow> {
        USER.with(|u| {
            let user = u.borrow();
            let set = entries(&user);
            let (actions, prefs) = (Default::default(), PREFS.with(|p| p.borrow().clone()));
            let rows = rows(&Inputs { entries: &set, user: &user, actions: &actions, prefs: &prefs, runs: |_| true, scanned: true, hotkey_name: &crate::hotkeys::text });
            Some(CommandsNow { rows, aliases: alias_rows(&set, &user, true) })
        })
    }

    fn done(edit: CommandsEdit) -> CommandsDone {
        let line = USER.with(|u| {
            let mut u = u.borrow_mut();
            match edit {
                CommandsEdit::Pin(key, true) => {
                    u.pin(&key);
                    None
                }
                CommandsEdit::Add(paths) => {
                    paths.iter().for_each(|(p, dir)| {
                        u.add_user_item(p, *dir);
                    });
                    Some(text::added(paths.len(), 0))
                }
                CommandsEdit::Remove(keys) => {
                    keys.iter().for_each(|k| {
                        u.remove_user_item(k);
                    });
                    Some(text::removed(keys.len()))
                }
                CommandsEdit::AddAlias(_, a) if a.is_empty() => Some(text::ALIAS_EMPTY.to_string()),
                CommandsEdit::AddAlias(key, a) => {
                    u.add_alias(&key, &a);
                    Some(String::new())
                }
                CommandsEdit::RenameAlias { key, old, new } => {
                    let list = u.aliases.get_mut(&key).expect("its aliases");
                    list.iter_mut().filter(|a| **a == old).for_each(|a| a.clone_from(&new));
                    Some(String::new())
                }
                CommandsEdit::RemoveAlias(_, a) if a == "kept" => Some("not saved".to_string()),
                CommandsEdit::RemoveAlias(key, alias) => {
                    u.aliases.entry(key).or_default().retain(|a| *a != alias);
                    Some(String::new())
                }
                other => panic!("{other:?}"),
            }
        });
        REVISION.with(|r| r.set(r.get() + 1));
        CommandsDone { line, now: current() }
    }

    fn live() -> Option<UserItemsNow> {
        let items = USER.with(|u| u.borrow().user_items.iter().map(|i| (EntryKey::for_user_item(&i.path), i.path.clone(), GONE.contains(&i.path.as_str()))).collect());
        Some((REVISION.with(|r| r.get()), items))
    }

    fn page(items: &[&str]) {
        USER.with(|u| items.iter().for_each(|p| {
            u.borrow_mut().add_user_item(p, false);
        }));
        install(CommandsHooks { current, apply: done, live });
        enter();
    }

    fn did(e: Event) {
        assert!(event(&e), "{e:?}");
    }

    /// The names listed, with the one chosen.
    fn listed() -> (Vec<String>, String) {
        let d = drawn(None, None);
        let names: Vec<String> = d.roster.lines.iter().filter_map(|l| if let RosterLine::Row(m) = l { Some(m.name.clone()) } else { None }).collect();
        let chosen = d.roster.selected.map(|s| names[s].clone()).unwrap_or_default();
        (names, chosen)
    }

    fn labels(items: &[Item]) -> Vec<String> {
        items
            .iter()
            .filter_map(|i| match i {
                Item::Tokens { label, .. } | Item::Switch { label, .. } | Item::Fact { label, .. } => Some(label.clone()),
                Item::Buttons(b) => Some(b[0].label.clone()),
                _ => None,
            })
            .collect()
    }

    /// REQ-425: each kind of command shows only what can be set for it, on the page and in its menu alike.
    #[test]
    fn a_command_shows_what_it_allows() {
        page(&[r"C:\note.txt", GONE[0]]);
        let of = |key: Option<EntryKey>, name: &str| {
            match key {
                Some(key) => assert!(show(&key)),
                None => {
                    did(Event::Typed(ID_QUERY, name.into()));
                }
            }
            let menu: Vec<&str> = menu_of(&chosen().unwrap()).iter().map(|e| e.map_or("-", |(l, _)| l)).collect();
            assert_eq!(listed().1, name);
            (labels(&drawn(None, None).items), menu)
        };
        assert_eq!(of(Some(EntryKey::for_user_item(r"C:\note.txt")), "note.txt"), (vec!["快捷键".into(), "别名".into(), "固定".into(), "启用".into(), "位置".into(), "移除…".into()], vec!["固定", "录制快捷键…", "添加别名…", "-", "停用", "移除…"]));
        assert_eq!(of(Some(EntryKey::for_user_item(GONE[0])), "gone1.txt").0, ["移除…", "快捷键", "别名", "固定", "启用", "位置"]);
        assert_eq!(of(Some(EntryKey::for_named(Named::Lock)), "锁屏"), (vec!["快捷键".into(), "固定".into(), "启用".into()], vec!["固定", "录制快捷键…", "-", "停用"]));
        assert_eq!(of(Some(EntryKey::for_named(Named::Settings)), "FinalTools 设置").1, ["固定", "录制快捷键…"]);
        assert_eq!(of(None, "打开网址"), (vec!["启用".into()], vec!["停用"]));
        assert!(drawn(None, None).items.iter().any(|i| matches!(i, Item::Switch { id: ID_DISABLE, on: true, enabled: true, .. })));
        assert_eq!(chosen().unwrap().id, CommandId::Content(ContentKind::OpenUrl));
    }

    /// REQ-424: the first is chosen from the start; a text looked for chooses the first it finds, and what was chosen stays so
    /// when the text goes. Esc empties the box, and is the window's when it is empty.
    #[test]
    fn a_search_chooses_the_first_it_finds() {
        page(&[]);
        assert_eq!((listed().0[..2].to_vec(), listed().1), (vec!["Alpha".into(), "Bravo".into()], "Alpha".to_string()));
        did(Event::Typed(ID_QUERY, "brav".into()));
        assert_eq!(listed(), (vec!["Bravo".into()], "Bravo".into()));
        did(Event::Typed(ID_QUERY, "没有这个".into()));
        let d = drawn(None, None);
        assert_eq!((d.roster.empty.as_str(), d.roster.selected, d.items.len()), (text::NO_MATCH.s(), None, 0));
        did(Event::Typed(ID_QUERY, "brav".into()));
        did(Event::Escape(ID_QUERY));
        assert_eq!(listed().1, "Bravo");
        assert!(!event(&Event::Escape(ID_QUERY)));
        did(Event::Choose(ID_FILTER, 2));
        assert_eq!(drawn(None, None).roster.empty, text::NO_ITEMS, "nothing was added yet");
        // From elsewhere a command is shown whatever the column was narrowed to.
        assert!(show(&EntryKey::for_named(Named::Lock)));
        assert_eq!(listed().1, "锁屏");
        assert!(drawn(None, None).roster.open && !show(&EntryKey::new("lnk|gone")));
    }

    /// REQ-427: an alias that could not be deleted from the list of all of them stays in it, and why is said there.
    #[test]
    fn an_alias_not_deleted_says_why() {
        page(&[r"C:\a.txt"]);
        let key = EntryKey::for_user_item(r"C:\a.txt");
        for alias in ["gone", "kept"] {
            assert_eq!(apply(CommandsEdit::AddAlias(key.clone(), alias.into())), "");
        }
        let over = || if let Some(Sheet::Pick { rows, said, .. }) = drawn(None, None).sheet { (rows.iter().map(|r| r.name.clone()).collect::<Vec<_>>(), said) } else { panic!("no list") };
        did(Event::Click(ID_ALL_ALIASES));
        did(Event::Press(ID_ALIAS_LIST, 0));
        assert_eq!(over(), (vec!["kept".to_string()], String::new()));
        did(Event::Press(ID_ALIAS_LIST, 0));
        assert_eq!(over(), (vec!["kept".to_string()], "not saved".to_string()));
        did(Event::Click(ID_DONE));
        did(Event::Click(ID_ALL_ALIASES));
        assert_eq!(over().1, "");
    }

    /// The command shown goes while its menu is up, or while a hotkey is recorded for it: its neighbour, which has its place
    /// then, is left alone, and nothing is recorded any more.
    #[test]
    fn what_was_asked_of_a_command_that_went_is_not_done_to_another() {
        page(&[r"C:\a.txt", r"C:\b.txt"]);
        let (a, b) = (EntryKey::for_user_item(r"C:\a.txt"), EntryKey::for_user_item(r"C:\b.txt"));
        let waits = || drawn(Some(Slot::Command(Binding::NEW)), None).items.iter().any(|i| matches!(i, Item::Tokens { id: ID_KEYS, entering: Some(_), .. }));
        assert!(show(&a));
        did(Event::Click(ID_RECORD));
        assert!(waits());
        changed();
        assert!(waits(), "a refresh with the command still there");
        let of = chosen().unwrap().id;
        USER.with(|u| u.borrow_mut().remove_user_item(&a));
        take(current().unwrap());
        assert_eq!(chosen().unwrap().id.key(), Some(b.clone()));
        assert!(!waits(), "not drawn for another");
        changed();
        assert!(command_hotkeys::pending().is_none());
        menu_does(&of, ID_PIN);
        assert!(!chosen().unwrap().pinned);
        menu_does(&CommandId::Entry(b), ID_PIN);
        assert!(chosen().unwrap().pinned);
    }

    /// REQ-426, SAFE-404: a removal asks, 取消 first, and says what goes; no removes nothing; yes chooses the neighbour. All
    /// that are gone stand together with one button.
    #[test]
    fn a_removal_asks_and_the_next_one_is_chosen() {
        page(&[r"C:\a.txt", r"C:\b.txt", GONE[0], GONE[1]]);
        did(Event::Choose(ID_FILTER, 2));
        assert_eq!(listed(), (vec!["gone1.txt".into(), "gone2.txt".into(), "a.txt".into(), "b.txt".into()], "gone1.txt".into()));
        let RosterLine::Group(name, Some(all)) = &drawn(None, None).roster.lines[0] else { panic!("no group") };
        assert_eq!((name.as_str(), all.id), ("需要处理", ID_REMOVE_BROKEN));
        let asked = || if let Some(Sheet::Ask { title, buttons, .. }) = drawn(None, None).sheet { Some((title, buttons[0].id)) } else { None };
        for no in [Event::Click(ID_CONFIRM_CANCEL), Event::Escape(SHEET)] {
            did(Event::Press(ID_LIST, 2));
            assert_eq!(asked(), Some(("移除「a.txt」？".into(), ID_CONFIRM_CANCEL)));
            did(no);
            assert_eq!((asked(), listed().0.len()), (None, 4));
        }
        // A notice about a hotkey brings the page up while the question stands.
        did(Event::Press(ID_LIST, 2));
        show_hotkeys();
        did(Event::Choose(ID_FILTER, 2));
        assert_eq!((asked(), listed().0.len(), chosen().unwrap().name), (None, 4, "gone1.txt".into()));
        did(Event::Select(ID_LIST, 2));
        did(Event::Click(ID_REMOVE));
        did(Event::Click(ID_CONFIRM_OK));
        assert_eq!((asked(), listed()), (None, (vec!["gone1.txt".into(), "gone2.txt".into(), "b.txt".into()], "b.txt".into())));
        assert_eq!(drawn(None, None).roster.said, [kit::note(&text::removed(1))]);
        did(Event::Click(ID_REMOVE_BROKEN));
        assert_eq!(asked().map(|a| a.0), Some("移除 2 个找不到文件的条目？".into()));
        // What was added is chosen.
        did(Event::Dropped(vec![r"C:\new.txt".into()]));
        assert_eq!((asked(), listed().1), (None, "new.txt".into()));
    }

    /// REQ-427: an alias is typed in its place on the command it is for; a refusal is said and leaves what was typed.
    #[test]
    fn an_alias_is_typed_renamed_and_deleted() {
        page(&[]);
        let tokens = || {
            drawn(None, None).items.into_iter().find_map(|i| match i {
                Item::Tokens { id: ID_ALIASES, tokens, entering, button, .. } => Some((tokens.len(), entering.map(|(at, _)| at), button.is_some())),
                _ => None,
            })
        };
        did(Event::Click(ID_ALIAS_ADD));
        assert_eq!(tokens(), Some((0, Some(0), false)));
        did(Event::Enter(ID_ALIAS_FIELD));
        assert_eq!(tokens(), Some((0, Some(0), false)));
        assert!(drawn(None, None).items.contains(&kit::warn(text::ALIAS_EMPTY.s())));
        did(Event::Typed(ID_ALIAS_FIELD, "a".into()));
        did(Event::Enter(ID_ALIAS_FIELD));
        assert_eq!(tokens(), Some((1, None, true)));
        did(Event::Select(ID_ALIASES, 0));
        assert_eq!(tokens(), Some((1, Some(0), false)));
        did(Event::Escape(ID_ALIAS_FIELD));
        assert_eq!(tokens(), Some((1, None, true)));

        // The same from the list of all of them; one is added for an entry looked for there.
        let over = || if let Some(Sheet::Pick { id, rows, .. }) = drawn(None, None).sheet { Some((id, rows.iter().map(|r| r.name.clone()).collect::<Vec<_>>())) } else { None };
        did(Event::Click(ID_ALL_ALIASES));
        assert_eq!(over(), Some((ID_ALIAS_LIST, vec!["a".into()])));
        did(Event::Click(ID_ALIAS_NEW));
        did(Event::Typed(ID_ENTRY_FIND, "brav".into()));
        assert_eq!(over(), Some((ID_ENTRIES, vec!["Bravo".into()])));
        did(Event::Enter(ID_ENTRY_FIND));
        assert_eq!((over(), listed().1, tokens()), (None, "Bravo".into(), Some((0, Some(0), false))));
        did(Event::Typed(ID_ALIAS_FIELD, "b".into()));
        did(Event::Enter(ID_ALIAS_FIELD));
        did(Event::Click(ID_ALL_ALIASES));
        did(Event::Select(ID_ALIAS_LIST, 0));
        assert_eq!((over(), listed().1, tokens()), (None, "Alpha".into(), Some((1, Some(0), false))));
        did(Event::Typed(ID_ALIAS_FIELD, "c".into()));
        did(Event::Enter(ID_ALIAS_FIELD));
        assert_eq!(chosen().unwrap().aliases, ["c"]);
        did(Event::Click(ID_ALL_ALIASES));
        did(Event::Press(ID_ALIAS_LIST, 0));
        assert_eq!(over(), Some((ID_ALIAS_LIST, vec!["b".into()])));
        did(Event::Escape(SHEET));
        assert_eq!(over(), None);
        // What is typed belongs to the command it was begun on.
        did(Event::Click(ID_ALIAS_ADD));
        did(Event::Select(ID_LIST, 1));
        assert_eq!(tokens(), Some((1, None, true)));
    }

    /// Publishes the hotkeys of [`PREFS`] as the app does; the one for `off` is taken by another program.
    fn publish(off: Option<u16>) {
        use ft_prefs_core::table::{Row, Status, Why};
        let list = PREFS.with(|p| p.borrow().command_hotkeys.clone());
        let lines = command_hotkeys::tests::bindings(&list).into_iter().zip(list.iter()).map(|(binding, c)| {
            let status = if off == Some(c.hotkey.virtual_key) { Status::Unavailable(Why::Taken) } else { Status::Yielded };
            command_hotkeys::CommandLine { binding, row: Row { stored: c.hotkey, status }, target_key: c.target.key().clone(), target: String::new() }
        });
        command_hotkeys::set_shown(lines.collect());
        changed();
    }

    /// REQ-417, REQ-419: 有快捷键 lists every hotkey, those whose command is gone first; these can be given to another
    /// command, which is then shown, or deleted, and nothing else is offered. One hotkey of several is given away by its own
    /// menu. A hotkey not in force is marked in the column (REQ-416 ③).
    #[test]
    fn the_hotkeys_are_listed_and_given_to_another_command() {
        use ft_common::summon::Hotkey;
        use ft_prefs_core::prefs::{CommandHotkey, CommandHotkeys, CommandTarget};
        use command_hotkeys::{CommandDone, CommandEdit, CommandHooks};
        fn retargets(edit: CommandEdit) -> CommandDone {
            let CommandEdit::Retarget(b, key) = edit else { panic!("{edit:?}") };
            let list = PREFS.with(|p| p.borrow().command_hotkeys.clone());
            let at = command_hotkeys::tests::bindings(&list).iter().position(|x| *x == b).expect("the row");
            let list = list.iter().enumerate().map(|(i, c)| if i == at { CommandHotkey { target: CommandTarget::new(key.clone()).unwrap(), ..c.clone() } } else { c.clone() });
            let list = CommandHotkeys::new(list.collect()).unwrap();
            PREFS.with(|p| p.borrow_mut().command_hotkeys = list);
            publish(None);
            CommandDone::Done { said: String::new(), added: None }
        }
        let find = |_: &str| vec![Pick { key: EntryKey::for_named(Named::Lock), name: "锁屏".into(), kind: ft_launcher_core::session::TargetKind::Named }];
        command_hotkeys::install(CommandHooks { current: || None, find, apply: retargets, detach_input_method: false });
        page(&[]);
        show_hotkeys();
        assert_eq!((listed().0.len(), drawn(None, None).roster.empty), (0, text::NO_HOTKEYS.to_string()));
        let alpha = with_state(|st| st.rows.iter().find(|r| r.name == "Alpha").and_then(|r| r.id.key())).unwrap();
        let bind = |vk, target: &EntryKey| CommandHotkey { hotkey: Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: vk }, target: CommandTarget::new(target.clone()).unwrap() };
        let list = CommandHotkeys::new(vec![bind(0x41, &alpha), bind(0x42, &EntryKey::new("lnk|gone")), bind(0x43, &alpha)]).unwrap();
        PREFS.with(|p| p.borrow_mut().command_hotkeys = list);
        publish(Some(0x43));
        show_hotkeys();
        assert_eq!(listed(), (vec!["gone".into(), "Alpha".into()], "gone".into()));
        let d = drawn(None, None);
        assert!(matches!(&d.roster.lines[0], RosterLine::Group(name, None) if name == "需要处理"), "no file is lost");
        assert_eq!(labels(&d.items), ["换给其他应用或动作…", "快捷键"]);
        assert!(d.items.iter().any(|i| matches!(i, Item::Tokens { id: ID_KEYS, tokens, button: None, .. } if tokens.len() == 1)));
        assert_eq!(menu_of(&chosen().unwrap()).iter().map(|e| e.map_or("-", |(l, _)| l)).collect::<Vec<_>>(), ["换给其他应用或动作…"]);
        let row_of_alpha = || drawn(None, None).roster.lines.into_iter().find_map(|l| if let RosterLine::Row(m) = l { (m.name == "Alpha").then_some(m) } else { None }).unwrap();
        let m = row_of_alpha();
        assert!(m.warns && m.more == 0 && m.under == ["Ctrl", "Alt", "C"] && m.note.starts_with("快捷键不可用 · "), "{m:?}");
        did(Event::Choose(ID_FILTER, 0));
        let m = row_of_alpha();
        assert!(m.more == 1 && m.under.is_empty(), "{m:?}");

        assert!(show(&EntryKey::new("lnk|gone")));
        did(Event::Click(ID_RETARGET));
        assert!(matches!(drawn(None, None).sheet, Some(Sheet::Pick { id: command_hotkeys::ID_PICKS, .. })));
        // A notice about a hotkey brings the page up while a list is over it.
        show_hotkeys();
        assert!(drawn(None, None).sheet.is_none());
        with_state(|st| st.over = Over::Aliases);
        assert!(drawn(None, None).sheet.is_some());
        show_hotkeys();
        assert!(drawn(None, None).sheet.is_none());
        assert!(show(&EntryKey::new("lnk|gone")));
        did(Event::Click(ID_RETARGET));
        did(Event::Enter(command_hotkeys::ID_FIND));
        assert!(drawn(None, None).sheet.is_none());
        assert_eq!((listed().1, chosen().unwrap().hotkeys), ("锁屏".into(), vec!["Ctrl+Alt+B".into()]));
        assert!(!listed().0.contains(&"gone".into()));

        assert!(show(&alpha));
        let of_alpha = chosen_hotkeys();
        hotkey_menu_does(of_alpha[1].binding, Some(0));
        did(Event::Select(command_hotkeys::ID_PICKS, 0));
        assert_eq!((listed().1, chosen().unwrap().hotkeys), ("锁屏".into(), vec!["Ctrl+Alt+B".into(), "Ctrl+Alt+C".into()]));
        // The menu was up while the hotkey went to another command: nothing is done to it.
        hotkey_menu_does(of_alpha[0].binding, Some(0));
        assert!(drawn(None, None).sheet.is_none());
    }
}
