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
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::WindowsAndMessaging::{
    SendMessageW, SetWindowPos, BN_CLICKED, BN_DOUBLECLICKED, BN_KILLFOCUS, EN_CHANGE, ES_AUTOHSCROLL, LBN_SELCHANGE,
    LBS_HASSTRINGS, LBS_NOTIFY, LBS_OWNERDRAWFIXED, LB_ADDSTRING, LB_RESETCONTENT, SWP_NOACTIVATE, SWP_NOZORDER, WINDOW_STYLE, WS_BORDER,
    WS_GROUP, WS_TABSTOP, WS_VSCROLL,
};

use super::controls;
use super::launcher::Role;
use super::layout::{flow, scale as s, BLOCK_GAP_DIP};

const ID_TITLE: u16 = 200;
const ID_NOTE: u16 = 201;
const ID_LIST: u16 = 202;
const ID_ADD: u16 = 203;
const ID_RETARGET: u16 = 204;
const ID_REMOVE: u16 = 205;
const ID_FIELD_LABEL: u16 = 206;
pub(super) const ID_FIELD: u16 = 207;
const ID_REASON: u16 = 208;
const ID_STATUS: u16 = 209;
const ID_FIND_LABEL: u16 = 210;
const ID_FIND: u16 = 211;
const ID_PICKS: u16 = 212;

const LABEL_DIP: i32 = 20;
const FIELD_DIP: i32 = 28;
const FIELD_WIDTH_DIP: i32 = 220;
/// Six rows of the page's lists (`CHOICE_ROW_DIP`, 24) and the frame.
const LIST_DIP: i32 = 148;
/// 更改目标, four characters of 15 DIP, with 10 DIP on each side, as PR 5's 恢复默认.
const BUTTON_WIDTH_DIP: i32 = 80;
const BUTTON_GAP_DIP: i32 = 8;

/// One command row as the page shows it: the table's row, its target's name and kind (`None`: the session does not
/// know the target, which is then named from its key), and whether the target is there and enabled now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandLine {
    pub binding: Binding,
    pub row: Row,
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

/// Where a row's parts go in `avail` pixels, given their widths: the marks always whole, right after the main part,
/// which is cut (with an ellipsis) only when both do not fit. Returns the main part's width and the marks' left.
pub fn fit_row(main: i32, marks: i32, avail: i32) -> (i32, i32) {
    let room = (avail - marks).max(0);
    let main = main.min(room);
    (main, main)
}

/// What the list's item `item` draws: a row's parts; for the one item of an empty list, its placeholder
/// [`text::EMPTY`]; nothing for the focus frame of a list with no item (`u32::MAX`).
pub fn drawn_parts(item: u32, shown: &[CommandLine]) -> (String, String) {
    match item {
        u32::MAX => Default::default(),
        0 if shown.is_empty() => (text::EMPTY.to_string(), String::new()),
        i => shown.get(i as usize).map(row_parts).unwrap_or_default(),
    }
}

/// Draws a row of the list: the selection and focus as every list of the window draws them, the marks whole
/// ([`fit_row`]).
pub fn draw_row(d: &windows::Win32::UI::Controls::DRAWITEMSTRUCT, palette: &crate::theme::Palette, font: windows::Win32::Graphics::Gdi::HFONT, pad: i32) {
    use windows::Win32::Graphics::Gdi::{DrawTextW, SelectObject, SetBkMode, SetTextColor, DT_CALCRECT, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, TRANSPARENT};
    let (main, marks) = SHOWN.with(|s| drawn_parts(d.itemID, &s.borrow()));
    // The selection, the focus frame and the main part as any row; the marks drawn over the part's end.
    controls::draw_row(d, "", palette, font, pad);
    let selected = d.itemState.0 & windows::Win32::UI::Controls::ODS_SELECTED.0 != 0;
    let fore = if selected { palette.selected_text } else { palette.text };
    let r = RECT { left: d.rcItem.left + pad, top: d.rcItem.top, right: d.rcItem.right - pad, bottom: d.rcItem.bottom };
    let mut main_w: Vec<u16> = main.encode_utf16().collect();
    let mut marks_w: Vec<u16> = marks.encode_utf16().collect();
    // SAFETY: measuring and drawing into the device context the list handed us, with our own font.
    unsafe {
        let old = SelectObject(d.hDC, font.into());
        SetBkMode(d.hDC, TRANSPARENT);
        SetTextColor(d.hDC, fore.colorref());
        let flags = DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
        let width = |t: &mut Vec<u16>| {
            if t.is_empty() {
                return 0;
            }
            let mut m = r;
            DrawTextW(d.hDC, t, &mut m, flags | DT_CALCRECT);
            m.right - m.left
        };
        let (mw, kw) = (width(&mut main_w), width(&mut marks_w));
        let (main_right, marks_left) = fit_row(mw, kw, r.right - r.left);
        // An empty text is never handed to DrawTextW: an empty slice is a dangling pointer with a count of 0 (the
        // focus frame of an empty list, an item past the rows).
        if !main_w.is_empty() {
            let mut mr = RECT { right: r.left + main_right, ..r };
            DrawTextW(d.hDC, &mut main_w, &mut mr, flags | DT_END_ELLIPSIS);
        }
        if !marks_w.is_empty() {
            let mut kr = RECT { left: r.left + marks_left, ..r };
            DrawTextW(d.hDC, &mut marks_w, &mut kr, flags);
        }
        SelectObject(d.hDC, old);
    }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    pub title: HWND,
    pub note: HWND,
    pub list: HWND,
    pub add: HWND,
    pub retarget: HWND,
    pub remove: HWND,
    pub field_label: HWND,
    /// PR 5's field: an owner-drawn push button (BS_NOTIFY).
    pub field: HWND,
    pub reason: HWND,
    pub status: HWND,
    pub find_label: HWND,
    pub find: HWND,
    pub picks: HWND,
}

impl Block {
    /// Creates the block's controls in `host`; `add` keeps each one made, so the page can destroy them on a failure.
    pub fn create(host: HWND, add: &mut dyn FnMut(Option<HWND>) -> Option<HWND>) -> Option<Block> {
        let list_style = WS_TABSTOP | WS_GROUP | WS_VSCROLL | WINDOW_STYLE((LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOTIFY) as u32);
        let b = Block {
            title: add(controls::label(host, text::TITLE, ID_TITLE))?,
            note: add(controls::label(host, text::NOTE, ID_NOTE))?,
            list: add(controls::child(host, w!("LISTBOX"), "", list_style, ID_LIST))?,
            add: add(controls::push_button(host, text::ADD, ID_ADD))?,
            retarget: add(controls::push_button(host, text::RETARGET, ID_RETARGET))?,
            remove: add(controls::push_button(host, text::REMOVE, ID_REMOVE))?,
            field_label: add(controls::label(host, text::FIELD, ID_FIELD_LABEL))?,
            field: add(controls::push_button(host, "", ID_FIELD))?,
            reason: add(controls::label(host, "", ID_REASON))?,
            status: add(controls::label(host, "", ID_STATUS))?,
            find_label: add(controls::label(host, text::FIND, ID_FIND_LABEL))?,
            find: add(controls::child(host, w!("EDIT"), "", WS_TABSTOP | WS_GROUP | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32), ID_FIND))?,
            picks: add(controls::child(host, w!("LISTBOX"), "", list_style, ID_PICKS))?,
        };
        crate::hotkeys::without_input_method(b.field);
        if hooks().is_some_and(|h| h.detach_input_method) {
            // SAFETY: detaching the input method from our own edit control.
            unsafe {
                windows::Win32::UI::Input::Ime::ImmAssociateContext(b.find, windows::Win32::UI::Input::Ime::HIMC::default());
            }
        }
        Some(b)
    }

    pub fn all(&self) -> [HWND; 13] {
        [
            self.title,
            self.note,
            self.list,
            self.add,
            self.retarget,
            self.remove,
            self.field_label,
            self.field,
            self.reason,
            self.status,
            self.find_label,
            self.find,
            self.picks,
        ]
    }

    /// The controls whose frame the page host paints.
    pub fn framed(&self) -> [HWND; 3] {
        [self.list, self.field, self.picks]
    }

    /// Places the block below `top` (the content height above it) in a page `width` wide, scrolled by `scroll`: the
    /// list, its buttons, the field and its line in one block, the picker and the status line in the other, side by
    /// side when two columns fit. Returns the content's height with the block.
    pub fn layout(&self, dpi: u32, width: i32, top: i32, scroll: i32) -> i32 {
        let (items, height) = places(dpi, width, &self.reason_text(), &self.status_text());
        let below = top + s(BLOCK_GAP_DIP, dpi);
        let at = |r: RECT| RECT { left: r.left, top: r.top + below - scroll, right: r.right, bottom: r.bottom + below - scroll };
        let inset = |r: RECT| RECT { left: r.left + 1, top: r.top + 1, right: r.right - 1, bottom: r.bottom - 1 };
        let [title, note, list, buttons, field_label, field, reason, find_label, find, picks, status] = items.map(at);
        place(self.title, title);
        place(self.note, note);
        place(self.list, inset(list));
        let bw = s(BUTTON_WIDTH_DIP, dpi).min((buttons.right - buttons.left) / 3);
        let gap = s(BUTTON_GAP_DIP, dpi);
        for (i, b) in [self.add, self.retarget, self.remove].into_iter().enumerate() {
            let left = buttons.left + i as i32 * (bw + gap);
            place(b, RECT { left, right: (left + bw).min(buttons.right), ..buttons });
        }
        place(self.field_label, field_label);
        let fw = s(FIELD_WIDTH_DIP, dpi).min(field.right - field.left);
        place(self.field, inset(RECT { right: field.left + fw, ..field }));
        place(self.reason, reason);
        place(self.find_label, find_label);
        place(self.find, find);
        place(self.picks, inset(picks));
        place(self.status, status);
        below + height
    }

    pub fn command(&self, id: u16, code: u32) -> Option<CommandSaid> {
        match (id, code) {
            (ID_ADD, BN_CLICKED | BN_DOUBLECLICKED) => Some(CommandSaid::Add),
            (ID_RETARGET, BN_CLICKED | BN_DOUBLECLICKED) => Some(CommandSaid::Retarget),
            (ID_REMOVE, BN_CLICKED | BN_DOUBLECLICKED) => Some(CommandSaid::Remove),
            (ID_LIST, LBN_SELCHANGE) => Some(CommandSaid::Selected),
            (ID_FIND, EN_CHANGE) => Some(CommandSaid::Find),
            _ => None,
        }
    }

    /// Whether `code` from the field arms it or ends its recording: `Some(true)` arms, `Some(false)` lost the focus.
    pub fn field_command(id: u16, code: u32) -> Option<bool> {
        match (id, code) {
            (ID_FIELD, BN_CLICKED | BN_DOUBLECLICKED) => Some(true),
            (ID_FIELD, BN_KILLFOCUS) => Some(false),
            _ => None,
        }
    }

    /// The text of one of the block's buttons, for the window's draw arm.
    pub fn button_text(&self, h: HWND) -> Option<&'static str> {
        if h == self.add {
            Some(text::ADD)
        } else if h == self.retarget {
            Some(text::RETARGET)
        } else if h == self.remove {
            Some(text::REMOVE)
        } else {
            None
        }
    }

    /// The notification a click on the button `h` sends, for Enter on a focused button.
    pub fn button_id(&self, h: HWND) -> Option<u16> {
        if h == self.add {
            Some(ID_ADD)
        } else if h == self.retarget {
            Some(ID_RETARGET)
        } else if h == self.remove {
            Some(ID_REMOVE)
        } else {
            None
        }
    }

    pub fn role(&self, h: HWND) -> Option<Role> {
        if h == self.reason {
            Some(Role::Warning)
        } else if h == self.note {
            Some(Role::Secondary)
        } else if self.all().contains(&h) {
            Some(Role::Text)
        } else {
            None
        }
    }

    /// The page is entered: nothing selected or waiting from before, the rows as they stand, every named action in
    /// the picker (empty 查找指令).
    pub fn enter(&self) {
        forget();
        if let Some(lines) = hooks().and_then(|h| (h.current)()) {
            set_shown(lines);
        }
        self.refresh_list();
        self.refresh_picks();
    }

    /// Shows the rows published last, the selected one kept if it is still there.
    pub fn refresh_list(&self) {
        let rows: Vec<(Binding, String)> = SHOWN.with(|s| s.borrow().iter().map(|c| (c.binding, row_text(c))).collect());
        let texts: Vec<String> = if rows.is_empty() { vec![text::EMPTY.to_string()] } else { rows.iter().map(|(_, t)| t.clone()).collect() };
        fill(self.list, &texts);
        let keep = selected().and_then(|b| rows.iter().position(|(r, _)| *r == b));
        if keep.is_none() {
            SELECTED.with(|s| s.set(None));
        }
        controls::select_row(self.list, keep);
    }

    /// The list's selection, taken as the selected row.
    pub fn selection_changed(&self) {
        let b = controls::selected_row(self.list).and_then(|i| SHOWN.with(|s| s.borrow().get(i).map(|c| c.binding)));
        SELECTED.with(|s| s.set(b));
    }

    /// Selects the row of `b`.
    pub fn select(&self, b: Binding) {
        SELECTED.with(|s| s.set(Some(b)));
        self.refresh_list();
    }

    /// The picker's matches for its text now.
    pub fn refresh_picks(&self) {
        let picks = hooks().map(|h| (h.find)(&crate::dialogs::text_of(self.find))).unwrap_or_default();
        let texts: Vec<String> = if picks.is_empty() { vec![text::NO_MATCH.to_string()] } else { picks.iter().map(pick_text).collect() };
        fill(self.picks, &texts);
        PICKS.with(|p| *p.borrow_mut() = picks);
    }

    /// The picker with `pick` chosen (REQ-425's 绑定快捷键): 查找指令 holds its name and the match is selected; a target
    /// the search does not list (a disabled entry) is put first.
    pub fn choose(&self, pick: Pick) {
        self.set_find(&pick.name);
        self.refresh_picks();
        let at = PICKS.with(|p| chosen_at(&mut p.borrow_mut(), pick));
        let texts: Vec<String> = PICKS.with(|p| p.borrow().iter().map(pick_text).collect());
        fill(self.picks, &texts);
        controls::select_row(self.picks, Some(at));
    }

    /// The match selected in the picker.
    pub fn picked(&self) -> Option<Pick> {
        controls::selected_row(self.picks).and_then(|i| PICKS.with(|p| p.borrow().get(i).cloned()))
    }

    /// The field's window text (PR 5's four forms), its line, and the field label: `新指令的快捷键` while a 新增 records.
    /// `recording`: the field records now; `said`: a refusal said on its line.
    pub fn refresh_field(&self, recording: bool, said: Option<&str>) {
        let slot = field_slot();
        let (label, name, line) = match slot {
            Slot::Command(b) if b != Binding::NEW => {
                let c = shown_command(b);
                let name = c.as_ref().map(|c| crate::hotkeys::text(c.row.stored)).unwrap_or_default();
                let line = match (said, &c) {
                    (Some(t), _) => t.to_string(),
                    (None, Some(c)) => state_line(c),
                    (None, None) => String::new(),
                };
                (label_of(b), name, line)
            }
            _ => {
                let label = pending().map_or_else(|| text::FIELD_NEW.to_string(), |p| text::label(&p.name));
                (label, String::new(), said.unwrap_or("").to_string())
            }
        };
        let window_text = if recording {
            format!("{label}：{}{}", super::hotkeys::text::RECORDING, said.unwrap_or(""))
        } else if line.is_empty() {
            format!("{label}：{name}")
        } else {
            format!("{label}：{name}。{line}")
        };
        controls::set_own_text(self.field, &window_text);
        controls::set_label(self.field_label, if pending().is_some() { text::FIELD_NEW } else { text::FIELD });
        self.set_line(self.reason, &line);
        // SAFETY: repainting our own control: the field draws its part from the row and the recording.
        unsafe {
            let _ = InvalidateRect(Some(self.field), None, false);
        }
    }

    /// What the field draws: the prompt while recording, else the selected row's hotkey, else nothing.
    pub fn field_part(recording: bool) -> String {
        if recording {
            return super::hotkeys::text::RECORDING.to_string();
        }
        match field_slot() {
            Slot::Command(b) if b != Binding::NEW => shown_command(b).map(|c| crate::hotkeys::text(c.row.stored)).unwrap_or_default(),
            _ => String::new(),
        }
    }

    pub fn say(&self, t: &str) {
        self.set_line(self.status, t);
    }

    /// The reason or the status line says `t`; the page is laid out again when the text changed, so the line is as
    /// high as this text needs ([`places`]).
    fn set_line(&self, line: HWND, t: &str) {
        if controls::label_text(line) == t {
            return;
        }
        controls::set_label(line, t);
        super::relayout();
    }

    pub fn status_text(&self) -> String {
        controls::label_text(self.status)
    }

    pub fn reason_text(&self) -> String {
        controls::label_text(self.reason)
    }

    pub fn set_find(&self, t: &str) {
        controls::set_own_text(self.find, t);
    }

}

fn fill(list: HWND, rows: &[String]) {
    // SAFETY: messages to our own list; each string outlives its call.
    unsafe {
        SendMessageW(list, LB_RESETCONTENT, None, None);
        for r in rows {
            let t = HSTRING::from(r.as_str());
            SendMessageW(list, LB_ADDSTRING, None, Some(LPARAM(t.as_ptr() as isize)));
        }
    }
}

/// Where the block's items go in a page `width` wide, from the block's own top, and its height. The left block: the
/// title, its note, the list, the buttons, the field's label, the field, its line; the right block: 查找指令, the box,
/// the matches, the status line. The note is as high as its text needs at the column's width, and the reason and the
/// status line as high as the text each says now (PR 5's estimate), at least one line.
pub fn places(dpi: u32, width: i32, reason: &str, status: &str) -> ([RECT; 11], i32) {
    let one: &[i32] = &[0];
    let column_px = flow(width, dpi, &[(one, one)]).items.first().map_or(0, |r| r.right - r.left);
    let column = (i64::from(column_px) * 96 / i64::from(dpi.max(1))) as i32;
    let tall = |t: &str| super::hotkeys::text_height_dip(t, column);
    let line = |t: &str| s(tall(t).max(LABEL_DIP), dpi);
    let left = [s(LABEL_DIP, dpi), s(tall(text::NOTE), dpi), s(LIST_DIP, dpi), s(FIELD_DIP, dpi), s(LABEL_DIP, dpi), s(FIELD_DIP, dpi), line(reason)];
    let right = [s(LABEL_DIP, dpi), s(FIELD_DIP, dpi), s(LIST_DIP, dpi), line(status)];
    let f = flow(width, dpi, &[(&left, &right)]);
    let inset = s(super::layout::INSET_DIP, dpi);
    let mut items = [RECT::default(); 11];
    for (i, r) in f.items.iter().take(11).enumerate() {
        // From the block's own top: `flow` starts below its inset.
        items[i] = RECT { top: r.top - inset, bottom: r.bottom - inset, ..*r };
    }
    (items, f.height - inset)
}

fn place(h: HWND, r: RECT) {
    // SAFETY: moving our own control.
    unsafe {
        let _ = SetWindowPos(h, None, r.left, r.top, (r.right - r.left).max(0), (r.bottom - r.top).max(0), SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_prefs_core::table::{HotkeyId, Why};

    const K: Hotkey = Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: 0x4C };

    fn line(status: Status, state: TargetState) -> CommandLine {
        CommandLine { binding: Binding::NEW, row: Row { stored: K, status }, target: "锁屏".to_string(), kind: Some(TargetKind::Named), state }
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

    /// The reason and the status line are as high as the text each says (PR 5's estimate), at every width the page
    /// has and at both DPIs, with a short text and with a long target name; the items keep their order.
    #[test]
    fn the_block_sizes_its_lines_from_their_texts_at_every_width() {
        let long = "一个名字很长的自添条目".repeat(12);
        let texts = [
            String::new(),
            text::full(),
            text::gone(&long),
            text::disabled(&long),
            text::added(&long, "Ctrl+Alt+Shift+Win+PrintScreen"),
            format!("与{}相同，现在不可用。请录制另一个快捷键。", text::label(&long)),
        ];
        for dpi in [96, 144] {
            for width in [287, 304, 512, 544, 816] {
                let one: &[i32] = &[0];
                let first = flow(width, dpi, &[(one, one)]).items[0];
                let column = (i64::from(first.right - first.left) * 96 / i64::from(dpi)) as i32;
                let need = |t: &str| s(super::super::hotkeys::text_height_dip(t, column).max(LABEL_DIP), dpi);
                for reason in &texts {
                    for status in [&texts[0], reason] {
                        let (items, height) = places(dpi, width, reason, status);
                        assert!(items.iter().all(|r| r.bottom <= height), "every item inside the block's height");
                        assert!(items[2].bottom <= items[3].top && items[5].bottom <= items[6].top, "the list, its buttons, the field and its line in order");
                        assert!(items[9].bottom <= items[10].top, "the matches above the status line");
                        assert!(items[6].bottom - items[6].top >= need(reason), "{dpi} {width}: the reason holds {reason}");
                        assert!(items[10].bottom - items[10].top >= need(status), "{dpi} {width}: the status holds {status}");
                    }
                }
                let (short, _) = places(dpi, width, "", "");
                let (tall, _) = places(dpi, width, &texts[2], "");
                assert!(tall[6].bottom - tall[6].top > short[6].bottom - short[6].top, "{dpi} {width}: a long name makes the line taller");
            }
        }
    }

    /// G2 6: the empty list's one row is its placeholder, drawn; a list with no item draws only its focus frame.
    #[test]
    fn the_empty_list_draws_its_placeholder_and_no_item_draws_nothing() {
        assert_eq!(drawn_parts(0, &[]), (text::EMPTY.to_string(), String::new()), "the empty list's one row");
        assert_eq!(drawn_parts(u32::MAX, &[]), (String::new(), String::new()), "the focus frame with no item");
        let rows = [line(held(), TargetState::Ready)];
        assert_eq!(drawn_parts(0, &rows), row_parts(&rows[0]));
        assert_eq!(drawn_parts(u32::MAX, &rows), (String::new(), String::new()));
        assert_eq!(drawn_parts(1, &rows), (String::new(), String::new()), "past the rows");
    }

    /// A row's marks: the target's and the hotkey's both, each whole; the main part is cut first.
    #[test]
    fn every_mark_that_applies_is_drawn_whole() {
        let clash = Status::Unavailable(Why::SameAs(Slot::Summon));
        assert_eq!(row_parts(&line(clash, TargetState::Gone)).1, "（目标已失效）（不可用）", "a clash is not hidden by a gone target");
        assert_eq!(row_parts(&line(clash, TargetState::Disabled)).1, "（已停用）（不可用）");
        assert_eq!(row_parts(&line(held(), TargetState::Ready)).1, "");
        assert_eq!(row_parts(&line(held(), TargetState::Gone)).0, "Ctrl+Alt+L\u{3000}锁屏");
        // Room for both: the marks right after the main part.
        assert_eq!(fit_row(100, 40, 300), (100, 100));
        // A long name: the main part is cut, the marks keep their width at the end.
        assert_eq!(fit_row(900, 40, 300), (260, 260));
        // Not even the marks fit: they start at the left, the main part gets nothing.
        assert_eq!(fit_row(900, 400, 300), (0, 0));
    }

    /// REQ-425's 绑定快捷键 hands 快捷键 the row's key, name and kind; a content action hands nothing. The target is
    /// chosen where the search lists it, else put first (a disabled entry, which the search leaves out).
    #[test]
    fn bind_hands_over_the_rows_target_and_the_picker_chooses_it() {
        use ft_actions_core::registry::Named;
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
