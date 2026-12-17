//! PR 6 (shape): the 免打扰 page (04-preferences' REQ-420 to REQ-422). It has a switch, 全屏免打扰; the
//! 不呼出名单 list with 移除; an edit for a program file name with 加入; and 从当前有窗口的程序中选择…. Like the
//! 常规 page, the page holds no value of its own. What it shows comes from the app through [`QuietHooks`], and each
//! edit goes back through them and is answered with the values as they stand after it.
//!
//! The page's controls follow `general.rs`'s pattern. The 程序文件名 box is the argument of 加入, not a setting's value
//! (Q11 a): Enter in it, or 加入 by a click, Space or Enter, adds once; leaving it adds nothing and keeps the text while
//! the page shows; Esc clears it; a page change, a close or 退出 discards it.

use ft_prefs_core::prefs::{NameError, NoSummonList, ProgramName};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, DrawTextW, FillRect, GetDC, GetTextExtentPoint32W, ReleaseDC, SelectObject, SetBkMode, SetTextColor,
    DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HFONT, TRANSPARENT,
};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, EM_SETCUEBANNER, ODS_FOCUS, ODS_SELECTED};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, SendMessageW, SetWindowPos, BN_CLICKED, BN_DOUBLECLICKED, ES_AUTOHSCROLL, LBN_SELCHANGE, LBS_HASSTRINGS, LBS_NOTIFY,
    LBS_OWNERDRAWFIXED, LB_ADDSTRING, LB_RESETCONTENT, LB_SETHORIZONTALEXTENT, SWP_NOACTIVATE, SWP_NOZORDER, WINDOW_STYLE, WS_BORDER,
    WS_GROUP, WS_HSCROLL, WS_TABSTOP, WS_VSCROLL,
};

use super::controls;
use super::launcher::Role;
use super::layout::{flow, scale as s};
use crate::theme::Palette;

/// What the page shows: the two settings as the preferences hold them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuietNow {
    pub fullscreen_dnd: bool,
    pub list: NoSummonList,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuietEdit {
    /// The 全屏免打扰 switch.
    Fullscreen(bool),
    /// 加入: a name typed or picked from the menu.
    Add(ProgramName),
    /// 移除: the selected row.
    Remove(ProgramName),
}

/// How the app answered an edit (the same three answers as the 常规 page's).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuietDone {
    Applied(QuietNow),
    /// The name was already on the list: nothing was written, and the page says so.
    Already(QuietNow),
    /// The edit was made on values that had changed meanwhile: nothing was written, and the page shows the values as
    /// they stand.
    Stale(QuietNow),
    Refused { reason: String, now: QuietNow },
}

#[derive(Clone, Copy)]
pub struct QuietHooks {
    /// The values the page shows now; `None` if the app state is in use.
    pub current: fn() -> Option<QuietNow>,
    /// The hub for the page: applies one edit against the values the page showed. Every applied edit is followed by
    /// one evaluation of the guard in the same message.
    pub apply: fn(QuietEdit, &QuietNow) -> QuietDone,
    /// The programs that have a top-level window now, for the menu: each file name once, ours and listed left out.
    pub candidates: fn() -> Vec<String>,
}

/// The page's texts, in full (the sketch's section 8).
pub mod text {
    pub const TITLE: &str = "免打扰";
    pub const FULLSCREEN: &str = "全屏免打扰";
    pub const FULLSCREEN_NOTE: &str = "开启后，前台是全屏程序时，全局快捷键不生效，按键交给那个程序。刚切换窗口或刚离开全屏时可能例外。";
    pub const LIST: &str = "不呼出名单";
    pub const LIST_NOTE: &str = "前台是名单里的程序时，呼出快捷键和剪贴板历史快捷键不生效，按键交给那个程序。刚切换窗口时可能例外。按程序文件名判断，不区分大小写。";
    pub const EMPTY: &str = "名单是空的。";
    pub const REMOVE: &str = "移除";
    pub const NAME_LABEL: &str = "程序文件名";
    pub const NAME_CUE: &str = "例如 game.exe";
    pub const ADD: &str = "加入";
    pub const PICK: &str = "从当前有窗口的程序中选择…";
    pub const PICK_NONE: &str = "没有可加入的程序。";
    pub const EMPTY_NAME: &str = "请输入程序文件名。";
    pub const NOT_A_FILE_NAME: &str = "只能输入文件名，不能含路径或 \\ / : * ? \" < > | 这些字符。";
    pub const DOTS: &str = "「.」和「..」不是文件名。";
    pub const CONTROL: &str = "文件名不能含控制字符。";
    pub const TOO_LONG: &str = "文件名不能超过 255 个 UTF-16 代码单元。";
    pub const OURS: &str = "不能把 FinalTools 加入不呼出名单。";
    pub const NOT_SAVED: &str = "设置未保存。";
    pub const FILE_CHANGED: &str = "设置已被文件更改，请重试。";
    /// `已加入 X。`
    pub fn added(name: &str) -> String {
        format!("已加入 {name}。")
    }
    /// `X 已在名单中。`
    pub fn already(name: &str) -> String {
        format!("{name} 已在名单中。")
    }
    /// `已移除 X。`
    pub fn removed(name: &str) -> String {
        format!("已移除 {name}。")
    }
}

/// 加入's check of a typed name: `ProgramName`'s own rule (PR 1), each refusal said in the page's words with its own
/// reason (B12). `NotAFileName` covers four cases of `ProgramName::new`; the page tells them apart on the trimmed
/// name in this order: length, the two dot names, a control character, a reserved character.
pub fn typed(name: &str) -> Result<ProgramName, &'static str> {
    ProgramName::new(name).map_err(|e| match e {
        NameError::Empty => text::EMPTY_NAME,
        NameError::NotAFileName => {
            let n = name.trim();
            if n.encode_utf16().count() > 255 {
                text::TOO_LONG
            } else if n == "." || n == ".." {
                text::DOTS
            } else if n.chars().any(char::is_control) {
                text::CONTROL
            } else {
                text::NOT_A_FILE_NAME
            }
        }
        NameError::Ours => text::OURS,
    })
}

/// The menu's labels: each entry's short form, except that entries whose short forms are equal are shown in full
/// (finding 17 of review round 2).
pub fn labels(entries: &[ProgramName]) -> Vec<String> {
    ft_prefs_core::prefs::short_labels(entries)
}

/// The menu's entries: each program once by `ProgramName`'s own equality (the stored list's `PathKey`, so É.exe and
/// é.EXE are one entry, B11), the first spelling kept, in `ProgramName`'s order, with FinalTools and the names already
/// listed left out.
pub fn menu(names: impl IntoIterator<Item = String>, list: &NoSummonList) -> Vec<ProgramName> {
    let mut out = std::collections::BTreeSet::new();
    for n in names {
        let Ok(p) = ProgramName::new(&n) else { continue };
        if list.contains(p.as_str()) {
            continue;
        }
        // An equal name already in the set stays, with its spelling.
        out.insert(p);
    }
    out.into_iter().collect()
}

/// The list's row, as the other pages' lists (`settings/mod.rs` `CHOICE_ROW_DIP`).
const ROW_DIP: i32 = 24;
const ID_FULLSCREEN: u16 = 180;
const ID_FULLSCREEN_NOTE: u16 = 181;
const ID_LIST_LABEL: u16 = 182;
const ID_LIST_NOTE: u16 = 183;
const ID_LIST: u16 = 184;
const ID_REMOVE: u16 = 185;
const ID_NAME_LABEL: u16 = 186;
const ID_NAME: u16 = 187;
const ID_ADD: u16 = 188;
const ID_PICK: u16 = 189;
const ID_LINE: u16 = 190;
/// The ids the window's test seam clicks through (`settings::test_quiet`).
pub const ID_FULLSCREEN_PUB: u16 = ID_FULLSCREEN;
pub const ID_ADD_PUB: u16 = ID_ADD;
pub const ID_REMOVE_PUB: u16 = ID_REMOVE;
pub const ID_PICK_PUB: u16 = ID_PICK;

const CHECK_DIP: i32 = 22;
const LABEL_DIP: i32 = 20;
const FIELD_DIP: i32 = 28;
/// Six rows of the page's lists (`CHOICE_ROW_DIP`, 24) and the list's own edges.
const LIST_DIP: i32 = 6 * 24 + 4;
/// 移除 and 加入: two characters of 15 DIP with room on each side, as 恢复默认's 80 DIP holds four.
const BUTTON_WIDTH_DIP: i32 = 64;
const BUTTON_GAP_DIP: i32 = 8;
/// The result line, four lines high (8.1): three for the longest known example at 240 DIP, and PR 5's margin of one.
const RESULT_DIP: i32 = 4 * 20;
/// A row's text starts this far in, as the other lists' rows (`ROW_PAD_DIP`).
const ROW_PAD_DIP: i32 = 8;

/// What a notification on the page asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuietSaid {
    Nothing,
    /// The switch clicked: the other state is asked for.
    Fullscreen(bool),
    /// 加入: the name in the box.
    Add,
    Remove,
    Pick,
    /// The list's selection changed: 移除 follows it.
    Selected,
}

/// The page's controls, in tab order after the page list.
#[derive(Clone, Copy, Debug)]
pub struct Page {
    pub fullscreen: HWND,
    pub fullscreen_note: HWND,
    pub list_label: HWND,
    pub list_note: HWND,
    pub list: HWND,
    pub remove: HWND,
    pub name_label: HWND,
    pub name: HWND,
    pub add: HWND,
    pub pick: HWND,
    pub line: HWND,
}

impl Page {
    /// Creates the page's controls in `host`, showing `now`. On any failure the ones made go and `None` returns.
    pub fn create(host: HWND, now: &QuietNow) -> Option<Page> {
        let mut made: Vec<HWND> = Vec::new();
        let mut add = |h: Option<HWND>| -> Option<HWND> {
            let h = h?;
            made.push(h);
            Some(h)
        };
        let build = |add: &mut dyn FnMut(Option<HWND>) -> Option<HWND>| -> Option<Page> {
            let list_style = WS_TABSTOP | WS_GROUP | WS_VSCROLL | WS_HSCROLL | WINDOW_STYLE((LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOTIFY) as u32);
            Some(Page {
                fullscreen: add(controls::check_box(host, text::FULLSCREEN, ID_FULLSCREEN))?,
                fullscreen_note: add(controls::label(host, text::FULLSCREEN_NOTE, ID_FULLSCREEN_NOTE))?,
                list_label: add(controls::label(host, text::LIST, ID_LIST_LABEL))?,
                list_note: add(controls::label(host, text::LIST_NOTE, ID_LIST_NOTE))?,
                list: add(controls::child(host, w!("LISTBOX"), "", list_style, ID_LIST))?,
                remove: add(controls::push_button(host, text::REMOVE, ID_REMOVE))?,
                name_label: add(controls::label(host, text::NAME_LABEL, ID_NAME_LABEL))?,
                name: add(controls::child(host, w!("EDIT"), "", WS_TABSTOP | WS_GROUP | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32), ID_NAME))?,
                add: add(controls::push_button(host, text::ADD, ID_ADD))?,
                pick: add(controls::push_button(host, text::PICK, ID_PICK))?,
                line: add(controls::label(host, "", ID_LINE))?,
            })
        };
        let Some(page) = build(&mut add) else {
            destroy_all(&made);
            return None;
        };
        let cue = HSTRING::from(text::NAME_CUE);
        // SAFETY: a message to our own edit; the string outlives the call.
        unsafe {
            SendMessageW(page.name, EM_SETCUEBANNER, Some(WPARAM(0)), Some(LPARAM(cue.as_ptr() as isize)));
        }
        page.refresh(now, None);
        Some(page)
    }

    pub fn all(&self) -> [HWND; 11] {
        [
            self.fullscreen,
            self.fullscreen_note,
            self.list_label,
            self.list_note,
            self.list,
            self.remove,
            self.name_label,
            self.name,
            self.add,
            self.pick,
            self.line,
        ]
    }

    /// The controls whose frame the page host paints: the list, as the other pages' lists.
    pub fn framed(&self) -> [HWND; 1] {
        [self.list]
    }

    /// The font at `dpi`, and what follows from it: the list's row height (as the other pages' lists, so a name is not
    /// clipped after a DPI change) and its horizontal extent.
    pub fn set_font(&self, font: HFONT, dpi: u32) {
        for c in self.all() {
            controls::set_font(c, font);
        }
        controls::set_row_height(self.list, s(ROW_DIP, dpi));
        self.set_extent(font);
    }

    /// Places the controls in a page `width` wide, scrolled down by `scroll`: the switch and the list in one block,
    /// the box, 加入, the pick button and the result line in the other, side by side when two columns fit. The notes
    /// are as high as their lines at the column's width. Returns the content's height.
    pub fn layout(&self, dpi: u32, width: i32, scroll: i32) -> i32 {
        let (items, height) = places(dpi, width);
        let at = |r: RECT| RECT { left: r.left, top: r.top - scroll, right: r.right, bottom: r.bottom - scroll };
        let inset = |r: RECT| RECT { left: r.left + 1, top: r.top + 1, right: r.right - 1, bottom: r.bottom - 1 };
        let [fs, fs_note, list_label, list_note, list, remove_row, name_label, name_row, pick, line] = items.map(at);
        place(self.fullscreen, fs);
        place(self.fullscreen_note, fs_note);
        place(self.list_label, list_label);
        place(self.list_note, list_note);
        place(self.list, inset(list));
        let bw = s(BUTTON_WIDTH_DIP, dpi).min(remove_row.right - remove_row.left);
        place(self.remove, RECT { right: remove_row.left + bw, ..remove_row });
        place(self.name_label, name_label);
        let (field, button) = field_and_button(name_row, dpi);
        place(self.name, field);
        place(self.add, button);
        place(self.pick, pick);
        place(self.line, line);
        height
    }

    pub fn command(&self, id: u16, code: u32) -> QuietSaid {
        match (id, code) {
            (ID_FULLSCREEN, BN_CLICKED | BN_DOUBLECLICKED) => QuietSaid::Fullscreen(!controls::checked(self.fullscreen)),
            (ID_ADD, BN_CLICKED | BN_DOUBLECLICKED) => QuietSaid::Add,
            (ID_REMOVE, BN_CLICKED | BN_DOUBLECLICKED) => QuietSaid::Remove,
            (ID_PICK, BN_CLICKED | BN_DOUBLECLICKED) => QuietSaid::Pick,
            (ID_LIST, LBN_SELCHANGE) => QuietSaid::Selected,
            _ => QuietSaid::Nothing,
        }
    }

    /// The button `h` is and its text, for the window's draw arm: the default owner-drawn arm draws a switch.
    pub fn button_text(&self, h: HWND) -> Option<&'static str> {
        if h == self.remove {
            Some(text::REMOVE)
        } else if h == self.add {
            Some(text::ADD)
        } else if h == self.pick {
            Some(text::PICK)
        } else {
            None
        }
    }

    /// The control id of the button `h` is, for Enter on a focused button (finding 10).
    pub fn button_id(&self, h: HWND) -> Option<u16> {
        if h == self.remove {
            Some(ID_REMOVE)
        } else if h == self.add {
            Some(ID_ADD)
        } else if h == self.pick {
            Some(ID_PICK)
        } else {
            None
        }
    }

    pub fn role(&self, h: HWND) -> Role {
        if h == self.fullscreen_note || h == self.list_note {
            Role::Secondary
        } else {
            Role::Text
        }
    }

    pub fn first_focus(&self) -> HWND {
        self.fullscreen
    }

    /// Shows `now`: the switch, the list (one row per name, full names; the empty state when there is none) with
    /// `keep` selected if it is still listed, and 移除 enabled while a row is selected.
    pub fn refresh(&self, now: &QuietNow, keep: Option<&ProgramName>) {
        controls::set_checked(self.fullscreen, now.fullscreen_dnd);
        // SAFETY: messages to our own list; the strings outlive each call.
        unsafe {
            SendMessageW(self.list, LB_RESETCONTENT, None, None);
            let rows: Vec<&str> = if now.list.iter().next().is_none() { vec![text::EMPTY] } else { now.list.iter().map(|n| n.as_str()).collect() };
            for r in rows {
                let t = HSTRING::from(r);
                SendMessageW(self.list, LB_ADDSTRING, None, Some(LPARAM(t.as_ptr() as isize)));
            }
        }
        let row = keep.and_then(|k| now.list.iter().position(|n| n == k));
        controls::select_row(self.list, row);
        self.selection_changed(now);
        // SAFETY: a query to our own control.
        let font = HFONT(unsafe { SendMessageW(self.list, windows::Win32::UI::WindowsAndMessaging::WM_GETFONT, None, None) }.0 as *mut _);
        self.set_extent(font);
    }

    /// 移除 follows the list's selection (the empty state's row selects no name).
    pub fn selection_changed(&self, now: &QuietNow) {
        let on = self.selected(now).is_some();
        // SAFETY: enabling our own control.
        unsafe {
            let _ = EnableWindow(self.remove, on);
        }
    }

    /// The name of the selected row.
    pub fn selected(&self, now: &QuietNow) -> Option<ProgramName> {
        controls::selected_row(self.list).and_then(|r| now.list.iter().nth(r).cloned())
    }

    /// Selects the row of `name`, as a click on it would; `false` if it is not listed.
    pub fn select(&self, now: &QuietNow, name: &str) -> bool {
        let Ok(n) = ProgramName::new(name) else { return false };
        let Some(row) = now.list.iter().position(|m| *m == n) else { return false };
        controls::select_row(self.list, Some(row));
        self.selection_changed(now);
        true
    }

    /// The text in the 程序文件名 box.
    pub fn typed(&self) -> String {
        crate::dialogs::text_of(self.name)
    }

    pub fn set_typed(&self, t: &str) {
        controls::set_own_text(self.name, t);
    }

    pub fn say(&self, t: &str) {
        controls::set_label(self.line, t);
    }

    pub fn line_text(&self) -> String {
        controls::label_text(self.line)
    }

    /// Whether 移除 is enabled.
    pub fn remove_enabled(&self) -> bool {
        // SAFETY: a query of our own control.
        unsafe { IsWindowEnabled(self.remove).as_bool() }
    }

    /// The list's horizontal extent: its widest row in `font`, with the row's padding on each side ("a list box does
    /// not update its horizontal extent dynamically", so this runs after every fill).
    fn set_extent(&self, font: HFONT) {
        let n = controls_rows(self.list);
        // SAFETY: a device context of our own list, released here, with our own font selected and put back.
        unsafe {
            let hdc = GetDC(Some(self.list));
            if hdc.is_invalid() {
                return;
            }
            let old = (!font.is_invalid()).then(|| SelectObject(hdc, font.into()));
            let mut widest = 0;
            for i in 0..n {
                let t: Vec<u16> = controls::row_text(self.list, i).encode_utf16().collect();
                let mut size = SIZE::default();
                if GetTextExtentPoint32W(hdc, &t, &mut size).as_bool() {
                    widest = widest.max(size.cx);
                }
            }
            if let Some(o) = old {
                SelectObject(hdc, o);
            }
            ReleaseDC(Some(self.list), hdc);
            let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(self.list).max(96);
            let extent = widest + 2 * s(ROW_PAD_DIP, dpi);
            SendMessageW(self.list, LB_SETHORIZONTALEXTENT, Some(WPARAM(extent.max(0) as usize)), None);
        }
    }

    pub fn destroy(&self) {
        destroy_all(&self.all());
    }
}

/// The rows a list holds.
fn controls_rows(list: HWND) -> usize {
    // SAFETY: a query to our own list.
    let n = unsafe { SendMessageW(list, windows::Win32::UI::WindowsAndMessaging::LB_GETCOUNT, None, None) }.0;
    usize::try_from(n).unwrap_or(0)
}

/// One row of the list, drawn in full: the other lists cut a long row with an ellipsis, this one keeps the whole
/// name so the horizontal scroll reaches its end. The selection and the focus as the other lists draw them.
pub fn draw_row(d: &DRAWITEMSTRUCT, row: &str, palette: &Palette, font: HFONT, dpi: u32) {
    let selected = d.itemState.0 & ODS_SELECTED.0 != 0;
    let focused = d.itemState.0 & ODS_FOCUS.0 != 0;
    let (back, fore) = if selected { (palette.selected_background, palette.selected_text) } else { (palette.background, palette.text) };
    let pad = s(ROW_PAD_DIP, dpi);
    let mut r = RECT { left: d.rcItem.left + pad, top: d.rcItem.top, right: d.rcItem.right.max(d.rcItem.left + pad), bottom: d.rcItem.bottom };
    let mut wide: Vec<u16> = row.encode_utf16().collect();
    // SAFETY: a brush made, used and deleted here, and drawing into the device context the list handed us.
    unsafe {
        let b = CreateSolidBrush(back.colorref());
        FillRect(d.hDC, &d.rcItem, b);
        let _ = DeleteObject(b.into());
        if focused {
            controls::frame(d.hDC, &d.rcItem, fore);
        }
        let old = SelectObject(d.hDC, font.into());
        SetBkMode(d.hDC, TRANSPARENT);
        SetTextColor(d.hDC, fore.colorref());
        DrawTextW(d.hDC, &mut wide, &mut r, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
        SelectObject(d.hDC, old);
    }
}

/// The box and 加入 in a row `f`: 加入 at its width (at most half the row), the box in the rest.
fn field_and_button(f: RECT, dpi: u32) -> (RECT, RECT) {
    let room = f.right - f.left;
    let bw = s(BUTTON_WIDTH_DIP, dpi).min(room / 2);
    let gap = s(BUTTON_GAP_DIP, dpi);
    let fw = (room - bw - gap).max(0);
    let bl = f.left + fw + gap;
    (RECT { right: f.left + fw, ..f }, RECT { left: bl, right: (bl + bw).min(f.right.max(bl)), ..f })
}

/// Where the page's items go in a page `width` wide, before scrolling, and the content's height. The first block:
/// the switch, its note, 不呼出名单, its note, the list, 移除's row; the second: 程序文件名, the box with 加入, the pick
/// button, the result line. Each note is as tall as its lines + 1 at the column's width (PR 5's estimate).
pub fn places(dpi: u32, width: i32) -> ([RECT; 10], i32) {
    let one: &[i32] = &[0];
    let column_px = flow(width, dpi, &[(one, one)]).items.first().map_or(0, |r| r.right - r.left);
    let column = (i64::from(column_px) * 96 / i64::from(dpi.max(1))) as i32;
    let note = |t: &str| s(super::hotkeys::text_height_dip(t, column), dpi);
    let left = [s(CHECK_DIP, dpi), note(text::FULLSCREEN_NOTE), s(LABEL_DIP, dpi), note(text::LIST_NOTE), s(LIST_DIP, dpi), s(FIELD_DIP, dpi)];
    let right = [s(LABEL_DIP, dpi), s(FIELD_DIP, dpi), s(FIELD_DIP, dpi), s(RESULT_DIP, dpi)];
    let f = flow(width, dpi, &[(&left, &right)]);
    let mut items = [RECT::default(); 10];
    for (i, r) in f.items.iter().take(10).enumerate() {
        items[i] = *r;
    }
    (items, f.height)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Finding 18 of review round 2: the six reasons `typed` gives, in its order. Not saved and the outside edit come
    /// from the hub, not from `typed`.
    #[test]
    fn typed_says_why_a_name_is_refused() {
        let long = format!("{}.exe", "a".repeat(252));
        for (name, why) in [
            ("   ", text::EMPTY_NAME),
            (long.as_str(), text::TOO_LONG),
            ("..", text::DOTS),
            ("a\u{7}.exe", text::CONTROL),
            ("C:\\game.exe", text::NOT_A_FILE_NAME),
            ("FinalTools.EXE", text::OURS),
        ] {
            assert_eq!(typed(name).err(), Some(why), "{name:?}");
        }
        assert!(typed(" game.exe ").is_ok());
    }

    #[test]
    fn the_menu_lists_each_program_once_by_program_name_equality() {
        let list = NoSummonList::new([ProgramName::new("listed.exe").unwrap()]);
        let names = ["\u{c9}.exe", "\u{e9}.EXE", "LISTED.exe", "finaltools.exe", "tool.exe"].map(String::from);
        let shown: Vec<String> = menu(names, &list).iter().map(|n| n.as_str().to_string()).collect();
        assert_eq!(shown.len(), 2, "{shown:?}");
        assert!(shown.contains(&"\u{c9}.exe".to_string()) && shown.contains(&"tool.exe".to_string()), "the first spelling kept: {shown:?}");
    }

    /// Sketch 8.1's fit: at the four page widths of PR 5's table (columns of 240, 256, 296 and 279 DIP) and at 96 and
    /// 144 DPI, each note is as tall as its estimated lines + 1, the result line holds four lines, and the items of a
    /// block go down the page without overlapping.
    #[test]
    fn the_notes_and_the_result_line_hold_their_texts_at_every_width() {
        for (dpi, widths) in [(96, [512, 544, 304, 287]), (144, [768, 816, 456, 430])] {
            for width in widths {
                let (items, height) = places(dpi, width);
                let column = ((items[0].right - items[0].left) as i64 * 96 / dpi as i64) as i32;
                let h = |r: RECT| r.bottom - r.top;
                assert!(h(items[1]) >= s(super::super::hotkeys::text_height_dip(text::FULLSCREEN_NOTE, column), dpi), "the switch's note at {width}, DPI {dpi}");
                assert!(h(items[3]) >= s(super::super::hotkeys::text_height_dip(text::LIST_NOTE, column), dpi), "the list's note at {width}, DPI {dpi}");
                assert!(h(items[9]) >= s(4 * 20, dpi), "the result line: four lines at {width}, DPI {dpi}");
                for block in [&items[0..6], &items[6..10]] {
                    for pair in block.windows(2) {
                        assert!(pair[0].bottom <= pair[1].top, "{pair:?} overlap at {width}, DPI {dpi}");
                    }
                }
                assert!(height >= items.iter().map(|r| r.bottom).max().unwrap_or(0), "the content height holds every item");
            }
        }
    }

    #[test]
    fn two_entries_that_shorten_alike_are_labelled_in_full() {
        let entries = menu(["abcdefghijklmnAA12345.exe", "abcdefghijklmnBB12345.exe"].map(String::from), &NoSummonList::default());
        assert_eq!(labels(&entries), ["abcdefghijklmnAA12345.exe", "abcdefghijklmnBB12345.exe"]);
    }
}
