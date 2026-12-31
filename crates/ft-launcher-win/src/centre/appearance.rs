//! The 外观 page (04-preferences' REQ-412, REQ-413, REQ-443 to REQ-447), a group each for 主题模式 with 主题色 and 自定义颜色,
//! 外观主题 with what 我的图片 is made of, 固定区样式, 输入窗宽度, and 动画帧率 with what it costs. As the 常规 page, it holds no value of its
//! own: what it shows comes from the app through [`AppearanceHooks`], and an edit goes back through them.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use ft_launcher_core::settings::{LauncherWidth, PinLook};
use ft_plugin_core::theme::Corner;
use ft_prefs_core::palette::{colour_refusal_text, parse_colour_text, AccentUse, BadColour, Shade};
use ft_prefs_core::prefs::{Accent, FrameRate, Preset, ThemeMode};
use ft_prefs_core::skin::{Ground, SkinChoice};

use super::kit::{self, Event, FieldText, Group, Id, Item, Offer, Opt, Says, Set, Sketch};
use crate::theme::Rgb;

pub const ID_THEME: Id = 141;
pub const ID_ACCENT: Id = 143;
pub const ID_CUSTOM: Id = 145;
/// The length of 自定义颜色 in UTF-16 units: `#RRGGBB`, the form REQ-413 names. An insertion that would take the
/// field past it is refused whole, as the old edit control's limit did (S6), not cut to fit.
pub const CUSTOM_UNITS: u32 = 7;
pub const ID_PICK: Id = 146;
pub const ID_PINS: Id = 147;
pub const ID_LOOK: Id = 148;
pub const ID_BACKGROUND: Id = 149;
pub const ID_CHARACTER: Id = 150;
pub const ID_NO_CHARACTER: Id = 151;
pub const ID_CORNER: Id = 152;
pub const ID_SHOW_CHARACTER: Id = 153;
pub const ID_FRAMES: Id = 154;
pub const ID_MEASURE: Id = 155;
pub const ID_WIDTH: Id = 156;

/// 外观主题 as the page has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Default,
    /// 我的图片.
    Own,
    /// An installed one, which is on the page while it is in use.
    Installed,
}

impl Look {
    pub fn of(skin: &SkinChoice) -> Look {
        match skin {
            SkinChoice::Default => Look::Default,
            SkinChoice::Own => Look::Own,
            SkinChoice::Installed(_) => Look::Installed,
        }
    }

    /// What choosing it stores; `None` for the installed one, which is in use already.
    pub fn choice(self) -> Option<SkinChoice> {
        match self {
            Look::Default => Some(SkinChoice::Default),
            Look::Own => Some(SkinChoice::Own),
            Look::Installed => None,
        }
    }
}

/// The options of 外观主题, in order; the last shows only while it is the one in use.
const LOOKS: [Look; 3] = [Look::Default, Look::Own, Look::Installed];
const CORNERS: [Corner; 2] = [Corner::Left, Corner::Right];

/// What there is of 我的图片 (REQ-447).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OwnNow {
    /// A background was chosen, which every one of them has.
    pub there: bool,
    /// Where the character stands, if there is one.
    pub character: Option<Corner>,
    /// A copy of a picture is being made.
    pub copying: bool,
}

/// A picture of 我的图片.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picture {
    Background,
    Character,
}

impl Picture {
    /// The file dialog's title.
    pub fn title(self) -> &'static str {
        match self {
            Picture::Background => text::PICK_BACKGROUND.s(),
            Picture::Character => text::PICK_CHARACTER.s(),
        }
    }
}

/// What is asked of 我的图片.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PictureAsk {
    Background(PathBuf),
    Character(PathBuf),
    NoCharacter,
    Corner(Corner),
}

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
    pub width: LauncherWidth,
    pub frames: FrameRate,
    pub look: Look,
    pub own: OwnNow,
    /// 显示人物, as it is stored.
    pub character: bool,
    /// The 外观主题 in use has one.
    pub has_character: bool,
    pub ground: Ground,
    pub high_contrast: bool,
}

/// The stored part of what the page shows: the theme mode and the accent chosen, which the colour field's typed edit is about,
/// the pinned area's look, 输入窗宽度, 动画帧率, 外观主题 and 显示人物. An edit is applied against the values it was made on (R13, S5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stored {
    pub theme: ThemeMode,
    pub accent: Option<Accent>,
    pub pins: PinLook,
    pub width: LauncherWidth,
    pub frames: FrameRate,
    pub look: Look,
    pub character: bool,
}

impl AppearanceNow {
    /// R13: what the preferences store, the only part a stale check compares. `ground` and `high_contrast` follow
    /// the system and never make an edit stale.
    pub fn stored(&self) -> Stored {
        Stored { theme: self.theme, accent: self.chosen, pins: self.pins, width: self.width, frames: self.frames, look: self.look, character: self.character }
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
    Width(LauncherWidth),
    Frames(FrameRate),
    Look(Look),
    /// 显示人物.
    Character(bool),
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
        AppearanceEdit::Theme(t) => t == base.theme,
        AppearanceEdit::Accent(a) => Some(a) == base.accent,
        AppearanceEdit::Pins(p) => p == base.pins,
        AppearanceEdit::Width(w) => w == base.width,
        AppearanceEdit::Frames(f) => f == base.frames,
        AppearanceEdit::Look(l) => l == base.look,
        AppearanceEdit::Character(on) => on == base.character,
    };
    if stored_already {
        return Chose::Skipped;
    }
    let row = match edit {
        AppearanceEdit::Theme(_) => ID_THEME,
        AppearanceEdit::Accent(_) => ID_ACCENT,
        AppearanceEdit::Pins(_) => ID_PINS,
        AppearanceEdit::Width(_) => ID_WIDTH,
        AppearanceEdit::Frames(_) => ID_FRAMES,
        AppearanceEdit::Look(_) => ID_LOOK,
        AppearanceEdit::Character(_) => ID_SHOW_CHARACTER,
    };
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.editing = row;
        // What was said of the last try goes; what is said of another row stays.
        if s.reason_of == row {
            s.reason.clear();
        }
    });
    Chose::Applied(apply(edit, base).is_some())
}

/// Ends the typed edit in `cell` and decides its commit: `text` is the field's text, `shown` the values the page
/// shows. A cut insertion (S6) is refused as not a colour whatever is left of it; text that is no colour is refused;
/// a colour equal to the shown colour on the base pair is kept; any other colour is applied against the base pair
/// (S5). The window and the unit tests both commit through this.
pub fn commit(cell: &Cell<TypedEdit>, text: &str, shown: Option<&AppearanceNow>) -> Commit {
    editing(ID_CUSTOM);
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
    /// Changes 我的图片. A picture is copied in the background: the page is refreshed when it is done, or told why not
    /// through `picture_said`.
    pub picture: fn(PictureAsk),
}

/// The texts of the sketch's section 15.
pub mod text {
    use ft_common::lang::Text;
    use ft_common::tr;

    pub const THEME: Text = Text::new("主题模式", "Theme");
    pub const THEME_ROWS: [Text; 3] = [Text::new("跟随系统", "Same as Windows"), Text::new("浅色", "Light"), Text::new("深色", "Dark")];
    pub const LOOK: Text = Text::new("外观主题", "Appearance theme");
    /// In the order of `LOOKS`.
    pub const LOOK_ROWS: [Text; 3] = [Text::new("默认", "Default"), Text::new("我的图片", "My pictures"), Text::new("已安装的主题", "Installed theme")];
    /// What each of them is, in the same order.
    pub const LOOK_NOTES: [Text; 3] = [
        Text::new("没有图片，用程序自己的颜色。", "No images, in the app’s own colors."),
        Text::new("用自己的图片作背景，也可以再加一张人物图。", "Your own image as the background, and a character if you want one."),
        Text::new("背景、人物和颜色都由这个主题决定。", "The theme sets the background, character, and colors."),
    ];
    pub const BACKGROUND: Text = Text::new("背景图", "Background");
    pub const CHARACTER: Text = Text::new("人物图", "Character");
    pub const CHARACTER_NOTE: Text = Text::new("透明背景的 PNG 效果最好。", "A PNG with a transparent background works best.");
    pub const CHOOSE: Text = Text::new("选择…", "Choose…");
    pub const REMOVE: Text = Text::new("移除", "Remove");
    pub const NO_CHARACTER_NOTE: Text = Text::new("只删除程序保存的副本，原文件不受影响。", "Only the app’s copy is deleted. Your original file stays.");
    pub const PICK_BACKGROUND: Text = Text::new("选择背景图…", "Choose Background…");
    pub const PICK_CHARACTER: Text = Text::new("选择人物图…", "Choose Character…");
    pub const NO_CHARACTER: Text = Text::new("移除人物", "Remove character");
    pub const CORNER: Text = Text::new("人物位置", "Character position");
    pub const CORNER_ROWS: [Text; 2] = [Text::new("左下", "Bottom left"), Text::new("右下", "Bottom right")];
    pub const SHOW_CHARACTER: Text = Text::new("显示人物", "Show character");
    pub const SHOW_CHARACTER_NOTE: Text = Text::new("窗口太窄时会自动隐藏。", "Hidden automatically when a window is too narrow.");
    pub const OWN_NOTE: Text = Text::new("程序会保存图片的副本，移走原文件不受影响。", "Copies of your images are kept, so you can move or delete the original files.");
    pub const COPYING: Text = Text::new("正在处理图片…", "Preparing the image…");
    pub const ACCENT: Text = Text::new("主题色", "Accent color");
    pub const CUSTOM_ROW: Text = Text::new("自定义", "Custom");
    pub const CUSTOM: Text = Text::new("自定义颜色", "Custom color");
    pub const PICK: Text = Text::new("选择颜色…", "Choose Color…");
    pub const PINS: Text = Text::new("固定区样式", "Pinned area style");
    /// In the order of `PinLook::ALL`.
    pub const PIN_ROWS: [Text; 3] = [Text::new("托盘", "Tray"), Text::new("简洁", "Simple"), Text::new("焦点", "Focus")];
    pub const PIN_NOTES: [Text; 3] = [
        Text::new("图标放在一块浅色托盘上，名称显示在输入行右端。", "Icons sit on a light tray, with the name at the end of the input row."),
        Text::new("没有底色，最近使用的条目分成两栏。", "No background, with recent items in two columns."),
        Text::new("选中的图标放大，名称显示在它下面。", "The selected icon is larger, with its name below."),
    ];
    pub const WIDTH: Text = Text::new("输入窗宽度", "Launcher width");
    /// In the order of `LauncherWidth::ALL`.
    pub const WIDTH_ROWS: [Text; 3] = [Text::new("窄", "Narrow"), Text::new("适中", "Medium"), Text::new("宽", "Wide")];
    pub const WIDTH_NOTES: [Text; 3] = [
        Text::new("占的地方最小。", "Takes the least space."),
        Text::new("大小和内容都适中。", "Between the two in size and room."),
        Text::new("名称显示得更完整，文件预览也更大。", "Shows more of each name, and larger file previews."),
    ];
    pub const WIDTH_NOTE: Text = Text::new(
        "上图按比例缩小，虚线是最宽的大小。换宽度后，输入窗会回到屏幕左右的正中间，高低不变。扩展的面板和文件预览跟着一起变；屏幕没有这么宽时，以屏幕为准。数字是缩放 100% 时的像素。",
        "The image above is scaled down, and its dashed outline is the widest size. After a change, the launcher returns to the center of the display from side to side, at the same height. Extension panels and file previews change with it. On a narrower display, the launcher is as wide as the display. The numbers are pixels at 100% scaling.",
    );
    pub const FRAMES: Text = Text::new("动画帧率", "Animation frame rate");
    /// In the order of `FrameRate::ALL`.
    pub const FRAME_ROWS: [Text; 3] = [Text::new("省电", "Save power"), Text::new("平衡", "Balanced"), Text::new("极致", "Smoothest")];
    /// How often each draws, and what it is for.
    pub const FRAME_COSTS: [Text; 3] = [Text::new("每秒约 30 帧", "About 30 fps"), Text::new("每秒约 60 帧", "About 60 fps"), Text::new("跟随屏幕刷新", "Matches your display")];
    pub const FRAME_NOTES: [Text; 3] = [
        Text::new("适合笔记本用电池时。", "Good for a laptop on battery."),
        Text::new("流畅和耗电都适中。", "Between the two in smoothness and power use."),
        Text::new("屏幕每刷新一次就换一张画面，最流畅，也最耗电。", "A new image every time the display refreshes. Uses the most power."),
    ];
    pub const COST: Text = Text::new("在这台电脑上的消耗", "Resource use on this PC");
    pub const MEASURE: Text = Text::new("测量", "Measure");
    pub const FRAMES_NOTE: Text = Text::new(
        "实际帧率由屏幕决定，测量后可以看到；Windows 开启节能模式时最多约 30 帧。打字不受影响，动画停下后不再消耗。\n消耗是动画播放时本程序占整台电脑的比例，每次测量会有浮动，显卡更明显。有些电脑读不到显卡占用，就只显示 CPU。",
        "The actual rate depends on your display; measure to see it. When energy saver is on in Windows, the limit is about 30 fps. Typing isn’t affected, and nothing is used once the animation stops.\nResults are this app’s share of the whole PC while an animation plays. They vary each time, GPU use most of all. Some PCs don’t report GPU use, so only CPU is shown.",
    );
    pub const HIGH_CONTRAST: Text = Text::new("系统已开启高对比度，主题模式、外观主题与主题色暂不生效；关闭高对比度后恢复。", "High contrast is turned on in Windows, so the theme, appearance theme, and accent color aren’t in use. They return when you turn off high contrast.");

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

/// What the person did on the page.
#[derive(Clone, Debug, PartialEq, Eq)]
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
    /// A picture of 我的图片 is to be chosen from the files.
    PickPicture(Picture),
    Picture(PictureAsk),
    /// 测量 of what 动画帧率 costs.
    Measure,
}

#[derive(Default)]
struct State {
    custom: FieldText,
    reason: String,
    /// The row the reason is about, and the one an edit is being made on.
    reason_of: Id,
    editing: Id,
    /// Why a picture did not become one of 我的图片.
    picture: String,
    /// The row that last asked something of 我的图片.
    asked: Id,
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
        s.picture.clear();
    });
}

/// The edit now made is of row `id`: a reason that comes of it is shown there.
fn editing(id: Id) {
    STATE.with(|s| s.borrow_mut().editing = id);
}

/// What `event` means on values `now`.
pub fn said(event: &Event, now: &AppearanceNow) -> AppearanceSaid {
    match event {
        Event::Click(id @ (ID_BACKGROUND | ID_CHARACTER | ID_NO_CHARACTER)) | Event::Choose(id @ (ID_LOOK | ID_CORNER), _) if !now.own.copying => STATE.with(|s| {
            let mut s = s.borrow_mut();
            s.asked = *id;
            // What was said is of what was asked before. A picture on its way keeps its row until it is there or refused.
            s.picture.clear();
        }),
        Event::Click(ID_PICK) => editing(ID_CUSTOM),
        _ => {}
    }
    match event {
        Event::Choose(ID_THEME, r) => match THEMES.get(*r) {
            Some(t) if *t != now.theme => AppearanceSaid::Edit(AppearanceEdit::Theme(*t)),
            _ => AppearanceSaid::Nothing,
        },
        Event::Choose(ID_PINS, r) => match PinLook::ALL.get(*r) {
            Some(l) if *l != now.pins => AppearanceSaid::Edit(AppearanceEdit::Pins(*l)),
            _ => AppearanceSaid::Nothing,
        },
        Event::Choose(ID_WIDTH, r) => match LauncherWidth::ALL.get(*r) {
            Some(w) if *w != now.width => AppearanceSaid::Edit(AppearanceEdit::Width(*w)),
            _ => AppearanceSaid::Nothing,
        },
        Event::Choose(ID_FRAMES, r) => match FrameRate::ALL.get(*r) {
            Some(f) if *f != now.frames => AppearanceSaid::Edit(AppearanceEdit::Frames(*f)),
            _ => AppearanceSaid::Nothing,
        },
        Event::Click(ID_MEASURE) if !super::cost::is_under_way() => AppearanceSaid::Measure,
        Event::Choose(ID_LOOK, r) => match LOOKS.get(*r) {
            None | Some(Look::Installed) => AppearanceSaid::Nothing,
            Some(l) if *l == now.look => AppearanceSaid::Nothing,
            Some(Look::Own) if now.own.copying => AppearanceSaid::Nothing,
            Some(Look::Own) if !now.own.there => AppearanceSaid::PickPicture(Picture::Background),
            Some(l) => AppearanceSaid::Edit(AppearanceEdit::Look(*l)),
        },
        Event::Click(ID_BACKGROUND) => AppearanceSaid::PickPicture(Picture::Background),
        Event::Click(ID_CHARACTER) => AppearanceSaid::PickPicture(Picture::Character),
        Event::Click(ID_NO_CHARACTER) => AppearanceSaid::Picture(PictureAsk::NoCharacter),
        Event::Choose(ID_CORNER, r) => match CORNERS.get(*r) {
            Some(c) if now.own.character != Some(*c) => AppearanceSaid::Picture(PictureAsk::Corner(*c)),
            _ => AppearanceSaid::Nothing,
        },
        Event::Click(ID_SHOW_CHARACTER) => AppearanceSaid::Edit(AppearanceEdit::Character(!now.character)),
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
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.reason = text.to_string();
        s.reason_of = s.editing;
    });
}

/// Sets the line for what came of a picture; empty clears it.
pub fn say_picture(text: &str) {
    STATE.with(|s| s.borrow_mut().picture = text.to_string());
}

pub fn reason_text() -> String {
    STATE.with(|s| s.borrow().reason.clone())
}

/// Why the last edit of row `id` was not made; empty when it was.
fn reason(id: Id) -> String {
    STATE.with(|s| if s.borrow().reason_of == id { s.borrow().reason.clone() } else { String::new() })
}

fn offers<const N: usize>(labels: [&str; N], costs: [&str; N], notes: [&str; N]) -> Vec<Offer> {
    (0..N).map(|i| Offer { label: labels[i].to_string(), mark: String::new(), cost: costs[i].to_string(), text: notes[i].to_string() }).collect()
}

/// 主题模式, 主题色 and 自定义颜色, which is always there: a colour can be typed whatever is chosen.
fn colours(now: &AppearanceNow, last_custom: Option<ft_actions_core::tools::Rgb>) -> Group {
    let shades = [None, Some(Shade::Light), Some(Shade::Dark)];
    let themes = text::THEME_ROWS.iter().zip(shades).map(|(name, shade)| (name.to_string(), kit::sketch(Sketch::Shade(shade)))).collect();
    let chosen = accent_row(now.accent);
    let accents: Vec<Opt> = (0..=CUSTOM_ROW)
        .map(|row| Opt {
            label: Preset::ALL.get(row).map_or(text::CUSTOM_ROW.s(), |p| text::preset_label(*p)).to_string(),
            // Before there is one of their own, its dot is of many colours, not one more of the preset in use.
            swatch: swatch(row, now, last_custom).filter(|_| row != CUSTOM_ROW || chosen == row || last_custom.is_some()).map(|c| (c.0, c.1, c.2)),
        })
        .collect();
    let name = accents[chosen].label.clone();
    let field = STATE.with(|s| s.borrow().custom.limited(ID_CUSTOM, text::CUSTOM.s(), CUSTOM_UNITS));
    let field = Set::Field { field: Box::new(field), masked: false, clears: false, short: true, buttons: vec![kit::button(ID_PICK, text::PICK.s())] };
    let rows = [
        kit::row(ID_THEME, text::THEME.s(), Set::Styles(themes, Some(theme_row(now.theme)))).warns(&reason(ID_THEME)),
        kit::row(ID_ACCENT, text::ACCENT.s(), Set::Swatches(accents, Some(chosen))).detail(&name).warns(&reason(ID_ACCENT)),
        kit::row(ID_CUSTOM, text::CUSTOM.s(), field).detail(&note_text(now)).warns(&reason(ID_CUSTOM)),
    ];
    Group { warns: if now.high_contrast { text::HIGH_CONTRAST.to_string() } else { String::new() }, ..kit::group("", rows) }
}

/// 外观主题, what 我的图片 is made of while it is the one in use, and 显示人物 while there is one.
fn looks(now: &AppearanceNow) -> Group {
    let (own, copying) = (now.look == Look::Own, now.own.copying);
    let (asked, picture) = STATE.with(|s| (s.borrow().asked, s.borrow().picture.clone()));
    // The rows of 我的图片 say what comes of a picture themselves; before they are there, its option and the group do.
    let there = own && asked != ID_LOOK;
    let mut options = offers(text::LOOK_ROWS.map(|t| t.s()), ["", if copying && !there { text::COPYING.s() } else { "" }, ""], text::LOOK_NOTES.map(|t| t.s()));
    options.truncate(if now.look == Look::Installed { 3 } else { 2 });
    let mut rows = vec![kit::row(ID_LOOK, "", Set::Offers(options, LOOKS.iter().position(|l| *l == now.look)))];
    let why = |id| if there && asked == id { picture.as_str() } else { "" };
    if own {
        let pick = |id, title: ft_common::lang::Text, says: &str| {
            let busy = copying && asked == id;
            let set = Set::Button { label: text::CHOOSE.to_string(), danger: false, busy };
            kit::row(id, title.s(), set).detail(if busy { text::COPYING.s() } else { says }).warns(why(id)).enabled(!copying || busy)
        };
        rows.extend([pick(ID_BACKGROUND, text::BACKGROUND, ""), pick(ID_CHARACTER, text::CHARACTER, text::CHARACTER_NOTE.s())]);
        if let Some(corner) = now.own.character {
            let corners = kit::pick(&text::CORNER_ROWS.map(|t| t.s()), CORNERS.iter().position(|c| *c == corner));
            rows.push(kit::row(ID_CORNER, text::CORNER.s(), corners).warns(why(ID_CORNER)).enabled(!copying));
        }
    }
    if now.has_character {
        rows.push(kit::row(ID_SHOW_CHARACTER, text::SHOW_CHARACTER.s(), Set::Switch(now.character)).detail(text::SHOW_CHARACTER_NOTE.s()).warns(&reason(ID_SHOW_CHARACTER)));
    }
    if own && now.own.character.is_some() {
        rows.push(kit::row(ID_NO_CHARACTER, text::NO_CHARACTER.s(), kit::danger(text::REMOVE.s())).detail(text::NO_CHARACTER_NOTE.s()).warns(why(ID_NO_CHARACTER)).enabled(!copying));
    }
    let warns = [reason(ID_LOOK), if there { String::new() } else { picture.clone() }].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join("\n");
    Group { warns, note: if own { text::OWN_NOTE.to_string() } else { String::new() }, ..kit::group(text::LOOK.s(), rows) }
}

/// The pinned area's look, drawn; the note is on the one chosen.
fn pins(now: &AppearanceNow) -> Group {
    let look = pins_row(now.pins);
    let drawn = PinLook::ALL.iter().zip(text::PIN_ROWS).map(|(pins, name)| (name.to_string(), kit::sketch(Sketch::Pins(*pins)))).collect();
    Group { warns: reason(ID_PINS), note: text::PIN_NOTES[look].to_string(), ..kit::group(text::PINS.s(), [kit::row(ID_PINS, "", Set::Styles(drawn, Some(look)))]) }
}

/// 输入窗宽度, each with how wide it is, under the window drawn as wide as the one chosen: the window itself is not in sight while
/// the settings are.
fn width(now: &AppearanceNow) -> Group {
    let wide = LauncherWidth::ALL.map(|w| w.dip().to_string());
    let options = offers(text::WIDTH_ROWS.map(|t| t.s()), wide.each_ref().map(String::as_str), text::WIDTH_NOTES.map(|t| t.s()));
    let row = kit::row(ID_WIDTH, "", Set::Offers(options, LauncherWidth::ALL.iter().position(|w| *w == now.width)));
    Group { stage: kit::sketch(Sketch::Wide(now.width.dip())), warns: reason(ID_WIDTH), note: text::WIDTH_NOTE.to_string(), ..kit::group(text::WIDTH.s(), [row]) }
}

/// 动画帧率, and what the one in use costs on this computer.
fn frames(now: &AppearanceNow) -> Group {
    let options = offers(text::FRAME_ROWS.map(|t| t.s()), text::FRAME_COSTS.map(|t| t.s()), text::FRAME_NOTES.map(|t| t.s()));
    // The ring of the busy button is what moves while it is measured.
    let measure = Set::Button { label: text::MEASURE.to_string(), danger: false, busy: super::cost::is_under_way() };
    let rows = [
        kit::row(ID_FRAMES, "", Set::Offers(options, FrameRate::ALL.iter().position(|f| *f == now.frames))),
        kit::row(ID_MEASURE, text::COST.s(), measure).detail(&super::cost::says()),
    ];
    Group { warns: reason(ID_FRAMES), note: text::FRAMES_NOTE.to_string(), ..kit::group(text::FRAMES.s(), rows) }
}

pub fn items(now: &AppearanceNow, last_custom: Option<ft_actions_core::tools::Rgb>, out: &mut Vec<Item>) {
    out.extend([colours(now, last_custom), looks(now), pins(now), width(now), frames(now)].map(Item::Group));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now(theme: ThemeMode, accent: Accent, shade: Shade, high_contrast: bool) -> AppearanceNow {
        AppearanceNow { theme, accent, chosen: Some(accent), pins: PinLook::Tray, width: LauncherWidth::Medium, frames: FrameRate::Screen, look: Look::Default, own: OwnNow::default(), character: true, has_character: false, ground: Ground::plain(shade), high_contrast }
    }

    fn stored(theme: ThemeMode, accent: Option<Accent>) -> Stored {
        Stored { theme, accent, pins: PinLook::Tray, width: LauncherWidth::Medium, frames: FrameRate::Screen, look: Look::Default, character: true }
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
        let page = kit::plain(page);
        let field = page.iter().find_map(|i| match i {
            Item::Field { id: ID_CUSTOM, limit, .. } => Some(*limit),
            _ => None,
        });
        assert_eq!(field, Some(Some(CUSTOM_UNITS)));
        assert_eq!(CUSTOM_UNITS as usize, "#RRGGBB".encode_utf16().count());
        assert_eq!(said(&Event::Cut(ID_CUSTOM), &shown), AppearanceSaid::Cut);
        assert_eq!(said(&Event::Cut(ID_PICK), &shown), AppearanceSaid::Nothing, "another field's cut is not this one's");
    }

    #[test]
    fn the_frame_rate_is_chosen_and_only_another_one_is_an_edit() {
        let mut shown = now(ThemeMode::System, BLUE, Shade::Light, false);
        assert_eq!(said(&Event::Choose(ID_FRAMES, 2), &shown), AppearanceSaid::Nothing);
        assert_eq!(said(&Event::Choose(ID_FRAMES, 0), &shown), AppearanceSaid::Edit(AppearanceEdit::Frames(FrameRate::Thirty)));
        let base = shown.stored();
        shown.frames = FrameRate::Thirty;
        assert_eq!(after_drain(base, &shown), AfterDrain::Conflict, "changed in the file meanwhile");
        let mut page = Vec::new();
        items(&shown, None, &mut page);
        let page = kit::plain(page);
        assert!(page.iter().any(|i| matches!(i, Item::Choice { id: ID_FRAMES, selected: Some(0), .. })));
    }

    #[test]
    fn the_width_is_chosen_with_its_number_beside_its_name() {
        let mut shown = now(ThemeMode::System, BLUE, Shade::Light, false);
        assert_eq!(said(&Event::Choose(ID_WIDTH, 1), &shown), AppearanceSaid::Nothing);
        assert_eq!(said(&Event::Choose(ID_WIDTH, 2), &shown), AppearanceSaid::Edit(AppearanceEdit::Width(LauncherWidth::Wide)));
        let base = shown.stored();
        shown.width = LauncherWidth::Narrow;
        assert_eq!(after_drain(base, &shown), AfterDrain::Conflict, "changed in the file meanwhile");
        let group = groups(&shown).into_iter().find(|g| g.rows.iter().any(|r| r.id == ID_WIDTH)).unwrap();
        assert_eq!(group.stage, kit::sketch(Sketch::Wide(640)), "drawn as wide as the one chosen");
        let Set::Offers(offers, chosen) = &group.rows[0].set else { panic!("{:?}", group.rows) };
        let chosen = *chosen;
        assert_eq!((offers.iter().map(|o| o.cost.as_str()).collect::<Vec<_>>(), chosen), (vec!["640", "760", "860"], Some(0)));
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
        assert_eq!(after_drain(stored(ThemeMode::Light, Some(custom)), &now(ThemeMode::Light, other, Shade::Light, false)), AfterDrain::Conflict);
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
        assert_eq!(e.base(), Some(stored(ThemeMode::System, Some(BLUE))));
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
        assert_eq!(taken.base(), Some(stored(ThemeMode::Dark, Some(BLUE))));
        assert!(taken.is_cut() && taken.is_left());
        assert_eq!(cell.get(), TypedEdit::default(), "the cell holds nothing after the take");
        // A cut waiting for its text goes too.
        let cell = cell_with(&[cut], &shown);
        let _ = TypedEdit::take(&cell);
        let mut e = cell.get();
        e.typed(&now(ThemeMode::Light, GREEN, Shade::Light, false));
        assert!(!e.is_cut(), "no mark survives the take");
        assert_eq!(e.base(), Some(stored(ThemeMode::Light, Some(GREEN))), "the next edit takes its own base");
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
        let mut f = FakeApply::new(&[Some(stored(ThemeMode::Light, Some(BLUE)))]);
        assert_eq!(f.run(Commit::Nothing, blue, shown.stored(), None), Chose::Applied(true));
        assert_eq!(f.calls, [(blue, stored(ThemeMode::Light, None))]);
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
        let shown = stored(ThemeMode::Light, Some(BLUE));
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
        let shown = stored(ThemeMode::Light, Some(BLUE));
        let c = ft_actions_core::tools::Rgb(0x12, 0x34, 0x56);
        let after = stored(ThemeMode::Light, Some(Accent::Custom(c)));
        let mut f = FakeApply::new(&[Some(after)]);
        // The row's edit as `command` works it out on the shown preset: its colour, replaced by the last custom one.
        let row = AppearanceEdit::Accent(Accent::Custom(ft_actions_core::tools::Rgb(0x00, 0x5F, 0xB8)));
        assert_eq!(f.run(Commit::Apply(c, shown), row, shown, None), Chose::Skipped);
        assert_eq!(f.calls.len(), 1, "one apply: {:?}", f.calls);
    }

    /// T2: a typed colour and a different theme are two edits: the theme goes on the pair the typed apply left.
    #[test]
    fn a_typed_colour_and_a_theme_apply_twice() {
        let shown = stored(ThemeMode::Light, Some(BLUE));
        let c = ft_actions_core::tools::Rgb(0x12, 0x34, 0x56);
        let after = stored(ThemeMode::Light, Some(Accent::Custom(c)));
        let mut f = FakeApply::new(&[Some(after), Some(stored(ThemeMode::Dark, Some(Accent::Custom(c))))]);
        let dark = AppearanceEdit::Theme(ThemeMode::Dark);
        assert_eq!(f.run(Commit::Apply(c, shown), dark, shown, None), Chose::Applied(true));
        assert_eq!(f.calls, [(AppearanceEdit::Accent(Accent::Custom(c)), shown), (dark, after)]);
    }

    /// T2: a refused text holds the choice with no apply; nothing typed, or the shown colour kept, applies the
    /// list's edit on the pair shown; 自定义 from a preset takes the last custom colour.
    #[test]
    fn the_list_path_without_a_typed_apply() {
        let shown = stored(ThemeMode::Light, Some(BLUE));
        let mut f = FakeApply::new(&[]);
        assert_eq!(f.run(Commit::Refuse("「abc」不是颜色，请填 #RRGGBB 形式的颜色".to_string()), AppearanceEdit::Theme(ThemeMode::Dark), shown, None), Chose::Held);
        assert!(f.calls.is_empty());
        for typed in [Commit::Nothing, Commit::Keep] {
            let mut f = FakeApply::new(&[None]);
            assert_eq!(f.run(typed, AppearanceEdit::Accent(GREEN), shown, None), Chose::Applied(false));
            assert_eq!(f.calls, [(AppearanceEdit::Accent(GREEN), shown)]);
        }
        let last = ft_actions_core::tools::Rgb(0x3A, 0x7B, 0xD5);
        let mut f = FakeApply::new(&[Some(stored(ThemeMode::Light, Some(Accent::Custom(last))))]);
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

    /// The page's choice of 外观主题, by the options' labels and the one selected.
    fn looks(now: &AppearanceNow) -> (Vec<String>, Option<usize>) {
        let mut page = Vec::new();
        items(now, None, &mut page);
        let page = kit::plain(page);
        page.iter()
            .find_map(|i| match i {
                Item::Choice { id: ID_LOOK, options, selected, .. } => Some((options.iter().map(|o| o.label.clone()).collect(), *selected)),
                _ => None,
            })
            .unwrap()
    }

    fn has(now: &AppearanceNow, id: Id) -> Option<bool> {
        let mut page = Vec::new();
        items(now, None, &mut page);
        let page = kit::plain(page);
        page.iter().find_map(|i| match i {
            Item::Switch { id: at, enabled, .. } | Item::Choice { id: at, enabled, .. } if *at == id => Some(*enabled),
            Item::Buttons(all) => all.iter().find(|b| b.id == id).map(|b| b.enabled),
            _ => None,
        })
    }

    fn groups(now: &AppearanceNow) -> Vec<Group> {
        let mut page = Vec::new();
        items(now, None, &mut page);
        page.into_iter().map(|i| if let Item::Group(g) = i { g } else { panic!("only groups: {i:?}") }).collect()
    }

    /// What is wrong is said on the row it is about, or under its group where that row has no title.
    #[test]
    fn a_reason_stands_where_the_edit_was_made() {
        let shown = now(ThemeMode::Light, BLUE, Shade::Light, false);
        let warned = || groups(&shown).iter().flat_map(|g| g.rows.iter().map(|r| (r.id, r.warns.clone())).chain([(g.rows[0].id, g.warns.clone())])).filter(|(_, w)| !w.is_empty()).collect::<Vec<_>>();
        enter(&shown);
        assert_eq!(warned(), []);
        let Commit::Refuse(why) = commit(&cell_with(&[typed], &shown), "abc", Some(&shown)) else { panic!("no colour") };
        say(&why);
        assert_eq!(warned(), [(ID_CUSTOM, why.clone())]);
        // Another row goes through: what was said of the colour stays.
        let mut f = FakeApply::new(&[Some(stored(ThemeMode::Dark, Some(BLUE)))]);
        assert_eq!(f.run(Commit::Nothing, AppearanceEdit::Theme(ThemeMode::Dark), shown.stored(), None), Chose::Applied(true));
        assert_eq!(warned(), [(ID_CUSTOM, why)]);
        for (edit, id) in [(AppearanceEdit::Theme(ThemeMode::Dark), ID_THEME), (AppearanceEdit::Accent(GREEN), ID_ACCENT), (AppearanceEdit::Pins(PinLook::Focus), ID_PINS), (AppearanceEdit::Width(LauncherWidth::Wide), ID_WIDTH), (AppearanceEdit::Frames(FrameRate::Sixty), ID_FRAMES), (AppearanceEdit::Look(Look::Own), ID_LOOK)] {
            assert_eq!(FakeApply::new(&[None]).run(Commit::Nothing, edit, shown.stored(), None), Chose::Applied(false));
            say("not saved");
            assert_eq!(warned(), [(id, "not saved".to_string())]);
            // The next try of the same row begins without it.
            let _ = FakeApply::new(&[None]).run(Commit::Nothing, edit, shown.stored(), None);
            assert_eq!(warned(), []);
        }
        // The colour dialog's colour is the field's.
        assert_eq!(said(&Event::Click(ID_PICK), &shown), AppearanceSaid::Pick);
        say("not saved");
        assert_eq!(warned(), [(ID_CUSTOM, "not saved".to_string())]);
        say("");
        assert_eq!(warned(), []);
    }

    /// REQ-413: under high contrast every row stays, and the page says why the colours are not in use.
    #[test]
    fn high_contrast_is_told_and_takes_no_row_away() {
        let custom = Accent::Custom(ft_actions_core::tools::Rgb(0xFF, 0xFF, 0xFF));
        let light = now(ThemeMode::Light, custom, Shade::Light, false);
        let ids = |now: &AppearanceNow| groups(now).iter().flat_map(|g| g.rows.iter().map(|r| (r.id, r.off))).collect::<Vec<_>>();
        let high = AppearanceNow { high_contrast: true, ..light };
        assert_eq!(ids(&light), ids(&high));
        let custom_row = |now: &AppearanceNow| groups(now)[0].rows[2].clone();
        assert_eq!((custom_row(&light).id, custom_row(&light).detail), (ID_CUSTOM, note_text(&light)));
        assert_eq!((custom_row(&high).detail.as_str(), groups(&high)[0].warns.as_str()), ("", text::HIGH_CONTRAST.s()));
        assert_eq!(groups(&light)[0].warns, "");
    }

    /// The one asked for has the ring; what went wrong with it is said on its row, or by the group while it has none.
    #[test]
    fn a_picture_on_its_way_and_one_refused_are_told_at_their_row() {
        let plain = now(ThemeMode::Light, BLUE, Shade::Light, false);
        let own = AppearanceNow { look: Look::Own, own: OwnNow { there: true, character: Some(Corner::Left), copying: false }, has_character: true, ..plain };
        let copying = AppearanceNow { own: OwnNow { copying: true, ..own.own }, ..own };
        enter(&own);
        let _ = said(&Event::Click(ID_CHARACTER), &own);
        let row = |now: &AppearanceNow, id| groups(now)[1].rows.iter().find(|r| r.id == id).cloned().expect("the row");
        assert!(matches!(row(&copying, ID_CHARACTER).set, Set::Button { busy: true, .. }) && row(&copying, ID_CHARACTER).detail == text::COPYING.s());
        assert!(matches!(row(&copying, ID_BACKGROUND).set, Set::Button { busy: false, .. }) && row(&copying, ID_BACKGROUND).off);
        let _ = said(&Event::Choose(ID_LOOK, 1), &copying);
        assert!(matches!(row(&copying, ID_CHARACTER).set, Set::Button { busy: true, .. }), "whatever else is pressed meanwhile");
        say_picture("too large");
        assert_eq!((row(&own, ID_CHARACTER).warns.as_str(), row(&own, ID_BACKGROUND).warns.as_str(), groups(&own)[1].warns.as_str()), ("too large", "", ""));
        let _ = said(&Event::Click(ID_BACKGROUND), &own);
        assert_eq!((row(&own, ID_CHARACTER).warns, row(&own, ID_BACKGROUND).warns), (String::new(), String::new()), "it was of the other picture");
        let _ = said(&Event::Choose(ID_LOOK, 1), &plain);
        say_picture("too large");
        assert_eq!(groups(&plain)[1].warns, "too large");
        let first = AppearanceNow { own: OwnNow { copying: true, ..OwnNow::default() }, ..plain };
        assert!(matches!(&row(&first, ID_LOOK).set, Set::Offers(all, Some(0)) if all[1].cost == text::COPYING.s()));
        say_picture("");
    }

    /// REQ-443, REQ-447: 我的图片 asks for a picture while there is none, and is chosen when there is one; an installed theme
    /// is among the options while it is in use.
    #[test]
    fn my_pictures_are_chosen_or_asked_for() {
        let plain = now(ThemeMode::Light, BLUE, Shade::Light, false);
        assert_eq!(looks(&plain), (vec!["默认".to_string(), "我的图片".to_string()], Some(0)));
        for id in [ID_BACKGROUND, ID_CHARACTER, ID_NO_CHARACTER, ID_CORNER, ID_SHOW_CHARACTER] {
            assert_eq!(has(&plain, id), None, "{id}: 默认 has no pictures");
        }
        assert_eq!(said(&Event::Choose(ID_LOOK, 0), &plain), AppearanceSaid::Nothing);
        assert_eq!(said(&Event::Choose(ID_LOOK, 1), &plain), AppearanceSaid::PickPicture(Picture::Background));
        let there = AppearanceNow { own: OwnNow { there: true, ..OwnNow::default() }, ..plain };
        assert_eq!(said(&Event::Choose(ID_LOOK, 1), &there), AppearanceSaid::Edit(AppearanceEdit::Look(Look::Own)));
        let copying = AppearanceNow { own: OwnNow { copying: true, ..OwnNow::default() }, ..plain };
        assert_eq!(said(&Event::Choose(ID_LOOK, 1), &copying), AppearanceSaid::Nothing, "one is on its way");
        let installed = AppearanceNow { look: Look::Installed, has_character: true, ..plain };
        assert_eq!((looks(&installed).0.len(), looks(&installed).1), (3, Some(2)));
        assert_eq!((has(&installed, ID_SHOW_CHARACTER), has(&installed, ID_BACKGROUND)), (Some(true), None));
        assert_eq!(said(&Event::Choose(ID_LOOK, 0), &installed), AppearanceSaid::Edit(AppearanceEdit::Look(Look::Default)));
        assert_eq!(after_drain(plain.stored(), &installed), AfterDrain::Conflict);
    }

    /// REQ-445, REQ-447: what 我的图片 can be told, with and without a character, and while a copy is made.
    #[test]
    fn my_pictures_have_their_controls() {
        let own = |character, copying| AppearanceNow {
            look: Look::Own,
            own: OwnNow { there: true, character, copying },
            has_character: character.is_some(),
            ..now(ThemeMode::Light, BLUE, Shade::Light, false)
        };
        let bare = own(None, false);
        assert_eq!([ID_BACKGROUND, ID_CHARACTER, ID_NO_CHARACTER, ID_CORNER, ID_SHOW_CHARACTER].map(|id| has(&bare, id)), [Some(true), Some(true), None, None, None]);
        let both = own(Some(Corner::Right), false);
        assert_eq!([ID_BACKGROUND, ID_CHARACTER, ID_NO_CHARACTER, ID_CORNER, ID_SHOW_CHARACTER].map(|id| has(&both, id)), [Some(true); 5]);
        let copying = own(Some(Corner::Right), true);
        assert_eq!([ID_BACKGROUND, ID_CHARACTER, ID_NO_CHARACTER, ID_CORNER].map(|id| has(&copying, id)), [Some(false); 4]);
        assert_eq!(said(&Event::Click(ID_BACKGROUND), &both), AppearanceSaid::PickPicture(Picture::Background));
        assert_eq!(said(&Event::Click(ID_CHARACTER), &both), AppearanceSaid::PickPicture(Picture::Character));
        assert_eq!(said(&Event::Click(ID_NO_CHARACTER), &both), AppearanceSaid::Picture(PictureAsk::NoCharacter));
        assert_eq!(said(&Event::Choose(ID_CORNER, 0), &both), AppearanceSaid::Picture(PictureAsk::Corner(Corner::Left)));
        assert_eq!(said(&Event::Choose(ID_CORNER, 1), &both), AppearanceSaid::Nothing, "it stands there");
        assert_eq!(said(&Event::Click(ID_SHOW_CHARACTER), &both), AppearanceSaid::Edit(AppearanceEdit::Character(false)));
    }
}
