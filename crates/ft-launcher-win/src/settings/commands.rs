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
use ft_prefs_core::bulk::{Bulk, Decision, Found};
use ft_prefs_core::wrap::break_lines;
use ft_prefs_core::commands::{self, text, AliasRow, Category, CommandId, Op, Row, FILTERS};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    DrawTextW, GetDC, GetTextExtentExPointW, ReleaseDC, SelectObject, SetBkMode, SetTextColor, DT_CALCRECT, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, HFONT, HGDIOBJ, TRANSPARENT,
};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_SELECTED};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, PostMessageW, SendMessageW, SetWindowPos, ShowWindow, BN_CLICKED, BN_DOUBLECLICKED, EN_CHANGE, ES_AUTOHSCROLL, LBN_SELCHANGE,
    LBS_HASSTRINGS, LBS_NOINTEGRALHEIGHT, LBS_NOTIFY, LBS_OWNERDRAWFIXED, LB_ADDSTRING, LB_GETCOUNT, LB_RESETCONTENT, SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE,
    SW_SHOW, WINDOW_STYLE, WM_APP, WM_GETFONT, WM_SETREDRAW, WS_GROUP, WS_TABSTOP, WS_VSCROLL,
};

use super::controls;
use super::launcher::Role;
use super::layout::{scale as s, ITEM_GAP_DIP};
use crate::theme::Palette;
use crate::util::log;

const ID_QUERY_LABEL: u16 = 200;
const ID_QUERY: u16 = 201;
const ID_FILTER: u16 = 202;
const ID_LIST: u16 = 203;
const ID_PIN: u16 = 204;
const ID_DISABLE: u16 = 205;
const ID_REMOVE: u16 = 206;
const ID_ADD_FILE: u16 = 207;
const ID_ADD_FOLDER: u16 = 208;
const ID_REMOVE_BROKEN: u16 = 209;
const ID_STATUS: u16 = 210;
const ID_CONFIRM_TEXT: u16 = 211;
const ID_CONFIRM_CANCEL: u16 = 212;
const ID_CONFIRM_OK: u16 = 213;
const ID_ALIAS_LABEL: u16 = 214;
const ID_ALIAS_LIST: u16 = 215;
const ID_ALIAS_FIELD: u16 = 216;
const ID_ALIAS_ADD: u16 = 217;
const ID_ALIAS_RENAME: u16 = 218;
const ID_ALIAS_DELETE: u16 = 219;
const ID_ALIAS_STATUS: u16 = 220;
const ID_DETAILS: u16 = 221;
/// PR 8: 绑定快捷键 (REQ-425).
const ID_BIND: u16 = 222;

/// Posted to the page host when the check that 全部移除 starts has its answer.
pub const WM_COMMANDS_CHECKED: u32 = WM_APP + 22;

const LABEL_DIP: i32 = 20;
const FIELD_DIP: i32 = 24;
const FILTER_WIDTH_DIP: i32 = 120;
const CHOICE_ROW_DIP: i32 = 24;
/// Two lines of the page's font (20 DIP each) and a margin.
const ROW_DIP: i32 = 44;
const LIST_ROWS: i32 = 8;
const ALIAS_ROWS: i32 = 6;
const BUTTON_DIP: i32 = 28;
const BUTTON_GAP_DIP: i32 = 8;
/// The least height of a status line: one line of the page's font. A longer text gets the height it is measured to
/// need at the page's width (see [`wrap`]).
const STATUS_DIP: i32 = 20;
/// An em of the page's font, and the padding of a button on each side.
const EM_DIP: i32 = 15;
const BUTTON_PAD_DIP: i32 = 12;
const PAD_DIP: i32 = 8;

/// What the page shows: every command, and every alias with its entry.
#[derive(Clone, Debug, Default)]
pub struct CommandsNow {
    pub rows: Vec<Row>,
    pub aliases: Vec<AliasRow>,
    /// Every user item's key and path, for the check 全部移除 makes before it removes anything.
    pub user_items: Vec<(EntryKey, String)>,
}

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
}

/// What the confirm row will do.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Confirm {
    Remove(EntryKey, String),
    /// The failed items, and the generation of the user items when the row opened.
    Broken(Vec<EntryKey>, u64),
}

#[derive(Default)]
struct State {
    rows: Vec<Row>,
    /// The rows listed, by index into `rows`.
    shown: Vec<usize>,
    aliases: Vec<AliasRow>,
    filter: Option<Category>,
    query: String,
    confirm: Option<Confirm>,
    user_items: Vec<(EntryKey, String)>,
    /// The texts of the wrapped labels as written, by [`Line`]; the labels hold them wrapped to the page's width.
    lines: [String; 4],
    /// The one check 全部移除 may have pending, and what its answer allows.
    bulk: Bulk,
    /// Bumped at every change to the user items or to their 已失效 marks the page sees (an add, a removal, the same
    /// path added again, a check that changes a mark): a pending check's answer counts only at the generation it
    /// started at (B2).
    generation: u64,
    /// The user items and their marks at the last refresh, which the generation is bumped from.
    fingerprint: Vec<(EntryKey, String, bool)>,
}

/// The labels the page wraps itself: a static control truncates a word longer than its width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Status = 0,
    Confirm = 1,
    AliasStatus = 2,
    Details = 3,
}

/// One answer of the check before 全部移除: its ticket, and what it found for each item.
type Checked = (u64, Vec<(EntryKey, Found)>);

thread_local! {
    static HOOKS: Cell<Option<CommandsHooks>> = const { Cell::new(None) };
    static STATE: RefCell<State> = RefCell::new(State::default());
    static MATCHER: RefCell<Option<Matcher>> = const { RefCell::new(None) };
    /// The page shown now, if it is this one.
    static PAGE: Cell<Option<Page>> = const { Cell::new(None) };
    /// Where the check's thread sends its answer; dropped with the page, so a late answer goes nowhere.
    static CHECKED: RefCell<Option<mpsc::Receiver<Checked>>> = const { RefCell::new(None) };
}

/// Lets go of everything the page holds: the rows, the names indexed for the search, the aliases, the confirm row, a
/// check it waits for and the matcher's scratch. Called when the page goes and when the window is destroyed, before
/// anything could refresh it; from then on a refresh finds no page and does nothing.
pub fn dispose() {
    PAGE.with(|p| p.set(None));
    STATE.with(|st| *st.borrow_mut() = State::default());
    MATCHER.with(|m| *m.borrow_mut() = None);
    CHECKED.with(|c| *c.borrow_mut() = None);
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

/// What a notification on the page asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandsSaid {
    Nothing,
    Query,
    Filter,
    Selected,
    AliasSelected,
    Click(u16),
}

/// The page's controls, in tab order after the page list.
#[derive(Clone, Copy, Debug)]
pub struct Page {
    pub query_label: HWND,
    pub query: HWND,
    pub filter: HWND,
    pub list: HWND,
    /// The selected row whole, wrapped (REQ-424): what the two lines of a row may cut.
    pub details: HWND,
    pub pin: HWND,
    pub disable: HWND,
    /// PR 8: 绑定快捷键 (REQ-425), offered for every row but a content action.
    pub bind: HWND,
    pub remove: HWND,
    pub add_file: HWND,
    pub add_folder: HWND,
    pub remove_broken: HWND,
    pub status: HWND,
    pub confirm_text: HWND,
    pub confirm_cancel: HWND,
    pub confirm_ok: HWND,
    pub alias_label: HWND,
    pub alias_list: HWND,
    pub alias_field: HWND,
    pub alias_add: HWND,
    pub alias_rename: HWND,
    pub alias_delete: HWND,
    pub alias_status: HWND,
}

fn list_box(host: HWND, id: u16) -> Option<HWND> {
    let style = WS_TABSTOP | WS_GROUP | WS_VSCROLL | WINDOW_STYLE((LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32);
    controls::child(host, w!("LISTBOX"), "", style, id)
}

fn field(host: HWND, id: u16) -> Option<HWND> {
    controls::child(host, w!("EDIT"), "", WS_TABSTOP | WS_GROUP | WINDOW_STYLE(ES_AUTOHSCROLL as u32), id)
}

impl Page {
    /// Creates the page in `host`, showing the values the app gives now, and takes dropped files there.
    pub fn create(host: HWND) -> Option<Page> {
        let now = hooks().and_then(|h| (h.current)())?;
        let mut made: Vec<HWND> = Vec::new();
        let mut add = |h: Option<HWND>| -> Option<HWND> {
            let h = h?;
            made.push(h);
            Some(h)
        };
        let filters: Vec<&str> = FILTERS.iter().map(|f| commands::filter_title(*f)).collect();
        let build = |add: &mut dyn FnMut(Option<HWND>) -> Option<HWND>| -> Option<Page> {
            Some(Page {
                query_label: add(controls::label(host, text::QUERY, ID_QUERY_LABEL))?,
                query: add(field(host, ID_QUERY))?,
                filter: add(controls::choice_list(host, &filters, ID_FILTER))?,
                list: add(list_box(host, ID_LIST))?,
                details: add(controls::label(host, "", ID_DETAILS))?,
                pin: add(controls::push_button(host, text::PIN, ID_PIN))?,
                disable: add(controls::push_button(host, text::DISABLE, ID_DISABLE))?,
                bind: add(controls::push_button(host, text::BIND, ID_BIND))?,
                remove: add(controls::push_button(host, text::REMOVE, ID_REMOVE))?,
                add_file: add(controls::push_button(host, text::ADD_FILE, ID_ADD_FILE))?,
                add_folder: add(controls::push_button(host, text::ADD_FOLDER, ID_ADD_FOLDER))?,
                remove_broken: add(controls::push_button(host, text::REMOVE_BROKEN, ID_REMOVE_BROKEN))?,
                status: add(controls::label(host, "", ID_STATUS))?,
                confirm_text: add(controls::label(host, "", ID_CONFIRM_TEXT))?,
                confirm_cancel: add(controls::push_button(host, text::CANCEL, ID_CONFIRM_CANCEL))?,
                confirm_ok: add(controls::push_button(host, text::REMOVE, ID_CONFIRM_OK))?,
                alias_label: add(controls::label(host, text::ALIASES_TITLE, ID_ALIAS_LABEL))?,
                alias_list: add(list_box(host, ID_ALIAS_LIST))?,
                alias_field: add(field(host, ID_ALIAS_FIELD))?,
                alias_add: add(controls::push_button(host, text::ADD_ALIAS, ID_ALIAS_ADD))?,
                alias_rename: add(controls::push_button(host, text::RENAME_ALIAS, ID_ALIAS_RENAME))?,
                alias_delete: add(controls::push_button(host, text::DELETE_ALIAS, ID_ALIAS_DELETE))?,
                alias_status: add(controls::label(host, "", ID_ALIAS_STATUS))?,
            })
        };
        let Some(page) = build(&mut add) else {
            destroy_all(&made);
            return None;
        };
        STATE.with(|st| *st.borrow_mut() = State::default());
        controls::select_row(page.filter, Some(0));
        page.confirm_visible(false);
        // Filled before it is the page shown: until the window holds it, a layout would place the page before it.
        page.take(now, None, None);
        PAGE.with(|p| p.set(Some(page)));
        // SAFETY: our own page host takes dropped files while this page shows (REQ-426).
        unsafe { DragAcceptFiles(host, true) };
        Some(page)
    }

    pub fn all(&self) -> [HWND; 23] {
        [
            self.query_label,
            self.query,
            self.filter,
            self.list,
            self.details,
            self.pin,
            self.disable,
            self.bind,
            self.remove,
            self.add_file,
            self.add_folder,
            self.remove_broken,
            self.status,
            self.confirm_text,
            self.confirm_cancel,
            self.confirm_ok,
            self.alias_label,
            self.alias_list,
            self.alias_field,
            self.alias_add,
            self.alias_rename,
            self.alias_delete,
            self.alias_status,
        ]
    }

    /// The controls whose frame the page host paints.
    pub fn framed(&self) -> [HWND; 5] {
        [self.query, self.filter, self.list, self.alias_list, self.alias_field]
    }

    pub fn buttons(&self) -> [HWND; 12] {
        [
            self.pin,
            self.disable,
            self.bind,
            self.remove,
            self.add_file,
            self.add_folder,
            self.remove_broken,
            self.confirm_cancel,
            self.confirm_ok,
            self.alias_add,
            self.alias_rename,
            self.alias_delete,
        ]
    }

    pub fn is_button(&self, h: HWND) -> bool {
        self.buttons().contains(&h)
    }

    pub fn set_font(&self, font: HFONT, dpi: u32) {
        for c in self.all() {
            controls::set_font(c, font);
        }
        controls::set_row_height(self.list, s(ROW_DIP, dpi));
        controls::set_row_height(self.filter, s(CHOICE_ROW_DIP, dpi));
        controls::set_row_height(self.alias_list, s(CHOICE_ROW_DIP, dpi));
    }

    /// Places the controls in a page `width` wide, scrolled down by `scroll`, top to bottom: 查找 with the category
    /// list beside it (under it when the page is narrow), the overview, its buttons (wrapping), the status line, the
    /// confirm row while it shows, then the alias block. Returns the content's height.
    pub fn layout(&self, dpi: u32, width: i32, scroll: i32) -> i32 {
        let gap = s(ITEM_GAP_DIP, dpi);
        let width = width.max(s(160, dpi));
        let mut y = 0;
        let at = |h: HWND, x: i32, y: i32, w: i32, ht: i32| place(h, RECT { left: x, top: y - scroll, right: x + w, bottom: y - scroll + ht });
        // Lists and fields get a frame one pixel outside, so they sit one pixel in.
        let framed = |h: HWND, x: i32, y: i32, w: i32, ht: i32| at(h, x + 1, y + 1, w - 2, ht - 2);
        let filter_w = s(FILTER_WIDTH_DIP, dpi);
        let filter_h = s(CHOICE_ROW_DIP, dpi) * FILTERS.len() as i32 + 2;
        let label_h = s(LABEL_DIP, dpi);
        let field_h = s(FIELD_DIP, dpi);
        if width >= filter_w * 3 {
            let left_w = width - filter_w - gap * 2;
            at(self.query_label, 0, y, left_w, label_h);
            framed(self.query, 0, y + label_h + gap, left_w, field_h);
            framed(self.filter, width - filter_w, y, filter_w, filter_h);
            y += filter_h.max(label_h + gap + field_h) + gap * 2;
        } else {
            at(self.query_label, 0, y, width, label_h);
            y += label_h + gap;
            framed(self.query, 0, y, width, field_h);
            y += field_h + gap * 2;
            framed(self.filter, 0, y, filter_w.min(width), filter_h);
            y += filter_h + gap * 2;
        }
        let list_h = s(ROW_DIP, dpi) * LIST_ROWS + 2;
        framed(self.list, 0, y, width, list_h);
        y += list_h + gap * 2;
        // Each wrapped label gets the height its text is measured to need at this width.
        let one_line = s(STATUS_DIP, dpi);
        let details_h = self.wrap_line(Line::Details, width);
        at(self.details, 0, y, width, details_h);
        if details_h > 0 {
            y += details_h + gap * 2;
        }
        y = flow_buttons(&[self.pin, self.disable, self.bind, self.remove, self.add_file, self.add_folder, self.remove_broken], y, width, dpi, scroll);
        let status_h = self.wrap_line(Line::Status, width).max(one_line);
        at(self.status, 0, y, width, status_h);
        y += status_h + gap;
        let confirm_h = self.wrap_line(Line::Confirm, width).max(one_line);
        if STATE.with(|st| st.borrow().confirm.is_some()) {
            at(self.confirm_text, 0, y, width, confirm_h);
            y += confirm_h + gap;
            y = flow_buttons(&[self.confirm_cancel, self.confirm_ok], y, width, dpi, scroll);
        }
        y += gap * 2;
        at(self.alias_label, 0, y, width, label_h);
        y += label_h + gap;
        let alias_h = s(CHOICE_ROW_DIP, dpi) * ALIAS_ROWS + 2;
        framed(self.alias_list, 0, y, width, alias_h);
        y += alias_h + gap * 2;
        framed(self.alias_field, 0, y, width, field_h);
        y += field_h + gap * 2;
        y = flow_buttons(&[self.alias_add, self.alias_rename, self.alias_delete], y, width, dpi, scroll);
        let alias_status_h = self.wrap_line(Line::AliasStatus, width).max(one_line);
        at(self.alias_status, 0, y, width, alias_status_h);
        y + alias_status_h
    }

    fn label_of(&self, line: Line) -> HWND {
        match line {
            Line::Status => self.status,
            Line::Confirm => self.confirm_text,
            Line::AliasStatus => self.alias_status,
            Line::Details => self.details,
        }
    }

    /// Puts `line`'s text in its label wrapped to `width` pixels and gives the height it takes.
    fn wrap_line(&self, line: Line, width: i32) -> i32 {
        let h = self.label_of(line);
        let text = STATE.with(|st| st.borrow().lines[line as usize].clone());
        let (wrapped, height) = wrap(h, &text, width);
        if controls::label_text(h) != wrapped {
            controls::set_label(h, &wrapped);
        }
        height
    }

    /// Sets `line`'s text; the layout wraps it and gives it the height it needs.
    fn set_line(&self, line: Line, t: &str) {
        let changed = STATE.with(|st| {
            let mut st = st.borrow_mut();
            let changed = st.lines[line as usize] != t;
            st.lines[line as usize] = t.to_string();
            changed
        });
        // Only the page the window holds is laid out; while it is being made the window lays it out once it holds it.
        if changed && page().is_some() {
            super::relayout();
        }
    }

    pub fn command(&self, id: u16, code: u32) -> CommandsSaid {
        match (id, code) {
            (ID_QUERY, EN_CHANGE) => CommandsSaid::Query,
            (ID_FILTER, LBN_SELCHANGE) => CommandsSaid::Filter,
            (ID_LIST, LBN_SELCHANGE) => CommandsSaid::Selected,
            (ID_ALIAS_LIST, LBN_SELCHANGE) => CommandsSaid::AliasSelected,
            (ID_PIN..=ID_REMOVE_BROKEN | ID_CONFIRM_CANCEL | ID_CONFIRM_OK | ID_ALIAS_ADD..=ID_ALIAS_DELETE | ID_BIND, BN_CLICKED | BN_DOUBLECLICKED) => {
                CommandsSaid::Click(id)
            }
            _ => CommandsSaid::Nothing,
        }
    }

    /// Whether `id` is one of this page's controls.
    pub fn owns(id: u16) -> bool {
        (ID_QUERY_LABEL..=ID_BIND).contains(&id)
    }

    pub fn role(&self, h: HWND) -> Role {
        if h == self.status || h == self.alias_status || h == self.confirm_text {
            Role::Warning
        } else {
            Role::Text
        }
    }

    pub fn first_focus(&self) -> HWND {
        self.query
    }

    pub fn destroy(&self) {
        dispose();
        if let Some(host) = self.host() {
            // SAFETY: our own page host stops taking dropped files with the page.
            unsafe { DragAcceptFiles(host, false) };
        }
        destroy_all(&self.all());
    }

    fn host(&self) -> Option<HWND> {
        // SAFETY: a plain query of our own control's parent.
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetParent(self.query).ok() }
    }

    /// Takes `now`, keeping the query, the category and the selection where they still are; `status` and
    /// `alias_status`, when given, replace the lines.
    fn take(&self, now: CommandsNow, status: Option<&str>, alias_status: Option<&str>) {
        let selected = self.selected_id();
        let alias = self.selected_alias();
        let (shown, lines, alias_lines, gone) = STATE.with(|st| {
            let mut st = st.borrow_mut();
            st.rows = now.rows;
            st.aliases = now.aliases;
            st.user_items = now.user_items;
            // Any change to the user items or their marks is a new generation: a pending check's answer then counts
            // for nothing (B2). Each edit of the page and of the input window refreshes the page, so a removal and the
            // same path added again are two refreshes and two generations.
            let fingerprint: Vec<(EntryKey, String, bool)> = st
                .user_items
                .iter()
                .map(|(k, path)| (k.clone(), path.clone(), st.rows.iter().any(|r| r.id == CommandId::Entry(k.clone()) && r.broken)))
                .collect();
            if fingerprint != st.fingerprint {
                st.fingerprint = fingerprint;
                st.generation += 1;
            }
            let shown = MATCHER.with(|m| {
                let mut m = m.borrow_mut();
                let m = m.get_or_insert_with(Matcher::new);
                commands::filter(&st.rows, st.filter, &st.query, m)
            });
            st.shown = shown.clone();
            let lines: Vec<String> = shown.iter().map(|&i| format!("{}　{}", st.rows[i].line1(), st.rows[i].line2())).collect();
            let alias_lines: Vec<String> = st.aliases.iter().map(AliasRow::line).collect();
            // A confirm row whose item is gone closes; a 全部移除 row opened at an older generation asks again with the
            // items failed now, or closes when none is.
            let generation = st.generation;
            let ask = match &st.confirm {
                Some(Confirm::Remove(k, _)) if !st.rows.iter().any(|r| r.id == CommandId::Entry(k.clone())) => Some(None),
                Some(Confirm::Broken(_, at)) if *at != generation => {
                    let now = commands::broken_items(&st.rows);
                    Some((!now.is_empty()).then_some(Confirm::Broken(now, generation)))
                }
                _ => None,
            };
            (shown, lines, alias_lines, ask)
        });
        fill(self.list, &lines);
        fill(self.alias_list, &alias_lines);
        let row = selected.and_then(|id| STATE.with(|st| {
            let st = st.borrow();
            shown.iter().position(|&i| st.rows[i].id == id)
        }));
        controls::select_row(self.list, row);
        let alias_row = alias.and_then(|(k, a)| STATE.with(|st| st.borrow().aliases.iter().position(|r| r.key == k && r.alias == a)));
        controls::select_row(self.alias_list, alias_row);
        self.label_buttons();
        if let Some(t) = status {
            self.say(t);
        }
        if let Some(t) = alias_status {
            self.say_alias(t);
        }
        match gone {
            Some(Some(again)) => {
                self.say(text::BROKEN_CHANGED);
                self.show_confirm(Some(again));
            }
            Some(None) => {
                if STATE.with(|st| matches!(st.borrow().confirm, Some(Confirm::Broken(..)))) {
                    self.say(text::NO_BROKEN);
                }
                self.show_confirm(None);
            }
            None => {}
        }
    }

    /// The row selected in the overview.
    fn selected_row(&self) -> Option<Row> {
        let n = controls::selected_row(self.list)?;
        STATE.with(|st| {
            let st = st.borrow();
            st.shown.get(n).map(|&i| st.rows[i].clone())
        })
    }

    fn selected_id(&self) -> Option<CommandId> {
        self.selected_row().map(|r| r.id)
    }

    fn selected_alias(&self) -> Option<(EntryKey, String)> {
        let n = controls::selected_row(self.alias_list)?;
        STATE.with(|st| st.borrow().aliases.get(n).map(|a| (a.key.clone(), a.alias.clone())))
    }

    /// 固定 / 取消固定 and 停用 / 启用 follow the selected row.
    fn label_buttons(&self) {
        let row = self.selected_row();
        let pin = if row.as_ref().is_some_and(|r| r.pinned) { text::UNPIN } else { text::PIN };
        let disable = if row.as_ref().is_some_and(|r| r.disabled) { text::ENABLE } else { text::DISABLE };
        for (h, t) in [(self.pin, pin), (self.disable, disable)] {
            if crate::dialogs::text_of(h) != t {
                controls::set_own_text(h, t);
            }
        }
        // PR 8: 绑定快捷键 is offered only for a row that can be a command hotkey's target (REQ-425).
        let bindable = row.as_ref().is_none_or(|r| r.allows(Op::Bind).is_ok());
        // SAFETY: enabling or disabling our own control.
        unsafe {
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(self.bind, bindable);
        }
        self.set_line(Line::Details, &row.map(|r| r.details()).unwrap_or_default());
    }

    /// Shows the confirm row for `c`, or hides it; the focus goes to 取消 when it shows.
    fn show_confirm(&self, c: Option<Confirm>) {
        let shows = c.is_some();
        if let Some(c) = &c {
            let (question, ok) = match c {
                Confirm::Remove(_, name) => (text::confirm_remove(name), text::REMOVE),
                Confirm::Broken(keys, _) => (text::confirm_remove_broken(keys.len()), text::REMOVE_ALL),
            };
            STATE.with(|st| st.borrow_mut().lines[Line::Confirm as usize] = question);
            controls::set_own_text(self.confirm_ok, ok);
        }
        STATE.with(|st| st.borrow_mut().confirm = c);
        self.confirm_visible(shows);
        super::relayout();
        if shows {
            // SAFETY: focusing our own control: 取消 is the default (SAFE-404).
            unsafe {
                let _ = SetFocus(Some(self.confirm_cancel));
            }
            super::reveal(&[self.confirm_text, self.confirm_cancel, self.confirm_ok]);
        }
    }

    fn confirm_visible(&self, shows: bool) {
        let cmd = if shows { SW_SHOW } else { SW_HIDE };
        // SAFETY: showing or hiding our own controls.
        unsafe {
            for h in [self.confirm_text, self.confirm_cancel, self.confirm_ok] {
                let _ = ShowWindow(h, cmd);
            }
        }
    }

    fn say(&self, t: &str) {
        self.set_line(Line::Status, t);
    }

    fn say_alias(&self, t: &str) {
        self.set_line(Line::AliasStatus, t);
    }
}

/// `text` broken into lines that each fit `width` pixels in `h`'s font, joined by CR-LF, with the height they take. A
/// static control breaks lines only between words and cuts a word longer than its width ("Words that are longer than
/// the width of the control are truncated", SS_LEFT), so the lines are made by [`break_lines`] (never inside a
/// surrogate pair, always progressing) from `GetTextExtentExPointW`'s fit, and joined by CR-LF ("A carriage
/// return-line feed sequence also breaks the line", DT_WORDBREAK). A measurement that fails keeps its line whole. The
/// height is DrawTextW's own for the joined text (DT_CALCRECT), or, if that fails, the lines at the measured line
/// height. Empty text takes no height.
fn wrap(h: HWND, text: &str, width: i32) -> (String, i32) {
    if text.is_empty() || width <= 0 {
        return (text.to_string(), 0);
    }
    // SAFETY: a device context of our own control, released below; the font is the control's own, selected back; each
    // measured slice outlives its call.
    unsafe {
        let dc = GetDC(Some(h));
        if dc.is_invalid() {
            return (text.to_string(), 0);
        }
        let font = HGDIOBJ(SendMessageW(h, WM_GETFONT, None, None).0 as *mut _);
        let old = (!font.is_invalid()).then(|| SelectObject(dc, font));
        let mut line_h = 0;
        let lines = break_lines(text, |units| {
            let mut fit = 0i32;
            let mut size = SIZE::default();
            let len = i32::try_from(units.len()).ok()?;
            GetTextExtentExPointW(dc, windows::core::PCWSTR(units.as_ptr()), len, width, Some(&mut fit), None, &mut size).ok().ok()?;
            line_h = line_h.max(size.cy);
            usize::try_from(fit).ok()
        });
        let joined = lines.join("\r\n");
        let mut wide: Vec<u16> = joined.encode_utf16().collect();
        let mut r = RECT { left: 0, top: 0, right: width, bottom: 0 };
        let drawn = DrawTextW(dc, &mut wide, &mut r, DT_LEFT | DT_WORDBREAK | DT_NOPREFIX | DT_CALCRECT);
        if let Some(o) = old {
            SelectObject(dc, o);
        }
        ReleaseDC(Some(h), dc);
        let height = if drawn > 0 { r.bottom - r.top } else { line_h * lines.len() as i32 };
        (joined, height)
    }
}

/// Buttons left to right, each as wide as its text, wrapping to a new line when the page is too narrow. Returns the
/// top of what follows.
fn flow_buttons(buttons: &[HWND], top: i32, width: i32, dpi: u32, scroll: i32) -> i32 {
    let (gap, h) = (s(BUTTON_GAP_DIP, dpi), s(BUTTON_DIP, dpi));
    let (mut x, mut y) = (0, top);
    for b in buttons {
        let chars = crate::dialogs::text_of(*b).chars().count().max(4) as i32;
        let w = s(chars * EM_DIP + BUTTON_PAD_DIP * 2, dpi).min(width);
        if x > 0 && x + w > width {
            x = 0;
            y += h + gap;
        }
        place(*b, RECT { left: x, top: y - scroll, right: x + w, bottom: y - scroll + h });
        x += w + gap;
    }
    y + h + s(ITEM_GAP_DIP, dpi)
}

fn fill(list: HWND, lines: &[String]) {
    // SAFETY: messages to our own list; each string is copied during its call.
    unsafe {
        SendMessageW(list, WM_SETREDRAW, Some(WPARAM(0)), None);
        SendMessageW(list, LB_RESETCONTENT, None, None);
        for l in lines {
            let t = windows::core::HSTRING::from(l.as_str());
            SendMessageW(list, LB_ADDSTRING, None, Some(LPARAM(t.as_ptr() as isize)));
        }
        SendMessageW(list, WM_SETREDRAW, Some(WPARAM(1)), None);
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(list), None, true);
    }
}

/// The page shown now, if it is this one.
fn page() -> Option<Page> {
    PAGE.with(|p| p.get())
}

/// The 查找 field while the page shows, for the window's `settings_focus` line (test builds).
#[cfg(feature = "desktop-tests")]
pub fn query_field() -> HWND {
    page().map_or(HWND::default(), |p| p.query)
}

/// The app's values changed (the catalog, the user data, a settings file): the page shows them, if it is shown.
pub fn changed() {
    drain();
    let Some(p) = page() else { return };
    let Some(now) = hooks().and_then(|h| (h.current)()) else { return };
    p.take(now, None, None);
}

fn apply(p: &Page, edit: CommandsEdit, alias: bool) {
    let Some(h) = hooks() else { return };
    let done = (h.apply)(edit);
    // The page may have gone while the hub ran.
    if page().is_none() {
        return;
    }
    let line = done.line.as_deref();
    match done.now {
        Some(now) if alias => p.take(now, None, Some(line.unwrap_or(""))),
        Some(now) => p.take(now, Some(line.unwrap_or("")), None),
        None => {
            if alias {
                p.say_alias(line.unwrap_or(super::general::text::NOT_SAVED));
            } else {
                p.say(line.unwrap_or(super::general::text::NOT_SAVED));
            }
        }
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

/// What the page does with a notification.
pub fn command(said: CommandsSaid) {
    drain();
    let Some(p) = page() else { return };
    match said {
        CommandsSaid::Nothing => {}
        CommandsSaid::Query | CommandsSaid::Filter => {
            let query = crate::dialogs::text_of(p.query);
            let filter = controls::selected_row(p.filter).and_then(|r| FILTERS.get(r).copied()).flatten();
            STATE.with(|st| {
                let mut st = st.borrow_mut();
                st.query = query;
                st.filter = filter;
            });
            changed();
        }
        CommandsSaid::Selected => {
            p.label_buttons();
            if STATE.with(|st| st.borrow().confirm.is_some()) {
                p.show_confirm(None);
            }
        }
        CommandsSaid::AliasSelected => {
            if let Some((_, a)) = p.selected_alias() {
                controls::set_own_text(p.alias_field, &a);
            }
        }
        CommandsSaid::Click(id) => click(&p, id),
    }
}

/// A click on the page `_shown`; the page is read again after the drain, which may have changed it.
fn click(_shown: &Page, id: u16) {
    // A check's answer that came without its wake is taken first (B3). If that changed the confirm row, a click on the
    // row's buttons was for a row that is gone, and does nothing.
    let before = STATE.with(|st| st.borrow().confirm.clone());
    drain();
    let Some(p) = &page() else { return };
    if matches!(id, ID_CONFIRM_OK | ID_CONFIRM_CANCEL) && STATE.with(|st| st.borrow().confirm != before) {
        return;
    }
    // Any other click closes an open confirm row first.
    if !matches!(id, ID_CONFIRM_OK | ID_CONFIRM_CANCEL) && STATE.with(|st| st.borrow().confirm.is_some()) {
        p.show_confirm(None);
    }
    let row = p.selected_row();
    let refuse = |t: &str| p.say(t);
    match id {
        ID_PIN | ID_DISABLE | ID_REMOVE => {
            let Some(row) = row else { return refuse(text::PICK_COMMAND) };
            let op = match id {
                ID_PIN => Op::Pin,
                ID_DISABLE => Op::Disable,
                _ => Op::Remove,
            };
            if let Err(why) = row.allows(op) {
                return refuse(why);
            }
            match (op, row.id.key()) {
                (Op::Pin, Some(key)) => apply(p, CommandsEdit::Pin(key, !row.pinned), false),
                (Op::Disable, _) => apply(p, CommandsEdit::Disable(row.id.clone(), !row.disabled), false),
                (Op::Remove, Some(key)) => {
                    p.say("");
                    p.show_confirm(Some(Confirm::Remove(key, row.name.clone())));
                }
                _ => {}
            }
        }
        // Several files at once (REQ-426); a folder one per pick.
        // PR 8, REQ-425: 快捷键 opens with this command chosen as the target, and its 新增 starts.
        ID_BIND => {
            let Some(row) = row else { return refuse(text::PICK_COMMAND) };
            if let Err(why) = row.allows(Op::Bind) {
                return refuse(why);
            }
            let Some(pick) = bind_pick(&row) else { return };
            p.say("");
            super::bind_command_hotkey(pick);
        }
        ID_ADD_FILE => {
            let Some(owner) = super::window() else { return };
            let picked = crate::dialogs::pick_files(owner);
            if picked.unreadable > 0 {
                log(&format!("settings: {} picked items had no file system path; left out", picked.unreadable));
            }
            let Some(p) = page() else { return };
            // The line starts empty, so a pick of only unreadable items does not repeat an earlier result.
            let mut line = String::new();
            if !picked.paths.is_empty() {
                apply(&p, CommandsEdit::Add(picked.paths.into_iter().map(|path| (path, false)).collect()), false);
                line = STATE.with(|st| st.borrow().lines[Line::Status as usize].clone());
            }
            if picked.unreadable > 0 {
                p.say(&format!("{line}{}", text::unreadable(picked.unreadable)));
            }
        }
        ID_ADD_FOLDER => {
            let Some(owner) = super::window() else { return };
            if let Some(path) = crate::dialogs::pick_path(owner, true) {
                if let Some(p) = page() {
                    apply(&p, CommandsEdit::Add(vec![(path, true)]), false);
                }
            }
        }
        ID_REMOVE_BROKEN => {
            // One check at a time (B2): while one is pending the row is not offered again.
            if STATE.with(|st| st.borrow().bulk.pending()) {
                return refuse(text::CHECK_PENDING);
            }
            let (broken, generation) = STATE.with(|st| {
                let st = st.borrow();
                (commands::broken_items(&st.rows), st.generation)
            });
            if broken.is_empty() {
                return refuse(text::NO_BROKEN);
            }
            p.say("");
            p.show_confirm(Some(Confirm::Broken(broken, generation)));
        }
        ID_CONFIRM_CANCEL => {
            p.show_confirm(None);
            focus(p.list);
        }
        ID_CONFIRM_OK => {
            let Some(c) = STATE.with(|st| st.borrow().confirm.clone()) else { return };
            p.show_confirm(None);
            match c {
                Confirm::Remove(k, _) => apply(p, CommandsEdit::Remove(vec![k]), false),
                // Something changed since the row opened: it asks again. Otherwise the items are checked again first.
                Confirm::Broken(_, at) if at != STATE.with(|st| st.borrow().generation) => ask_again(text::BROKEN_CHANGED),
                Confirm::Broken(keys, _) => recheck(p, keys),
            }
            focus(p.list);
        }
        ID_ALIAS_ADD => {
            let Some(row) = row else { return p.say_alias(text::PICK_ENTRY) };
            if let Err(why) = row.allows(Op::Alias) {
                return p.say_alias(why);
            }
            let Some(key) = row.id.key() else { return };
            let alias = crate::dialogs::text_of(p.alias_field);
            apply(p, CommandsEdit::AddAlias(key, alias), true);
        }
        ID_ALIAS_RENAME => {
            let Some((key, old)) = p.selected_alias() else { return p.say_alias(text::PICK_ALIAS) };
            let new = crate::dialogs::text_of(p.alias_field);
            apply(p, CommandsEdit::RenameAlias { key, old, new }, true);
        }
        ID_ALIAS_DELETE => {
            let Some((key, alias)) = p.selected_alias() else { return p.say_alias(text::PICK_ALIAS) };
            apply(p, CommandsEdit::RemoveAlias(key, alias), true);
            controls::set_own_text(p.alias_field, "");
        }
        _ => {}
    }
}

/// 全部移除 accepted for `keys`, confirmed at the generation the row opened at. Whether each path exists is asked
/// again, off this thread, since a path on a share may take long to answer; nothing is removed until [`drain`] takes
/// the answer on this thread and [`Bulk::answer`] allows it. At most one check is pending (B2).
fn recheck(p: &Page, keys: Vec<EntryKey>) {
    let Some(host) = p.host() else { return };
    let started = STATE.with(|st| {
        let mut st = st.borrow_mut();
        let generation = st.generation;
        let items: Vec<(EntryKey, String)> = st.user_items.iter().filter(|(k, _)| keys.contains(k)).cloned().collect();
        st.bulk.start(generation, keys).map(|ticket| (ticket, items))
    });
    let Some((ticket, items)) = started else { return p.say(text::CHECK_PENDING) };
    let (tx, rx) = mpsc::channel::<Checked>();
    CHECKED.with(|c| *c.borrow_mut() = Some(rx));
    p.say(text::CHECKING);
    let host = host.0 as isize;
    let spawned = std::thread::Builder::new().name("commands-check".into()).spawn(move || {
        // Only `Ok(false)` is absence; an error says nothing (B1).
        let answer: Vec<(EntryKey, Found)> = items.into_iter().map(|(k, path)| (k, Found::of(std::path::Path::new(&path).try_exists()))).collect();
        #[cfg(feature = "desktop-tests")]
        faults::hold();
        if tx.send((ticket, answer)).is_err() {
            return;
        }
        #[cfg(feature = "desktop-tests")]
        if faults::lose_wake() {
            return;
        }
        for _ in 0..3 {
            // SAFETY: a post to the page host, by value; it carries no pointer, so a window that is gone loses nothing.
            if unsafe { PostMessageW(Some(HWND(host as *mut _)), WM_COMMANDS_CHECKED, WPARAM(0), LPARAM(0)) }.is_ok() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        // The answer waits in the channel: the page's next refresh or click takes it (`drain`).
        log("settings: the check before 全部移除 could not wake the page; its next refresh or click takes the answer");
    });
    if spawned.is_err() {
        log("settings: the check before 全部移除 could not start; nothing removed");
        STATE.with(|st| st.borrow_mut().bulk.abandon());
        CHECKED.with(|c| *c.borrow_mut() = None);
        p.say(text::CHECK_LOST);
    }
}

/// The page's wake for the check's answer.
pub fn rechecked() {
    drain();
}

/// Takes the pending check's answer, if one has come, on this thread: at the wake, and at every refresh and click of
/// the page, so a lost wake is made up at the next one and never blocks a retry (B3). An empty wake leaves a pending
/// check alone; a check whose thread ended without an answer is abandoned and removes nothing.
fn drain() {
    let Some(p) = page() else { return };
    let got = CHECKED.with(|c| c.borrow().as_ref().map(|rx| rx.try_recv()));
    let (ticket, answer) = match got {
        None | Some(Err(mpsc::TryRecvError::Empty)) => return,
        Some(Err(mpsc::TryRecvError::Disconnected)) => {
            CHECKED.with(|c| *c.borrow_mut() = None);
            if STATE.with(|st| st.borrow().bulk.pending()) {
                STATE.with(|st| st.borrow_mut().bulk.abandon());
                log("settings: the check before 全部移除 ended without an answer; nothing removed");
                p.say(text::CHECK_LOST);
            }
            return;
        }
        Some(Ok(got)) => got,
    };
    let decision = STATE.with(|st| {
        let mut st = st.borrow_mut();
        let generation = st.generation;
        st.bulk.answer(ticket, &answer, generation)
    });
    let Some(decision) = decision else { return };
    // The pending check ended with this answer: its channel goes with it.
    CHECKED.with(|c| *c.borrow_mut() = None);
    log(&format!("settings: the check before 全部移除 answered: {}", decision_name(&decision)));
    match decision {
        // Removed here, on this thread, right after the decision: nothing ran in between (B1).
        Decision::Remove(keys) => apply(&p, CommandsEdit::Remove(keys), false),
        Decision::AskAgain { marks } => {
            apply(&p, CommandsEdit::Checked(marks), false);
            ask_again(text::BROKEN_CHANGED);
        }
        Decision::Unknown { marks, unknown } => {
            if !marks.is_empty() {
                apply(&p, CommandsEdit::Checked(marks), false);
            }
            if let Some(p) = page() {
                p.say(&text::unknown_paths(unknown));
            }
        }
        Decision::Stale => ask_again(text::BROKEN_CHANGED),
    }
}

fn decision_name(d: &Decision) -> String {
    match d {
        Decision::Remove(k) => format!("remove {}", k.len()),
        Decision::AskAgain { marks } => format!("ask again ({} checked)", marks.len()),
        Decision::Unknown { unknown, .. } => format!("{unknown} could not be checked; nothing removed"),
        Decision::Stale => "the user items changed since it started; nothing removed".to_string(),
    }
}

/// Nothing was removed: the row asks again with the items failed now, at the generation now, or says none is.
fn ask_again(line: &str) {
    let Some(p) = page() else { return };
    let (broken, generation) = STATE.with(|st| {
        let st = st.borrow();
        (commands::broken_items(&st.rows), st.generation)
    });
    if broken.is_empty() {
        p.say(text::NO_BROKEN);
    } else {
        p.say(line);
        p.show_confirm(Some(Confirm::Broken(broken, generation)));
    }
}

/// Test builds only: faults the desktop tests set through the page's script, to force a slow check and a lost wake.
#[cfg(feature = "desktop-tests")]
mod faults {
    use std::sync::atomic::{AtomicBool, Ordering};

    static HOLD: AtomicBool = AtomicBool::new(false);
    static LOSE_WAKE: AtomicBool = AtomicBool::new(false);

    pub fn set_hold(on: bool) {
        HOLD.store(on, Ordering::SeqCst);
    }

    pub fn set_lose_wake() {
        LOSE_WAKE.store(true, Ordering::SeqCst);
    }

    /// The check's thread waits here, after it has its answer, while a test holds it; at most 60 s.
    pub fn hold() {
        let mut waited = 0;
        while HOLD.load(Ordering::SeqCst) && waited < 3000 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            waited += 1;
        }
    }

    /// Whether this check's wake is to be lost (once).
    pub fn lose_wake() -> bool {
        LOSE_WAKE.swap(false, Ordering::SeqCst)
    }
}

fn focus(h: HWND) {
    // SAFETY: focusing our own control.
    unsafe {
        let _ = SetFocus(Some(h));
    }
}

/// Enter on one of the page's buttons acts as a click; Enter in the alias field adds it. `true` when it was taken.
pub fn enter(h: HWND) -> bool {
    let Some(p) = page() else { return false };
    let id = p.buttons().iter().position(|b| *b == h).map(|_| {
        // SAFETY: a plain query of our own control's id.
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgCtrlID(h) as u16 }
    });
    match id {
        Some(id) => click(&p, id),
        None if h == p.alias_field => click(&p, ID_ALIAS_ADD),
        None => return false,
    }
    true
}

/// Files dropped on the page (REQ-426): each is added, several at once.
pub fn dropped(drop: HDROP) {
    let mut paths = Vec::new();
    // SAFETY: the drop handle the system gave this message; each buffer is sized from the length it reports, and the
    // handle is released once read.
    unsafe {
        let n = DragQueryFileW(drop, u32::MAX, None);
        for i in 0..n {
            let len = DragQueryFileW(drop, i, None) as usize;
            let mut buf = vec![0u16; len + 1];
            let got = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
            let path = String::from_utf16_lossy(&buf[..got.min(len)]);
            if !path.is_empty() {
                paths.push(path);
            }
        }
        DragFinish(drop);
    }
    add_paths(paths);
}

/// Adds paths as user items, each a folder when it is one on disk.
pub fn add_paths(paths: Vec<String>) {
    let Some(p) = page() else {
        log("settings: files dropped while the 指令 page is not shown; nothing added");
        return;
    };
    if paths.is_empty() {
        return;
    }
    let items = paths.into_iter().map(|path| {
        let dir = std::fs::metadata(&path).is_ok_and(|m| m.is_dir());
        (path, dir)
    });
    apply(&p, CommandsEdit::Add(items.collect()), false);
}

/// Draws one overview row: line 1 in the text colour, line 2 in the secondary one, the selection in the selected
/// pair and the focus as a frame, as the other lists.
pub fn draw_row(d: &DRAWITEMSTRUCT, palette: &Palette, font: HFONT, dpi: u32) {
    let row = (d.itemID != u32::MAX)
        .then(|| STATE.with(|st| {
            let st = st.borrow();
            st.shown.get(d.itemID as usize).map(|&i| (st.rows[i].line1(), st.rows[i].line2()))
        }))
        .flatten();
    let selected = d.itemState.0 & ODS_SELECTED.0 != 0;
    let (fore, second) = if selected { (palette.selected_text, palette.selected_text) } else { (palette.text, palette.secondary) };
    // The fill and the focus frame as every list row of the window.
    controls::draw_row(d, "", palette, font, 0);
    let r = d.rcItem;
    let pad = s(PAD_DIP, dpi);
    let half = (r.bottom - r.top) / 2;
    let Some((l1, l2)) = row else { return };
    // SAFETY: drawing into the device context the list handed us, with our own font.
    unsafe {
        let old = SelectObject(d.hDC, font.into());
        SetBkMode(d.hDC, TRANSPARENT);
        for (text, colour, top, bottom) in [(l1, fore, r.top + 2, r.top + half), (l2, second, r.top + half, r.bottom - 2)] {
            let mut wide: Vec<u16> = text.encode_utf16().collect();
            let mut tr = RECT { left: r.left + pad, top, right: r.right - pad, bottom };
            SetTextColor(d.hDC, colour.colorref());
            DrawTextW(d.hDC, &mut wide, &mut tr, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
        }
        SelectObject(d.hDC, old);
    }
}

/// Test builds only: what the page shows, for the state file.
#[cfg(feature = "desktop-tests")]
pub fn test_lines(esc: impl Fn(&str) -> String) -> String {
    let Some(p) = page() else { return String::new() };
    let mut out = String::new();
    let (shown, aliases, confirm, query, filter, texts) = STATE.with(|st| {
        let st = st.borrow();
        let shown: Vec<String> = st.shown.iter().map(|&i| format!("{}\t{}", st.rows[i].line1(), st.rows[i].line2())).collect();
        let aliases: Vec<String> = st.aliases.iter().map(AliasRow::line).collect();
        (shown, aliases, st.confirm.is_some(), st.query.clone(), commands::filter_title(st.filter), st.lines.clone())
    });
    out.push_str(&format!("commands_query\t{}\n", esc(&query)));
    out.push_str(&format!("commands_filter\t{filter}\n"));
    out.push_str(&format!("commands_count\t{}\n", shown.len()));
    // The rows listed, at most 40, so a test filters by name first.
    for (i, l) in shown.iter().take(40).enumerate() {
        out.push_str(&format!("commands_row\t{i}\t{}\n", esc(l).replace("\\t", "\t")));
    }
    out.push_str(&format!("commands_selected\t{}\n", controls::selected_row(p.list).map_or(-1, |r| r as i64)));
    out.push_str(&format!("commands_pin\t{}\n", crate::dialogs::text_of(p.pin)));
    out.push_str(&format!("commands_disable\t{}\n", crate::dialogs::text_of(p.disable)));
    // The wrapped labels as written; and for each, the label's height and the height its wrapped text needs, so a
    // test sees that nothing of it is cut.
    out.push_str(&format!("commands_status\t{}\n", esc(&texts[Line::Status as usize])));
    let confirm_text = if confirm { texts[Line::Confirm as usize].as_str() } else { "" };
    out.push_str(&format!("commands_confirm\t{}\t{}\n", u8::from(confirm), esc(confirm_text)));
    out.push_str(&format!("commands_details\t{}\n", esc(&texts[Line::Details as usize])));
    for (name, line) in [("details", Line::Details), ("confirm", Line::Confirm), ("status", Line::Status)] {
        let h = p.label_of(line);
        let mut r = RECT::default();
        // SAFETY: a plain query of our own control.
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClientRect(h, &mut r) };
        let (_, needed) = wrap(h, &texts[line as usize], r.right - r.left);
        out.push_str(&format!("commands_fits\t{name}\t{}\t{needed}\n", r.bottom - r.top));
        // And the label's own text, as the control holds it, with the breaks the page put in.
        out.push_str(&format!("commands_shown\t{name}\t{}\n", esc(&crate::dialogs::text_of(h))));
    }
    for (i, a) in aliases.iter().take(40).enumerate() {
        out.push_str(&format!("commands_alias\t{i}\t{}\n", esc(a)));
    }
    out.push_str(&format!("commands_alias_selected\t{}\n", controls::selected_row(p.alias_list).map_or(-1, |r| r as i64)));
    out.push_str(&format!("commands_alias_status\t{}\n", esc(&texts[Line::AliasStatus as usize])));
    // SAFETY: a plain query of this thread's focus.
    let focus = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() };
    let named = [
        (p.query, "query"),
        (p.filter, "filter"),
        (p.list, "list"),
        (p.pin, "pin"),
        (p.disable, "disable"),
        (p.remove, "remove"),
        (p.remove_broken, "remove_broken"),
        (p.confirm_cancel, "confirm_cancel"),
        (p.confirm_ok, "confirm_ok"),
        (p.alias_list, "alias_list"),
        (p.alias_field, "alias_field"),
    ];
    let name = named.iter().find(|(h, _)| *h == focus && !focus.is_invalid()).map_or("other", |(_, n)| n);
    out.push_str(&format!("commands_focus\t{name}\n"));
    out
}

/// Test builds only: what the page holds, written with or without a window: whether it is the page shown, its rows,
/// its aliases, an open confirm row, the matcher's scratch and a check it waits for.
#[cfg(feature = "desktop-tests")]
pub fn kept_line() -> String {
    let shown = page().is_some();
    let (rows, aliases, confirm, checking) = STATE.with(|st| {
        let st = st.borrow();
        (st.rows.len(), st.aliases.len(), st.confirm.is_some(), st.bulk.pending())
    });
    let matcher = MATCHER.with(|m| m.borrow().is_some());
    let waiting = CHECKED.with(|c| c.borrow().is_some());
    format!(
        "commands_kept\t{}\t{rows}\t{aliases}\t{}\t{}\t{}\n",
        u8::from(shown),
        u8::from(confirm),
        u8::from(matcher),
        u8::from(checking || waiting)
    )
}

/// Test builds only: runs a script of the page's own steps, one per line, `step\targument`: `query` (types the search
/// text), `filter` (a category list row), `select` (the listed row whose name is the argument), `alias_select` (the
/// alias), `alias_text` (the alias field's text), `click` (the button with this text, through the page's own click),
/// `enter` (Enter on the button with this text, or `alias_field`), `drop` (a path, as a drop: each `drop` line joins one
/// drop), `confirm` (the open confirm row's 移除 or 全部移除, whose text the list's own 移除 shares). `false` when the page is not shown or a step names nothing.
#[cfg(feature = "desktop-tests")]
pub fn test_script(script: &str) -> bool {
    let mut dropped: Vec<String> = Vec::new();
    for line in script.lines().filter(|l| !l.trim().is_empty()) {
        let Some(p) = page() else { return false };
        let (step, arg) = line.split_once('\t').unwrap_or((line, ""));
        let button = |t: &str| p.buttons().into_iter().find(|b| crate::dialogs::text_of(*b) == t);
        match step {
            "query" => {
                controls::set_own_text(p.query, arg);
                command(CommandsSaid::Query);
            }
            "filter" => {
                let Ok(n) = arg.parse::<usize>() else { return false };
                controls::select_row(p.filter, Some(n));
                command(CommandsSaid::Filter);
            }
            "select" => {
                let n = STATE.with(|st| {
                    let st = st.borrow();
                    st.shown.iter().position(|&i| st.rows[i].name == arg)
                });
                let Some(n) = n else { return false };
                controls::select_row(p.list, Some(n));
                command(CommandsSaid::Selected);
            }
            "alias_select" => {
                let Some(n) = STATE.with(|st| st.borrow().aliases.iter().position(|a| a.alias == arg)) else { return false };
                controls::select_row(p.alias_list, Some(n));
                command(CommandsSaid::AliasSelected);
            }
            "alias_text" => controls::set_own_text(p.alias_field, arg),
            "click" => {
                let Some(b) = button(arg) else { return false };
                // SAFETY: a plain query of our own control's id.
                let id = unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgCtrlID(b) } as u16;
                click(&p, id);
            }
            "enter" => {
                let h = if arg == "alias_field" { Some(p.alias_field) } else { button(arg) };
                let Some(h) = h else { return false };
                focus(h);
                if !enter(h) {
                    return false;
                }
            }
            "drop" => dropped.push(arg.to_string()),
            // The check before 全部移除: held after it has its answer until released, or its wake lost once.
            "hold_check" => faults::set_hold(true),
            "release_check" => faults::set_hold(false),
            "lose_wake" => faults::set_lose_wake(),
            "confirm" => {
                if STATE.with(|st| st.borrow().confirm.is_none()) {
                    return false;
                }
                // SAFETY: a plain query of our own control's id.
                let id = unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgCtrlID(p.confirm_ok) } as u16;
                click(&p, id);
            }
            _ => return false,
        }
    }
    if !dropped.is_empty() {
        add_paths(dropped);
    }
    true
}

/// The list's row count, for tests of the window itself.
#[doc(hidden)]
pub fn row_count() -> usize {
    page().map_or(0, |p| {
        // SAFETY: a query to our own list.
        usize::try_from(unsafe { SendMessageW(p.list, LB_GETCOUNT, None, None) }.0).unwrap_or(0)
    })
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
