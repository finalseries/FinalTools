//! The 输入窗 page: 01's settings (REQ-409). Two choice lists, two check boxes and two number fields, each number
//! field with a line under it for the reason a value was refused.

use std::cell::Cell;

use ft_launcher_core::settings::Settings;
use ft_prefs_core::fields::{position_index, position_label, retention_index, retention_label, Change, LauncherEdit, LauncherField, LimitField, POSITIONS};
use ft_prefs_core::groups::RETENTION;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::HFONT;
use windows::Win32::UI::Controls::EM_SETMARGINS;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, SendMessageW, SetWindowPos, BN_CLICKED, BN_DOUBLECLICKED, EC_LEFTMARGIN, EC_RIGHTMARGIN, EN_CHANGE, EN_KILLFOCUS, EN_MAXTEXT,
    LBN_SELCHANGE, SWP_NOACTIVATE, SWP_NOZORDER,
};

use super::controls;
use super::layout::{flow, scale as s};

const ID_POSITION: u16 = 110;
const ID_RETENTION: u16 = 111;
const ID_SEARCH: u16 = 112;
const ID_RECENTS: u16 = 113;
const ID_PINNED: u16 = 114;
const ID_RECENTS_LIMIT: u16 = 115;
const ID_LABEL: u16 = 130;

/// Heights and widths in logical pixels.
const LABEL_DIP: i32 = 20;
const ROW_DIP: i32 = 24;
const CHECK_DIP: i32 = 22;
const FIELD_DIP: i32 = 24;
/// Two lines, so the longest reason fits a narrow column and nothing moves when it shows (4.3).
const REASON_DIP: i32 = 40;
const NUMBER_LABEL_DIP: i32 = 112;
const FIELD_WIDTH_DIP: i32 = 64;
const HINT_GAP_DIP: i32 = 8;
const FIELD_MARGIN_DIP: i32 = 4;

thread_local! {
    /// Which field each reason line speaks for, left then right, so a refresh of another field leaves it alone.
    static REASON_OF: Cell<[Option<LauncherField>; 2]> = const { Cell::new([None, None]) };
}

/// The page's controls, in tab order after the page list.
#[derive(Clone, Copy, Debug)]
pub struct Page {
    pub position_label: HWND,
    pub position: HWND,
    pub retention_label: HWND,
    pub retention: HWND,
    pub search: HWND,
    pub recents: HWND,
    pub pinned_label: HWND,
    pub pinned: HWND,
    pub pinned_hint: HWND,
    pub pinned_reason: HWND,
    pub recents_limit_label: HWND,
    pub recents_limit: HWND,
    pub recents_limit_hint: HWND,
    pub recents_limit_reason: HWND,
}

/// How a control's text is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Text,
    /// The range beside a field.
    Secondary,
    /// A reason line.
    Warning,
}

/// What a field's reason line does when the field shows the value in effect (4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason<'a> {
    /// Says why a value was refused.
    Say(&'a str),
    /// Cleared if it spoke for the field: a commit of the field, or a change of it from outside.
    Clear,
    /// Left as it is: Esc puts back only the typed text (Q6).
    Keep,
}

/// What a control's notification means for the waiting changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Nothing,
    /// The user changed a number field's text.
    Typed(LimitField),
    /// The control cut an insertion into a number field (`EN_MAXTEXT`).
    Cut(LimitField),
    /// A number field lost the focus.
    Left,
    /// A choice or a check box: one edit, made at once.
    Picked(Change),
}

fn hint_text(f: LimitField) -> String {
    let r = f.range();
    format!("{}～{}", r.start(), r.end())
}

impl Page {
    /// Creates the page's controls in `host`, showing `now`. On any failure the ones made go and `None` returns.
    pub fn create(host: HWND, now: &Settings) -> Option<Page> {
        let mut made: Vec<HWND> = Vec::new();
        let mut add = |h: Option<HWND>| -> Option<HWND> {
            let h = h?;
            made.push(h);
            Some(h)
        };
        let build = |add: &mut dyn FnMut(Option<HWND>) -> Option<HWND>| -> Option<Page> {
            let positions: Vec<&str> = POSITIONS.iter().map(|p| position_label(*p)).collect();
            let retentions: Vec<&str> = RETENTION.iter().map(|r| retention_label(*r)).collect();
            Some(Page {
                position_label: add(controls::label(host, "呼出位置", ID_LABEL))?,
                position: add(controls::choice_list(host, &positions, ID_POSITION))?,
                retention_label: add(controls::label(host, "输入保留时间", ID_LABEL + 1))?,
                retention: add(controls::choice_list(host, &retentions, ID_RETENTION))?,
                search: add(controls::check_box(host, "搜索本机应用", ID_SEARCH))?,
                recents: add(controls::check_box(host, "显示最近区", ID_RECENTS))?,
                pinned_label: add(controls::label(host, "固定区显示数量", ID_LABEL + 2))?,
                pinned: add(controls::number_field(host, ID_PINNED))?,
                pinned_hint: add(controls::label(host, &hint_text(LimitField::Pinned), ID_LABEL + 3))?,
                pinned_reason: add(controls::label(host, "", ID_LABEL + 4))?,
                recents_limit_label: add(controls::label(host, "最近区显示数量", ID_LABEL + 5))?,
                recents_limit: add(controls::number_field(host, ID_RECENTS_LIMIT))?,
                recents_limit_hint: add(controls::label(host, &hint_text(LimitField::Recents), ID_LABEL + 6))?,
                recents_limit_reason: add(controls::label(host, "", ID_LABEL + 7))?,
            })
        };
        let page = build(&mut add);
        let Some(page) = page else {
            for h in made {
                // SAFETY: destroying the controls this call made.
                unsafe {
                    let _ = DestroyWindow(h);
                }
            }
            return None;
        };
        REASON_OF.with(|r| r.set([None, None]));
        for f in ALL {
            page.write(f, now);
        }
        Some(page)
    }

    /// Every control, for the font.
    pub fn all(&self) -> [HWND; 14] {
        [
            self.position_label,
            self.position,
            self.retention_label,
            self.retention,
            self.search,
            self.recents,
            self.pinned_label,
            self.pinned,
            self.pinned_hint,
            self.pinned_reason,
            self.recents_limit_label,
            self.recents_limit,
            self.recents_limit_hint,
            self.recents_limit_reason,
        ]
    }

    /// The controls whose frame the page host paints: the lists and the fields.
    pub fn framed(&self) -> [HWND; 4] {
        [self.position, self.retention, self.pinned, self.recents_limit]
    }

    /// The font at `dpi`, and what follows from it: the lists' row height and the fields' margins.
    pub fn set_font(&self, font: HFONT, dpi: u32) {
        for c in self.all() {
            controls::set_font(c, font);
        }
        controls::set_row_height(self.position, s(ROW_DIP, dpi));
        controls::set_row_height(self.retention, s(ROW_DIP, dpi));
        let m = s(FIELD_MARGIN_DIP, dpi) as usize & 0xFFFF;
        for f in [self.pinned, self.recents_limit] {
            // SAFETY: a message to our own field.
            unsafe {
                SendMessageW(f, EM_SETMARGINS, Some(WPARAM((EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize)), Some(LPARAM((m | (m << 16)) as isize)));
            }
        }
    }

    /// Places the controls in a page `width` wide, scrolled down by `scroll`. Returns the content's height.
    pub fn layout(&self, dpi: u32, width: i32, scroll: i32) -> i32 {
        let label = s(LABEL_DIP, dpi);
        let row = s(ROW_DIP, dpi);
        let list = |n: i32| n * row + 2;
        let check = s(CHECK_DIP, dpi);
        let field = s(FIELD_DIP, dpi);
        let reason = s(REASON_DIP, dpi);
        let f = flow(
            width,
            dpi,
            &[
                (&[label, list(POSITIONS.len() as i32)], &[label, list(RETENTION.len() as i32)]),
                (&[check], &[check]),
                (&[field, reason], &[field, reason]),
            ],
        );
        let at = |r: RECT| RECT { left: r.left, top: r.top - scroll, right: r.right, bottom: r.bottom - scroll };
        let inset = |r: RECT| RECT { left: r.left + 1, top: r.top + 1, right: r.right - 1, bottom: r.bottom - 1 };
        let items: Vec<RECT> = f.items.iter().map(|r| at(*r)).collect();
        let [pl, p, rl, r, sa, sr, pin_row, pin_reason, rec_row, rec_reason] = items[..] else { return f.height };
        place(self.position_label, pl);
        place(self.position, inset(p));
        place(self.retention_label, rl);
        place(self.retention, inset(r));
        place(self.search, sa);
        place(self.recents, sr);
        // A label is one line high, centred on the field's row.
        let centred = |row: RECT| {
            let top = row.top + (row.bottom - row.top - label) / 2;
            RECT { top, bottom: top + label, ..row }
        };
        let number_row = |row: RECT, l: HWND, edit: HWND, hint: HWND| {
            let lw = s(NUMBER_LABEL_DIP, dpi).min(row.right - row.left);
            let fw = s(FIELD_WIDTH_DIP, dpi);
            let fl = row.left + lw;
            place(l, centred(RECT { right: fl, ..row }));
            place(edit, inset(RECT { left: fl, right: fl + fw, ..row }));
            let hl = fl + fw + s(HINT_GAP_DIP, dpi);
            place(hint, centred(RECT { left: hl, right: row.right.max(hl), ..row }));
        };
        number_row(pin_row, self.pinned_label, self.pinned, self.pinned_hint);
        place(self.pinned_reason, pin_reason);
        number_row(rec_row, self.recents_limit_label, self.recents_limit, self.recents_limit_hint);
        place(self.recents_limit_reason, rec_reason);
        f.height
    }

    /// What a notification from control `id` means.
    pub fn command(&self, id: u16, code: u32) -> Said {
        let edit = |e: LauncherEdit| Said::Picked(Change::Edit(e));
        match (id, code) {
            (ID_POSITION, LBN_SELCHANGE) => controls::selected_row(self.position)
                .and_then(|r| POSITIONS.get(r))
                .map_or(Said::Nothing, |p| edit(LauncherEdit::Position(*p))),
            (ID_RETENTION, LBN_SELCHANGE) => controls::selected_row(self.retention)
                .and_then(|r| RETENTION.get(r))
                .map_or(Said::Nothing, |r| edit(LauncherEdit::Retention(*r))),
            // A quick second click arrives as a double click; it turns the switch over as well.
            (ID_SEARCH, BN_CLICKED | BN_DOUBLECLICKED) => edit(LauncherEdit::SearchApps(controls::toggle(self.search))),
            (ID_RECENTS, BN_CLICKED | BN_DOUBLECLICKED) => edit(LauncherEdit::ShowRecents(controls::toggle(self.recents))),
            (ID_PINNED | ID_RECENTS_LIMIT, _) => {
                let f = if id == ID_PINNED { LimitField::Pinned } else { LimitField::Recents };
                match code {
                    EN_CHANGE if !controls::own_text() => Said::Typed(f),
                    EN_MAXTEXT => Said::Cut(f),
                    EN_KILLFOCUS => Said::Left,
                    _ => Said::Nothing,
                }
            }
            _ => Said::Nothing,
        }
    }

    pub fn field_control(&self, f: LimitField) -> HWND {
        match f {
            LimitField::Pinned => self.pinned,
            LimitField::Recents => self.recents_limit,
        }
    }

    /// The number field `hwnd` is, if it is one.
    pub fn number_field(&self, hwnd: HWND) -> Option<LimitField> {
        [LimitField::Pinned, LimitField::Recents].into_iter().find(|f| self.field_control(*f) == hwnd)
    }

    /// A number field's whole text.
    pub fn text(&self, f: LimitField) -> String {
        crate::dialogs::text_of(self.field_control(f))
    }

    pub fn role(&self, h: HWND) -> Role {
        if h == self.pinned_reason || h == self.recents_limit_reason {
            Role::Warning
        } else if h == self.pinned_hint || h == self.recents_limit_hint {
            Role::Secondary
        } else {
            Role::Text
        }
    }

    pub fn first_focus(&self) -> HWND {
        self.position
    }

    /// The fields whose values differ between `before` and `now`, and that `keep` does not protect, show `now`. A
    /// field whose value changed loses its reason (4.3), protected or not: a protected field keeps only its text.
    pub fn refresh(&self, before: &Settings, now: &Settings, keep: impl Fn(LauncherField) -> bool) {
        for f in ALL {
            if !differs(f, before, now) {
                continue;
            }
            if keep(f) {
                self.clear_reason(f);
            } else {
                self.show(f, now, Reason::Clear);
            }
        }
    }

    /// Field `f` shows the value in effect, and its reason line does as `reason` says.
    pub fn show(&self, f: LauncherField, now: &Settings, reason: Reason) {
        self.write(f, now);
        match reason {
            Reason::Say(text) => {
                REASON_OF.with(|r| {
                    let mut owners = r.get();
                    owners[side_of(f)] = Some(f);
                    r.set(owners);
                });
                controls::set_label(self.reason_line(f), text);
            }
            Reason::Clear => self.clear_reason(f),
            Reason::Keep => {}
        }
    }

    /// Field `f`'s reason line goes blank if it holds `f`'s reason; the field's text is left as it is.
    fn clear_reason(&self, f: LauncherField) {
        let side = side_of(f);
        let mut owners = REASON_OF.with(|r| r.get());
        if owners[side] == Some(f) {
            owners[side] = None;
            REASON_OF.with(|r| r.set(owners));
            controls::set_label(self.reason_line(f), "");
        }
    }

    /// The line under field `f`'s column that says why its value was refused.
    pub fn reason_line(&self, f: LauncherField) -> HWND {
        if side_of(f) == 0 {
            self.pinned_reason
        } else {
            self.recents_limit_reason
        }
    }

    /// Whether a refusal of field `f` shows on screen now.
    pub fn shows_reason(&self, f: LauncherField) -> bool {
        REASON_OF.with(|r| r.get())[side_of(f)] == Some(f) && !controls::label_text(self.reason_line(f)).is_empty()
    }

    /// The control that shows field `f`.
    pub fn control(&self, f: LauncherField) -> HWND {
        match f {
            LauncherField::Position => self.position,
            LauncherField::Retention => self.retention,
            LauncherField::SearchApps => self.search,
            LauncherField::ShowRecents => self.recents,
            LauncherField::PinnedLimit => self.pinned,
            LauncherField::RecentsLimit => self.recents_limit,
        }
    }

    fn write(&self, f: LauncherField, now: &Settings) {
        match f {
            LauncherField::Position => controls::select_row(self.position, Some(position_index(now.summon_position))),
            LauncherField::Retention => controls::select_row(self.retention, retention_index(now.input_retention)),
            LauncherField::SearchApps => controls::set_checked(self.search, now.search_local_apps),
            LauncherField::ShowRecents => controls::set_checked(self.recents, now.show_recents),
            LauncherField::PinnedLimit => controls::set_own_text(self.pinned, &LimitField::Pinned.shown(now)),
            LauncherField::RecentsLimit => controls::set_own_text(self.recents_limit, &LimitField::Recents.shown(now)),
        }
    }

    /// The reason lines' texts, left then right.
    pub fn reasons(&self) -> [String; 2] {
        [controls::label_text(self.pinned_reason), controls::label_text(self.recents_limit_reason)]
    }

    pub fn destroy(&self) {
        for c in self.all() {
            // SAFETY: destroying our own controls.
            unsafe {
                let _ = DestroyWindow(c);
            }
        }
    }
}

/// Every field, in the page's order.
pub const ALL: [LauncherField; 6] = [
    LauncherField::Position,
    LauncherField::Retention,
    LauncherField::SearchApps,
    LauncherField::ShowRecents,
    LauncherField::PinnedLimit,
    LauncherField::RecentsLimit,
];

/// The column a field sits in: its reason shows on that column's line. Only the number fields are ever refused by
/// their own check; a choice refused by the store (unreachable, 5.1) speaks on its column's line.
fn side_of(f: LauncherField) -> usize {
    match f {
        LauncherField::Position | LauncherField::SearchApps | LauncherField::PinnedLimit => 0,
        LauncherField::Retention | LauncherField::ShowRecents | LauncherField::RecentsLimit => 1,
    }
}

fn differs(f: LauncherField, a: &Settings, b: &Settings) -> bool {
    match f {
        LauncherField::Position => a.summon_position != b.summon_position,
        LauncherField::Retention => a.input_retention != b.input_retention,
        LauncherField::SearchApps => a.search_local_apps != b.search_local_apps,
        LauncherField::ShowRecents => a.show_recents != b.show_recents,
        LauncherField::PinnedLimit => a.pinned_limit != b.pinned_limit,
        LauncherField::RecentsLimit => a.recents_limit != b.recents_limit,
    }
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

    #[test]
    fn every_field_has_a_side_and_a_difference() {
        let a = Settings::default();
        for f in ALL {
            assert!(side_of(f) < 2);
            assert!(!differs(f, &a, &a));
        }
        let b = Settings { pinned_limit: a.pinned_limit + 1, ..a.clone() };
        assert_eq!(ALL.iter().filter(|f| differs(**f, &a, &b)).count(), 1);
    }

    #[test]
    fn hints_name_the_store_ranges() {
        assert_eq!(hint_text(LimitField::Pinned), "1～50");
        assert_eq!(hint_text(LimitField::Recents), "1～50");
    }
}
