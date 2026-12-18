//! The controls of PR 9's pages (剪贴板历史, 动作, 数据, 关于) in one column: each item is a label, a switch, a list, a
//! field, a row of buttons or a read-only text box, made with [`super::controls`] and placed top to bottom. The page
//! modules say which items a page has; this module creates, places, colours and destroys them.

use windows::core::w;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::HFONT;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, SetWindowPos, ShowWindow, ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY, SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE,
    SW_SHOWNA, WINDOW_STYLE, WS_TABSTOP, WS_VSCROLL,
};

use super::controls;
use super::launcher::Role;
use super::layout::{scale as s, BLOCK_GAP_DIP, INSET_DIP, ITEM_GAP_DIP};

/// A line of text, in logical pixels.
pub const LINE_DIP: i32 = 20;
const SWITCH_DIP: i32 = 22;
const FIELD_DIP: i32 = 26;
const BUTTON_DIP: i32 = 28;
const ROW_DIP: i32 = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Label,
    Switch,
    /// A list that shows every row.
    Choice,
    /// A list that scrolls, `rows` high.
    List,
    Field,
    Button,
    /// A read-only text box that scrolls, `rows` lines high.
    Text,
}

/// One control and where it goes.
#[derive(Clone, Copy, Debug)]
pub struct Item {
    pub id: u16,
    pub hwnd: HWND,
    pub kind: Kind,
    pub role: Role,
    /// Height in logical pixels.
    height: i32,
    /// Width in logical pixels; `None` is the column's width.
    width: Option<i32>,
    /// Placed to the right of the item before it, in the same row.
    beside: bool,
    /// A block starts here: more room above.
    block: bool,
    pub hidden: bool,
}

/// A page's items, in tab order.
#[derive(Debug, Default)]
pub struct Form {
    pub items: Vec<Item>,
    next_block: bool,
    failed: bool,
}

impl Form {
    /// `size` is the height and the width, in logical pixels.
    fn push(&mut self, made: Option<HWND>, id: u16, kind: Kind, role: Role, size: (i32, Option<i32>), beside: bool) {
        let (height, width) = size;
        let Some(hwnd) = made else {
            self.failed = true;
            return;
        };
        let block = std::mem::take(&mut self.next_block);
        self.items.push(Item { id, hwnd, kind, role, height, width, beside, block, hidden: false });
    }

    /// The next item starts a block.
    pub fn gap(&mut self) {
        self.next_block = true;
    }

    /// A label `lines` lines high.
    pub fn label(&mut self, host: HWND, id: u16, text: &str, role: Role, lines: i32) {
        self.push(controls::label(host, text, id), id, Kind::Label, role, (lines * LINE_DIP, None), false);
    }

    pub fn switch(&mut self, host: HWND, id: u16, text: &str) {
        self.push(controls::check_box(host, text, id), id, Kind::Switch, Role::Text, (SWITCH_DIP, None), false);
    }

    pub fn choice(&mut self, host: HWND, id: u16, rows: &[&str], width: i32) {
        let n = rows.len() as i32;
        self.push(controls::choice_list(host, rows, id), id, Kind::Choice, Role::Text, (n * ROW_DIP + 2, Some(width)), false);
    }

    /// A list with no rows yet, `rows` rows high.
    pub fn list(&mut self, host: HWND, id: u16, rows: i32) {
        let made = controls::scroll_list(host, id);
        self.push(made, id, Kind::List, Role::Text, (rows * ROW_DIP + 2, None), false);
    }

    pub fn field(&mut self, host: HWND, id: u16, width: Option<i32>) {
        self.push(controls::number_field(host, id), id, Kind::Field, Role::Text, (FIELD_DIP, width), false);
    }

    /// A button; `beside` puts it to the right of the item before it.
    pub fn button(&mut self, host: HWND, id: u16, text: &str, width: i32, beside: bool) {
        self.push(controls::push_button(host, text, id), id, Kind::Button, Role::Text, (BUTTON_DIP, Some(width)), beside);
    }

    pub fn text(&mut self, host: HWND, id: u16, text: &str, rows: i32) {
        let style = WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE((ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32);
        let made = controls::child(host, w!("EDIT"), "", style, id);
        if let Some(e) = made {
            controls::set_own_text(e, &text.replace('\n', "\r\n"));
        }
        self.push(made, id, Kind::Text, Role::Text, (rows * LINE_DIP + 4, None), false);
    }

    /// Whether every control was made; a page with a missing one is destroyed and not shown.
    pub fn whole(&self) -> bool {
        !self.failed
    }

    pub fn hwnd(&self, id: u16) -> HWND {
        self.items.iter().find(|i| i.id == id).map_or(HWND::default(), |i| i.hwnd)
    }

    pub fn item_of(&self, hwnd: HWND) -> Option<&Item> {
        self.items.iter().find(|i| i.hwnd == hwnd)
    }

    pub fn all(&self) -> Vec<HWND> {
        self.items.iter().map(|i| i.hwnd).collect()
    }

    /// The controls the page host frames: fields, lists and text boxes that show.
    pub fn framed(&self) -> Vec<HWND> {
        self.items.iter().filter(|i| !i.hidden && matches!(i.kind, Kind::Field | Kind::Choice | Kind::List | Kind::Text)).map(|i| i.hwnd).collect()
    }

    pub fn role(&self, hwnd: HWND) -> Role {
        self.item_of(hwnd).map_or(Role::Text, |i| i.role)
    }

    pub fn first_focus(&self) -> HWND {
        self.items.iter().find(|i| !i.hidden && i.kind != Kind::Label).map_or(HWND::default(), |i| i.hwnd)
    }

    pub fn set_font(&self, font: HFONT, dpi: u32) {
        for i in &self.items {
            controls::set_font(i.hwnd, font);
            if matches!(i.kind, Kind::Choice | Kind::List) {
                controls::set_row_height(i.hwnd, s(ROW_DIP, dpi));
            }
        }
    }

    /// Shows or hides the item `id`; a hidden item takes no room.
    pub fn show(&mut self, id: u16, on: bool) {
        if let Some(i) = self.items.iter_mut().find(|i| i.id == id) {
            i.hidden = !on;
            // SAFETY: showing or hiding our own control.
            unsafe {
                let _ = ShowWindow(i.hwnd, if on { SW_SHOWNA } else { SW_HIDE });
            }
        }
    }

    /// Places every item that shows in a column `width` wide; the content's height.
    pub fn layout(&self, dpi: u32, width: i32, scroll: i32) -> i32 {
        let inset = s(INSET_DIP, dpi);
        let column = (width - 2 * inset).max(1);
        let mut y = inset;
        let mut row: Option<(i32, i32, i32)> = None; // (top, right edge, height)
        // A hidden item that began a row (and whether it began a block): the next shown item of that row begins it
        // instead of going beside what is above, which would put it past the right edge.
        let mut lead: Option<bool> = None;
        for i in &self.items {
            if i.hidden {
                if !i.beside {
                    lead = Some(i.block);
                }
                continue;
            }
            let (beside, block) = match lead.take() {
                Some(block) if i.beside => (false, block),
                _ => (i.beside, i.block),
            };
            let h = s(i.height, dpi);
            let w = i.width.map_or(column, |w| s(w, dpi).min(column));
            let (left, top) = match row {
                Some((top, right, _)) if beside => (right + s(ITEM_GAP_DIP, dpi), top),
                Some((top, _, rh)) => {
                    let gap = if block { s(BLOCK_GAP_DIP, dpi) } else { s(ITEM_GAP_DIP, dpi) };
                    (inset, top + rh + gap)
                }
                None => (inset, y),
            };
            let framed = matches!(i.kind, Kind::Field | Kind::Choice | Kind::List | Kind::Text);
            let r = RECT { left, top: top - scroll, right: left + w, bottom: top - scroll + h };
            let r = if framed { RECT { left: r.left + 1, top: r.top + 1, right: r.right - 1, bottom: r.bottom - 1 } } else { r };
            place(i.hwnd, r);
            let rh = match row {
                Some((rt, _, rh)) if beside && rt == top => rh.max(h),
                _ => h,
            };
            row = Some((top, left + w, rh));
            y = top + rh;
        }
        y + inset
    }

    pub fn destroy(&self) {
        for i in &self.items {
            // SAFETY: destroying our own controls.
            unsafe {
                let _ = DestroyWindow(i.hwnd);
            }
        }
    }
}

fn place(h: HWND, r: RECT) {
    // SAFETY: moving our own control.
    unsafe {
        let _ = SetWindowPos(h, None, r.left, r.top, (r.right - r.left).max(0), (r.bottom - r.top).max(0), SWP_NOZORDER | SWP_NOACTIVATE);
    }
}
