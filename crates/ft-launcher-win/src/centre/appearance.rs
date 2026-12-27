//! The 外观 page (04-preferences' REQ-412, REQ-413): 主题模式, 主题色 with its eight presets and 自定义, the
//! 自定义颜色 field with 选择颜色…, the lines under them, and 固定区样式. As the 常规 page, it holds no value of its own: what it
//! shows comes from the app through [`AppearanceHooks`], and an edit goes back through them.

use std::cell::{Cell, RefCell};

use ft_launcher_core::settings::PinLook;
use ft_prefs_core::palette::{colour_refusal_text, parse_colour_text, AccentUse, BadColour};
use ft_prefs_core::prefs::{Accent, Preset, ThemeMode};
use ft_prefs_core::skin::Ground;

use super::kit::{self, Event, FieldText, Id, Item, Opt};
use crate::theme::Rgb;

pub const ID_THEME: Id = 141;
pub const ID_ACCENT: Id = 143;
pub const ID_CUSTOM: Id = 145;
/// The length of 自定义颜色 in UTF-16 units: `#RRGGBB`, the form REQ-413 names. An insertion that would take the
/// field past it is refused whole, as the old edit control's limit did (S6), not cut to fit.
pub const CUSTOM_UNITS: u32 = 7;
pub const ID_PICK: Id = 146;
pub const ID_PINS: Id = 147;

/// What the page shows: the settings as the preferences hold them, the ground the windows have on this system, and
/// whether high contrast is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppearanceNow {
    pub theme: ThemeMode,
    /// The accent in force: the one chosen, or while none is, the 外观主题's or the default.
    pub accent: Accent,
    /// The accent the person chose, if they did.
    pub chosen: Option<Accent>,
    pub pins: PinLook,
    pub ground: Ground,
    pub high_contrast: bool,
}

/// The stored part of what the page shows: the theme mode and the accent chosen, which the colour field's typed edit is about,
/// and the pinned area's look. An edit is applied against the values it was made on (R13, S5).
pub type Stored = (ThemeMode, Option<Accent>, PinLook);

impl AppearanceNow {
    /// R13: what the preferences store, the only part a stale check compares. `ground` and `high_contrast` follow
    /// the system and never make an edit stale.
    pub fn stored(&self) -> Stored {
        (self.theme, self.chosen, self.pins)
    }

    /// The accent in force and what is drawn for it on [`Self::ground`].
    pub fn accent_use(&self) -> AccentUse {
        ft_prefs_core::palette::accent_on(self.accent, self.ground)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppearanceEdit {
    Theme(ThemeMode),
    Accent(Accent),
    Pins(PinLook),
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
        AppearanceEdit::Accent(a) => Some(a) == base.1,
        AppearanceEdit::Pins(p) => p == base.2,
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
    use ft_common::lang::Text;
    use ft_common::tr;

    pub const THEME: Text = Text::new("主题模式", "Theme");
    pub const THEME_ROWS: [Text; 3] = [Text::new("跟随系统", "Same as Windows"), Text::new("浅色", "Light"), Text::new("深色", "Dark")];
    pub const ACCENT: Text = Text::new("主题色", "Accent color");
    pub const CUSTOM_ROW: Text = Text::new("自定义", "Custom");
    pub const CUSTOM: Text = Text::new("自定义颜色", "Custom color");
    pub const PICK: Text = Text::new("选择颜色…", "Choose color…");
    pub const PINS: Text = Text::new("固定区样式", "Pinned area style");
    /// In the order of `PinLook::ALL`.
    pub const PIN_ROWS: [Text; 3] = [Text::new("托盘", "Tray"), Text::new("简洁", "Simple"), Text::new("焦点", "Focus")];
    pub const PIN_NOTES: [Text; 3] = [
        Text::new("图标放在一块浅色托盘上，名称显示在输入行右端。", "The icons lie on a light tray, and the name shows at the right end of the input row."),
        Text::new("没有底色，最近使用的条目分成两栏。", "No background, and recent items in two columns."),
        Text::new("选中的图标放大，名称显示在它下面。", "The selected icon is larger, with its name below it."),
    ];
    pub const HIGH_CONTRAST: Text = Text::new("系统已开启高对比度，主题模式与主题色暂不生效；关闭高对比度后恢复。", "High contrast is on in Windows, so the theme and the accent color don't apply for now. They come back when high contrast is turned off.");

    pub fn preset_label(p: ft_prefs_core::prefs::Preset) -> &'static str {
        use ft_prefs_core::prefs::Preset;
        match p {
            Preset::Blue => tr!("蓝色", "Blue"),
            Preset::Teal => tr!("青色", "Teal"),
            Preset::Green => tr!("绿色", "Green"),
            Preset::Purple => tr!("紫色", "Purple"),
            Preset::Pink => tr!("粉色", "Pink"),
            Preset::Red => tr!("红色", "Red"),
            Preset::Orange => tr!("橙色", "Orange"),
            Preset::Graphite => tr!("石墨", "Graphite"),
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

/// The row of a look of the pinned area.
pub fn pins_row(look: PinLook) -> usize {
    PinLook::ALL.iter().position(|l| *l == look).unwrap_or(0)
}

/// The swatch drawn in accent row `row`: the colour drawn for that preset in the page's shade. The 自定义 row shows
/// the custom colour drawn; while a preset is chosen, the colour choosing 自定义 would apply, drawn: `last_custom`
/// (the last custom colour of this opening, R12), or the shown preset's colour when there is none.
pub fn swatch(row: usize, now: &AppearanceNow, last_custom: Option<ft_actions_core::tools::Rgb>) -> Option<Rgb> {
    let drawn = |a: Accent| ft_prefs_core::palette::accent_on(a, now.ground).drawn.into();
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
/// What the person did on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppearanceSaid {
    Nothing,
    /// An option chosen: one edit, made at once. Choosing 自定义 commits the last custom colour of this opening of
    /// the window, or the shown preset's colour when there is none (R12).
    Edit(AppearanceEdit),
    /// The field's text changed.
    Typed,
    /// The field refused an insertion past its length (S6, as `EN_MAXTEXT`).
    Cut,
    /// The field lost the focus: typed text, and only typed text, is committed (R12, as PR 2's `left()`).
    Left,
    /// Enter in the field.
    Commit,
    /// Esc in the field.
    Revert,
    /// 选择颜色… was pressed.
    Pick,
}

#[derive(Default)]
struct State {
    custom: FieldText,
    reason: String,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// The page is entered: the field shows the colour chosen and no reason shows.
pub fn enter(now: &AppearanceNow) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.custom.show(&field_text(now));
        s.reason.clear();
    });
}

/// What `event` means on values `now`.
pub fn said(event: &Event, now: &AppearanceNow) -> AppearanceSaid {
    match event {
        Event::Choose(ID_THEME, r) => match THEMES.get(*r) {
            Some(t) if *t != now.theme => AppearanceSaid::Edit(AppearanceEdit::Theme(*t)),
            _ => AppearanceSaid::Nothing,
        },
        Event::Choose(ID_PINS, r) => match PinLook::ALL.get(*r) {
            Some(l) if *l != now.pins => AppearanceSaid::Edit(AppearanceEdit::Pins(*l)),
            _ => AppearanceSaid::Nothing,
        },
        Event::Choose(ID_ACCENT, r) if *r == accent_row(now.accent) => AppearanceSaid::Nothing,
        Event::Choose(ID_ACCENT, r) => match Preset::ALL.get(*r) {
            Some(p) => AppearanceSaid::Edit(AppearanceEdit::Accent(Accent::Preset(*p))),
            // 自定义 from a preset: the shown preset's colour, which the window replaces with its last custom colour
            // when it has one (R12).
            None if *r == CUSTOM_ROW => AppearanceSaid::Edit(AppearanceEdit::Accent(Accent::Custom(now.accent_use().chosen))),
            None => AppearanceSaid::Nothing,
        },
        Event::Typed(ID_CUSTOM, text) => {
            STATE.with(|s| s.borrow_mut().custom.typed(text.clone()));
            AppearanceSaid::Typed
        }
        Event::Cut(ID_CUSTOM) => AppearanceSaid::Cut,
        Event::Blur(ID_CUSTOM) => AppearanceSaid::Left,
        Event::Enter(ID_CUSTOM) => AppearanceSaid::Commit,
        Event::Escape(ID_CUSTOM) => AppearanceSaid::Revert,
        Event::Click(ID_PICK) => AppearanceSaid::Pick,
        _ => AppearanceSaid::Nothing,
    }
}

/// The field shows the colour chosen unless `keep_typed` (text typed and not yet committed stays, REQ-406).
pub fn refresh(now: &AppearanceNow, keep_typed: bool) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let text = field_text(now);
        if keep_typed {
            s.custom.show_unless_typed(&text);
        } else if s.custom.is_typed() || s.custom.text() != text {
            s.custom.show(&text);
        }
    });
}

/// The field's text as it stands.
pub fn typed() -> String {
    STATE.with(|s| s.borrow().custom.text().to_string())
}

/// Sets the reason line; empty clears it.
pub fn say(text: &str) {
    STATE.with(|s| s.borrow_mut().reason = text.to_string());
}

pub fn reason_text() -> String {
    STATE.with(|s| s.borrow().reason.clone())
}

pub fn items(now: &AppearanceNow, last_custom: Option<ft_actions_core::tools::Rgb>, out: &mut Vec<Item>) {
    out.push(kit::choice(ID_THEME, text::THEME.s(), &text::THEME_ROWS.map(|t| t.s()), Some(theme_row(now.theme))));
    let accents = (0..=CUSTOM_ROW)
        .map(|row| Opt {
            label: Preset::ALL.get(row).map_or(text::CUSTOM_ROW.s(), |p| text::preset_label(*p)).to_string(),
            swatch: swatch(row, now, last_custom).map(|c| (c.0, c.1, c.2)),
        })
        .collect();
    out.push(Item::Choice { id: ID_ACCENT, label: text::ACCENT.to_string(), options: accents, selected: Some(accent_row(now.accent)), enabled: true });
    STATE.with(|s| {
        let s = s.borrow();
        out.push(s.custom.limited(ID_CUSTOM, text::CUSTOM.s(), CUSTOM_UNITS));
        out.push(kit::buttons([kit::button(ID_PICK, text::PICK.s())]));
        out.push(kit::warn(&s.reason));
    });
    out.push(kit::note(&note_text(now)));
    out.push(kit::note(if now.high_contrast { text::HIGH_CONTRAST.s() } else { "" }));
    let look = pins_row(now.pins);
    out.push(kit::choice(ID_PINS, text::PINS.s(), &text::PIN_ROWS.map(|t| t.s()), Some(look)));
    out.push(kit::note(text::PIN_NOTES[look].s()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_prefs_core::palette::Shade;

    fn now(theme: ThemeMode, accent: Accent, shade: Shade, high_contrast: bool) -> AppearanceNow {
        AppearanceNow { theme, accent, chosen: Some(accent), pins: PinLook::Tray, ground: Ground::plain(shade), high_contrast }
    }

    const BLUE: Accent = Accent::Preset(Preset::Blue);
    const GREEN: Accent = Accent::Preset(Preset::Green);

    /// S6 on the GPUI window: the field is seven units long (`#RRGGBB`), and the window's word that it refused an
    /// insertion is the cut that marks the edit.
    #[test]
    fn the_colour_field_has_a_length_and_its_cut_is_told() {
        let shown = now(ThemeMode::System, BLUE, Shade::Light, false);
        let mut page = Vec::new();
        items(&shown, None, &mut page);
        let field = page.iter().find_map(|i| match i {
            Item::Field { id: ID_CUSTOM, limit, .. } => Some(*limit),
            _ => None,
        });
        assert_eq!(field, Some(Some(CUSTOM_UNITS)));
        assert_eq!(CUSTOM_UNITS as usize, "#RRGGBB".encode_utf16().count());
        assert_eq!(said(&Event::Cut(ID_CUSTOM), &shown), AppearanceSaid::Cut);
        assert_eq!(said(&Event::Cut(ID_PICK), &shown), AppearanceSaid::Nothing, "another field's cut is not this one's");
    }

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
        assert_eq!(after_drain((ThemeMode::Light, Some(custom), PinLook::Tray), &now(ThemeMode::Light, other, Shade::Light, false)), AfterDrain::Conflict);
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
        assert_eq!(e.base(), Some((ThemeMode::System, Some(BLUE), PinLook::Tray)));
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
        assert_eq!(taken.base(), Some((ThemeMode::Dark, Some(BLUE), PinLook::Tray)));
        assert!(taken.is_cut() && taken.is_left());
        assert_eq!(cell.get(), TypedEdit::default(), "the cell holds nothing after the take");
        // A cut waiting for its text goes too.
        let cell = cell_with(&[cut], &shown);
        let _ = TypedEdit::take(&cell);
        let mut e = cell.get();
        e.typed(&now(ThemeMode::Light, GREEN, Shade::Light, false));
        assert!(!e.is_cut(), "no mark survives the take");
        assert_eq!(e.base(), Some((ThemeMode::Light, Some(GREEN), PinLook::Tray)), "the next edit takes its own base");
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

    /// REQ-413 under an 外观主题: while no accent was chosen the page shows the theme's; choosing any, the one the
    /// preferences start with too, makes it the person's own.
    #[test]
    fn the_themes_accent_shows_until_one_is_chosen() {
        let theirs = Accent::Custom(ft_actions_core::tools::Rgb(0xB3, 0x32, 0x6B));
        let shown = AppearanceNow { chosen: None, ..now(ThemeMode::Light, theirs, Shade::Light, false) };
        assert_eq!((field_text(&shown).as_str(), accent_row(shown.accent)), ("#B3326B", CUSTOM_ROW));
        let blue = AppearanceEdit::Accent(BLUE);
        assert_eq!(said(&Event::Choose(ID_ACCENT, accent_row(BLUE)), &shown), AppearanceSaid::Edit(blue));
        let mut f = FakeApply::new(&[Some((ThemeMode::Light, Some(BLUE), PinLook::Tray))]);
        assert_eq!(f.run(Commit::Nothing, blue, shown.stored(), None), Chose::Applied(true));
        assert_eq!(f.calls, [(blue, (ThemeMode::Light, None, PinLook::Tray))]);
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
        let shown = (ThemeMode::Light, Some(BLUE), PinLook::Tray);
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
        let shown = (ThemeMode::Light, Some(BLUE), PinLook::Tray);
        let c = ft_actions_core::tools::Rgb(0x12, 0x34, 0x56);
        let after = (ThemeMode::Light, Some(Accent::Custom(c)), PinLook::Tray);
        let mut f = FakeApply::new(&[Some(after)]);
        // The row's edit as `command` works it out on the shown preset: its colour, replaced by the last custom one.
        let row = AppearanceEdit::Accent(Accent::Custom(ft_actions_core::tools::Rgb(0x00, 0x5F, 0xB8)));
        assert_eq!(f.run(Commit::Apply(c, shown), row, shown, None), Chose::Skipped);
        assert_eq!(f.calls.len(), 1, "one apply: {:?}", f.calls);
    }

    /// T2: a typed colour and a different theme are two edits: the theme goes on the pair the typed apply left.
    #[test]
    fn a_typed_colour_and_a_theme_apply_twice() {
        let shown = (ThemeMode::Light, Some(BLUE), PinLook::Tray);
        let c = ft_actions_core::tools::Rgb(0x12, 0x34, 0x56);
        let after = (ThemeMode::Light, Some(Accent::Custom(c)), PinLook::Tray);
        let mut f = FakeApply::new(&[Some(after), Some((ThemeMode::Dark, Some(Accent::Custom(c)), PinLook::Tray))]);
        let dark = AppearanceEdit::Theme(ThemeMode::Dark);
        assert_eq!(f.run(Commit::Apply(c, shown), dark, shown, None), Chose::Applied(true));
        assert_eq!(f.calls, [(AppearanceEdit::Accent(Accent::Custom(c)), shown), (dark, after)]);
    }

    /// T2: a refused text holds the choice with no apply; nothing typed, or the shown colour kept, applies the
    /// list's edit on the pair shown; 自定义 from a preset takes the last custom colour.
    #[test]
    fn the_list_path_without_a_typed_apply() {
        let shown = (ThemeMode::Light, Some(BLUE), PinLook::Tray);
        let mut f = FakeApply::new(&[]);
        assert_eq!(f.run(Commit::Refuse("「abc」不是颜色，请填 #RRGGBB 形式的颜色".to_string()), AppearanceEdit::Theme(ThemeMode::Dark), shown, None), Chose::Held);
        assert!(f.calls.is_empty());
        for typed in [Commit::Nothing, Commit::Keep] {
            let mut f = FakeApply::new(&[None]);
            assert_eq!(f.run(typed, AppearanceEdit::Accent(GREEN), shown, None), Chose::Applied(false));
            assert_eq!(f.calls, [(AppearanceEdit::Accent(GREEN), shown)]);
        }
        let last = ft_actions_core::tools::Rgb(0x3A, 0x7B, 0xD5);
        let mut f = FakeApply::new(&[Some((ThemeMode::Light, Some(Accent::Custom(last)), PinLook::Tray))]);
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
        assert_eq!(swatch(0, &AppearanceNow { ground: Ground::plain(Shade::Dark), ..light }, None), Some(Rgb(0x60, 0xCD, 0xFF)));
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
