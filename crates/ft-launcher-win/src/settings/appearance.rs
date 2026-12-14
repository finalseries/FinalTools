//! The 外观 page (04-preferences' REQ-412, REQ-413): 主题模式, 主题色 with its eight presets and 自定义, the
//! 自定义颜色 field with 选择颜色…, and the lines under them. As the 常规 page, it holds no value of its own: what it
//! shows comes from the app through [`AppearanceHooks`], and an edit goes back through them.

use std::cell::Cell;

use ft_prefs_core::palette::{colour_refusal_text, parse_colour_text, AccentUse, BadColour, Shade};
use ft_prefs_core::prefs::{Accent, Preset, ThemeMode};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{InvalidateRect, HFONT};
use windows::Win32::UI::Controls::EM_SETMARGINS;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, SendMessageW, SetWindowPos, BN_CLICKED, BN_DOUBLECLICKED, EC_LEFTMARGIN, EC_RIGHTMARGIN, EN_CHANGE, EN_KILLFOCUS, EN_MAXTEXT,
    LBN_SELCHANGE, SWP_NOACTIVATE, SWP_NOZORDER,
};

use super::controls;
use super::launcher::Role;
use super::layout::{flow, scale as s, BLOCK_GAP_DIP, INSET_DIP};
use crate::theme::Rgb;

const ID_THEME_LABEL: u16 = 140;
const ID_THEME: u16 = 141;
const ID_ACCENT_LABEL: u16 = 142;
const ID_ACCENT: u16 = 143;
const ID_CUSTOM_LABEL: u16 = 144;
const ID_CUSTOM: u16 = 145;
const ID_PICK: u16 = 146;
const ID_REASON: u16 = 147;
const ID_NOTE: u16 = 148;
const ID_HIGH_CONTRAST: u16 = 149;

/// Heights and widths in logical pixels, as the 输入窗 page's.
const LABEL_DIP: i32 = 20;
const ROW_DIP: i32 = 24;
const FIELD_DIP: i32 = 24;
/// Two lines, so the longest reason fits a narrow column and nothing moves when it shows.
const LINE_DIP: i32 = 40;
/// The high-contrast line in a column of two: three lines, as the narrowest column of two takes it.
const HIGH_CONTRAST_DIP: i32 = 60;
const FIELD_WIDTH_DIP: i32 = 96;
const BUTTON_WIDTH_DIP: i32 = 96;
const BUTTON_GAP_DIP: i32 = 8;
const FIELD_MARGIN_DIP: i32 = 4;

/// What the page shows: the two settings as the preferences hold them, the shade the theme mode gives on this
/// system, and whether high contrast is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppearanceNow {
    pub theme: ThemeMode,
    pub accent: Accent,
    pub shade: Shade,
    pub high_contrast: bool,
}

/// The stored part of what the page shows: the theme mode and the accent. An edit is applied against the pair it was
/// made on (R13, S5).
pub type Stored = (ThemeMode, Accent);

impl AppearanceNow {
    /// R13: what the preferences store, the only part a stale check compares. `shade` and `high_contrast` follow
    /// the system and never make an edit stale.
    pub fn stored(&self) -> Stored {
        (self.theme, self.accent)
    }

    /// The accent chosen and drawn in [`Self::shade`].
    pub fn accent_use(&self) -> AccentUse {
        ft_prefs_core::palette::accent_use(self.accent, self.shade)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppearanceEdit {
    Theme(ThemeMode),
    Accent(Accent),
}

/// How the app answered an edit; the same three answers as the 常规 page's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppearanceDone {
    Applied(AppearanceNow),
    Stale(AppearanceNow),
    Refused { reason: String, now: AppearanceNow },
}

/// R13: after a stale drain, what the apply does with the edit made on `base` (a list edit: the pair shown; the
/// picker: the pair when the dialog opened; typed text: the pair at its first change, S5), now that the values are
/// `now`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterDrain {
    /// The stored theme and accent are as the edit saw them: only unrelated settings changed, so the edit is made
    /// again on the fresh preferences.
    Retry,
    /// The theme or the accent changed under the edit: `Stale`, the rows and the field refreshed, the pending edit
    /// cleared so losing the focus cannot replay it.
    Conflict,
}

pub fn after_drain(base: Stored, now: &AppearanceNow) -> AfterDrain {
    if base == now.stored() {
        AfterDrain::Retry
    } else {
        AfterDrain::Conflict
    }
}

/// S5 and S6: the colour field's typed edit. The stored pair is taken at the first text change and kept across
/// refreshes, so a file change shown while the user types still conflicts at commit and at retry. The cut marker
/// is PR 2's (`EN_MAXTEXT`, either order of the two notifications, as `fields::Pending` keeps it): a cut insertion is
/// refused with the not-a-colour reason even when what remains parses. Every path that ends the edit (commit,
/// refusal, Esc, page switch, close, destruction) goes through [`TypedEdit::take`], which leaves nothing behind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TypedEdit {
    base: Option<Stored>,
    cut: bool,
    /// A cut reported before the text it cut: it marks the next text change.
    cut_next: bool,
    /// The field lost the focus with this text: a commit is posted for it (as PR 2's `left()` queues the text).
    left: bool,
}

impl TypedEdit {
    /// Nothing typed.
    pub const fn new() -> TypedEdit {
        TypedEdit { base: None, cut: false, cut_next: false, left: false }
    }

    /// The edit in `cell`, which holds nothing afterwards: the one way an edit ends, used by the commit
    /// ([`commit`]), Esc, a page switch and the window's destruction.
    pub fn take(cell: &Cell<TypedEdit>) -> TypedEdit {
        cell.replace(TypedEdit::new())
    }

    /// The user changed the field's text (`EN_CHANGE`): the first change takes `shown`'s stored pair as the base,
    /// later ones keep it; a cut reported just before marks the edit. Text typed after the field was left is being
    /// edited again: the posted commit leaves it to the next focus loss.
    pub fn typed(&mut self, shown: &AppearanceNow) {
        if self.base.is_none() {
            self.base = Some(shown.stored());
        }
        if self.cut_next {
            self.cut = true;
            self.cut_next = false;
        }
        self.left = false;
    }

    /// The field lost the focus (`EN_KILLFOCUS`): typed text is marked for the posted commit. True if there was any,
    /// so the caller posts the commit (as `fields::Pending::left`).
    pub fn leave(&mut self) -> bool {
        self.cut_next = false;
        self.left = self.base.is_some();
        self.left
    }

    /// Whether typed text waits for the commit posted at focus loss.
    pub fn is_left(&self) -> bool {
        self.left
    }

    /// The control cut an insertion (`EN_MAXTEXT`): marks the edit, or the next text change when none is typed yet.
    pub fn cut(&mut self) {
        if self.base.is_some() {
            self.cut = true;
        } else {
            self.cut_next = true;
        }
    }

    /// The pair the typed text was made on; `None` while nothing is typed.
    pub fn base(&self) -> Option<Stored> {
        self.base
    }

    pub fn is_cut(&self) -> bool {
        self.cut
    }
}

/// What committing the typed text comes to (R12, REQ-405, S5, S6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Commit {
    /// Nothing was typed: nothing to do, nothing refused.
    Nothing,
    /// Refused: nothing is saved, the field shows the value in effect and the reason line says this.
    Refuse(String),
    /// The colour already shown, on the values the text was typed on: the field shows it again and the reason line
    /// clears; nothing is saved.
    Keep,
    /// The custom colour, applied against the pair the text was typed on.
    Apply(ft_actions_core::tools::Rgb, Stored),
}

/// What a row chosen in 主题模式 or 主题色 came to, with the field's typed text committed first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chose {
    /// The typed text was refused: the choice is held, and the next choice goes through.
    Held,
    /// The typed colour was not applied (stale, a conflict, a failed save): the list action stops and the apply's
    /// reason stays shown.
    Stopped,
    /// The list's edit equals the value now stored: nothing more is applied.
    Skipped,
    /// The list's edit was handed to the apply; true when it was applied.
    Applied(bool),
}

/// The list path (R12, R13, sketch 5.2): a row chosen while the field may hold typed text. `edit` is the list's edit,
/// worked out against `shown`, the pair shown when the row was chosen; `typed` is the field's commit decision
/// ([`commit`]); `last_custom` the last custom colour of this opening. `apply` hands one edit and its base to the app
/// and returns the stored pair after it when it was applied, `None` otherwise.
///
/// The typed text goes first. A refusal holds the choice. A typed colour that is not applied stops the list action.
/// Only a typed colour applied advances the base the list's edit is made on; otherwise it is `shown`. 自定义 takes the
/// last custom colour, the typed one once applied. A list edit equal to the value then stored is skipped, so 自定义
/// after a typed colour saves once.
pub fn choose(
    typed: Commit,
    edit: AppearanceEdit,
    shown: Stored,
    last_custom: Option<ft_actions_core::tools::Rgb>,
    apply: &mut dyn FnMut(AppearanceEdit, Stored) -> Option<Stored>,
) -> Chose {
    let (base, last_custom) = match typed {
        Commit::Refuse(_) => return Chose::Held,
        Commit::Nothing | Commit::Keep => (shown, last_custom),
        Commit::Apply(c, typed_base) => match apply(AppearanceEdit::Accent(Accent::Custom(c)), typed_base) {
            Some(now) => (now, Some(c)),
            None => return Chose::Stopped,
        },
    };
    let edit = match edit {
        AppearanceEdit::Accent(Accent::Custom(c)) => AppearanceEdit::Accent(Accent::Custom(last_custom.unwrap_or(c))),
        e => e,
    };
    let stored_already = match edit {
        AppearanceEdit::Theme(t) => t == base.0,
        AppearanceEdit::Accent(a) => a == base.1,
    };
    if stored_already {
        return Chose::Skipped;
    }
    Chose::Applied(apply(edit, base).is_some())
}

/// Ends the typed edit in `cell` and decides its commit: `text` is the field's text, `shown` the values the page
/// shows. A cut insertion (S6) is refused as not a colour whatever is left of it; text that is no colour is refused;
/// a colour equal to the shown colour on the base pair is kept; any other colour is applied against the base pair
/// (S5). The window and the unit tests both commit through this.
pub fn commit(cell: &Cell<TypedEdit>, text: &str, shown: Option<&AppearanceNow>) -> Commit {
    let typed = TypedEdit::take(cell);
    let Some(base) = typed.base() else { return Commit::Nothing };
    let parsed = if typed.is_cut() { Err(BadColour::NotColour) } else { parse_colour_text(text) };
    match parsed {
        Err(why) => Commit::Refuse(colour_refusal_text(text, why)),
        Ok(c) if shown.is_some_and(|n| n.stored() == base && n.accent_use().chosen == c) => Commit::Keep,
        Ok(c) => Commit::Apply(c, base),
    }
}

#[derive(Clone, Copy)]
pub struct AppearanceHooks {
    /// The values the page shows now; `None` if the app state is in use.
    pub current: fn() -> Option<AppearanceNow>,
    /// Applies one edit against the values the page showed, saves it under the store's generation and repaints
    /// every window of the program in the new palette before it returns (K-402).
    pub apply: fn(AppearanceEdit, Stored) -> AppearanceDone,
}

/// The texts of the sketch's section 15.
pub mod text {
    pub const THEME: &str = "主题模式";
    pub const THEME_ROWS: [&str; 3] = ["跟随系统", "浅色", "深色"];
    pub const ACCENT: &str = "主题色";
    pub const CUSTOM_ROW: &str = "自定义";
    pub const CUSTOM: &str = "自定义颜色";
    pub const PICK: &str = "选择颜色…";
    pub const HIGH_CONTRAST: &str = "系统已开启高对比度，主题模式与主题色暂不生效；关闭高对比度后恢复。";

    pub fn preset_label(p: ft_prefs_core::prefs::Preset) -> &'static str {
        use ft_prefs_core::prefs::Preset;
        match p {
            Preset::Blue => "蓝色",
            Preset::Teal => "青色",
            Preset::Green => "绿色",
            Preset::Purple => "紫色",
            Preset::Pink => "粉色",
            Preset::Red => "红色",
            Preset::Orange => "橙色",
            Preset::Graphite => "石墨",
        }
    }
}

/// The list rows' theme modes, in order.
pub const THEMES: [ThemeMode; 3] = [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark];

/// The 自定义 row: the last of the accent list.
pub const CUSTOM_ROW: usize = Preset::ALL.len();

/// The accent list's row for an accent: a preset's place in [`Preset::ALL`], or the last row for 自定义.
pub fn accent_row(a: Accent) -> usize {
    match a {
        Accent::Preset(p) => Preset::ALL.iter().position(|q| *q == p).unwrap_or(0),
        Accent::Custom(_) => CUSTOM_ROW,
    }
}

/// The theme list's row for a theme mode.
pub fn theme_row(t: ThemeMode) -> usize {
    THEMES.iter().position(|m| *m == t).unwrap_or(0)
}

/// The swatch drawn in accent row `row`: the colour drawn for that preset in the page's shade. The 自定义 row shows
/// the custom colour drawn; while a preset is chosen, the colour choosing 自定义 would apply, drawn: `last_custom`
/// (the last custom colour of this opening, R12), or the shown preset's colour when there is none.
pub fn swatch(row: usize, now: &AppearanceNow, last_custom: Option<ft_actions_core::tools::Rgb>) -> Option<Rgb> {
    let drawn = |a: Accent| ft_prefs_core::palette::accent_use(a, now.shade).drawn.into();
    match Preset::ALL.get(row) {
        Some(p) => Some(drawn(Accent::Preset(*p))),
        None if row == CUSTOM_ROW => match now.accent {
            Accent::Custom(_) => Some(drawn(now.accent)),
            Accent::Preset(_) => Some(drawn(Accent::Custom(last_custom.unwrap_or(now.accent_use().chosen)))),
        },
        None => None,
    }
}

/// The text the field shows for `now`: the colour chosen, as `#RRGGBB` (a preset's colour in the page's shade).
pub fn field_text(now: &AppearanceNow) -> String {
    now.accent_use().chosen.hex()
}

/// The note under the field (Q3 a): only while the colour drawn differs from the colour chosen and high contrast is
/// off; presets never need it.
pub fn note_text(now: &AppearanceNow) -> String {
    let u = now.accent_use();
    if u.adjusted() && !now.high_contrast {
        ft_prefs_core::palette::adjusted_note(u.drawn)
    } else {
        String::new()
    }
}

/// What a notification on the page asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppearanceSaid {
    Nothing,
    /// A list row chosen: one edit, made at once. Choosing 自定义 commits the last custom colour of this opening of
    /// the window, or the shown preset's colour when there is none (R12).
    Edit(AppearanceEdit),
    /// The field's text changed.
    Typed,
    /// The field cut an insertion (`EN_MAXTEXT`, S6).
    Cut,
    /// The field lost the focus: typed text, and only typed text, is committed by a posted commit (R12, as PR 2's
    /// `left()`).
    Left,
    /// 选择颜色… was pressed.
    Pick,
}

/// The page's controls, in tab order after the page list.
#[derive(Clone, Copy, Debug)]
pub struct Page {
    pub theme_label: HWND,
    pub theme: HWND,
    pub accent_label: HWND,
    pub accent: HWND,
    pub custom_label: HWND,
    pub custom: HWND,
    pub pick: HWND,
    /// Why typed text was refused (Warning).
    pub reason: HWND,
    /// That the colour drawn differs from the colour chosen (Secondary, Q3 a).
    pub note: HWND,
    pub high_contrast: HWND,
}

impl Page {
    /// Creates the page's controls in `host`, showing `now`. On any failure the ones made go and `None` returns.
    pub fn create(host: HWND, now: &AppearanceNow) -> Option<Page> {
        let mut made: Vec<HWND> = Vec::new();
        let mut add = |h: Option<HWND>| -> Option<HWND> {
            let h = h?;
            made.push(h);
            Some(h)
        };
        let build = |add: &mut dyn FnMut(Option<HWND>) -> Option<HWND>| -> Option<Page> {
            let mut accents: Vec<&str> = Preset::ALL.iter().map(|p| text::preset_label(*p)).collect();
            accents.push(text::CUSTOM_ROW);
            Some(Page {
                theme_label: add(controls::label(host, text::THEME, ID_THEME_LABEL))?,
                theme: add(controls::choice_list(host, &text::THEME_ROWS, ID_THEME))?,
                accent_label: add(controls::label(host, text::ACCENT, ID_ACCENT_LABEL))?,
                accent: add(controls::choice_list(host, &accents, ID_ACCENT))?,
                custom_label: add(controls::label(host, text::CUSTOM, ID_CUSTOM_LABEL))?,
                // S6: PR 2's field, with the limit raised to the largest a one-line edit takes.
                custom: add(controls::number_field(host, ID_CUSTOM))?,
                pick: add(controls::push_button(host, text::PICK, ID_PICK))?,
                reason: add(controls::label(host, "", ID_REASON))?,
                note: add(controls::label(host, "", ID_NOTE))?,
                high_contrast: add(controls::label(host, "", ID_HIGH_CONTRAST))?,
            })
        };
        let page = build(&mut add);
        let Some(page) = page else {
            destroy_all(&made);
            return None;
        };
        page.refresh(now, false);
        Some(page)
    }

    pub fn all(&self) -> [HWND; 10] {
        [
            self.theme_label,
            self.theme,
            self.accent_label,
            self.accent,
            self.custom_label,
            self.custom,
            self.pick,
            self.reason,
            self.note,
            self.high_contrast,
        ]
    }

    /// The controls whose frame the page host paints: the lists and the field, as on the 输入窗 page.
    pub fn framed(&self) -> [HWND; 3] {
        [self.theme, self.accent, self.custom]
    }

    /// The font at `dpi`, and what follows from it: the lists' row height and the field's margins.
    pub fn set_font(&self, font: HFONT, dpi: u32) {
        for c in self.all() {
            controls::set_font(c, font);
        }
        controls::set_row_height(self.theme, s(ROW_DIP, dpi));
        controls::set_row_height(self.accent, s(ROW_DIP, dpi));
        let m = s(FIELD_MARGIN_DIP, dpi) as usize & 0xFFFF;
        // SAFETY: a message to our own field.
        unsafe {
            SendMessageW(self.custom, EM_SETMARGINS, Some(WPARAM((EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize)), Some(LPARAM((m | (m << 16)) as isize)));
        }
    }

    /// Places the controls in a page `width` wide, scrolled down by `scroll`. Returns the content's height.
    pub fn layout(&self, dpi: u32, width: i32, scroll: i32) -> i32 {
        let (items, height) = places(dpi, width);
        let at = |r: RECT| RECT { left: r.left, top: r.top - scroll, right: r.right, bottom: r.bottom - scroll };
        let inset = |r: RECT| RECT { left: r.left + 1, top: r.top + 1, right: r.right - 1, bottom: r.bottom - 1 };
        let [tl, t, al, a, cl, field_row, reason, note, hc] = items.map(at);
        place(self.theme_label, tl);
        place(self.theme, inset(t));
        place(self.accent_label, al);
        place(self.accent, inset(a));
        place(self.custom_label, cl);
        let fw = s(FIELD_WIDTH_DIP, dpi).min(field_row.right - field_row.left);
        place(self.custom, inset(RECT { right: field_row.left + fw, ..field_row }));
        let bl = field_row.left + fw + s(BUTTON_GAP_DIP, dpi);
        let br = (bl + s(BUTTON_WIDTH_DIP, dpi)).min(field_row.right.max(bl));
        place(self.pick, RECT { left: bl, right: br, ..field_row });
        place(self.reason, reason);
        place(self.note, note);
        place(self.high_contrast, hc);
        height
    }

    /// What a notification from control `id` means, on values `now`.
    pub fn command(&self, id: u16, code: u32, now: &AppearanceNow) -> AppearanceSaid {
        match (id, code) {
            (ID_THEME, LBN_SELCHANGE) => match controls::selected_row(self.theme).and_then(|r| THEMES.get(r)) {
                Some(t) if *t != now.theme => AppearanceSaid::Edit(AppearanceEdit::Theme(*t)),
                _ => AppearanceSaid::Nothing,
            },
            (ID_ACCENT, LBN_SELCHANGE) => match controls::selected_row(self.accent) {
                Some(r) if r == accent_row(now.accent) => AppearanceSaid::Nothing,
                Some(r) => match Preset::ALL.get(r) {
                    Some(p) => AppearanceSaid::Edit(AppearanceEdit::Accent(Accent::Preset(*p))),
                    // 自定义 from a preset: the shown preset's colour, which the window replaces with its last custom
                    // colour when it has one (R12).
                    None if r == CUSTOM_ROW => AppearanceSaid::Edit(AppearanceEdit::Accent(Accent::Custom(now.accent_use().chosen))),
                    None => AppearanceSaid::Nothing,
                },
                None => AppearanceSaid::Nothing,
            },
            (ID_CUSTOM, EN_CHANGE) if !controls::own_text() => AppearanceSaid::Typed,
            (ID_CUSTOM, EN_MAXTEXT) => AppearanceSaid::Cut,
            (ID_CUSTOM, EN_KILLFOCUS) => AppearanceSaid::Left,
            (ID_PICK, BN_CLICKED | BN_DOUBLECLICKED) => AppearanceSaid::Pick,
            _ => AppearanceSaid::Nothing,
        }
    }

    pub fn role(&self, h: HWND) -> Role {
        if h == self.reason {
            Role::Warning
        } else if h == self.note || h == self.high_contrast {
            Role::Secondary
        } else {
            Role::Text
        }
    }

    pub fn first_focus(&self) -> HWND {
        self.theme
    }

    /// Both lists, the note and the high-contrast line show `now`; the field shows the colour chosen unless
    /// `keep_typed` (text typed and not yet committed stays, REQ-406).
    pub fn refresh(&self, now: &AppearanceNow, keep_typed: bool) {
        controls::select_row(self.theme, Some(theme_row(now.theme)));
        controls::select_row(self.accent, Some(accent_row(now.accent)));
        // The swatches follow the shade and the custom colour.
        // SAFETY: repainting our own list.
        unsafe {
            let _ = InvalidateRect(Some(self.accent), None, false);
        }
        if !keep_typed {
            controls::set_own_text(self.custom, &field_text(now));
        }
        controls::set_label(self.note, &note_text(now));
        controls::set_label(self.high_contrast, if now.high_contrast { text::HIGH_CONTRAST } else { "" });
    }

    /// The field's text as typed.
    pub fn typed(&self) -> String {
        crate::dialogs::text_of(self.custom)
    }

    /// Sets the reason line; empty clears it.
    pub fn say(&self, text: &str) {
        controls::set_label(self.reason, text);
    }

    pub fn reason_text(&self) -> String {
        controls::label_text(self.reason)
    }

    pub fn destroy(&self) {
        destroy_all(&self.all());
    }
}

/// Where the page's items go in a page `width` wide, before scrolling, and the content's height. In order: the
/// 主题模式 label and list, the 主题色 label and list, the 自定义颜色 label, the field's row, the reason line, the note and
/// the high-contrast line.
///
/// In two columns a column is too narrow for the note with a wide colour (it broke before its `。` at 144 DPI), so the
/// note is a row of its own across the page under the field's block, and the high-contrast line beside that block has
/// three lines, as many as it takes in the narrowest column. The page then still fits the window's default size. In
/// one column the column is already the page's width and nothing moves.
fn places(dpi: u32, width: i32) -> ([RECT; 9], i32) {
    let label = s(LABEL_DIP, dpi);
    let row = s(ROW_DIP, dpi);
    let list = |n: usize| n as i32 * row + 2;
    let field = s(FIELD_DIP, dpi);
    let line = s(LINE_DIP, dpi);
    let lists: (&[i32], &[i32]) = (&[label, list(THEMES.len())], &[label, list(CUSTOM_ROW + 1)]);
    let empty = RECT::default();
    if !flow(width, dpi, &[]).two_columns {
        let f = flow(width, dpi, &[lists, (&[label, field, line], &[line, line])]);
        let item = |i: usize| f.items.get(i).copied().unwrap_or(empty);
        return (std::array::from_fn(item), f.height);
    }
    let f = flow(width, dpi, &[lists, (&[label, field, line], &[s(HIGH_CONTRAST_DIP, dpi)])]);
    let item = |i: usize| f.items.get(i).copied().unwrap_or(empty);
    let inset = s(INSET_DIP, dpi);
    let top = f.height - inset + s(BLOCK_GAP_DIP, dpi);
    let note = RECT { left: inset, top, right: inset + (width - 2 * inset).max(1), bottom: top + line };
    ([item(0), item(1), item(2), item(3), item(4), item(5), item(6), note, item(7)], note.bottom + inset)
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

    fn overlap(a: RECT, b: RECT) -> bool {
        a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
    }

    /// In two columns the note is a row across the page under the field's block and the high-contrast line, three
    /// lines high, sits beside that block; the page still fits the default window. In one column nothing moves.
    #[test]
    fn the_note_runs_across_the_page_in_two_columns() {
        for dpi in [96, 120, 144, 192] {
            for (width_dip, two) in [(544, true), (504 + 2 * INSET_DIP, true), (304, false)] {
                let width = s(width_dip, dpi);
                let (r, height) = places(dpi, width);
                let inset = s(INSET_DIP, dpi);
                let (label, field, line) = (s(LABEL_DIP, dpi), s(FIELD_DIP, dpi), s(LINE_DIP, dpi));
                let list = |n: usize| n as i32 * s(ROW_DIP, dpi) + 2;
                let before = flow(width, dpi, &[(&[label, list(THEMES.len())], &[label, list(CUSTOM_ROW + 1)]), (&[label, field, line], &[line, line])]);
                assert_eq!(before.two_columns, two, "{width_dip} DIP at {dpi}");
                for a in 0..9 {
                    assert!(r[a].left >= inset && r[a].right <= width - inset, "item {a} inside the page, {width_dip} DIP at {dpi}: {r:?}");
                    for b in a + 1..9 {
                        assert!(!overlap(r[a], r[b]), "items {a} and {b} overlap, {width_dip} DIP at {dpi}: {r:?}");
                    }
                }
                if two {
                    assert_eq!((r[7].left, r[7].right, r[7].bottom - r[7].top), (inset, width - inset, line), "the note across, {width_dip} DIP at {dpi}");
                    let lowest = r[..7].iter().chain([&r[8]]).map(|x| x.bottom).max().unwrap_or(0);
                    assert!(r[7].top > lowest, "the note under the rest, {width_dip} DIP at {dpi}: {r:?}");
                    let hc = (r[8].top, r[8].bottom - r[8].top);
                    assert_eq!(hc, (before.items[7].top, s(HIGH_CONTRAST_DIP, dpi)), "the high-contrast line where the note was");
                    assert_eq!(height, r[7].bottom + inset);
                    // The default client area (720 by 460) leaves a page host of 460 less two margins.
                    if width_dip == 544 {
                        assert!(height <= s(460 - 24, dpi), "the page fits the default window at {dpi}: {height}");
                    }
                } else {
                    assert_eq!((r.to_vec(), height), (before.items, before.height), "one column: nothing moves");
                }
            }
        }
    }

    fn now(theme: ThemeMode, accent: Accent, shade: Shade, high_contrast: bool) -> AppearanceNow {
        AppearanceNow { theme, accent, shade, high_contrast }
    }

    const BLUE: Accent = Accent::Preset(Preset::Blue);
    const GREEN: Accent = Accent::Preset(Preset::Green);

    /// R13: a change of the system's shade or of high contrast alone leaves the stored values: retry.
    #[test]
    fn a_system_change_alone_retries() {
        let base = now(ThemeMode::System, BLUE, Shade::Light, false).stored();
        assert_eq!(after_drain(base, &now(ThemeMode::System, BLUE, Shade::Dark, false)), AfterDrain::Retry);
        assert_eq!(after_drain(base, &now(ThemeMode::System, BLUE, Shade::Light, true)), AfterDrain::Retry);
        assert_eq!(after_drain(base, &now(ThemeMode::System, BLUE, Shade::Dark, true)), AfterDrain::Retry);
    }

    /// R13: a file change of the theme or the accent under the edit is a conflict, never a retry over it.
    #[test]
    fn a_stored_change_is_a_conflict() {
        let base = now(ThemeMode::System, BLUE, Shade::Light, false).stored();
        assert_eq!(after_drain(base, &now(ThemeMode::Dark, BLUE, Shade::Dark, false)), AfterDrain::Conflict);
        assert_eq!(after_drain(base, &now(ThemeMode::System, GREEN, Shade::Light, false)), AfterDrain::Conflict);
        let custom = Accent::Custom(ft_actions_core::tools::Rgb(0x3A, 0x7B, 0xD5));
        let other = Accent::Custom(ft_actions_core::tools::Rgb(0x3A, 0x7B, 0xD6));
        assert_eq!(after_drain((ThemeMode::Light, custom), &now(ThemeMode::Light, other, Shade::Light, false)), AfterDrain::Conflict);
    }

    /// S5: typed on (system, blue), a refresh shows a file's (system, green), more typing, then the commit: the base
    /// is still (system, blue), so `after_drain` gives `Conflict`.
    #[test]
    fn a_typed_edit_keeps_its_first_base_across_a_refresh() {
        let mut e = TypedEdit::new();
        assert_eq!(e.base(), None);
        let shown = now(ThemeMode::System, BLUE, Shade::Light, false);
        e.typed(&shown);
        let refreshed = now(ThemeMode::System, GREEN, Shade::Light, false);
        e.typed(&refreshed);
        assert_eq!(e.base(), Some((ThemeMode::System, BLUE)));
        assert_eq!(after_drain(e.base().unwrap(), &refreshed), AfterDrain::Conflict);
        // Against the rows shown it would have been a retry over the file's change (V-B2).
        assert_eq!(after_drain(refreshed.stored(), &refreshed), AfterDrain::Retry);
    }

    fn cell_with(steps: &[fn(&mut TypedEdit, &AppearanceNow)], shown: &AppearanceNow) -> Cell<TypedEdit> {
        let cell = Cell::new(TypedEdit::new());
        for step in steps {
            let mut e = cell.get();
            step(&mut e, shown);
            cell.set(e);
        }
        cell
    }

    fn typed(e: &mut TypedEdit, shown: &AppearanceNow) {
        e.typed(shown);
    }

    fn cut(e: &mut TypedEdit, _: &AppearanceNow) {
        e.cut();
    }

    fn leave(e: &mut TypedEdit, _: &AppearanceNow) {
        let _ = e.leave();
    }

    /// S5: the shared take ends the edit: its base, both cut marks and the focus-loss mark go, so the next edit takes
    /// its own base and no mark carries over. Esc, a page switch and the window's destruction end the edit with it.
    #[test]
    fn taking_a_typed_edit_leaves_nothing_behind() {
        let shown = now(ThemeMode::Dark, BLUE, Shade::Dark, false);
        let cell = cell_with(&[typed, cut, leave], &shown);
        let taken = TypedEdit::take(&cell);
        assert_eq!(taken.base(), Some((ThemeMode::Dark, BLUE)));
        assert!(taken.is_cut() && taken.is_left());
        assert_eq!(cell.get(), TypedEdit::default(), "the cell holds nothing after the take");
        // A cut waiting for its text goes too.
        let cell = cell_with(&[cut], &shown);
        let _ = TypedEdit::take(&cell);
        let mut e = cell.get();
        e.typed(&now(ThemeMode::Light, GREEN, Shade::Light, false));
        assert!(!e.is_cut(), "no mark survives the take");
        assert_eq!(e.base(), Some((ThemeMode::Light, GREEN)), "the next edit takes its own base");
        assert_eq!(TypedEdit::new(), TypedEdit::default());
    }

    /// S5: every commit decision ends the edit, refused or not.
    #[test]
    fn every_commit_ends_the_edit() {
        let shown = now(ThemeMode::Light, BLUE, Shade::Light, false);
        for text in ["", "abc", "#005FB8", "#123456"] {
            let cell = cell_with(&[typed, cut, leave], &shown);
            let _ = commit(&cell, text, Some(&shown));
            assert_eq!(cell.get(), TypedEdit::default(), "after a cut commit of {text:?}");
            let cell = cell_with(&[typed], &shown);
            let _ = commit(&cell, text, Some(&shown));
            assert_eq!(cell.get(), TypedEdit::default(), "after a commit of {text:?}");
        }
    }

    /// S6: `EN_MAXTEXT` before or after the text change marks the edit, and the commit then refuses it as not a
    /// colour even though what is left (`#123456`) parses.
    #[test]
    fn a_cut_in_either_order_is_refused_even_when_the_rest_parses() {
        let shown = now(ThemeMode::System, BLUE, Shade::Light, false);
        let refused = Commit::Refuse("「#123456」不是颜色，请填 #RRGGBB 形式的颜色".to_string());
        let before = cell_with(&[cut], &shown);
        assert!(!before.get().is_cut() && before.get().base().is_none(), "the mark waits for the text");
        let before = cell_with(&[cut, typed], &shown);
        assert!(before.get().is_cut());
        assert_eq!(commit(&before, "#123456", Some(&shown)), refused, "EN_MAXTEXT before EN_CHANGE");
        let after = cell_with(&[typed, cut], &shown);
        assert_eq!(commit(&after, "#123456", Some(&shown)), refused, "EN_MAXTEXT after EN_CHANGE");
        let none = cell_with(&[typed, typed], &shown);
        assert_eq!(commit(&none, "#123456", Some(&shown)), Commit::Apply(ft_actions_core::tools::Rgb(0x12, 0x34, 0x56), shown.stored()));
        // A cut reported and then left before any text: the next text is not marked.
        let left_first = cell_with(&[cut, leave, typed], &shown);
        assert_eq!(commit(&left_first, "#123456", Some(&shown)), Commit::Apply(ft_actions_core::tools::Rgb(0x12, 0x34, 0x56), shown.stored()));
    }

    /// R12, REQ-405, S5: nothing typed commits nothing; text that is no colour, or none, is refused with its reason;
    /// the colour shown on the base pair is kept; another colour, or the shown one after a file changed the pair, is
    /// applied against the base pair, so the apply's stale check sees the change.
    #[test]
    fn the_commit_decision() {
        let shown = now(ThemeMode::Light, BLUE, Shade::Light, false);
        assert_eq!(commit(&Cell::new(TypedEdit::new()), "abc", Some(&shown)), Commit::Nothing);
        assert_eq!(commit(&cell_with(&[typed], &shown), "abc", Some(&shown)), Commit::Refuse("「abc」不是颜色，请填 #RRGGBB 形式的颜色".to_string()));
        assert_eq!(commit(&cell_with(&[typed], &shown), " ", Some(&shown)), Commit::Refuse("不能为空，请填 #RRGGBB 形式的颜色".to_string()));
        assert_eq!(commit(&cell_with(&[typed], &shown), "#005fb8", Some(&shown)), Commit::Keep);
        let base = shown.stored();
        assert_eq!(commit(&cell_with(&[typed], &shown), "#005FB8", None), Commit::Apply(ft_actions_core::tools::Rgb(0x00, 0x5F, 0xB8), base));
        let file = now(ThemeMode::Dark, BLUE, Shade::Dark, false);
        let c = commit(&cell_with(&[typed], &shown), "#005FB8", Some(&file));
        assert_eq!(c, Commit::Apply(ft_actions_core::tools::Rgb(0x00, 0x5F, 0xB8), base));
        assert_eq!(after_drain(base, &file), AfterDrain::Conflict);
    }

    /// A stand-in for the app's apply: records each call and answers from `answers` in turn (`None`: not applied).
    struct FakeApply {
        calls: Vec<(AppearanceEdit, Stored)>,
        answers: Vec<Option<Stored>>,
    }

    impl FakeApply {
        fn new(answers: &[Option<Stored>]) -> FakeApply {
            FakeApply { calls: Vec::new(), answers: answers.iter().rev().copied().collect() }
        }

        fn run(&mut self, typed: Commit, edit: AppearanceEdit, shown: Stored, last: Option<ft_actions_core::tools::Rgb>) -> Chose {
            let calls = &mut self.calls;
            let answers = &mut self.answers;
            choose(typed, edit, shown, last, &mut |e, b| {
                calls.push((e, b));
                answers.pop().expect("an answer for each apply")
            })
        }
    }

    /// T2: a typed colour that meets a file change (stale) stops the list action: the list's edit is never applied, so
    /// nothing replaces the reason the stale apply showed; on the file's values it would have been made over the change.
    #[test]
    fn a_stale_typed_colour_stops_the_list_action() {
        let shown = (ThemeMode::Light, BLUE);
        let c = ft_actions_core::tools::Rgb(0x12, 0x34, 0x56);
        let mut f = FakeApply::new(&[None]);
        let orange = AppearanceEdit::Accent(Accent::Preset(Preset::Orange));
        assert_eq!(f.run(Commit::Apply(c, shown), orange, shown, None), Chose::Stopped);
        assert_eq!(f.calls, [(AppearanceEdit::Accent(Accent::Custom(c)), shown)], "the typed apply alone, on its base");
    }

    /// T2: 自定义 chosen after typing a new colour: the typed apply stores it, and the row's edit (now that colour) is
    /// the value stored, so it is skipped: one apply, one save.
    #[test]
    fn custom_after_a_typed_colour_applies_once() {
        let shown = (ThemeMode::Light, BLUE);
        let c = ft_actions_core::tools::Rgb(0x12, 0x34, 0x56);
        let after = (ThemeMode::Light, Accent::Custom(c));
        let mut f = FakeApply::new(&[Some(after)]);
        // The row's edit as `command` works it out on the shown preset: its colour, replaced by the last custom one.
        let row = AppearanceEdit::Accent(Accent::Custom(ft_actions_core::tools::Rgb(0x00, 0x5F, 0xB8)));
        assert_eq!(f.run(Commit::Apply(c, shown), row, shown, None), Chose::Skipped);
        assert_eq!(f.calls.len(), 1, "one apply: {:?}", f.calls);
    }

    /// T2: a typed colour and a different theme are two edits: the theme goes on the pair the typed apply left.
    #[test]
    fn a_typed_colour_and_a_theme_apply_twice() {
        let shown = (ThemeMode::Light, BLUE);
        let c = ft_actions_core::tools::Rgb(0x12, 0x34, 0x56);
        let after = (ThemeMode::Light, Accent::Custom(c));
        let mut f = FakeApply::new(&[Some(after), Some((ThemeMode::Dark, Accent::Custom(c)))]);
        let dark = AppearanceEdit::Theme(ThemeMode::Dark);
        assert_eq!(f.run(Commit::Apply(c, shown), dark, shown, None), Chose::Applied(true));
        assert_eq!(f.calls, [(AppearanceEdit::Accent(Accent::Custom(c)), shown), (dark, after)]);
    }

    /// T2: a refused text holds the choice with no apply; nothing typed, or the shown colour kept, applies the
    /// list's edit on the pair shown; 自定义 from a preset takes the last custom colour.
    #[test]
    fn the_list_path_without_a_typed_apply() {
        let shown = (ThemeMode::Light, BLUE);
        let mut f = FakeApply::new(&[]);
        assert_eq!(f.run(Commit::Refuse("「abc」不是颜色，请填 #RRGGBB 形式的颜色".to_string()), AppearanceEdit::Theme(ThemeMode::Dark), shown, None), Chose::Held);
        assert!(f.calls.is_empty());
        for typed in [Commit::Nothing, Commit::Keep] {
            let mut f = FakeApply::new(&[None]);
            assert_eq!(f.run(typed, AppearanceEdit::Accent(GREEN), shown, None), Chose::Applied(false));
            assert_eq!(f.calls, [(AppearanceEdit::Accent(GREEN), shown)]);
        }
        let last = ft_actions_core::tools::Rgb(0x3A, 0x7B, 0xD5);
        let mut f = FakeApply::new(&[Some((ThemeMode::Light, Accent::Custom(last)))]);
        let row = AppearanceEdit::Accent(Accent::Custom(ft_actions_core::tools::Rgb(0x00, 0x5F, 0xB8)));
        assert_eq!(f.run(Commit::Nothing, row, shown, Some(last)), Chose::Applied(true));
        assert_eq!(f.calls, [(AppearanceEdit::Accent(Accent::Custom(last)), shown)]);
    }

    /// The focus-loss mark: set only with typed text, cleared by more typing and by the take.
    #[test]
    fn leaving_marks_only_typed_text() {
        let shown = now(ThemeMode::Light, BLUE, Shade::Light, false);
        let mut e = TypedEdit::new();
        assert!(!e.leave() && !e.is_left(), "nothing typed: no commit is posted");
        e.typed(&shown);
        assert!(e.leave() && e.is_left());
        e.typed(&shown);
        assert!(!e.is_left(), "typing again: the field is being edited");
        assert_eq!(e.base(), Some(shown.stored()), "the base stays");
    }

    #[test]
    fn rows_and_swatches() {
        for (i, p) in Preset::ALL.iter().enumerate() {
            assert_eq!(accent_row(Accent::Preset(*p)), i);
            assert!(!text::preset_label(*p).is_empty());
        }
        let custom = Accent::Custom(ft_actions_core::tools::Rgb(0xFF, 0xFF, 0xFF));
        assert_eq!(accent_row(custom), 8);
        for (i, t) in THEMES.iter().enumerate() {
            assert_eq!(theme_row(*t), i);
        }
        let light = now(ThemeMode::Light, BLUE, Shade::Light, false);
        assert_eq!(swatch(0, &light, None), Some(Rgb(0x00, 0x5F, 0xB8)));
        assert_eq!(swatch(0, &AppearanceNow { shade: Shade::Dark, ..light }, None), Some(Rgb(0x60, 0xCD, 0xFF)));
        // While a preset is chosen, 自定义 shows the colour choosing it would apply, drawn: the shown preset's colour
        // with no last custom colour, else the last custom colour, adjusted as any custom colour is.
        assert_eq!(swatch(CUSTOM_ROW, &light, None), Some(Rgb(0x00, 0x5F, 0xB8)));
        let white = ft_actions_core::tools::Rgb(0xFF, 0xFF, 0xFF);
        assert_eq!(swatch(CUSTOM_ROW, &light, Some(white)), Some(Rgb(0x76, 0x76, 0x76)), "the last custom colour, drawn");
        let k404 = now(ThemeMode::Light, custom, Shade::Light, false);
        assert_eq!(swatch(CUSTOM_ROW, &k404, None), Some(Rgb(0x76, 0x76, 0x76)), "the colour drawn");
        assert_eq!(swatch(CUSTOM_ROW + 1, &k404, None), None);
        assert_eq!(field_text(&k404), "#FFFFFF", "the colour chosen");
        assert_eq!(note_text(&k404), "为保证文字清晰，实际使用 #767676。");
        assert_eq!(note_text(&AppearanceNow { high_contrast: true, ..k404 }), "", "the note hides under high contrast");
        assert_eq!(note_text(&light), "", "presets never need it");
        assert_eq!(field_text(&light), "#005FB8");
    }
}
