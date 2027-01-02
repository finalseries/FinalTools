//! The input window (01-launcher, with 03's actions, chip and confirm step): the input row with the brand logo,
//! the chip of what is attached and the input box, then the result lines; or, while a plug-in's panel is open
//! (08-plugins), the panel in the lines' place ([`crate::plugin_panel`]); and under them the bar ([`crate::footer`]).
//!
//! The window draws what its host says and decides nothing: each frame asks the host for the [`Scene`], and what
//! the person does is told to the host as an [`InputEvent`]. The host owns the session, places and sizes the native
//! window, and shows and hides it; the window is made hidden once and kept for the life of the program.

use ft_common::lang::Text;
use ft_common::tr;
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use ft_common::placement::{pins_left, LAUNCHER_SURFACE, PIN_CELL_DIP, PIN_MARGIN_DIP};
use ft_prefs_core::palette::Palette;
pub use ft_prefs_core::prefs::PinLook;
use gpui::{
    canvas, div, img, point, prelude::*, px, size, AnyElement, App, AsyncApp, Bounds, Context, DispatchPhase, Div, Entity, FontWeight,
    Focusable, HighlightStyle, Hsla, ImageSource, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    PlatformInput, Role, ScrollEvent, SharedString, StyledText, Subscription, TextRun, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions,
};

use crate::bar::{self, FIELD_FONT, GAP};
use crate::footer::{self, Footer};
use crate::gauge::{self, Gauge, Stickers};
use crate::glass::{self, Backdrop, Glassy};
use crate::listing::{self, Extent, Pointer, Wheel};
use crate::pace::{self, Again};
use crate::picture::Picture;
use crate::plugin_panel::{chat, first_slider, for_window, glows, Panel, PanelEvent, PanelScene, Stroke, Took};
use crate::scenery::{self, Around, Decor};
use crate::text_field::{TextField, TextFieldEvent};
use crate::theme::{self, Theme, GLYPH_FONT, UI_FONT};

/// The input row's height and a result line's, in logical units: 01's placement, which the host sizes the window by.
pub const INPUT_HEIGHT: f32 = bar::HEIGHT;
pub const LINE_HEIGHT: f32 = LAUNCHER_SURFACE.line_height_dip as f32;
/// The space left and right of the input row and of every line.
pub use crate::bar::MARGIN;
/// The brand logo's side.
pub use crate::bar::LOGO;
/// An entry's icon and an action's glyph box.
pub const ICON: f32 = 24.0;
/// Where a line's texts start.
const TEXT_LEFT: f32 = 52.0;
/// The room of a [`Line::Shot`]'s picture, around the middle of where other lines have their icon.
pub const THUMB: (f32, f32) = (36.0, 28.0);
/// The box of a pinned icon, in the middle of its cell, and how far it stands off the top of its line.
const PIN_CELL: f32 = PIN_CELL_DIP as f32;
const PIN_BOX: f32 = 36.0;
const PIN_TOP: f32 = 1.0;
/// The mark at the corner of an icon that waits, its arrow, and the plus of an empty place.
const MARK: f32 = 13.0;
const DOWN: &str = "\u{E74B}";
const PLUS: &str = "\u{E710}";
const PLAY: &str = "\u{E768}";
/// The tray the pinned icons lie on: what it leaves free under its last line.
const PIN_TRAY_GAP: f32 = 2.0;
/// From the row to the card that says what a gauge is.
const GAUGE_CARD_OFF: f32 = 4.0;
/// How much larger the marked icon is, and the room of its name, in [`PinLook::Focus`].
const FOCUS_GROWS: f32 = 1.3;
const PIN_NAME: f32 = 16.0;
/// Entries side by side: the space left and right of all of them and between two, and above and below each.
const CELLS_MARGIN: f32 = 8.0;
const CELLS_GAP: f32 = 8.0;
const CELL_INSET: f32 = 2.0;
/// The dot under the marked one.
const PIN_DOT: f32 = 4.0;
/// How far the pointer goes with the button down before it moves a pinned icon, and how far off the icons it may be let
/// go for the icon to stay moved.
const DRAG_FROM: f32 = 5.0;
const DRAG_OFF: f32 = LINE_HEIGHT;
/// The input box's narrowest width with the logo beside it: ten characters of its font. A narrower window (a work
/// area narrower than the launcher, WIN-06) shows no logo.
const LOGO_MIN_FIELD: f32 = 10.0 * FIELD_FONT;
const NAME_FONT: f32 = 14.0;
const SMALL_FONT: f32 = 12.0;
/// What a plug-in's answer is about, and how high its two texts are: together the pill of a selected line.
const ANSWER_FONT: f32 = 15.0;
const ANSWER_LINES: (f32, f32) = (20.0, 18.0);
/// From that to what is said beside it.
const ANSWER_GAP: f32 = 8.0;
const GLYPH_SIZE: f32 = 17.0;
/// What the empty box says while it is the launcher's own; an open plug-in's box says nothing.
pub(crate) const PLACEHOLDER: Text = Text::new("搜索应用和动作", "Search apps and actions");

/// A text and the characters to mark in it (01's REQ-51), by character index.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marked {
    pub text: String,
    pub marks: Vec<u32>,
}

impl Marked {
    pub fn plain(text: impl Into<String>) -> Marked {
        Marked { text: text.into(), marks: Vec::new() }
    }
}

/// One result line.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    /// A section's heading; empty for a section without one.
    Header(String),
    /// A text for the whole line: the empty state, the guide, a confirm step's question.
    Status(String),
    /// An entry: its icon (`None` draws the placeholder, REQ-25), its name, and under it the alias the match went
    /// through or the detail that tells same-named entries apart. `pinned` marks a found one that is pinned.
    Row { selected: bool, name: Marked, second: Option<Marked>, flag: Option<String>, icon: Option<Picture>, pinned: bool },
    /// What a plug-in answers (08-plugins): what it is about, with `note` in grey after it, and under them the answer. As high as
    /// every line, so that it can come in the place of the plug-in's [`Line::Row`] and nothing moves. What a plug-in offers to do
    /// is no answer and is a [`Line::Row`]. An empty text is left out.
    Answer { selected: bool, title: String, note: String, text: String, icon: Option<Picture>, pinned: bool },
    /// An action (03's REQ-304): a glyph of the system's icon font where an entry has its icon.
    Action { selected: bool, name: Marked, second: Option<Marked>, glyph: char, pinned: bool },
    /// A file that has its place by when it changed last (14's REQ-1451): `at`, the date, at the end of the line, which is there
    /// whole whatever the name is. Without an icon `glyph` stands for it.
    Dated { selected: bool, name: Marked, second: Option<Marked>, icon: Option<Picture>, glyph: char, at: String },
    /// A screenshot, a recording (`film`) or a picture (15's REQ-1520): the picture as it is, not stretched, where another line
    /// has its icon. Until there is one, `glyph` stands in the same room.
    Shot { selected: bool, name: Marked, second: Marked, picture: Option<Picture>, glyph: char, film: bool },
    /// What a sum comes to (03's REQ-345): the first line of its card that is in sight, `above` more of them scrolled away.
    Sum { card: SumCard, above: usize },
    /// A further line the card is drawn over.
    SumRest,
    /// What the lines under it are about, on up to two rows.
    Explains(String),
    /// Pinned icons side by side (01's REQ-61, REQ-66), the first of them pinned pick `from`. The longest of these lines
    /// holds `across`; `first` and `last` say where the tray under all of them starts and ends.
    Pins { from: usize, across: usize, icons: Vec<Pin>, first: bool, last: bool },
    /// Free: the name of the marked pinned icon stands here ([`PinLook::Focus`]).
    PinName,
    /// Entries side by side, `columns` of them on a whole line.
    Cells { columns: usize, cells: Vec<Pin> },
}

/// A pinned icon, whose name shows at the end of the input row while it is selected or under the pointer; or an entry of
/// [`Line::Cells`], which has its name beside the icon.
#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    /// What tells it from every other one; two may have the same name.
    pub key: String,
    pub selected: bool,
    pub name: String,
    /// What tells it from another of the same name, for the person.
    pub detail: Option<String>,
    pub face: Face,
    /// What it opens is not there any more: drawn faint.
    pub gone: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Face {
    /// `None` draws the placeholder (REQ-25).
    Icon(Option<Picture>),
    Glyph(char),
    /// A plug-in's icon, which fills its square: its corners are rounded.
    Tile(Picture),
    /// The icon of what a press brings here first: faint, with the mark of a download.
    Waits(Picture),
    /// An empty place, which shows that something can be pinned here.
    Place,
}

/// What a frame showed that the host waits to hear about (03's REQ-311: a confirm step can be chosen only once it
/// was on screen): tokens the host gave with the [`Scene`], handed back in [`InputEvent::Presented`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub step: Option<u64>,
    pub front: Option<(u64, u8)>,
    /// Files that came after the other results (14's REQ-1418).
    pub files: Option<u64>,
    /// Rows of plug-ins' answers that came, or went (08-plugins).
    pub answers: Option<u64>,
    /// A showing the host is timing: handed back with the first frame drawn after the window was shown.
    pub showing: Option<u64>,
}

impl Shown {
    fn any(&self) -> bool {
        self.step.is_some() || self.front.is_some() || self.files.is_some() || self.answers.is_some() || self.showing.is_some()
    }
}

pub use crate::centre::Travel;

mod cards;
mod fresh;
pub mod preview;
mod question;
mod sum;

pub use question::{Question, LINES as QUESTION_LINES};
pub use sum::SumCard;

/// What the bar at the bottom, and the question over it when there is one, take of the window's height.
pub fn foot(question: bool) -> f32 {
    footer::HEIGHT + if question { question::HEIGHT } else { 0.0 }
}

/// Everything one frame draws below and beside the input box.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub lines: Vec<Line>,
    /// Which lines of the whole list the last `extent.shown` of `lines` are; the lines above those stay.
    pub extent: Extent,
    /// The label of what is attached (03's REQ-329), or the open plug-in's name.
    pub chip: Option<String>,
    /// The chip has a × that closes what it names: the open plug-in's.
    pub chip_close: bool,
    /// A key and what it does with the typed text, at the end of the input row; not in a window too narrow for the logo.
    pub hint: Option<(&'static str, String)>,
    /// Another number whenever other icons are pinned or in another order, also on lines that are scrolled away.
    pub pins_stamp: u64,
    pub pin_look: PinLook,
    /// What the program asks the person, over the bar. The host leaves [`QUESTION_LINES`] result lines free for it.
    pub question: Option<Question>,
    /// The selected file, beside the lines.
    pub preview: Option<preview::Preview>,
    /// What is known of it, right of that.
    pub info: Option<preview::Info>,
    /// The bar at the bottom.
    pub footer: Footer,
    /// What plug-ins show at the end of the input row, the host's word that the box is empty and its own; not in a window too
    /// narrow for the logo.
    pub gauges: Vec<Gauge>,
    /// The pictures stuck on the screen, before the gauges and under the same rule.
    pub stickers: Option<Stickers>,
    /// The system does not animate what is inside windows: what a plug-in's dials and gauges do then is not moved.
    pub still: bool,
    pub shown: Shown,
    /// A plug-in's panel, drawn in the lines' place; the lines are not drawn then.
    pub panel: Option<PanelScene>,
    /// The box is the open plug-in's, and what is typed there may have line breaks.
    pub takes_lines: bool,
    /// A panel is open under these lines (a confirm step's) and comes back after them: what the person typed and
    /// chose in it is kept.
    pub covered: bool,
    /// The session's confirm step stands in the lines' place: a press there is its choice and moves no window.
    pub confirm: bool,
    /// The window is on its way to another size: what is under the row is drawn at the size it ends with, and comes up.
    pub travel: Option<Travel>,
    /// An update the person asked for is in: how long ago the window first showed that, in seconds. The window has its effect
    /// then; one that came in on its own has the words in the bar alone.
    pub fresh: Option<f32>,
}

/// A key the window hands to the host instead of the input box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    /// Told only while pinned icons are drawn and the box is empty: in a text they are the caret's.
    Left,
    Right,
    Enter,
    /// Ctrl+Enter with no panel drawn: the typed text is for the plug-in that is asked.
    Ask,
    Escape,
    /// Backspace on an empty box with something attached (03's REQ-330).
    Backspace,
}

/// One of [`Scene::gauges`]: which of them, whose, and how far its middle is from the window's left edge. A plug-in may have
/// several.
#[derive(Clone, Debug, PartialEq)]
pub struct GaugeAt {
    pub which: usize,
    pub plugin: String,
    pub middle: f32,
}

/// What the person did. A `line` is a result line of the frame on the screen, counted from the first one drawn: the
/// line whose drawn box holds the pointer, `None` anywhere else (the input row, a strip no line covers, outside the
/// window). On a line of pinned icons or of [`Line::Cells`], `pin` is the key of the one whose drawn box holds it; between them is no line. What is
/// clickable is what was drawn (03's SAFE-301).
#[derive(Clone, Debug, PartialEq)]
pub enum InputEvent {
    /// Something about the preview: its keys, or a button on it.
    Preview(preview::PreviewAct),
    /// The committed text of the input box changed by the person's hand.
    TextChanged(String),
    Key { key: Key, composing: bool, held: bool },
    /// Alt+F4, which the host takes as it sees fit; the window is never closed by it.
    CloseKey { held: bool },
    /// The menu key or Shift+F10: the selected row's menu.
    RowMenuKey,
    /// Ctrl+M: the window's menu.
    WindowMenuKey,
    /// A paste key outside a composition; `files` is the host's own answer to [`InputHost::clipboard_offers_files`].
    /// With files the box pastes nothing; without, it pastes the clipboard's text itself. `private` where the text is marked as not
    /// to be passed on, or where the clipboard changed until it was in the box, so that nobody can say: told again before its text.
    PasteKey { files: bool, private: bool },
    LeftDown { line: Option<usize>, pin: Option<String>, double: bool },
    LeftUp { line: Option<usize>, pin: Option<String> },
    RightUp { line: Option<usize>, pin: Option<String> },
    /// Ctrl+P: pin the selected line, or unpin it.
    PinToggled,
    /// Ctrl+Shift+Left or Right on an empty box while pinned icons are drawn.
    PinShifted { back: bool },
    /// The pinned icon with this key was dragged to the place of the one with the key `to`, in a frame of this stamp
    /// ([`Scene::pins_stamp`]).
    PinDragged { key: String, to: String, stamp: u64 },
    /// The left button went down on the result lines or in their room and moved past the drag threshold: the host
    /// starts moving the window from the pointer where it is now. The press opens nothing and tells no release.
    WindowDrag,
    /// The pointer went to the pinned icon with this key, which is the one the keys go on from.
    PinPointed(String),
    /// The wheel turned: the lines are to move by this many, down when above 0. Told only while there are lines that do
    /// not show.
    Scrolled(i32),
    /// A click on the brand logo.
    LogoClicked,
    /// A click on the left end of the bar at the bottom: the window's menu, or the open plug-in's.
    FooterMenu,
    /// A click on 立即更新, in that bar.
    /// With [`Footer::asks`] as it was drawn.
    RenewClicked(u64),
    /// An answer to [`Scene::question`], by its place.
    Answered(usize),
    /// A click on what Enter does, in that bar.
    FooterEnter,
    /// Ctrl+K with no panel drawn, or a click on what says so in the bar: the selected line's menu.
    MoreMenu,
    /// A gauge of this plug-in was clicked.
    GaugeClicked(String),
    /// The pin of [`Scene::stickers`] was clicked.
    StickersClicked,
    /// The pointer is on this one of the gauges, or on none that has a card ([`Gauge::card`]). Told again while it moves there.
    GaugeOver(Option<GaugeAt>),
    /// A click on the chip's ×.
    ChipClosed,
    /// A frame that drew these was put on the screen.
    Presented(Shown),
    /// A frame drawn while the window is on its way ([`Scene::travel`]) is on the screen: time for the next.
    Frame,
    /// The person did something in the plug-in's panel.
    Panel(PanelEvent),
}

/// The other side of the window: the session and the system services.
pub trait InputHost {
    /// What to draw now, for a client area of this many physical pixels at this scale.
    fn scene(&self, width_px: i32, height_px: i32, scale: f32) -> Scene;
    /// Called from inside GPUI's handling of an input message: the host must not show, hide, move, size or
    /// activate a window before it returns (queue the event and act on it from its own message).
    fn event(&self, event: InputEvent);
    /// Whether the plug-in's own window that is the panel has its place under the row now. Without one the box has every key.
    fn window_stands(&self) -> bool {
        true
    }
    /// Whether a paste key would attach files (03's REQ-328).
    fn clipboard_offers_files(&self) -> bool;
    /// The clipboard's number, another one with every change of it, and whether what it holds is marked as not to be passed on. For
    /// a host that passes nothing on there is nothing to tell.
    fn clipboard_state(&self) -> (u32, bool) {
        (0, false)
    }
    /// The brand logo for a box `side_px` physical pixels wide.
    fn logo(&self, side_px: u32) -> Option<Picture>;
}

/// What the host and the window both see, without either borrowing GPUI's state.
#[derive(Default)]
struct Shared {
    /// The committed text, as the window last had it.
    text: RefCell<String>,
    composing: Cell<bool>,
    /// A text the host wants in the box.
    pending_text: RefCell<Option<String>>,
    /// What was pasted in the box with line breaks since the host last put a text in.
    pasted: RefCell<cards::Pasted>,
    /// The panel's actions and the first of them, which is what Enter in the box does.
    first: RefCell<Option<(String, String)>>,
    /// The first action was pressed since the text is what it is: it was for the text.
    acted: Cell<bool>,
    /// The panel's switches: a press on one of them is for the text as well.
    switches: RefCell<Option<String>>,
    /// The text was for a switch, and is to go.
    switched: Cell<bool>,
    /// The system rounds the native window's corners.
    rounded: Cell<bool>,
    pointer: Pointer,
    wheel: Wheel,
    pending_palette: Cell<Option<Palette>>,
    pending_decor: RefCell<Option<Decor>>,
    /// The pinned icon under the pointer, and the one the button went down on.
    over: Cell<Option<usize>>,
    /// The arrows went among the lines since the pointer was on an icon: the selected icon has the mark. Until either, none has.
    keyed: Cell<bool>,
    /// Backspace was pressed in the empty box of a panel: once more, and the panel closes.
    leaves: Cell<bool>,
    /// The gauge under the pointer, the pin of the stickers counted as the first where it is.
    gauge: Cell<Option<usize>>,
    /// The last [`InputEvent::GaugeOver`] had one.
    gauge_told: Cell<bool>,
    drag: Cell<Option<Drag>>,
    /// A press that may move the window went down here, on the result lines or in their room.
    pull: Cell<Option<Pull>>,
    /// An icon was dragged since the right button went down: letting that go opens no menu, whichever is let go first.
    no_menu: Cell<bool>,
}

/// The left button went down on the result lines or in their room, and where it went down; `moving` says the drag
/// threshold was crossed and the host was told to move the window.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pull {
    start: gpui::Point<Pixels>,
    moving: bool,
}

impl Pull {
    fn far(&self, p: gpui::Point<Pixels>) -> bool {
        f32::from(p.x - self.start.x).hypot(f32::from(p.y - self.start.y)) >= DRAG_FROM
    }
}

/// The host as the window tells it: what sends the text in the box is noted on the way.
struct Heard {
    host: Rc<dyn InputHost>,
    shared: Rc<Shared>,
}

impl InputHost for Heard {
    fn scene(&self, width_px: i32, height_px: i32, scale: f32) -> Scene {
        self.host.scene(width_px, height_px, scale)
    }

    fn event(&self, event: InputEvent) {
        if let InputEvent::Panel(PanelEvent::Component(ft_plugin_core::ui::Event::Acted { id, action })) = &event {
            let first = self.shared.first.borrow().as_ref().is_some_and(|(of, first)| of == id && first == action);
            self.shared.acted.set(self.shared.acted.get() || first);
            if first && self.shared.switches.borrow().is_some() {
                self.shared.switched.set(true);
            }
        }
        if let InputEvent::Panel(PanelEvent::Component(ft_plugin_core::ui::Event::RowClicked { list, .. } | ft_plugin_core::ui::Event::RowButton { list, .. })) = &event {
            if self.shared.switches.borrow().as_ref() == Some(list) {
                self.shared.acted.set(true);
                self.shared.switched.set(true);
            }
        }
        self.host.event(event);
    }

    fn window_stands(&self) -> bool {
        self.host.window_stands()
    }

    fn clipboard_offers_files(&self) -> bool {
        self.host.clipboard_offers_files()
    }

    fn clipboard_state(&self) -> (u32, bool) {
        self.host.clipboard_state()
    }

    fn logo(&self, side_px: u32) -> Option<Picture> {
        self.host.logo(side_px)
    }
}

/// The button went down on pinned icon `from`; `to` is where it would be put now.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    from: usize,
    to: usize,
    start: gpui::Point<Pixels>,
    phase: Phase,
}

impl Drag {
    /// Too far from where the button went down for a click.
    fn far(&self, p: gpui::Point<Pixels>) -> bool {
        f32::from(p.x - self.start.x).hypot(f32::from(p.y - self.start.y)) >= DRAG_FROM
    }

    /// As it is with the pointer at `p`, which is for the icons at `place`.
    fn seen(self, p: gpui::Point<Pixels>, place: Option<usize>) -> Drag {
        let phase = match self.phase {
            Phase::Pressed if self.far(p) => Phase::Moving,
            Phase::Click if self.far(p) => Phase::GivenUp,
            phase => phase,
        };
        Drag { to: place.filter(|_| phase == Phase::Moving).unwrap_or(self.from), phase, ..self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// A click so far.
    Pressed,
    /// A click so far, and no drag from here on: the wheel was turned where nothing scrolls.
    Click,
    Moving,
    /// A key or the wheel gave it up, or the icons became others under it; the button is still down.
    GivenUp,
}

impl Phase {
    /// Let go where the button went down, it opens the icon.
    fn clicks(self) -> bool {
        matches!(self, Phase::Pressed | Phase::Click)
    }
}

/// The room for a pinned icon's name and what tells it apart, and what it leaves of a narrow row.
const HINT_ROOM: f32 = 304.0;
const HINT_LEAVES: f32 = 84.0;
/// Room for the key and a number, which it has in any row.
const HINT_LEAST: f32 = 72.0;

/// Where the lines of pinned icons were drawn in a frame.
struct PinRows {
    width: f32,
    /// Per line of icons: the line, the pinned pick its first icon is, how many it holds, and how many the longest does.
    rows: Vec<(usize, usize, usize, usize)>,
    /// The icons, one line after the other, as they were drawn.
    icons: Rc<Vec<Pin>>,
}

impl PinRows {
    fn of(lines: &[Line], width: f32, icons: Rc<Vec<Pin>>) -> PinRows {
        let rows = lines.iter().enumerate().filter_map(|(k, l)| if let Line::Pins { from, across, icons, .. } = l { Some((k, *from, icons.len(), *across)) } else { None });
        PinRows { width, rows: rows.collect(), icons }
    }

    /// The icon of line `line` whose box holds `p`; the line is drawn in `at`.
    fn cell(&self, line: usize, at: &Bounds<Pixels>, p: gpui::Point<Pixels>) -> Option<usize> {
        let &(_, _, len, across) = self.rows.iter().find(|r| r.0 == line)?;
        let (x, y) = (f32::from(p.x - at.origin.x) - pins_left(self.width, across), f32::from(p.y - at.origin.y) - PIN_TOP);
        let k = (x / PIN_CELL).floor();
        let beside = (PIN_CELL - PIN_BOX) / 2.0;
        let inside = (0.0..PIN_BOX).contains(&y) && (beside..beside + PIN_BOX).contains(&(x - k * PIN_CELL));
        (inside && k >= 0.0 && (k as usize) < len).then_some(k as usize)
    }

    /// The pinned pick icon `cell` of line `line` is.
    fn pick(&self, line: usize, cell: usize) -> Option<usize> {
        self.rows.iter().find(|r| r.0 == line).map(|r| r.1 + cell)
    }

    /// The icon of pinned pick `n`.
    fn icon(&self, n: usize) -> Option<&Pin> {
        self.icons.get(n.checked_sub(self.rows.first()?.1)?)
    }

    /// The pinned pick whose icon is at `p` once these lines are drawn, which each has its place for.
    fn under(&self, p: gpui::Point<Pixels>) -> Option<usize> {
        self.rows.iter().find_map(|&(line, from, ..)| self.cell(line, &self.frame(line), p).map(|k| from + k))
    }

    /// The box line `line` is drawn in.
    fn frame(&self, line: usize) -> Bounds<Pixels> {
        Bounds { origin: point(px(0.0), px(INPUT_HEIGHT + line as f32 * LINE_HEIGHT)), size: size(px(self.width), px(LINE_HEIGHT)) }
    }

    /// The place nearest to `p` for a dragged icon, beside the icons the end of their line; `None` more than [`DRAG_OFF`]
    /// above or below them or beyond the window's sides.
    fn place(&self, p: gpui::Point<Pixels>) -> Option<usize> {
        let off = |b: &Bounds<Pixels>| f32::from((b.top() - p.y).max(p.y - b.bottom())).max(0.0);
        let (row, at) = self.rows.iter().map(|r| (r, self.frame(r.0))).min_by(|a, b| off(&a.1).total_cmp(&off(&b.1)))?;
        let &(_, from, len, across) = row;
        let x = f32::from(p.x - at.origin.x);
        let k = (x - pins_left(self.width, across)) / PIN_CELL;
        (off(&at) <= DRAG_OFF && (-DRAG_OFF..=self.width + DRAG_OFF).contains(&x) && len > 0).then(|| from + (k.max(0.0) as usize).min(len - 1))
    }
}

/// Entries side by side in a window `width` wide: where the cell `k` of `columns` starts in its line, and its width.
fn cell_at(k: usize, columns: usize, width: f32) -> (f32, f32) {
    let columns = columns.max(1) as f32;
    let wide = ((width - 2.0 * CELLS_MARGIN - (columns - 1.0) * CELLS_GAP) / columns).max(0.0);
    (CELLS_MARGIN + k as f32 * (wide + CELLS_GAP), wide)
}

/// The pinned icons on these lines.
fn pins_of(lines: &[Line]) -> impl Iterator<Item = &Pin> {
    lines.iter().flat_map(|l| if let Line::Pins { icons, .. } = l { icons.as_slice() } else { &[] })
}

/// Draws the pinned icons as they would stand with `from` put at `to`.
fn put(lines: &mut [Line], from: usize, to: usize) {
    let mut all = Vec::new();
    let mut start = None;
    for l in lines.iter_mut() {
        if let Line::Pins { from, icons, .. } = l {
            start.get_or_insert(*from);
            all.push(std::mem::take(icons));
        }
    }
    let sizes: Vec<usize> = all.iter().map(Vec::len).collect();
    let mut icons: Vec<Pin> = all.into_iter().flatten().collect();
    let start = start.unwrap_or(0);
    if let (Some(a), Some(b)) = (from.checked_sub(start), to.checked_sub(start)) {
        if a < icons.len() && b < icons.len() {
            let icon = icons.remove(a);
            icons.insert(b, icon);
        }
    }
    let mut icons = icons.into_iter();
    let rows = lines.iter_mut().filter_map(|l| if let Line::Pins { icons, .. } = l { Some(icons) } else { None });
    for (row, size) in rows.zip(sizes) {
        *row = icons.by_ref().take(size).collect();
    }
}

impl Shared {
    /// The window comes up now: nothing of how the pointer and the wheel were left counts in this showing.
    fn comes_up(&self) {
        self.pointer.comes_up();
        self.wheel.comes_up();
        self.over.set(None);
        self.keyed.set(false);
        self.leaves.set(false);
        self.gauge.set(None);
        self.drag.set(None);
        self.pull.set(None);
        self.no_menu.set(false);
    }

    /// The pointer is at `p`: every mouse event tells it, for no move need have been told before one. True when the icons
    /// are drawn another way for it.
    fn see(&self, p: gpui::Point<Pixels>, rows: &PinRows) -> bool {
        let now = self.drag.get().map(|d| d.seen(p, rows.place(p)));
        if now.is_some_and(|d| !d.phase.clicks()) {
            self.no_menu.set(true);
        }
        self.drag.replace(now) != now
    }

    /// The press on an icon comes to nothing, and the icons stand as they did; true when one was on its way. A drag
    /// counts places, so it ends with whatever may put other icons on them.
    fn give_up_drag(&self) -> bool {
        let Some(d) = self.drag.get() else { return false };
        self.drag.set(Some(Drag { to: d.from, phase: Phase::GivenUp, ..d }));
        d.phase == Phase::Moving
    }
}

pub struct InputWindow {
    host: Rc<dyn InputHost>,
    shared: Rc<Shared>,
    field: Entity<TextField>,
    logo: Option<(u32, Picture)>,
    /// Something attached is shown: what Backspace on an empty box removes.
    chip: bool,
    /// Pinned icons are drawn: what takes the left and right keys on an empty box.
    pins: bool,
    /// Entries side by side are drawn, which take them too.
    cells: bool,
    /// The pinned icons as the host had them for the last frame.
    pin_icons: Rc<Vec<Pin>>,
    pins_stamp: u64,
    /// The box each result line of the last frame was drawn in.
    frames: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    /// The next picture of what glows.
    again: Again,
    fronts: gauge::Fronts,
    /// The plug-in panel's state, kept by component id across trees; empty while no panel is open.
    pub(crate) panel: Panel,
    /// The tree drawn last, for the keys; `None` while no panel is open.
    panel_tree: Option<Rc<ft_plugin_core::ui::Tree>>,
    /// The panel is not drawn and its state is still held: something covers it.
    panel_kept: bool,
    /// The plug-in was told of Enter with the text that is in the box.
    entered: bool,
    /// The clipboard's number at the paste key whose text is not in the box yet.
    pasting: Option<u32>,
    /// The long texts that were pasted for a plug-in that takes line breaks.
    cards: cards::Cards,
    /// The lines of the box were drawn once since it has them.
    laid: bool,
    /// The key that was pressed for the panel and is not let go of yet, as far as is known: held on, it is no press of what
    /// has the focus by then.
    spent: Option<String>,
    backdrop: Backdrop,
    _field_changes: Subscription,
}

/// The host's hold on the window. Main thread only.
#[derive(Clone)]
pub struct InputHandle {
    shared: Rc<Shared>,
    window: WindowHandle<InputWindow>,
    cx: AsyncApp,
    hwnd: isize,
}

impl InputHandle {
    /// The native window, for the host's placing, showing and hiding.
    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    /// The committed text of the input box.
    pub fn text(&self) -> String {
        self.shared.text.borrow().clone()
    }

    /// An input method holds uncommitted text in the box (01's REQ-54).
    pub fn composing(&self) -> bool {
        self.shared.composing.get()
    }

    /// Puts `text` in the box, caret at its end; no [`InputEvent::TextChanged`] comes back for it.
    pub fn set_text(&self, text: &str) {
        *self.shared.text.borrow_mut() = text.to_string();
        *self.shared.pending_text.borrow_mut() = Some(text.to_string());
        self.refresh();
    }

    /// The box's text with the line breaks back in what was pasted there: the box itself has one line.
    pub fn as_pasted(&self, text: &str) -> String {
        self.shared.pasted.borrow().restore(text)
    }

    /// The colours of every GPUI window from now on.
    pub fn set_palette(&self, palette: Palette) {
        self.shared.pending_palette.set(Some(palette));
        self.refresh();
    }

    /// The pictures of every GPUI window from now on.
    pub fn set_decor(&self, decor: Decor) {
        self.shared.pending_decor.replace(Some(decor));
        self.refresh();
    }

    /// The window comes up now: no row lights up under the pointer until the person moves it.
    pub fn comes_up(&self) {
        self.shared.comes_up();
        self.refresh();
    }

    /// Whether the system rounds the native window's corners: the edge drawn inside it goes along.
    pub fn set_rounded(&self, rounded: bool) {
        self.shared.rounded.set(rounded);
        self.refresh();
    }

    /// Draws the window again: the host's scene changed. Safe from anywhere on the main thread: when GPUI is in the
    /// middle of a message, the redraw is asked for right after it.
    pub fn refresh(&self) {
        let window = self.window;
        let apply = move |cx: &mut AsyncApp| window.update(cx, |view, window, cx| view.apply_pending(window, cx)).is_ok();
        let mut cx = self.cx.clone();
        if !apply(&mut cx) {
            self.cx.spawn(async move |cx| {
                apply(cx);
            })
            .detach();
        }
    }
}

/// Makes the input window, hidden: a borderless tool window that stays on top and has no taskbar button (REQ-09).
/// GPUI opens windows from its own queue, so the window exists a moment later: `ready` gets the handle then, from
/// outside GPUI's state, and the host shows the window with the native handle whenever it is summoned.
pub fn open(cx: &mut App, host: Rc<dyn InputHost>, ready: impl FnOnce(gpui::Result<InputHandle>) + 'static) {
    let shared = Rc::new(Shared::default());
    let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(LAUNCHER_SURFACE.width_dip as f32), px(INPUT_HEIGHT + LINE_HEIGHT)));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: true,
        is_resizable: false,
        is_minimizable: false,
        ..crate::pace::options()
    };
    let for_view = shared.clone();
    let opening = cx.open_window(options, move |window, cx| cx.new(|cx| InputWindow::new(host, for_view, window, cx)));
    cx.spawn(async move |cx| {
        let opened = opening.await.and_then(|window| {
            let hwnd = window.update(cx, |_, window, _| crate::native::hwnd(window))?;
            let hwnd = hwnd.ok_or_else(|| gpui::private::anyhow::anyhow!("the input window has no native handle"))?;
            Ok(InputHandle { shared, window, cx: cx.clone(), hwnd })
        });
        ready(opened);
    })
    .detach();
}

impl InputWindow {
    fn new(host: Rc<dyn InputHost>, shared: Rc<Shared>, window: &mut Window, cx: &mut Context<Self>) -> InputWindow {
        let field = cx.new(|cx| TextField::new(PLACEHOLDER.s(), px(FIELD_FONT), cx).moves_window());
        window.focus(&field.focus_handle(cx), cx);
        let changes = cx.subscribe(&field, |this: &mut InputWindow, field, event: &TextFieldEvent, cx| {
            if let TextFieldEvent::Pasted(text) = event {
                let typed = field.read(cx).committed();
                this.cards.add(text.clone(), &typed);
                cx.notify();
            } else {
                this.cards.settle();
            }
            let composing = field.read(cx).composing();
            let parts = field.read(cx).broken();
            this.shared.pasted.replace(if parts.is_empty() { cards::Pasted::default() } else { cards::Pasted { text: field.read(cx).committed(), parts } });
            let text = this.whole_text(cx);
            this.shared.composing.set(composing);
            this.panel.touch();
            if this.shared.pointer.rest() {
                cx.notify();
            }
            this.shared.keyed.set(false);
            this.shared.leaves.set(false);
            // The text was read since the key: with another number now, the marks looked at then may be of another copy.
            if this.pasting.take().is_some_and(|number| this.host.clipboard_state().0 != number) {
                this.host.event(InputEvent::PasteKey { files: false, private: true });
            }
            this.text_is(text);
        });
        let panel = Panel::new(field.focus_handle(cx), cx);
        let host: Rc<dyn InputHost> = Rc::new(Heard { host, shared: shared.clone() });
        InputWindow { host, shared, field, logo: None, chip: false, pins: false, cells: false, pin_icons: Rc::default(), pins_stamp: 0, frames: Rc::default(), again: Again::default(), fronts: gauge::Fronts::default(), panel, panel_tree: None, panel_kept: false, entered: false, pasting: None, cards: cards::Cards::default(), laid: false, spent: None, backdrop: Backdrop::default(), _field_changes: changes }
    }

    /// Takes what the host left in the shared state, then draws again.
    fn apply_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.shared.pending_text.borrow_mut().take() {
            self.cards.clear();
            let mut rest = None;
            if self.field.read(cx).has_lines() {
                let (long, short) = cards::Pasted::default().split(&text);
                rest = self.cards.hold(long, &short).then_some(short);
            }
            self.field.update(cx, |f, cx| f.set_text(rest.as_ref().unwrap_or(&text), cx));
            // What a panel is opened with is told to its plug-in as entered.
            self.entered = true;
            self.shared.composing.set(false);
            window.focus(&self.field.focus_handle(cx), cx);
        }
        if let Some(palette) = self.shared.pending_palette.take() {
            theme::set(cx, palette);
        }
        if let Some(decor) = self.shared.pending_decor.take() {
            scenery::set(cx, window, decor);
        }
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (composing, empty) = {
            let f = self.field.read(cx);
            (f.composing(), f.text().is_empty())
        };
        self.shared.composing.set(composing);
        self.pasting = None;
        if self.shared.pointer.rest() {
            cx.notify();
        }
        self.panel.touch();
        let m = event.keystroke.modifiers;
        let held = event.is_held;
        // Only the same key once more, in the box, is the second.
        let once_more = event.keystroke.key == "backspace" && !m.control && !m.alt && self.field.read(cx).focus_handle(cx).is_focused(window);
        if !once_more && self.shared.leaves.replace(false) {
            cx.notify();
        }
        if self.pins && self.panel_tree.is_none() && !composing && matches!(event.keystroke.key.as_str(), "left" | "right" | "up" | "down") && !self.shared.keyed.replace(true) {
            cx.notify();
        }
        if self.shared.give_up_drag() {
            cx.notify();
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                return;
            }
        }
        if !held {
            self.spent = None;
        } else if self.spent.as_ref() == Some(&event.keystroke.key) {
            cx.stop_propagation();
            return;
        }
        if !composing && !m.control && !m.alt && !m.platform && self.field.read(cx).has_lines() && self.field.read(cx).focus_handle(cx).is_focused(window) {
            // What moves or writes among the lines of the box is its own.
            let key = event.keystroke.key.as_str();
            let own = match key {
                "enter" => m.shift,
                "up" | "down" => m.shift || self.field.update(cx, |f, _| f.has_row(key == "up", window)),
                _ => false,
            };
            if own {
                return;
            }
            if key == "backspace" && empty && !held && self.cards.pop() {
                self.text_is(self.whole_text(cx));
                cx.stop_propagation();
                cx.notify();
                return;
            }
        }
        if let Some(tree) = self.panel_tree.clone() {
            // The panel is open: the box or one of the panel's controls has the focus.
            let in_box = self.field.read(cx).focus_handle(cx).is_focused(window);
            let composing = if in_box { composing } else { self.panel.composing(window, cx) };
            if composing {
                // The input method's key (REQ-54).
                return;
            }
            if let Some(theirs) = for_window(event, empty, &tree).filter(|_| in_box && self.host.window_stands()) {
                if let Some(key) = theirs.event {
                    self.host.event(InputEvent::Panel(PanelEvent::Component(key)));
                }
                // One that is told once is done until it is let go, whatever the tree says by then.
                if !held && theirs.once {
                    self.spent = Some(event.keystroke.key.clone());
                }
                cx.stop_propagation();
                return;
            }
            if self.panel.command(&event.keystroke, held, &tree, in_box, &self.host, window, cx) {
                // Those that move in a menu go on while they are held.
                if !held && !matches!(event.keystroke.key.as_str(), "up" | "down" | "home" | "end") {
                    self.spent = Some(event.keystroke.key.clone());
                }
                if in_box && event.keystroke.key == "enter" && !held && tree.first_action().is_some_and(|(_, first)| first.enabled) {
                    // The first action took the text as `entered` would have been told it.
                    self.entered = true;
                    self.select_entered(&tree, cx);
                }
                cx.stop_propagation();
                cx.notify();
                return;
            }
            let key = event.keystroke.key.as_str();
            if key == "enter" && held && !in_box && !self.panel.in_lines(window, cx) {
                // Held down it is one press: what a button or a field does each time may cost the person something.
                cx.stop_propagation();
                return;
            }
            match key {
                "escape" => {
                    self.host.event(InputEvent::Key { key: Key::Escape, composing: false, held });
                    cx.stop_propagation();
                    return;
                }
                "tab" | "up" | "down" | "left" | "right" | "pageup" | "pagedown" | "home" | "end" | "enter" if !m.control && !m.alt => {
                    let stroke = {
                        let field = self.field.read(cx);
                        Stroke { key, shift: m.shift, held, box_idle: in_box && (empty || self.entered && field.offered()), box_end: in_box && field.at_end() }
                    };
                    let (took, to_box) = self.panel.key(stroke, &tree, in_box, &self.host, window, cx);
                    if took != Took::No {
                        if took == Took::Once || key == "enter" && !held {
                            self.spent = Some(key.into());
                        }
                        if to_box {
                            window.focus(&self.field.focus_handle(cx), cx);
                        }
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    if in_box && key == "enter" {
                        self.host.event(InputEvent::Key { key: Key::Enter, composing: false, held });
                        self.entered = true;
                        self.select_entered(&tree, cx);
                        cx.stop_propagation();
                        return;
                    }
                }
                _ => {}
            }
            if !in_box {
                // A panel text field's own key.
                return;
            }
        }
        if self.panel_tree.is_none() && !composing {
            let along = (self.pins || self.cells) && empty && !m.alt && !m.platform;
            let told = match event.keystroke.key.as_str() {
                side @ ("left" | "right") if along && !m.control && !m.shift => {
                    Some(InputEvent::Key { key: if side == "left" { Key::Left } else { Key::Right }, composing: false, held })
                }
                side @ ("left" | "right") if along && m.control && m.shift => Some(InputEvent::PinShifted { back: side == "left" }),
                "p" if m.control && !m.shift && !m.alt && !m.platform && !held => Some(InputEvent::PinToggled),
                "k" if m.control && !m.shift && !m.alt && !m.platform && !held => Some(InputEvent::MoreMenu),
                key @ ("p" | "i") if m.alt && !m.control && !m.shift && !m.platform => {
                    // Held down it is one press, and the rest of it is no key of the box or of the system either.
                    if held {
                        cx.stop_propagation();
                        return;
                    }
                    Some(InputEvent::Preview(if key == "p" { preview::PreviewAct::Toggle } else { preview::PreviewAct::Info }))
                }
                _ => None,
            };
            if let Some(told) = told {
                self.host.event(told);
                cx.stop_propagation();
                return;
            }
        }
        let key = match event.keystroke.key.as_str() {
            "up" => Some(Key::Up),
            "down" => Some(Key::Down),
            "enter" if m.control && !m.alt && !m.shift && !m.platform && self.panel_tree.is_none() => Some(Key::Ask),
            "enter" => Some(Key::Enter),
            "escape" => Some(Key::Escape),
            _ => None,
        };
        if let Some(key) = key {
            // During a composition the key is the input method's (REQ-54): the host is told so, and the key goes on.
            self.host.event(InputEvent::Key { key, composing, held });
            if !composing {
                cx.stop_propagation();
            }
            return;
        }
        match event.keystroke.key.as_str() {
            // One more than it took to empty the box is soon pressed, and would end what the person is at.
            "backspace" if empty && self.chip && !composing && !m.control && !m.alt && !held && self.panel_tree.is_some() && !self.shared.leaves.replace(true) => cx.notify(),
            "backspace" if empty && self.chip && !composing && !m.control && !m.alt && !held => {
                self.shared.leaves.set(false);
                self.host.event(InputEvent::Key { key: Key::Backspace, composing: false, held: false });
            }
            "f4" if m.alt => self.host.event(InputEvent::CloseKey { held }),
            "menu" => self.host.event(InputEvent::RowMenuKey),
            "f10" if m.shift => self.host.event(InputEvent::RowMenuKey),
            "m" if m.control && !m.shift && !m.alt => self.host.event(InputEvent::WindowMenuKey),
            "v" if m.control && !m.shift && !m.alt && !composing => return self.paste_key(cx),
            "insert" if m.shift && !m.control && !m.alt && !composing => return self.paste_key(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The text the plug-in was told of is done with where a slider takes the arrows from here: what is typed next takes its
    /// place.
    fn select_entered(&mut self, tree: &ft_plugin_core::ui::Tree, cx: &mut Context<Self>) {
        if self.entered && first_slider(&tree.root).is_some() {
            self.field.update(cx, |f, cx| f.offer(cx));
        }
    }

    /// A paste key: files on the clipboard are the host's to attach; text is the box's own.
    fn paste_key(&mut self, cx: &mut Context<Self>) {
        let files = self.host.clipboard_offers_files();
        let (number, private) = self.host.clipboard_state();
        self.host.event(InputEvent::PasteKey { files, private });
        self.pasting = (!files && !private).then_some(number);
        if files {
            cx.stop_propagation();
        }
    }

    /// The text of the panel's text field `id`.
    #[cfg(test)]
    fn panel_field_text(&self, id: &str, cx: &App) -> Option<String> {
        self.panel.field_text(id, cx)
    }

    fn logo_for(&mut self, scale: f32) -> Option<Picture> {
        let side = (LOGO * scale).round().max(1.0) as u32;
        if self.logo.as_ref().map(|(s, _)| *s) != Some(side) {
            self.logo = self.host.logo(side).map(|p| (side, p));
        }
        self.logo.as_ref().map(|(_, p)| p.clone())
    }
}

/// Byte ranges of the marked characters, neighbours joined.
fn mark_ranges(text: &str, marks: &[u32]) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for (i, (at, c)) in text.char_indices().enumerate() {
        if marks.contains(&(i as u32)) {
            match ranges.last_mut() {
                Some(last) if last.end == at => last.end = at + c.len_utf8(),
                _ => ranges.push(at..at + c.len_utf8()),
            }
        }
    }
    ranges
}

/// A one-line text with its marked characters bold and in `mark`.
fn marked_text(m: &Marked, mark: Hsla) -> StyledText {
    let style = HighlightStyle { color: Some(mark), font_weight: Some(FontWeight::BOLD), ..Default::default() };
    let one_line: String = m.text.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
    let ranges = mark_ranges(&one_line, &m.marks);
    StyledText::new(SharedString::from(one_line)).with_highlights(ranges.into_iter().map(|r| (r, style)))
}

/// The name and, under it, the second text of an entry or action line.
fn texts(name: &Marked, flag: Option<&str>, second: Option<&Marked>, fg: Hsla, sec: Hsla, mark: Hsla) -> impl IntoElement {
    let mut shown = name.clone();
    if let Some(f) = flag {
        shown.text.push_str("  ");
        shown.text.push_str(f);
    }
    div()
        .flex()
        .flex_col()
        .justify_center()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .child(div().text_size(px(NAME_FONT)).line_height(px(20.0)).text_color(fg).whitespace_nowrap().overflow_hidden().child(marked_text(&shown, mark)))
        .children(second.map(|s| div().text_size(px(SMALL_FONT)).line_height(px(17.0)).text_color(sec).whitespace_nowrap().overflow_hidden().child(marked_text(s, mark))))
}

/// The texts of a [`Line::Answer`]. What has no room ends in an ellipsis, the note first.
fn answer_texts(title: &str, note: &str, text: &str, fg: Hsla, sec: Hsla) -> impl IntoElement {
    let one = |text: &str, font: f32, high: f32, colour: Hsla| {
        div().truncate().text_size(px(font)).line_height(px(high)).text_color(colour).child(SharedString::from(text.to_string()))
    };
    let (first, second) = ANSWER_LINES;
    div()
        .flex()
        .flex_col()
        .justify_center()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .child(
            div()
                .w_full()
                .flex()
                .items_baseline()
                .gap(px(ANSWER_GAP))
                .child(one(title, ANSWER_FONT, first, fg).flex_none().max_w_full().font_weight(FontWeight::SEMIBOLD).debug_selector(|| "ft-answered-title".into()))
                .children((!note.is_empty()).then(|| one(note, SMALL_FONT, first, sec).flex_1().min_w_0().debug_selector(|| "ft-answered-note".into()))),
        )
        .children((!text.is_empty()).then(|| one(text, NAME_FONT, second, fg).w_full().debug_selector(|| "ft-answered-text".into())))
}

/// An answer as a screen reader says it, and whether it is selected; `None` for the other lines.
fn answer_said(line: &Line) -> Option<(String, bool)> {
    let Line::Answer { selected, title, note, text, .. } = line else { return None };
    let said: Vec<&str> = [title, note, text].into_iter().map(String::as_str).filter(|s| !s.is_empty()).collect();
    Some((said.join(", "), *selected))
}

/// An entry's icon `side` wide: [`ICON`] on every line.
fn entry_icon(icon: Option<&Picture>, side: f32, t: &Theme, scale: f32) -> AnyElement {
    match icon {
        Some(p) => img(ImageSource::Render(p.drawn_at((side * scale).round() as u32).0)).size(px(side)).flex_none().into_any_element(),
        None => div().size(px(side)).flex_none().rounded(px(7.0)).bg(t.blank).into_any_element(),
    }
}

/// An action's glyph in the room of an icon.
fn action_glyph(glyph: char, side: f32, colour: Hsla) -> AnyElement {
    div()
        .size(px(side))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .font_family(GLYPH_FONT)
        .text_size(px(GLYPH_SIZE * side / ICON))
        .text_color(colour)
        .child(SharedString::from(glyph.to_string()))
        .into_any_element()
}

/// The picture of a [`Line::Shot`], in room that is the same with and without it.
fn thumb(picture: Option<&Picture>, glyph: char, film: bool, colour: Hsla, t: &Theme, scale: f32) -> AnyElement {
    let room = || div().debug_selector(|| "ft-thumb-room".into()).ml(px((ICON - THUMB.0) / 2.0)).w(px(THUMB.0)).h(px(THUMB.1)).flex_none().flex().items_center().justify_center();
    let Some(p) = picture else { return room().child(action_glyph(glyph, ICON, colour)).into_any_element() };
    let (w, h) = p.size();
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    // One that is small already is not made larger.
    let by = (THUMB.0 / w).min(THUMB.1 / h).min(1.0 / scale);
    let (w, h) = ((w * by).max(1.0), (h * by).max(1.0));
    let mark = div()
        .debug_selector(|| "ft-film".into())
        .absolute()
        .right(px(-3.0))
        .bottom(px(-3.0))
        .size(px(MARK))
        .rounded_full()
        .bg(t.selected_background)
        .border_1()
        .border_color(t.selected_text)
        .flex()
        .items_center()
        .justify_center()
        .font_family(GLYPH_FONT)
        .text_size(px(6.0))
        .text_color(t.selected_text)
        .child(PLAY);
    let shown = div()
        .debug_selector(|| "ft-thumb".into())
        .relative()
        .w(px(w))
        .h(px(h))
        .child(img(ImageSource::Render(p.drawn_at((w * scale).round() as u32).0)).size_full().rounded(px(3.0)))
        // A white picture on a light window, or a dark one on a dark window, has an end.
        .child(div().absolute().inset_0().rounded(px(3.0)).border_1().border_color(t.edge))
        .children(film.then_some(mark));
    room().child(shown).into_any_element()
}

fn tile(icon: &Picture, side: f32, scale: f32) -> gpui::Img {
    img(ImageSource::Render(icon.drawn_at((side * scale).round() as u32).0)).size(px(side)).flex_none().rounded(px(6.0))
}

/// The icon of what is not here yet, and at its corner the mark that a press brings it.
fn waiting_icon(icon: &Picture, side: f32, t: &Theme, scale: f32) -> AnyElement {
    let mark = div()
        .absolute()
        .right(px(-5.0))
        .bottom(px(-4.0))
        .size(px(MARK))
        .rounded_full()
        .bg(t.selected_background)
        .flex()
        .items_center()
        .justify_center()
        .font_family(GLYPH_FONT)
        .text_size(px(8.0))
        .line_height(px(MARK))
        .text_color(t.selected_text)
        .child(DOWN);
    div().relative().size(px(side)).child(div().when(!t.high_contrast, |d| d.opacity(0.5)).child(tile(icon, side, scale))).child(mark).into_any_element()
}

fn empty_place(side: f32, t: &Theme) -> AnyElement {
    div()
        .size(px(side))
        .rounded(px(7.0))
        .border_1()
        .border_dashed()
        .border_color(t.secondary)
        .flex()
        .items_center()
        .justify_center()
        .font_family(GLYPH_FONT)
        .text_size(px(10.0))
        .text_color(t.secondary)
        .child(PLUS)
        .into_any_element()
}

fn face(pin: &Pin, side: f32, t: &Theme, colour: Hsla, scale: f32) -> AnyElement {
    match &pin.face {
        Face::Icon(icon) => entry_icon(icon.as_ref(), side, t, scale),
        Face::Glyph(c) => action_glyph(*c, side, colour),
        Face::Tile(icon) => tile(icon, side, scale).into_any_element(),
        Face::Waits(icon) => waiting_icon(icon, side, t, scale),
        Face::Place => empty_place(side, t),
    }
}

/// The name of an icon under the lines of them, in the middle under it as far as the window has room.
fn pin_name(name: &str, detail: Option<&str>, middle: f32, width: f32, t: &Theme, window: &Window) -> Div {
    let says: String = name.chars().chain(detail.iter().flat_map(|d| "  ".chars().chain(d.chars()))).map(|c| if c.is_control() { ' ' } else { c }).collect();
    let says = SharedString::from(says);
    let run = TextRun { len: says.len(), font: gpui::font(UI_FONT), color: t.text.into(), background_color: None, underline: None, strikethrough: None };
    let words = f32::from(window.text_system().shape_line(says.clone(), px(SMALL_FONT), &[run], None).width()).ceil();
    let wide = (words + 2.0).min(width - 2.0 * MARGIN).max(0.0);
    div()
        .debug_selector(|| "ft-pin-name".into())
        .absolute()
        .left(px((middle - wide / 2.0).min(width - MARGIN - wide).max(MARGIN)))
        .w(px(wide))
        .h(px(PIN_NAME))
        .text_size(px(SMALL_FONT))
        .line_height(px(PIN_NAME))
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .child(says)
}

/// Entries side by side: each an icon and its name.
fn cells(columns: usize, cells: &[Pin], t: &Theme, lights: bool, scale: f32, width: f32) -> AnyElement {
    let theme = *t;
    let one = |(k, cell): (usize, &Pin)| {
        let (left, wide) = cell_at(k, columns, width);
        let colour: Hsla = if cell.selected { t.selected_text.into() } else { t.text.into() };
        div()
            .debug_selector(move || format!("ft-cell-{k}"))
            .absolute()
            .left(px(left))
            .w(px(wide))
            .top(px(CELL_INSET))
            .bottom(px(CELL_INSET))
            .px(px(MARGIN - CELLS_MARGIN))
            .flex()
            .items_center()
            .gap(px(GAP))
            .rounded(px(glass::ROW_RADIUS))
            .when(cell.selected, |d| d.accented(t))
            .when(lights && !cell.selected, |d| d.hover(move |s| glass::lit(s, &theme, theme.hover)))
            .child(div().flex_none().when(cell.gone, |d| d.opacity(0.4)).child(face(cell, ICON, t, colour, scale)))
            .child(div().min_w_0().text_size(px(NAME_FONT)).text_color(colour).whitespace_nowrap().overflow_hidden().text_ellipsis().child(SharedString::from(cell.name.clone())))
    };
    div().relative().w_full().h(px(LINE_HEIGHT)).flex_none().overflow_hidden().children(cells.iter().enumerate().map(one)).into_any_element()
}

/// A line of pinned icons, on its part of the tray where the look has one. All are alike but the one with the key `marked`,
/// which has a light of its own and a dot of the accent, or is larger than the others; under high contrast, a line of the
/// system's highlight.
#[allow(clippy::too_many_arguments)]
fn pin_line(across: usize, icons: &[Pin], (first, last): (bool, bool), look: PinLook, marked: Option<&str>, t: &Theme, scale: f32, width: f32) -> AnyElement {
    let focus = look == PinLook::Focus;
    let tray = (look == PinLook::Tray).then(|| div()
        .debug_selector(|| "ft-pins".into())
        .absolute()
        .left(px(PIN_MARGIN_DIP as f32))
        .right(px(PIN_MARGIN_DIP as f32))
        .top_0()
        .bottom(px(if last { PIN_TRAY_GAP } else { 0.0 }))
        .bg(t.raised)
        .when(first, |d| d.rounded_t(px(glass::CARD_RADIUS)))
        .when(last, |d| d.rounded_b(px(glass::CARD_RADIUS))));
    let left = pins_left(width, across) + (PIN_CELL - PIN_BOX) / 2.0;
    div()
        .relative()
        .w_full()
        .h(px(LINE_HEIGHT))
        .flex_none()
        .overflow_hidden()
        .children(tray)
        .children(icons.iter().enumerate().map(|(k, pin)| {
            let marked = marked == Some(pin.key.as_str());
            let face = face(pin, if focus && marked { (ICON * FOCUS_GROWS).round() } else { ICON }, t, t.text.into(), scale);
            div()
                .absolute()
                .left(px(left + k as f32 * PIN_CELL))
                .top(px(PIN_TOP))
                .size(px(PIN_BOX))
                .rounded(px(glass::ROW_RADIUS))
                .flex()
                .items_center()
                .justify_center()
                .when(marked && (!focus || t.high_contrast), |d| glass::lit(d, t, t.hover))
                .child(div().when(pin.gone, |d| d.opacity(0.4)).child(face))
                .when(marked && !focus, |d| {
                    d.child(
                        div()
                            .debug_selector(|| "ft-pin-marked".into())
                            .absolute()
                            .bottom(px(1.0))
                            .left(px((PIN_BOX - PIN_DOT) / 2.0))
                            .size(px(PIN_DOT))
                            .rounded_full()
                            .bg(t.selected_background),
                    )
                })
        }))
        .into_any_element()
}

/// One result line in a window `width` wide. `lights`: a line that can be picked lights up under the pointer. `scale`:
/// physical pixels to a unit.
fn line(line: &Line, look: PinLook, marked: Option<&str>, t: &Theme, lights: bool, scale: f32, width: f32) -> AnyElement {
    let base = || div().relative().w_full().h(px(LINE_HEIGHT)).flex_none().overflow_hidden();
    let colours = |selected: bool| -> (Hsla, Hsla, Hsla) {
        if selected {
            (t.selected_text.into(), t.selected_text.into(), t.selected_text.into())
        } else {
            (t.text.into(), t.mark.into(), t.secondary.into())
        }
    };
    let picked = |selected: bool| base().flex().flex_row().items_center().pl(px(MARGIN)).pr(px(MARGIN))
        .when(selected, |d| d.child(glass::row_mark(t)))
        .when(lights && !selected, |d| listing::lights_up(d, t));
    let mark_pinned = |pinned: bool, colour: Hsla| {
        // Pin, in the same font as the actions' glyphs.
        pinned.then(|| div().debug_selector(|| "ft-pinned".into()).flex_none().ml(px(GAP)).font_family(GLYPH_FONT).text_size(px(SMALL_FONT)).text_color(colour).child("\u{E718}"))
    };
    match line {
        Line::Pins { across, icons, first, last, .. } => pin_line(*across, icons, (*first, *last), look, marked, t, scale, width),
        // [`sum::draw`] draws the card.
        Line::PinName | Line::Sum { .. } | Line::SumRest => base().into_any_element(),
        Line::Cells { columns, cells: all } => cells(*columns, all, t, lights, scale, width),
        Line::Header(text) => base()
            .flex()
            .items_end()
            .pl(px(MARGIN))
            .pr(px(MARGIN))
            .pb(px(6.0))
            .text_size(px(SMALL_FONT))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.secondary)
            .child(SharedString::from(text.clone()))
            .into_any_element(),
        Line::Status(text) => base()
            .flex()
            .items_center()
            .pl(px(MARGIN))
            .pr(px(MARGIN))
            .text_size(px(NAME_FONT))
            .text_color(t.secondary)
            .whitespace_nowrap()
            .child(SharedString::from(text.clone()))
            .into_any_element(),
        Line::Explains(text) => base()
            .flex()
            .items_center()
            .pl(px(MARGIN))
            .pr(px(MARGIN))
            .child(div().debug_selector(|| "ft-explains".into()).w_full().line_clamp(2).text_size(px(SMALL_FONT)).line_height(px(16.0)).text_color(t.secondary).child(SharedString::from(text.clone())))
            .into_any_element(),
        Line::Shot { selected, name, second, picture, glyph, film } => {
            let (fg, mark, sec) = colours(*selected);
            picked(*selected)
                .child(thumb(picture.as_ref(), *glyph, *film, sec, t, scale))
                .child(div().w(px(TEXT_LEFT - MARGIN - (ICON + THUMB.0) / 2.0)).flex_none())
                .child(texts(name, None, Some(second), fg, sec, mark))
                .into_any_element()
        }
        Line::Row { selected, name, second, flag, icon, pinned } => {
            let (fg, mark, sec) = colours(*selected);
            picked(*selected)
                .child(entry_icon(icon.as_ref(), ICON, t, scale))
                .child(div().w(px(TEXT_LEFT - MARGIN - ICON)).flex_none())
                .child(texts(name, flag.as_deref(), second.as_ref(), fg, sec, mark))
                .children(mark_pinned(*pinned, sec))
                .into_any_element()
        }
        Line::Dated { selected, name, second, icon, glyph, at } => {
            let (fg, mark, sec) = colours(*selected);
            let face = if icon.is_some() { entry_icon(icon.as_ref(), ICON, t, scale) } else { action_glyph(*glyph, ICON, sec).into_any_element() };
            let date = div()
                .debug_selector(|| "ft-dated".into())
                .flex_none()
                .ml(px(GAP))
                .whitespace_nowrap()
                .text_size(px(SMALL_FONT))
                .text_color(sec)
                .child(SharedString::from(at.clone()));
            picked(*selected)
                .child(face)
                .child(div().w(px(TEXT_LEFT - MARGIN - ICON)).flex_none())
                .child(texts(name, None, second.as_ref(), fg, sec, mark))
                .child(date)
                .into_any_element()
        }
        Line::Answer { selected, title, note, text, icon, pinned } => {
            let (fg, _, sec) = colours(*selected);
            picked(*selected)
                .child(entry_icon(icon.as_ref(), ICON, t, scale))
                .child(div().w(px(TEXT_LEFT - MARGIN - ICON)).flex_none())
                .child(answer_texts(title, note, text, fg, sec))
                .children(mark_pinned(*pinned, sec))
                .into_any_element()
        }
        Line::Action { selected, name, second, glyph, pinned } => {
            let (fg, mark, sec) = colours(*selected);
            picked(*selected)
                .child(action_glyph(*glyph, ICON, sec))
                .child(div().w(px(TEXT_LEFT - MARGIN - ICON)).flex_none())
                .child(texts(name, None, second.as_ref(), fg, sec, mark))
                .children(mark_pinned(*pinned, sec))
                .into_any_element()
        }
    }
}

impl Render for InputWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::of(cx);
        self.backdrop.follow(&t, window);
        let ground = t;
        let scale = window.scale_factor();
        let client = window.viewport_size();
        let to_px = move |v: Pixels| (f32::from(v) * scale).round() as i32;
        let mut scene = self.host.scene(to_px(client.width), to_px(client.height), scale);
        let chat = scene.panel.as_ref().and_then(chat::talk_of);
        // It comes up with the panel; until it is there the texts are the person's theme's.
        let comes = scene.travel.map_or(1.0, |to| to.seen);
        let t = if chat.is_some() && comes >= 0.5 { t.talk() } else { t };
        self.chip = scene.chip.is_some();
        self.take_lines(scene.takes_lines, cx);
        let says = match chat {
            Some(_) if self.cards.is_empty() => tr!("问点什么", "Ask anything"),
            Some(_) => tr!("接着写你的问题", "Continue with your question"),
            None if scene.covered => "",
            None if scene.chip_close => scene.panel.as_ref().map_or("", |p| p.tree.box_hint()),
            None => PLACEHOLDER.s(),
        };
        if let Some(chat) = chat.filter(|c| c.begins) {
            let several = chat.faces.len() > 1;
            scene.footer.says = several.then(|| ("← →".into(), tr!("换一家", "Switch Provider").into()));
        }
        let line_count = if scene.takes_lines { self.field.update(cx, |f, _| f.rows(window)).min(cards::MOST_LINES) } else { 1 };
        let more = (line_count - 1) as f32 * cards::LINE + if self.cards.shows() { cards::ROW } else { 0.0 };
        let input_height = INPUT_HEIGHT + more;
        if scene.takes_lines && !std::mem::replace(&mut self.laid, true) {
            // How many lines there are is known once they were drawn in their width.
            window.request_animation_frame();
        }
        self.laid &= scene.takes_lines;
        self.field.update(cx, |f, cx| f.set_placeholder(says, cx));
        // The panel's state follows the tree; a control that went takes the focus back to the box, and a panel that
        // closed leaves nothing behind.
        match &scene.panel {
            Some(p) => {
                if self.panel.sync(p, &self.host, window, cx) {
                    window.focus(&self.field.focus_handle(cx), cx);
                }
                *self.shared.first.borrow_mut() = p.tree.first_action().map(|(id, first)| (id.to_string(), first.id.clone()));
                *self.shared.switches.borrow_mut() = crate::plugin_panel::switches_of(&p.tree).map(String::from);
                let before = self.panel_tree.replace(p.tree.clone());
                if before.is_none_or(|t| first_slider(&t.root).is_none()) {
                    self.select_entered(&p.tree, cx);
                }
            }
            None => {
                if self.panel_tree.take().is_some() {
                    self.panel_kept = true;
                    window.focus(&self.field.focus_handle(cx), cx);
                }
                if self.panel_kept && !scene.covered {
                    self.panel_kept = false;
                    self.panel.clear(window);
                }
            }
        }
        let taken = match &scene.panel {
            Some(p) => self.panel.sync_talk(p, chat::Around { wide: client.width.into(), high: client.height.into(), top: input_height }, scene.still, &t, window),
            None => false,
        };
        if taken {
            self.empty_box(cx);
        }
        // What was typed for a switch is done with: the arrows are for the next one, and Enter is not for the same again.
        // While an input method has a part of it, it waits: with that in it the text is another, which stays.
        if self.shared.switched.get() && !self.field.read(cx).composing() {
            self.shared.switched.set(false);
            self.empty_box(cx);
        }
        if scene.travel.is_some() {
            let host = self.host.clone();
            pace::next(window, move || host.event(InputEvent::Frame));
        }
        let sky = scene.panel.as_ref().and_then(|p| self.panel.sky(p, &t));
        let panel = scene.panel.as_ref().map(|p| self.panel.render(p, scene.still, &self.host, &t, window, cx));
        // Beside a preview the lines are as wide as it leaves them; the row, the question and the bar go along over and under both.
        let preview = scene.preview.as_ref().filter(|_| scene.panel.is_none());
        let beside = preview.is_some();
        let wide = |all: f32| if beside { all.min(preview::lines(all, scene.info.is_some())) } else { all };
        let (full, width) = (f32::from(client.width), wide(client.width.into()));
        // Beside it the lines are narrow: each is its name alone, and the bar says where the selected file is.
        if beside {
            for l in &mut scene.lines {
                if let Line::Row { second, .. } | Line::Action { second, .. } | Line::Dated { second, .. } = l {
                    *second = None;
                }
            }
        }
        if std::mem::replace(&mut self.pins_stamp, scene.pins_stamp) != scene.pins_stamp {
            self.shared.give_up_drag();
        }
        let icons_of = |lines: &[Line]| Rc::new(pins_of(lines).cloned().collect::<Vec<_>>());
        if !pins_of(&scene.lines).eq(self.pin_icons.iter()) {
            let before = std::mem::replace(&mut self.pin_icons, icons_of(&scene.lines));
            // Other icons are on the screen: what is dragged may not be, nor what it was over.
            if !before.iter().map(|p| &p.key).eq(self.pin_icons.iter().map(|p| &p.key)) {
                self.shared.give_up_drag();
            }
        }
        let mut pin_rows = PinRows::of(if scene.panel.is_some() { &[] } else { &scene.lines }, width, self.pin_icons.clone());
        let drag = self.shared.drag.get().filter(|d| d.phase == Phase::Moving);
        if let Some(d) = drag.filter(|d| d.to != d.from) {
            put(&mut scene.lines, d.from, d.to);
            pin_rows.icons = icons_of(&scene.lines);
        }
        let lines: &[Line] = if scene.panel.is_some() { &[] } else { &scene.lines };
        let pin_rows = Rc::new(pin_rows);
        self.pins = !pin_rows.rows.is_empty();
        self.cells = lines.iter().any(|l| matches!(l, Line::Cells { .. }));
        if scene.shown.any() {
            // The next frame starts after this one was put on the screen.
            let (host, shown) = (self.host.clone(), scene.shown);
            window.on_next_frame(move |_, _| host.event(InputEvent::Presented(shown)));
        }
        let with_logo = full - 2.0 * MARGIN - (LOGO + GAP) >= LOGO_MIN_FIELD;
        let logo = if with_logo { self.logo_for(scale) } else { None };

        // The lines' boxes are written as this frame is laid out; a press or release is told with the line whose
        // box holds it, so what is clickable is what was drawn.
        self.frames.borrow_mut().resize(lines.len(), Bounds::default());
        let frames = self.frames.clone();
        let rows_for_place = pin_rows.clone();
        // The line, and on a line of pinned icons the pinned pick, whose box holds the pointer; beside the icons is no line.
        let drawn = pin_rows.clone();
        // Of the lines with entries side by side: the line, how many a whole one holds, and the keys of those on it.
        let sides: Vec<(usize, usize, Vec<String>)> = lines
            .iter()
            .enumerate()
            .filter_map(|(k, l)| if let Line::Cells { columns, cells } = l { Some((k, *columns, cells.iter().map(|c| c.key.clone()).collect())) } else { None })
            .collect();
        // The bar at the bottom hides what a window too low for its lines has under it, and so does the question over the bar.
        let foot = foot(scene.question.is_some());
        let bar_top = f32::from(client.height) - foot;
        let sum_at = lines.iter().position(|l| matches!(l, Line::Sum { .. }));
        let sum_rest: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| **l == Line::SumRest).map(|(k, _)| k).collect();
        let line_at = Rc::new(move |p: gpui::Point<Pixels>| -> (Option<usize>, Option<usize>, Option<String>) {
            let frames = frames.borrow();
            let line = frames.iter().position(|b| b.contains(&p)).filter(|_| f32::from(p.y) < bar_top);
            // All of a sum's card is one thing to press.
            let line = line.map(|l| sum_at.filter(|_| sum_rest.contains(&l)).unwrap_or(l));
            let pick = line.and_then(|l| pin_rows.pick(l, pin_rows.cell(l, &frames[l], p)?));
            if let Some((l, columns, keys)) = line.and_then(|l| sides.iter().find(|s| s.0 == l)) {
                let (x, y) = (f32::from(p.x - frames[*l].left()), f32::from(p.y - frames[*l].top()));
                let holds = |k: &usize| {
                    let (left, wide) = cell_at(*k, *columns, width);
                    (left..left + wide).contains(&x) && (CELL_INSET..LINE_HEIGHT - CELL_INSET).contains(&y)
                };
                let key = (0..keys.len()).find(holds).map(|k| keys[k].clone());
                return (key.is_some().then_some(*l), None, key);
            }
            (line.filter(|l| pick.is_some() || !pin_rows.rows.iter().any(|r| r.0 == *l)), pick, None)
        });
        let mouse_host = self.host.clone();
        let extent = if scene.panel.is_some() { Extent::default() } else { scene.extent };
        let (for_wheel, shared, pin_icons, stamp) = (self.shared.clone(), self.shared.clone(), self.pin_icons.clone(), scene.pins_stamp);
        let lights = self.shared.pointer.moved();
        // The mark is on the pinned icon the pointer is on, else on the selected one once the keys went there. The name is of
        // that one, or else of the selected one, which Enter opens.
        // The icons may have moved under a pointer that did not.
        let over = drawn.under(window.mouse_position()).filter(|_| lights);
        self.shared.over.set(over);
        let selected = pins_of(lines).find(|p| p.selected);
        if over.is_some() {
            self.shared.keyed.set(false);
        }
        let marked = drag.map(|d| d.to).or(over).and_then(|o| drawn.icon(o)).or(selected.filter(|_| self.shared.keyed.get()));
        let named = marked.or(selected);
        let mark = marked.map(|p| p.key.clone());
        let fonts = window.text_system().clone();
        let drawn_line = |l: &Line| {
            let (card, above) = match l {
                Line::Sum { card, above } => (card, *above),
                _ => return line(l, scene.pin_look, mark.as_deref(), &t, lights, scale, width),
            };
            sum::draw(card, above, width, &t, lights, |part, size| {
                let (says, weight) = match part {
                    sum::Part::Sum => (&card.sum, FontWeight::NORMAL),
                    sum::Part::Result => (&card.result, FontWeight::SEMIBOLD),
                };
                let font = gpui::Font { weight, ..gpui::font(UI_FONT) };
                let run = TextRun { len: says.len(), font, color: t.text.into(), background_color: None, underline: None, strikethrough: None };
                f32::from(fonts.shape_line(says.clone().into(), px(size), &[run], None).width()).ceil() + 1.0
            })
        };
        let focus = scene.pin_look == PinLook::Focus;
        // In that look it stands under the marked icon, on the free part of the line under the last of them.
        let under_icon = marked.filter(|_| focus).and_then(|p| {
            let n = drawn.icons.iter().position(|q| q.key == p.key)?;
            let &(last, _, _, across) = drawn.rows.last()?;
            let k = drawn.rows.iter().find_map(|r| (n + drawn.rows[0].1).checked_sub(r.1).filter(|k| *k < r.2))?;
            let middle = pins_left(width, across) + (k as f32 + 0.5) * PIN_CELL;
            let top = INPUT_HEIGHT + (last + 1) as f32 * LINE_HEIGHT;
            // Else at the end of the input row, as in the other looks.
            (last + 1 < lines.len() && top + PIN_NAME <= bar_top).then(|| pin_name(&p.name, p.detail.as_deref(), middle, width, &t, window).top(px(top)))
        });
        let pin_named = named.filter(|_| under_icon.is_none()).map(|p| (if p.selected { "Enter" } else { "" }, p.name.clone(), p.detail.clone()));
        // The icons have no other name on the screen, so theirs shows in a narrow window too: in half the row, and in more of
        // a narrower one than the launcher's, so that what tells two apart is whole.
        let row = full - 2.0 * MARGIN;
        let widest = (row / 2.0).max((row - HINT_LEAVES).min(HINT_ROOM)).max(row.min(HINT_LEAST));
        let gauges: &[Gauge] = if with_logo && scene.panel.is_none() { &scene.gauges } else { &[] };
        let stickers = scene.stickers.as_ref().filter(|_| with_logo && scene.panel.is_none());
        // The places at the end of the row: the stickers' pin has the first, so the gauges stay where they are.
        let before = usize::from(stickers.is_some());
        // As with the icons, others may stand under a pointer that did not move.
        let (gauge_count, row_place) = (before + gauges.len(), (full, MARGIN, INPUT_HEIGHT));
        let gauge = gauge::under(window.mouse_position(), gauge_count, row_place).filter(|_| lights);
        self.shared.gauge.set(gauge);
        // What each says that has a card is in a window of its own.
        let cards = gauges.iter().enumerate().map(|(k, g)| g.card.is_some().then(|| GaugeAt { which: k, plugin: g.plugin.clone(), middle: gauge::middle(before + k, gauge_count, full, MARGIN) }));
        let with_card: Vec<Option<GaugeAt>> = stickers.map(|_| None).into_iter().chain(cards).collect();
        let on_card = gauge.and_then(|k| with_card.get(k)?.clone());
        if on_card.is_some() || self.shared.gauge_told.get() {
            self.shared.gauge_told.set(on_card.is_some());
            self.host.event(InputEvent::GaugeOver(on_card));
        }
        let says = |k: usize| match k.checked_sub(before) {
            None => stickers.map(|s| s.text.clone()),
            Some(k) => gauges.get(k).filter(|g| g.card.is_none()).map(|g| g.text.clone()),
        };
        let gauge_says = gauge.and_then(|k| Some((k, says(k)?))).filter(|(_, says)| !says.is_empty());
        // Under the row, or in it where the window is the row alone.
        let below = f32::from(client.height) >= INPUT_HEIGHT + LINE_HEIGHT;
        let gauge_card = gauge_says.as_ref().filter(|_| below).map(|(k, says)| gauge::card(says, (*k, gauge_count), (full, MARGIN, INPUT_HEIGHT + GAUGE_CARD_OFF), &t, window));
        let gauge_says = gauge_says.filter(|_| !below).map(|(_, says)| says);
        // Beside the gauges a hint has what the box can spare.
        let spare = if gauge_count == 0 { f32::MAX } else { full - 2.0 * MARGIN - (LOGO + GAP) - 2.0 * GAP - gauge::width(gauge_count) - LOGO_MIN_FIELD };
        if scene.panel.is_none() || !self.field.read(cx).focus_handle(cx).is_focused(window) {
            self.shared.leaves.set(false);
        }
        let leaves = self.shared.leaves.get();
        let hint = match (&scene.hint, gauge_says, pin_named) {
            _ if leaves => with_logo.then(|| bar::hint(&t, "Backspace", tr!("再按一次关闭", "again to close"), None, bar::HINT_MAX)),
            (Some((key, does)), ..) => with_logo.then(|| bar::hint(&t, key, does, None, bar::HINT_MAX)),
            (None, Some(says), _) => Some(bar::hint(&t, "", &says, None, spare.max(0.0))),
            (None, None, named) => named.map(|(key, name, detail)| bar::hint(&t, key, &name, detail.as_deref(), widest.min(spare).max(0.0))),
        };
        let moving = gauges.iter().filter_map(|g| gauge::pace(g, &t, scene.still)).chain(scene.panel.as_ref().and_then(|p| glows(&p.tree.root, scene.still))).chain(scene.panel.as_ref().and_then(|_| self.panel.sound_pace(scene.still))).chain(scene.panel.as_ref().and_then(|_| self.panel.talk_pace(scene.still)));
        // Its words go in time also where the window has no effect for them.
        let done = match &scene.footer.renewal {
            Some(footer::Renewal::Done { at, .. }) => Some(*at),
            _ => None,
        };
        let moving = moving.chain(done.map(|at| fresh::pace(at, scene.still || t.high_contrast, scene.fresh.is_some()))).chain(scene.footer.renewal.as_ref().and_then(footer::pace)).min();
        if moving == Some(std::time::Duration::ZERO) {
            pace::frame(window);
        } else if let Some(after) = moving {
            self.again.after(after, window, cx);
        }
        let gauge_row = (gauge_count > 0).then(|| {
            let pin = stickers.map(|s| {
                let host = self.host.clone();
                gauge::stickers(s, gauge == Some(0), &t)
                    .id("ft-stickers")
                    .debug_selector(|| "ft-stickers".into())
                    .occlude()
                    .cursor_pointer()
                    .on_click(move |_, _, _| host.event(InputEvent::StickersClicked))
            });
            let now = std::time::Instant::now();
            if !gauges.is_empty() {
                self.fronts.see(gauges, now);
            }
            let drawn = gauges.iter().enumerate().map(|(k, g)| {
                let (host, plugin) = (self.host.clone(), g.plugin.clone());
                let comes = self.fronts.comes(k, now).filter(|_| !scene.still);
                if comes.is_some() {
                    pace::frame(window);
                }
                let gauge = match comes {
                    Some((gauge::Came::All, there)) => gauge::coming(gauge::draw(g, &t, scale, scene.still, 1.0), there),
                    Some((gauge::Came::Badge, there)) => gauge::draw(g, &t, scale, scene.still, there),
                    None => gauge::draw(g, &t, scale, scene.still, 1.0),
                };
                gauge
                    .id(("ft-gauge", k))
                    .debug_selector(move || format!("ft-gauge-{k}"))
                    .occlude()
                    .cursor_pointer()
                    .on_click(move |_, _, _| host.event(InputEvent::GaugeClicked(plugin.clone())))
            });
            div().flex_none().ml(px(GAP)).flex().items_center().gap(px(gauge::GAP)).children(pin).children(drawn)
        });
        // A press on the result lines or in their room moves the window once it crosses the drag threshold, as a
        // press on the row's caption does at once: a press that stays is a click on the line still. A panel and a
        // confirm step keep their own presses.
        let list_room = scene.panel.is_none() && scene.question.is_none() && !scene.confirm;
        let (list_top, list_bottom, list_width) = (input_height, bar_top, width);
        let mouse = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let (host, at) = (mouse_host.clone(), line_at.clone());
                let (pressed, rows, icons) = (shared.clone(), rows_for_place.clone(), pin_icons.clone());
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, _| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    if e.button == MouseButton::Right {
                        pressed.no_menu.set(false);
                    }
                    if e.button != MouseButton::Left {
                        if pressed.see(e.position, &rows) {
                            window.refresh();
                        }
                    } else {
                        let (line, pick, cell) = at(e.position);
                        let pin = pick.and_then(|n| rows.icon(n)).map(|p| p.key.clone());
                        // Its place as the host had it, which is another one while a drag's picture still stands.
                        let from = pin.as_ref().and_then(|key| Some(rows.rows.first()?.1 + icons.iter().position(|p| p.key == *key)?));
                        pressed.drag.set(from.map(|from| Drag { from, to: from, start: e.position, phase: Phase::Pressed }));
                        let in_room = list_room && f32::from(e.position.y) >= list_top && f32::from(e.position.y) < list_bottom && f32::from(e.position.x) < list_width;
                        let pulls = list_room && pick.is_none() && (line.is_some() || in_room);
                        pressed.pull.set(pulls.then_some(Pull { start: e.position, moving: false }));
                        let pin = pin.or(cell);
                        host.event(InputEvent::LeftDown { line, pin, double: e.click_count >= 2 && e.click_count.is_multiple_of(2) });
                    }
                });
                let (host, rows) = (mouse_host.clone(), rows_for_place.clone());
                window.on_mouse_event(move |e: &ScrollEvent, phase, window, _| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let on_lines = !beside || f32::from(e.position.x) < width;
                    let lines = if extent.scrolls() && on_lines { for_wheel.wheel.rows(e.delta, LINE_HEIGHT, extent.shown) } else { 0 };
                    // Other icons come under the pointer where lines go by. A drag ends where nothing scrolls too; a press
                    // that has not moved is a click still, and no drag.
                    for_wheel.pull.set(None);
                    for_wheel.see(e.position, &rows);
                    match for_wheel.drag.get() {
                        Some(d) if lines == 0 && d.phase.clicks() => for_wheel.drag.set(Some(Drag { phase: Phase::Click, ..d })),
                        _ => if for_wheel.give_up_drag() { window.refresh() },
                    }
                    if lines != 0 {
                        host.event(InputEvent::Scrolled(lines));
                    }
                });
                let (moved, at, rows, over_host) = (shared.clone(), line_at.clone(), rows_for_place.clone(), mouse_host.clone());
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, _| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let mut again = moved.pointer.at(e.position);
                    let (_, over, _) = at(e.position);
                    again |= moved.over.replace(over) != over;
                    if let Some(pin) = over.filter(|_| again && e.pressed_button.is_none() && moved.pointer.moved()).and_then(|n| rows.icon(n)) {
                        over_host.event(InputEvent::PinPointed(pin.key.clone()));
                    }
                    let gauge = gauge::under(e.position, gauge_count, row_place);
                    again |= moved.gauge.replace(gauge) != gauge;
                    if let Some(on) = gauge.filter(|_| !again).and_then(|k| with_card.get(k)?.clone()) {
                        over_host.event(InputEvent::GaugeOver(Some(on)));
                    }
                    if e.pressed_button == Some(MouseButton::Left) {
                        again |= moved.see(e.position, &rows);
                        if let Some(pull) = moved.pull.get().filter(|p| !p.moving && p.far(e.position)) {
                            moved.pull.set(Some(Pull { moving: true, ..pull }));
                            over_host.event(InputEvent::WindowDrag);
                        }
                    } else {
                        // Let go of where the window was not told.
                        again |= moved.drag.take().is_some();
                        moved.pull.set(None);
                    }
                    if again {
                        window.refresh();
                    }
                });
                let (host, at, rows, icons) = (mouse_host.clone(), line_at, rows_for_place, pin_icons.clone());
                window.on_mouse_event(move |e: &MouseUpEvent, phase, window, _| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let (line, pick, cell) = at(e.position);
                    let pin = pick.and_then(|n| rows.icon(n)).map(|p| p.key.clone()).or(cell);
                    let pulled = e.button == MouseButton::Left && shared.pull.take().is_some_and(|p| p.moving);
                    if shared.see(e.position, &rows) {
                        window.refresh();
                    }
                    match e.button {
                        // The window moved from the press; letting go opens nothing, wherever the pointer is.
                        MouseButton::Left if pulled => {
                            host.event(InputEvent::LeftUp { line: None, pin: None });
                            window.refresh();
                        }
                        MouseButton::Left => match shared.drag.take().filter(|d| !d.phase.clicks()) {
                            // A drag is no click, wherever it ends.
                            Some(d) => {
                                host.event(InputEvent::LeftUp { line: None, pin: None });
                                let to = (d.to != d.from).then_some(d.to);
                                let key = |n: usize| rows.rows.first().and_then(|r| icons.get(n.checked_sub(r.1)?)).map(|p| p.key.clone());
                                if let Some((key, to)) = key(d.from).zip(to.and_then(key)) {
                                    host.event(InputEvent::PinDragged { key, to, stamp });
                                }
                                window.refresh();
                            }
                            None => host.event(InputEvent::LeftUp { line, pin }),
                        },
                        // While an icon is dragged the others are drawn where they do not stand yet.
                        MouseButton::Right if shared.no_menu.take() => {}
                        MouseButton::Right => host.event(InputEvent::RightUp { line, pin }),
                        _ => {}
                    }
                });
                files_are_held_by_the_pointer(window);
            },
        )
        .absolute()
        .size_full();

        let logo_host = self.host.clone();
        let chip_host = self.host.clone();
        let cards = self.cards.shows().then(|| self.cards(&t, cx));
        let input_row = bar::row(more)
            .w(px(full))
            // Nothing under the row in a window that is the row alone, or over the tray, which has an edge of its own.
            .when(!lines.is_empty() && !self.pins || panel.is_some(), |d| d.child(glass::hairline(&t, if sky.is_some() { 0.0 } else { MARGIN }).bottom_0()))
            .children(logo.map(|p| bar::logo(&p, move || logo_host.event(InputEvent::LogoClicked))))
            .children(scene.chip.as_ref().map(|label| bar::chip(&t, label, leaves, scene.chip_close.then_some(move || chip_host.event(InputEvent::ChipClosed)))))
            .child(bar::field(&t, &self.field, line_count, cards, cx))
            .children(hint)
            .children(gauge_row);

        let actions = scene.panel.as_ref().and_then(|p| self.panel.actions(&p.tree, &self.host, &t, window, cx));
        let menu_open = scene.panel.is_some() && self.panel.menu_of().is_some();
        let does = |event: InputEvent| {
            let host = self.host.clone();
            Some(move |_: &gpui::ClickEvent, _: &mut Window, _: &mut App| host.event(event.clone()))
        };
        let f = &scene.footer;
        let back = || footer::part("ft-footer-back", tr!("返回", "Back"), "Esc", t.text.into(), &t, does(InputEvent::ChipClosed)).flex_none().debug_selector(|| "ft-footer-back".into());
        // A panel's actions stand in the place of 返回, but the button of a plug-in's own window stands beside it: that one is not about the keys.
        let beside = f.back && scene.panel.as_ref().is_some_and(|p| p.tree.is_window());
        let right = actions.map(|a| [Some(a), beside.then(|| footer::between(&t).into_any_element()), beside.then(|| back().into_any_element())].into_iter().flatten().collect()).unwrap_or_else(|| {
            let main = f.enter.as_ref().map(|label| footer::part("ft-footer-enter", label, "Enter", t.text.into(), &t, does(InputEvent::FooterEnter)).debug_selector(|| "ft-footer-enter".into()));
            let more = f.more.then(|| footer::part("ft-footer-more", tr!("操作", "Actions"), "Ctrl+K", t.secondary.into(), &t, does(InputEvent::MoreMenu)).flex_none().debug_selector(|| "ft-footer-more".into()));
            let back = f.back.then(&back);
            let between = (main.is_some() && more.is_some()).then(|| footer::between(&t));
            [main.map(IntoElement::into_any_element), between.map(IntoElement::into_any_element), more.map(IntoElement::into_any_element), back.map(IntoElement::into_any_element)].into_iter().flatten().collect()
        });
        let footer_host = self.host.clone();
        let radius = glass::window_radius(self.shared.rounded.get());
        let renew_host = self.host.clone();
        let asks = scene.footer.asks;
        let bottom = footer::draw(&scene.footer, right, &t, scale, radius, scene.still, (move || footer_host.event(InputEvent::FooterMenu), move || renew_host.event(InputEvent::RenewClicked(asks))))
            // A press on the bar beside the panel's open menu closes that and does nothing else.
            .children(menu_open.then(|| self.panel.beside_menu(cx)).flatten());

        div()
            .id("ft-input-window")
            .key_context("FtInputWindow")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .font_family(UI_FONT)
            .text_color(t.text)
            .capture_key_down(cx.listener(Self::on_key))
            .capture_any_mouse_down(cx.listener(|this, e, _, _| {
                this.panel.pressed(e);
                this.panel.touch();
            }))
            .child(scenery::ground(&ground, |d| d.input.as_ref(), Around { row: input_height, foot: footer::HEIGHT, tallest: scenery::TALLEST, by: scenery::CHARACTER_BY }, cx))
            .children(scene.fresh.and_then(|at| fresh::under(at, scene.still, &ground, radius)))
            .children(sky.map(|sky| div().absolute().top_0().left_0().size_full().opacity(comes).child(sky)))
            .child(mouse)
            .child(input_row)
            // As much of it as there is over the bar, which stays at the window's edge while that moves.
            .child(
                div().w(px(width)).flex_1().min_h_0().overflow_hidden().child(
                    div()
                        .flex()
                        .flex_col()
                        .map(|d| match scene.travel {
                            Some(to) => d.w(px(wide(to.width_px as f32 / scale))).h(px((to.height_px as f32 / scale - input_height - foot).max(0.0))).opacity(to.seen),
                            None => d.size_full(),
                        })
                        .children(panel)
                        .children(lines.iter().enumerate().map(|(k, l)| {
                            let frames = self.frames.clone();
                            let frame = canvas(
                                move |bounds, _, _| {
                                    if let Some(f) = frames.borrow_mut().get_mut(k) {
                                        *f = bounds;
                                    }
                                },
                                |_, _, _, _| (),
                            );
                            let drawn = div().relative().w_full().h(px(LINE_HEIGHT)).flex_none().child(drawn_line(l)).child(frame.absolute().top_0().left_0().size_full());
                            match answer_said(l) {
                                Some((said, selected)) => drawn.id(("ft-answered", k)).role(Role::ListBoxOption).aria_label(said).aria_selected(selected).into_any_element(),
                                None => drawn.into_any_element(),
                            }
                        })),
                ),
            )
            .children(scene.question.as_ref().map(|q| question::draw(q, &t, {
                let host = self.host.clone();
                move |answer| host.event(answer)
            }).w(px(full))))
            .child(bottom)
            .children(preview.map(|p| preview::draw(p, scene.info.as_ref(), preview::place(client.width.into(), client.height.into(), foot, scene.info.is_some()), client.width.into(), scene.still, &t, scale, {
                let host = self.host.clone();
                move |act| host.event(InputEvent::Preview(act))
            })))
            .children(under_icon.filter(|_| scene.travel.is_none()))
            .children(scene.travel.is_none().then(|| listing::bar(extent, INPUT_HEIGHT + lines.len().saturating_sub(extent.shown) as f32 * LINE_HEIGHT, extent.shown as f32 * LINE_HEIGHT, &t)).flatten().map(|bar| {
                div().absolute().top_0().left_0().w(px(width)).h_full().child(bar)
            }))
            .children(gauge_card)
            // The window's edge is drawn over the picture and takes no room: the input row and the lines are where
            // 01's placement puts them, whole.
            .child(glass::rim(&t, radius))
            .children(scene.fresh.and_then(|at| fresh::over(at, scene.still, &ground, radius)))
    }
}

/// Files dragged in from outside reach GPUI as a drag whose moves it makes up itself, and GPUI counts nothing as hovered while
/// the last input was a key: after one, nothing would take the drop. The drag's first made-up move is dispatched once more,
/// after this one, as a mouse move of its own, so the pointer is the last input from then on. Called where the window paints.
pub(crate) fn files_are_held_by_the_pointer(window: &mut Window) {
    window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
        if phase == DispatchPhase::Capture && cx.has_active_drag() && window.last_input_was_keyboard() {
            let again = e.clone();
            window.defer(cx, move |window, cx| {
                if cx.has_active_drag() {
                    window.dispatch_event(PlatformInput::MouseMove(again), cx);
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    use ft_launcher_core::catalog::{CatalogBuilder, EntryKey, LaunchTarget, ScanOutcome, SOURCES};
    use ft_launcher_core::placement::{Dpi, MonitorInfo, PlaceInput, RectPx};
    use ft_launcher_core::session::{self, Command, Effect, Event, LaunchRequest, Session};
    use ft_launcher_core::settings::Settings;
    use ft_launcher_core::user::UserData;
    use gpui::TestAppContext;

    fn pin(key: &str) -> Pin {
        Pin { key: key.into(), selected: false, name: key.into(), detail: None, face: Face::Icon(None), gone: false }
    }

    /// The host of the tests: 01's session itself, with what it asked for kept as it came. It draws rows and
    /// status lines only, which is all these tests look at.
    struct SessionHost {
        session: RefCell<Session>,
        now: Cell<u64>,
        effects: RefCell<Vec<Effect>>,
    }

    impl SessionHost {
        /// A session with every source scanned and these user items, summoned.
        fn summoned(items: &[&str]) -> Rc<SessionHost> {
            let bounds = RectPx { left: 0, top: 0, right: 1920, bottom: 1080 };
            let monitors = vec![MonitorInfo { primary: true, bounds, work: RectPx { bottom: 1032, ..bounds }, dpi: Dpi(96) }];
            let host = Rc::new(SessionHost {
                session: RefCell::new(Session::new(Settings::default(), UserData::default(), monitors)),
                now: Cell::new(0),
                effects: RefCell::new(Vec::new()),
            });
            let mut catalog = CatalogBuilder::new();
            for source in SOURCES {
                catalog.apply(source, ScanOutcome::Ok(Vec::new()));
            }
            host.tell(Event::CatalogReady(std::sync::Arc::new(catalog.build())));
            for path in items {
                host.tell(Event::Command(Command::AddUserItem { path: (*path).into(), is_dir: false }));
            }
            host.tell(Event::Hotkey { focused: false, at: PlaceInput { pointer_monitor: 0, foreground_monitor: 0 } });
            host.effects.borrow_mut().clear();
            host
        }

        fn tell(&self, event: Event) {
            self.now.set(self.now.get() + 1);
            let effects = self.session.borrow_mut().handle(self.now.get(), event);
            self.effects.borrow_mut().extend(effects);
        }

        /// What the session asked for since the last call.
        fn asked(&self) -> Vec<Effect> {
            std::mem::take(&mut *self.effects.borrow_mut())
        }

        /// The names of the rows and pinned icons drawn, the selected one in brackets.
        fn rows(&self) -> Vec<String> {
            let rows = self.scene(640, 400, 1.0).lines.into_iter().flat_map(|l| match l {
                Line::Row { selected, name, .. } => vec![(selected, name.text)],
                Line::Pins { icons, .. } => icons.into_iter().map(|p| (p.selected, p.name)).collect(),
                _ => Vec::new(),
            });
            rows.map(|(selected, name)| if selected { format!("[{name}]") } else { name }).collect()
        }
    }

    impl InputHost for SessionHost {
        fn scene(&self, _: i32, _: i32, _: f32) -> Scene {
            let s = self.session.borrow();
            let view = s.view();
            let lines = view.lines.iter().enumerate().map(|(at, line)| match line {
                session::Line::Row(i) => Line::Row {
                    selected: view.pick_at_line(at) == view.selected,
                    name: Marked { text: view.rows[*i].entry.name.display.to_string(), marks: view.rows[*i].highlights.clone() },
                    second: None,
                    flag: None,
                    icon: None,
                    pinned: false,
                },
                session::Line::Pins { from, len } => Line::Pins {
                    from: *from,
                    across: if let session::Line::Pins { len, .. } = view.lines[0] { len } else { 1 },
                    icons: (*from..from + len)
                        .map(|k| {
                            let Some(session::Pick::Entry(row)) = view.pick(k) else { panic!("an entry is pinned") };
                            Pin { key: row.entry.key.as_str().into(), selected: view.selected == Some(k), name: row.entry.name.display.to_string(), detail: view.pinned_detail(k).map(str::to_string), face: Face::Icon(None), gone: false }
                        })
                        .collect(),
                    first: *from == 0,
                    last: from + len == view.pins.len(),
                },
                other => Line::Status(format!("{other:?}")),
            });
            let lines: Vec<Line> = lines.collect();
            let (top, shown) = (view.top, s.session_lines());
            let extent = Extent { top, shown: shown.min(lines.len() - top), total: lines.len() };
            Scene { lines: lines.into_iter().skip(top).take(shown).collect(), extent, pins_stamp: s.pins_stamp(), ..Scene::default() }
        }

        fn event(&self, event: InputEvent) {
            match event {
                InputEvent::TextChanged(text) => self.tell(Event::TextChanged(text)),
                InputEvent::Key { key, composing, held } => {
                    let key = match key {
                        Key::Up => session::Key::Up,
                        Key::Down => session::Key::Down,
                        Key::Left => session::Key::Left,
                        Key::Right => session::Key::Right,
                        Key::Enter | Key::Ask => session::Key::Enter,
                        Key::Escape => session::Key::Escape,
                        Key::Backspace => session::Key::Backspace,
                    };
                    self.tell(Event::KeyMade { key, composing, held, made: self.now.get() as u32 });
                }
                InputEvent::Scrolled(lines) => self.tell(Event::Scrolled(lines)),
                InputEvent::PinToggled => self.tell(Event::PinToggled),
                InputEvent::PinShifted { back } => self.tell(Event::PinShifted { back }),
                InputEvent::PinDragged { key, to, stamp } => self.tell(Event::PinDragged { key: EntryKey::new(key), to: EntryKey::new(to), stamp }),
                InputEvent::PinPointed(key) => self.tell(Event::PinPointed(EntryKey::new(key))),
                InputEvent::LeftUp { pin, .. } => {
                    let pick = pin.and_then(|key| self.session.borrow().view().pinned_pick(&EntryKey::new(key)));
                    if let Some(n) = pick {
                        self.tell(Event::RowClicked(n));
                    }
                }
                InputEvent::RightUp { pin, .. } => {
                    let pick = pin.and_then(|key| self.session.borrow().view().pinned_pick(&EntryKey::new(key)));
                    if let Some(n) = pick {
                        self.tell(Event::RowMenu(n));
                    }
                }
                _ => {}
            }
        }

        fn clipboard_offers_files(&self) -> bool {
            false
        }

        fn logo(&self, _: u32) -> Option<Picture> {
            None
        }
    }

    /// The window as the program makes it, in a test window: its host, what the host shares with it, and the view.
    fn window(cx: &mut TestAppContext, host: Rc<dyn InputHost>) -> (Rc<Shared>, Entity<InputWindow>, gpui::AnyWindowHandle) {
        cx.update(|cx| {
            theme::install(cx);
            crate::text_field::bind_keys(cx);
        });
        let shared = Rc::new(Shared::default());
        let for_view = shared.clone();
        let window = cx.add_window(move |window, cx| InputWindow::new(host, for_view, window, cx));
        cx.run_until_parked();
        let view = window.root(cx).expect("the window's view");
        (shared, view, window.into())
    }

    /// What the host's `InputHandle::set_text` does, without a native window.
    fn set_text(cx: &mut TestAppContext, shared: &Rc<Shared>, view: &Entity<InputWindow>, window: gpui::AnyWindowHandle, text: &str) {
        *shared.text.borrow_mut() = text.to_string();
        *shared.pending_text.borrow_mut() = Some(text.to_string());
        cx.update_window(window, |_, window, cx| view.update(cx, |v, cx| v.apply_pending(window, cx))).expect("the window is there");
        cx.run_until_parked();
    }

    /// Typed text reaches the session as it is typed, the rows it finds are drawn with the first selected, the down
    /// key moves the selection, and Enter asks to open the selected entry (01's REQ-12, REQ-67, REQ-70).
    #[gpui::test]
    fn typing_finds_rows_and_enter_opens_the_selected_one(cx: &mut TestAppContext) {
        let host = SessionHost::summoned(&[r"C:\Tools\notes.exe", r"C:\Tools\notebook.exe", r"C:\Tools\paint.exe"]);
        let (shared, _view, window) = window(cx, host.clone());
        cx.simulate_keystrokes(window, "n o t e");
        assert_eq!(*shared.text.borrow(), "note");
        assert_eq!(host.session.borrow().text(), "note", "the session has every character");
        let rows = host.rows();
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert!(rows[0].starts_with('['), "the first row is selected: {rows:?}");
        assert_eq!(host.asked().iter().filter(|e| matches!(e, Effect::Launch { .. })).count(), 0, "typing opens nothing");

        cx.simulate_keystrokes(window, "down");
        let moved = host.rows();
        assert!(moved[1].starts_with('[') && !moved[0].starts_with('['), "the second row is selected: {moved:?}");
        let second = moved[1].trim_matches(|c| c == '[' || c == ']').to_string();

        cx.simulate_keystrokes(window, "enter");
        let asked = host.asked();
        let opened: Vec<&LaunchRequest> = asked.iter().filter_map(|e| if let Effect::Launch { request, .. } = e { Some(request) } else { None }).collect();
        assert_eq!(opened.len(), 1, "{asked:?}");
        let LaunchRequest::Open(LaunchTarget::ShellFile { file, .. }) = opened[0] else { panic!("{:?}", opened[0]) };
        assert!(file.to_lowercase().contains(&second.to_lowercase()), "the selected entry is the one opened: {file} for {second}");
        assert_eq!(*shared.text.borrow(), "note", "Enter is not typed into the box");
    }

    /// Ctrl+Enter is told apart from Enter while no panel is drawn, and is Enter with Alt or Shift held too.
    #[gpui::test]
    fn ctrl_enter_asks_only_without_a_panel(cx: &mut TestAppContext) {
        let host = PanelHost::open(Tree { root: node("root", Kind::Text { text: "面板".into(), style: TextStyle::Hint }) });
        let (_, _, window) = window(cx, host.clone());
        cx.simulate_keystrokes(window, "ctrl-enter");
        assert_eq!(host.keys(), [Key::Enter], "a panel is open");

        *host.tree.borrow_mut() = None;
        cx.update_window(window, |_, window, _| window.refresh()).expect("the window is there");
        cx.run_until_parked();
        cx.simulate_keystrokes(window, "enter ctrl-enter ctrl-alt-enter shift-enter");
        assert_eq!(host.keys(), [Key::Enter, Key::Ask, Key::Enter, Key::Enter]);
    }

    /// The wheel moves the rows and the bar beside them, and the selected row is always one that is drawn (01's REQ-67):
    /// Enter then opens it.
    #[gpui::test]
    fn the_wheel_moves_the_rows_and_enter_opens_one_that_is_drawn(cx: &mut TestAppContext) {
        let paths: Vec<String> = (10..30).map(|n| format!(r"C:\Tools\note{n}.exe")).collect();
        let host = SessionHost::summoned(&paths.iter().map(String::as_str).collect::<Vec<_>>());
        let (_shared, view, window) = window(cx, host.clone());
        cx.simulate_keystrokes(window, "n o t e");
        let first = host.rows();
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        let redraw = |cx: &mut gpui::VisualTestContext| {
            view.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
        };
        redraw(cx);
        let bar = |cx: &mut gpui::VisualTestContext| f32::from(cx.debug_bounds("ft-bar").expect("the bar is drawn").origin.y);
        assert_eq!(bar(cx), INPUT_HEIGHT);
        let wheel = |cx: &mut gpui::VisualTestContext, lines: f32| {
            cx.simulate_event(ScrollEvent { position: point(px(200.0), px(120.0)), delta: gpui::ScrollDelta::Lines(point(0.0, lines)), ..Default::default() })
        };
        wheel(cx, -3.0);
        redraw(cx);
        let moved = host.rows();
        assert_eq!(moved.len(), first.len());
        assert_eq!(moved[0], format!("[{}]", first[3]), "three rows on, the selected one the first drawn");
        assert!(bar(cx) > INPUT_HEIGHT);
        host.asked();
        cx.simulate_keystrokes("enter");
        let asked = host.asked();
        assert!(asked.iter().any(|e| matches!(e, Effect::Launch { request: LaunchRequest::Open(LaunchTarget::ShellFile { file, .. }), .. } if file.contains(&first[3]))), "{asked:?}");
    }

    /// A row lights up only under a pointer the person moved since they last typed.
    #[gpui::test]
    fn typing_puts_the_pointer_at_rest(cx: &mut TestAppContext) {
        let host = SessionHost::summoned(&[r"C:\Tools\notes.exe", r"C:\Tools\notebook.exe"]);
        let (shared, _view, window) = window(cx, host);
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        let to = |cx: &mut gpui::VisualTestContext, x: f32| cx.simulate_mouse_move(point(px(x), px(120.0)), None, gpui::Modifiers::default());
        to(cx, 50.0);
        assert!(!shared.pointer.moved(), "the window came up under it");
        for typed in ["n", "器"] {
            to(cx, 52.0);
            to(cx, 54.0);
            assert!(shared.pointer.moved());
            cx.simulate_input(typed);
            to(cx, 54.0);
            assert!(!shared.pointer.moved(), "{typed}");
        }
    }

    /// Pinned files `D:\1.txt` and so on, the box empty and the window drawn.
    fn pinned(cx: &mut TestAppContext, n: usize) -> (Rc<SessionHost>, Rc<Shared>, gpui::AnyWindowHandle) {
        let paths: Vec<String> = (1..=n).map(|k| format!(r"D:\{k}.txt")).collect();
        pinned_paths(cx, &paths.iter().map(String::as_str).collect::<Vec<_>>())
    }

    fn pinned_paths(cx: &mut TestAppContext, paths: &[&str]) -> (Rc<SessionHost>, Rc<Shared>, gpui::AnyWindowHandle) {
        let host = SessionHost::summoned(paths);
        for p in paths {
            host.tell(Event::Command(Command::Pin(ft_launcher_core::catalog::EntryKey::for_user_item(p))));
        }
        host.asked();
        let (shared, _view, window) = window(cx, host.clone());
        (host, shared, window)
    }

    /// The middle of pinned icon `k` of `across` on result line `line`.
    fn icon(cx: &mut gpui::VisualTestContext, line: usize, k: usize, across: usize) -> gpui::Point<Pixels> {
        let width = cx.update(|window, _| f32::from(window.viewport_size().width));
        point(px(pins_left(width, across) + (k as f32 + 0.5) * PIN_CELL), px(INPUT_HEIGHT + (line as f32 + 0.5) * LINE_HEIGHT))
    }

    /// The left and right keys go along the pinned icons on an empty box, and are the caret's as soon as there is a text;
    /// Ctrl+Shift with them moves the icon, and Ctrl+P unpins it.
    #[gpui::test]
    fn the_keys_of_the_pinned_icons(cx: &mut TestAppContext) {
        let (host, _, window) = pinned(cx, 3);
        let redraw = |cx: &mut TestAppContext| {
            cx.update_window(window, |_, window, _| window.refresh()).expect("the window is there");
            cx.run_until_parked();
        };
        assert_eq!(host.rows(), ["[1.txt]", "2.txt", "3.txt"]);
        cx.simulate_keystrokes(window, "right right");
        assert_eq!(host.rows(), ["1.txt", "2.txt", "[3.txt]"]);
        cx.simulate_keystrokes(window, "ctrl-shift-left");
        assert_eq!(host.rows(), ["1.txt", "[3.txt]", "2.txt"]);
        cx.simulate_keystrokes(window, "ctrl-p");
        assert_eq!(host.rows(), ["1.txt", "[2.txt]"]);
        cx.simulate_keystrokes(window, "t x");
        redraw(cx);
        let found = host.rows();
        cx.simulate_keystrokes(window, "left left right ctrl-shift-left");
        assert_eq!(host.rows(), found, "in a text the keys are the box's");
    }

    /// A press and a release on one icon click it, and nothing between the icons does; a drag moves the icon and clicks
    /// nothing, and one given up or let go far from the icons leaves them.
    #[gpui::test]
    fn the_pointer_clicks_and_drags_the_pinned_icons(cx: &mut TestAppContext) {
        let (host, shared, window) = pinned(cx, 4);
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        let none = Modifiers::none();
        let opened = |host: &SessionHost| host.asked().iter().filter(|e| matches!(e, Effect::Launch { .. })).count();
        let drag = |cx: &mut gpui::VisualTestContext, from: gpui::Point<Pixels>, to: gpui::Point<Pixels>, keys: &str| {
            cx.simulate_mouse_down(from, MouseButton::Left, none);
            cx.simulate_mouse_move(from + point(px(2.0), px(0.0)), Some(MouseButton::Left), none);
            assert_eq!(shared.drag.get().map(|d| d.phase), Some(Phase::Pressed), "too little to move it");
            cx.simulate_mouse_move(to, Some(MouseButton::Left), none);
            if !keys.is_empty() {
                cx.simulate_keystrokes(keys);
            }
            cx.simulate_mouse_up(to, MouseButton::Left, none);
            assert_eq!(shared.drag.get(), None);
        };
        let [first, second, third, last] = [0, 1, 2, 3].map(|k| icon(cx, 0, k, 4));
        drag(cx, first, third, "");
        assert_eq!(host.rows(), ["2.txt", "3.txt", "[1.txt]", "4.txt"]);
        drag(cx, last, point(px(20.0), px(INPUT_HEIGHT + 4.0)), "");
        assert_eq!(host.rows(), ["[4.txt]", "2.txt", "3.txt", "1.txt"], "beside the icons is the nearest end");
        drag(cx, first, third, "escape");
        let width = cx.update(|window, _| f32::from(window.viewport_size().width));
        for far in [point(third.x, third.y + px(3.0 * LINE_HEIGHT)), point(px(width + 2.0 * DRAG_OFF), third.y)] {
            drag(cx, first, far, "");
        }
        drag(cx, last, point(px(-2.0 * DRAG_OFF), last.y), "");
        assert_eq!(host.rows(), ["[4.txt]", "2.txt", "3.txt", "1.txt"]);
        assert_eq!(opened(&host), 0, "no drag opens anything");
        assert!(host.session.borrow().visible(), "Esc gave the drag up, not the window");
        // Let go far away without a move that told it.
        cx.simulate_mouse_down(first, MouseButton::Left, none);
        cx.simulate_mouse_move(third, Some(MouseButton::Left), none);
        cx.simulate_mouse_up(third + point(px(0.0), px(3.0 * LINE_HEIGHT)), MouseButton::Left, none);
        assert_eq!(host.rows(), ["[4.txt]", "2.txt", "3.txt", "1.txt"]);

        // No move is told at all: let go on the same icon it is no click, and on another one the icon goes there.
        cx.simulate_mouse_down(first, MouseButton::Left, none);
        cx.simulate_mouse_up(first + point(px(10.0), px(0.0)), MouseButton::Left, none);
        assert_eq!((opened(&host), host.rows()), (0, ["[4.txt]", "2.txt", "3.txt", "1.txt"].map(String::from).to_vec()));
        cx.simulate_mouse_down(first, MouseButton::Left, none);
        cx.simulate_mouse_up(second, MouseButton::Left, none);
        assert_eq!((opened(&host), host.rows()), (0, ["2.txt", "[4.txt]", "3.txt", "1.txt"].map(String::from).to_vec()));

        cx.simulate_click(second + point(px(PIN_CELL / 2.0), px(0.0)), none);
        assert_eq!(opened(&host), 0, "between two icons");
        cx.simulate_click(second, none);
        assert_eq!(opened(&host), 1);
    }

    /// A drag counts places: what changes which icons stand on them ends it, and nothing else is moved instead. While it
    /// goes on, a right click has no icon to be on.
    #[gpui::test]
    fn a_drag_ends_when_the_icons_change_under_it(cx: &mut TestAppContext) {
        let (host, shared, window) = pinned(cx, 4);
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        let none = Modifiers::none();
        let key = |n: usize| ft_launcher_core::catalog::EntryKey::for_user_item(&format!(r"D:\{n}.txt"));
        let [first, third] = [0, 2].map(|k| icon(cx, 0, k, 4));
        let start = |cx: &mut gpui::VisualTestContext| {
            cx.simulate_mouse_down(first, MouseButton::Left, none);
            cx.simulate_mouse_move(third, Some(MouseButton::Left), none);
            assert_eq!(shared.drag.get().map(|d| (d.to, d.phase)), Some((2, Phase::Moving)));
        };
        start(cx);
        cx.simulate_mouse_down(third, MouseButton::Right, none);
        cx.simulate_mouse_up(third, MouseButton::Right, none);
        assert!(!host.asked().iter().any(|e| matches!(e, Effect::ShowMenu { .. })), "the menu of the icon that stood there");
        cx.simulate_mouse_up(first, MouseButton::Left, none);
        assert_eq!(host.rows(), ["[1.txt]", "2.txt", "3.txt", "4.txt"]);

        start(cx);
        cx.simulate_keystrokes("ctrl-shift-right");
        cx.simulate_mouse_up(third, MouseButton::Left, none);
        assert_eq!(host.rows(), ["2.txt", "[1.txt]", "3.txt", "4.txt"], "the key's move alone");

        start(cx);
        cx.simulate_keystrokes("ctrl-p");
        cx.simulate_mouse_up(third, MouseButton::Left, none);
        let shown = |host: &SessionHost| host.rows().iter().map(|r| r.trim_matches(['[', ']']).to_string()).collect::<Vec<_>>();
        assert_eq!(shown(&host), ["2.txt", "3.txt", "4.txt"], "the key's unpinning alone");

        // Something else than a key of this window unpins one.
        let [first, second] = [0, 1].map(|k| icon(cx, 0, k, 3));
        cx.simulate_mouse_down(first, MouseButton::Left, none);
        cx.simulate_mouse_move(second, Some(MouseButton::Left), none);
        host.tell(Event::Command(Command::Unpin(key(2))));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.simulate_mouse_up(second, MouseButton::Left, none);
        assert_eq!(shown(&host), ["3.txt", "4.txt"]);
        let first = icon(cx, 0, 0, 2);
        cx.simulate_mouse_down(first, MouseButton::Right, none);
        cx.simulate_mouse_up(first, MouseButton::Right, none);
        assert!(host.asked().iter().any(|e| matches!(e, Effect::ShowMenu { .. })), "with no drag the icon has its menu");
    }

    /// Two pins of one name change places while the first is dragged: neither is moved, whether or not the window was drawn
    /// again before the button came up.
    #[gpui::test]
    fn a_drag_tells_pins_of_one_name_apart(cx: &mut TestAppContext) {
        let paths = [r"D:\a\1.txt", r"D:\b\1.txt", r"D:\3.txt"];
        let [a, b, third] = paths.map(ft_launcher_core::catalog::EntryKey::for_user_item);
        for drawn in [true, false] {
            let (host, _, window) = pinned_paths(cx, &paths);
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            let [first, last] = [0, 2].map(|k| icon(cx, 0, k, 3));
            cx.simulate_mouse_down(first, MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_move(last, Some(MouseButton::Left), Modifiers::none());
            host.tell(Event::Command(Command::MovePinned { key: b.clone(), to: 0 }));
            if drawn {
                cx.update(|window, _| window.refresh());
                cx.run_until_parked();
            }
            cx.simulate_mouse_up(last, MouseButton::Left, Modifiers::none());
            assert_eq!(host.session.borrow().user().pinned, [b.clone(), a.clone(), third.clone()], "drawn: {drawn}");
        }
    }

    /// The pins change and the window is not drawn again yet: a click opens the icon that is on the screen, and a drag
    /// moves nothing, also when the one that went is neither the dragged one nor where it was let go.
    #[gpui::test]
    fn a_click_and_a_drop_are_on_the_icons_that_were_drawn(cx: &mut TestAppContext) {
        let (host, _, window) = pinned(cx, 4);
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        let none = Modifiers::none();
        let key = |n: usize| EntryKey::for_user_item(&format!(r"D:\{n}.txt"));
        let [first, second] = [0, 1].map(|k| icon(cx, 0, k, 4));
        cx.simulate_mouse_down(first, MouseButton::Left, none);
        cx.simulate_mouse_move(second, Some(MouseButton::Left), none);
        host.tell(Event::Command(Command::Unpin(key(2))));
        cx.simulate_mouse_up(second, MouseButton::Left, none);
        assert_eq!(host.session.borrow().user().pinned, [key(1), key(3), key(4)]);

        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let [first, second] = [0, 1].map(|k| icon(cx, 0, k, 3));
        cx.simulate_mouse_down(first, MouseButton::Left, none);
        cx.simulate_mouse_move(second, Some(MouseButton::Left), none);
        host.tell(Event::Command(Command::Unpin(key(4))));
        cx.simulate_mouse_up(second, MouseButton::Left, none);
        assert_eq!(host.session.borrow().user().pinned, [key(1), key(3)]);

        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        host.asked();
        let first = icon(cx, 0, 0, 2);
        cx.simulate_mouse_down(first, MouseButton::Left, none);
        host.tell(Event::Command(Command::MovePinned { key: key(3), to: 0 }));
        cx.simulate_mouse_up(first, MouseButton::Left, none);
        let opened: Vec<String> = host.asked().into_iter().filter_map(|e| if let Effect::Launch { request, .. } = e { Some(format!("{request:?}")) } else { None }).collect();
        assert!(opened.len() == 1 && opened[0].contains("1.txt"), "{opened:?}");
    }

    /// The end of the input row names the selected icon with the key that opens it, and the one under the pointer.
    #[gpui::test]
    fn the_input_row_names_the_pinned_icon(cx: &mut TestAppContext) {
        // Two of one name are told apart as in the results.
        let (long, wide) = ("long ".repeat(40), "資料夾".repeat(20));
        for (names, folders, told) in [
            (["1", "1"], ["a", "b"], true),
            (["1", "2"], ["a", "b"], false),
            ([&*long, &*long], ["a", "b"], true),
            ([&*format!("{wide}甲"), &*format!("{wide}乙")], ["a", "a"], true),
            ([&*long, &*long], [&*format!("{wide}甲"), &*format!("{wide}乙")], true),
            (["n", "n"], ["漢漢漢漢漢漢漢漢漢漢漢甲", "漢漢漢漢漢漢漢漢漢漢漢乙"], true),
            (["WWWWWWWWWWWWWWWWWWWWWA", "WWWWWWWWWWWWWWWWWWWWWB"], ["a", "a"], true),
        ] {
            let paths = [0, 1].map(|k| format!(r"D:\{}\{}.txt", folders[k], names[k]));
            let (_, _, window) = pinned_paths(cx, &paths.each_ref().map(String::as_str));
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            let hint = cx.debug_bounds("ft-hint").expect("the selected icon is named");
            let detail = cx.debug_bounds("ft-hint-detail");
            assert_eq!(detail.is_some(), told);
            assert!(detail.is_none_or(|d| d.size.width > px(20.0) && d.right() <= hint.right()), "{detail:?} in {hint:?}");
            // Whole: at its widest it would be cut.
            let half = (cx.update(|window, _| f32::from(window.viewport_size().width)) - 2.0 * MARGIN) / 2.0;
            assert!(detail.is_none_or(|d| d.size.width < px(bar::HINT_DETAIL * half - 1.0)), "{detail:?} of {half}");
            assert!(half > 300.0 && hint.size.width <= px(half), "{hint:?} of {half}");
            assert!(names[0].len() < 100 || hint.size.width > px(bar::HINT_MAX), "a long name has more room than a key's hint: {hint:?}");
        }

        let (host, shared, window) = pinned(cx, 3);
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        assert!(cx.debug_bounds("ft-pins").is_some() && cx.debug_bounds("ft-pin-marked").is_none());
        let selected = cx.debug_bounds("ft-hint").expect("the selected icon is named");
        for k in [1, 2] {
            let at = icon(cx, 0, k, 3);
            cx.simulate_mouse_move(at, None, Modifiers::none());
        }
        assert_eq!(shared.over.get(), Some(2));
        let over = cx.debug_bounds("ft-hint").expect("the icon under the pointer is named");
        assert_eq!(over.size.width, selected.size.width, "Enter opens it by now");
        assert_eq!(host.session.borrow().view().selected, Some(2));
        cx.simulate_mouse_move(point(px(20.0), px(INPUT_HEIGHT + 4.0)), None, Modifiers::none());
        assert_eq!(shared.over.get(), None);

        // Fewer icons stand elsewhere: a pointer that did not move is on another one.
        let beside = icon(cx, 0, 1, 3) - point(px(10.0), px(0.0));
        cx.simulate_mouse_move(beside, None, Modifiers::none());
        assert_eq!(shared.over.get(), Some(1));
        host.tell(Event::Command(Command::Unpin(EntryKey::for_user_item(r"D:\3.txt"))));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert_eq!(shared.over.get(), Some(0));

        // Too narrow for the logo: the icons' names are nowhere else.
        cx.simulate_resize(size(px(200.0), px(400.0)));
        cx.run_until_parked();
        let narrow = cx.debug_bounds("ft-hint").expect("the selected icon is named in a narrow window");
        assert!(narrow.size.width > px(0.0) && narrow.right() <= px(200.0 - MARGIN) && narrow.left() >= px(100.0), "{narrow:?}");

        // Narrower than it ever opens but on the smallest screens: what tells two apart, 18 characters of 12 units at the
        // most, still has room.
        let (_, _, window) = pinned_paths(cx, &[&format!(r"D:\{long}.txt")]);
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        cx.simulate_resize(size(px(400.0), px(400.0)));
        cx.run_until_parked();
        let room = cx.debug_bounds("ft-hint").expect("the selected icon is named").size.width;
        assert!(bar::HINT_DETAIL * f32::from(room) >= 18.0 * 12.0, "{room:?}");

        // A number has room in any window.
        cx.simulate_resize(size(px(120.0), px(400.0)));
        cx.run_until_parked();
        let room = cx.debug_bounds("ft-hint").expect("the selected icon is named").size.width;
        assert!(room >= px(HINT_LEAST), "{room:?}");
    }

    /// The gauges stand at the end of the row, over what the one under the pointer says; a click names its plug-in. A
    /// panel has the row to itself, and a window too narrow for the logo shows none.
    #[gpui::test]
    fn gauges_stand_at_the_end_of_the_row_and_say_what_they_are(cx: &mut TestAppContext) {
        use ft_plugin_core::protocol::{Glow, GlowLook, Level, Ring};
        const LOOKS: [GlowLook; 6] = [GlowLook::Stripes, GlowLook::Crumble, GlowLook::Dust, GlowLook::Count, GlowLook::Fuse, GlowLook::Stripes];
        let host = PanelHost::open(Tree { root: Node { id: "t".into(), kind: Kind::Divider } });
        let gauge = |k: usize| {
            let rings = [100, 38, 0].map(|value| Ring { value, level: Level::Warning, mark: Some(41) })[..k.min(3)].to_vec();
            Gauge { plugin: format!("p{k}"), rings, text: "每周剩 25%，周三重置".repeat(k), badge: "甲".repeat(k % 3), halo: (k == 0).then_some(Level::Info), glow: (k > 0).then(|| Glow { step: k.min(3) as u8, left: 24, of: 72, look: LOOKS[k] }), ..Gauge::default() }
        };
        *host.gauges.borrow_mut() = (0..6).map(gauge).collect();
        let (shared, _, window) = window(cx, host.clone());
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        cx.simulate_resize(size(px(640.0), px(400.0)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("ft-gauge-0").is_none(), "a panel is open");

        *host.tree.borrow_mut() = None;
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let at = ["ft-gauge-0", "ft-gauge-1", "ft-gauge-2", "ft-gauge-3", "ft-gauge-4", "ft-gauge-5"].map(|n| cx.debug_bounds(n).expect("a gauge"));
        assert!(at.windows(2).all(|w| w[0].right() < w[1].left()) && at[5].right() == px(640.0 - MARGIN), "{at:?}");
        assert!(at.iter().all(|b| b.size == size(px(36.0), px(36.0)) && b.center().y == px(INPUT_HEIGHT / 2.0)), "{at:?}");
        assert!(cx.debug_bounds("ft-hint").is_none());

        // The first says nothing; the longest is cut.
        cx.simulate_mouse_move(point(px(100.0), px(200.0)), None, Modifiers::none());
        cx.simulate_mouse_move(at[0].center(), None, Modifiers::none());
        assert!(cx.debug_bounds("ft-hint").is_none());
        for k in [1, 5] {
            cx.simulate_mouse_move(at[k].center(), None, Modifiers::none());
            let says = cx.debug_bounds("ft-gauge-says").expect("what it says");
            assert!(says.top() > at[k].bottom() && says.bottom() < px(INPUT_HEIGHT + LINE_HEIGHT), "{says:?}");
            assert!(says.left() >= px(MARGIN) && says.right() <= px(640.0 - MARGIN) && says.left() < at[k].center().x && says.right() > at[k].center().x, "{says:?}");
            assert!(cx.debug_bounds("ft-hint").is_none());
            assert_eq!(cx.debug_bounds("ft-gauge-5"), Some(at[5]), "they stay where they are");
        }

        // Fewer or more of them stand elsewhere: a pointer that did not move is on another one.
        cx.simulate_mouse_move(at[5].center(), None, Modifiers::none());
        assert_eq!(shared.gauge.get(), Some(5));
        for n in [2, 0, 6] {
            *host.gauges.borrow_mut() = (0..n).map(gauge).collect();
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            assert_eq!(shared.gauge.get(), n.checked_sub(1));
            assert_eq!(cx.debug_bounds("ft-gauge-says").is_some(), n > 0);
        }
        cx.simulate_click(at[5].center(), Modifiers::none());
        assert!(host.events.borrow().contains(&InputEvent::GaugeClicked("p5".into())));
        cx.simulate_mouse_move(point(px(100.0), px(200.0)), None, Modifiers::none());
        assert!(cx.debug_bounds("ft-gauge-says").is_none());

        // A window that is the row alone has no room under it: it is said in the row, and leaves the box its room.
        cx.simulate_resize(size(px(640.0), px(INPUT_HEIGHT)));
        cx.run_until_parked();
        cx.simulate_mouse_move(at[5].center(), None, Modifiers::none());
        assert!(cx.debug_bounds("ft-gauge-says").is_none());
        let says = cx.debug_bounds("ft-hint").expect("what it says");
        assert!(says.right() < at[0].left() && says.left() >= px(MARGIN + LOGO_MIN_FIELD), "{says:?}");

        cx.simulate_resize(size(px(200.0), px(400.0)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("ft-gauge-0").is_none(), "too narrow");
    }

    /// The stickers' pin stands before the gauges, which stay where they are, says how many there are and is clicked; it goes
    /// with the last of them.
    #[gpui::test]
    fn the_stickers_pin_stands_before_the_gauges(cx: &mut TestAppContext) {
        let host = PanelHost::open(Tree { root: Node { id: "t".into(), kind: Kind::Divider } });
        *host.tree.borrow_mut() = None;
        let gauge = |k: usize| Gauge { plugin: format!("p{k}"), text: "说明".into(), card: (k == 1).then(Default::default), ..Gauge::default() };
        *host.gauges.borrow_mut() = (0..2).map(gauge).collect();
        let (_, _, window) = window(cx, host.clone());
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        cx.simulate_resize(size(px(640.0), px(400.0)));
        cx.run_until_parked();
        let alone = ["ft-gauge-0", "ft-gauge-1"].map(|n| cx.debug_bounds(n).expect("a gauge"));
        assert!(cx.debug_bounds("ft-stickers").is_none());

        *host.stickers.borrow_mut() = Some(Stickers { count: 3, text: "3 张贴图，点击管理".into() });
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert_eq!(["ft-gauge-0", "ft-gauge-1"].map(|n| cx.debug_bounds(n).expect("a gauge")), alone);
        let pin = cx.debug_bounds("ft-stickers").expect("the pin");
        assert!(pin.right() < alone[0].left() && pin.size == alone[0].size && pin.center().y == alone[0].center().y, "{pin:?}");
        cx.simulate_mouse_move(point(px(100.0), px(200.0)), None, Modifiers::none());
        cx.simulate_mouse_move(pin.center(), None, Modifiers::none());
        assert!(cx.debug_bounds("ft-gauge-says").is_some_and(|s| s.left() < pin.center().x && s.right() > pin.center().x));
        cx.simulate_click(pin.center(), Modifiers::none());
        // What is told of a gauge is still by its own number and place.
        cx.simulate_mouse_move(alone[1].center(), None, Modifiers::none());
        let told = std::mem::take(&mut *host.events.borrow_mut());
        assert!(told.contains(&InputEvent::StickersClicked) && !told.iter().any(|e| matches!(e, InputEvent::GaugeClicked(_))), "{told:?}");
        let on = GaugeAt { which: 1, plugin: "p1".into(), middle: f32::from(alone[1].center().x) };
        assert!(told.contains(&InputEvent::GaugeOver(Some(on))), "{told:?}");

        // Alone in the row too, and gone with the last sticker.
        host.gauges.borrow_mut().clear();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("ft-stickers").map(|b| b.right()), Some(px(640.0 - MARGIN)));
        *host.stickers.borrow_mut() = None;
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert!(cx.debug_bounds("ft-stickers").is_none());
    }

    /// The empty box says what it searches while it is the launcher's own, and nothing while it is a plug-in's.
    #[gpui::test]
    fn the_box_says_what_it_searches_unless_it_is_a_plug_ins(cx: &mut TestAppContext) {
        let host = SessionHost::summoned(&[]);
        let (_, view, _) = window(cx, host);
        assert_eq!(view.read_with(cx, |v, cx| v.field.read(cx).placeholder().to_string()), PLACEHOLDER);
        let node = Node { id: "t".into(), kind: Kind::Text { text: "一".into(), style: ft_plugin_core::ui::TextStyle::Body } };
        let (_, view, _) = window(cx, PanelHost::open(Tree { root: node }));
        assert_eq!(view.read_with(cx, |v, cx| v.field.read(cx).placeholder().to_string()), "");
    }

    /// Esc with text clears the box and keeps the window; Esc on an empty box asks to hide it (01's REQ-04).
    #[gpui::test]
    fn escape_clears_then_hides(cx: &mut TestAppContext) {
        let host = SessionHost::summoned(&[r"C:\Tools\notes.exe"]);
        let (shared, view, window) = window(cx, host.clone());
        cx.simulate_keystrokes(window, "n o");
        assert_eq!(host.rows(), ["[notes.exe]"]);
        host.asked();

        cx.simulate_keystrokes(window, "escape");
        let asked = host.asked();
        assert!(asked.contains(&Effect::SetText(String::new())), "{asked:?}");
        assert!(!asked.iter().any(|e| matches!(e, Effect::Hide { .. })), "the first Esc does not hide: {asked:?}");
        set_text(cx, &shared, &view, window, "");
        assert_eq!(view.read_with(cx, |v, cx| v.field.read(cx).text().to_string()), "");
        assert_eq!(host.session.borrow().text(), "");
        assert_eq!(host.asked(), [], "a text the host puts in the box is not told back to it");

        cx.simulate_keystrokes(window, "escape");
        let asked = host.asked();
        assert!(asked.iter().any(|e| matches!(e, Effect::Hide { .. })), "{asked:?}");
        assert!(!host.session.borrow().visible());
    }

    /// A host that draws a confirm step's three lines, or the lines it is given, and keeps what the window tells it.
    /// With the third one set, all its lines show; with the fourth, it is the session's confirm step.
    struct StepHost(RefCell<Vec<InputEvent>>, RefCell<Vec<Line>>, Cell<bool>, Cell<bool>);

    impl InputHost for StepHost {
        fn scene(&self, _: i32, _: i32, _: f32) -> Scene {
            let choice = |text: &str, selected: bool| Line::Action { selected, name: Marked::plain(text), second: None, glyph: '\u{E711}', pinned: false };
            let step = vec![Line::Status("确定要关机吗？".into()), choice("取消", true), choice("关机", false)];
            let lines = self.1.borrow().clone();
            let extent = Extent { top: 0, shown: 3, total: if lines.is_empty() || self.2.get() { 3 } else { 9 } };
            Scene { lines: if lines.is_empty() { step } else { lines }, extent, confirm: self.3.get(), ..Scene::default() }
        }

        fn event(&self, event: InputEvent) {
            self.0.borrow_mut().push(event);
        }

        fn clipboard_offers_files(&self) -> bool {
            false
        }

        fn logo(&self, _: u32) -> Option<Picture> {
            None
        }
    }

    /// 03's SAFE-301: a press or release is on a line only inside the box that line is drawn in. The rows of pixels
    /// either side of the edge between 取消 and the action belong to the line drawn there, and the input row and
    /// the room below the last line are no line.
    #[gpui::test]
    fn a_press_is_on_the_line_drawn_under_it(cx: &mut TestAppContext) {
        let host = Rc::new(StepHost(RefCell::default(), RefCell::default(), Cell::default(), Cell::default()));
        let (_shared, _view, window) = window(cx, host.clone());
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        let mut line_at = |y: f32| {
            host.0.borrow_mut().clear();
            let at = point(px(200.0), px(y));
            cx.simulate_mouse_down(at, MouseButton::Left, gpui::Modifiers::none());
            cx.simulate_mouse_up(at, MouseButton::Left, gpui::Modifiers::none());
            let told = host.0.borrow().clone();
            let [InputEvent::LeftDown { line: down, pin: None, double: false }, InputEvent::LeftUp { line: up, pin: None }] = told[..] else { panic!("at {y}: {told:?}") };
            assert_eq!(down, up, "at {y}");
            down
        };
        let top = |k: usize| INPUT_HEIGHT + k as f32 * LINE_HEIGHT;
        assert_eq!(line_at(top(1)), Some(1), "取消's first row of pixels");
        assert_eq!(line_at(top(2) - 0.5), Some(1), "取消's last row of pixels");
        assert_eq!(line_at(top(2)), Some(2), "the action's first row of pixels");
        assert_eq!(line_at(top(3) - 0.5), Some(2), "the action's last row of pixels");
        assert_eq!(line_at(top(1) - 0.5), Some(0), "the question's last row of pixels");
        assert_eq!(line_at(top(0)), Some(0), "the question's first row of pixels");
        assert_eq!(line_at(top(0) - 0.5), None, "the input row is no line");
        assert_eq!(line_at(top(3)), None, "below the last line is no line");
    }

    /// Between two pinned icons and beside them is no line: a press there is on nothing that a line drawn there later
    /// could be taken for.
    #[gpui::test]
    fn a_press_beside_the_pinned_icons_is_on_no_line(cx: &mut TestAppContext) {
        let pins = Line::Pins { from: 0, across: 2, icons: vec![pin("a"), pin("b")], first: true, last: true };
        let host = Rc::new(StepHost(RefCell::new(Vec::new()), RefCell::new(vec![pins]), Cell::default(), Cell::default()));
        let (_shared, _view, window) = window(cx, host.clone());
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        let first = icon(cx, 0, 0, 2);
        for (at, on) in [(first, true), (first + point(px(PIN_CELL / 2.0), px(0.0)), false), (first - point(px(PIN_CELL), px(0.0)), false)] {
            host.0.borrow_mut().clear();
            cx.simulate_click(at, Modifiers::none());
            let (line, pin) = if on { (Some(0), Some("a".to_string())) } else { (None, None) };
            assert_eq!(*host.0.borrow(), [InputEvent::LeftDown { line, pin: pin.clone(), double: false }, InputEvent::LeftUp { line, pin }]);
        }
    }

    /// The wheel ends a drag, from the press on: let go on an icon of another line, nothing is moved or opened.
    #[gpui::test]
    fn the_wheel_ends_a_drag(cx: &mut TestAppContext) {
        let row = |from: usize, keys: [&str; 2]| Line::Pins { from, across: 2, icons: keys.map(pin).to_vec(), first: from == 0, last: from == 2 };
        let none = Modifiers::none();
        // The last is moved with no move told: the wheel is turned over the other icon.
        for (moved, wheel, redrawn, scrolls) in [(true, true, true, true), (true, true, false, true), (true, false, true, true), (false, true, true, true), (false, false, true, true), (true, true, false, false), (false, true, false, false)] {
            let host = Rc::new(StepHost(RefCell::new(Vec::new()), RefCell::new(vec![row(0, ["a", "b"]), row(2, ["c", "d"])]), Cell::default(), Cell::default()));
            host.2.set(!scrolls);
            let (shared, _view, window) = window(cx, host.clone());
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            let (first, second) = (icon(cx, 0, 0, 2), icon(cx, 0, 1, 2));
            cx.simulate_mouse_down(first, MouseButton::Left, none);
            if moved {
                cx.simulate_mouse_move(second, Some(MouseButton::Left), none);
            }
            if wheel {
                cx.simulate_event(ScrollEvent { position: second, delta: gpui::ScrollDelta::Lines(point(0.0, -1.0)), ..Default::default() });
                assert_eq!(host.0.borrow().iter().any(|e| matches!(e, InputEvent::Scrolled(_))), scrolls);
            }
            if redrawn {
                host.1.borrow_mut().remove(0);
                cx.update(|window, _| window.refresh());
                cx.run_until_parked();
            }
            assert_eq!(shared.drag.get().map(|d| d.phase), Some(Phase::GivenUp), "{moved} {wheel} {redrawn}");
            cx.simulate_mouse_up(second, MouseButton::Left, none);
            assert_eq!(host.0.borrow().last(), Some(&InputEvent::LeftUp { line: None, pin: None }));
            assert_eq!(shared.drag.get(), None);
        }
    }

    /// The wheel turned where the button went down and nothing scrolls: let go there, it is a click still; moved to
    /// another icon after it, told or not, or turned there too, it is neither a click nor a drag.
    #[gpui::test]
    fn the_wheel_before_a_drag_leaves_a_click(cx: &mut TestAppContext) {
        let none = Modifiers::none();
        for (moved, turned, away) in [(false, false, false), (true, false, true), (false, false, true), (false, true, false)] {
            let row = Line::Pins { from: 0, across: 2, icons: ["a", "b"].map(pin).to_vec(), first: true, last: true };
            let host = Rc::new(StepHost(RefCell::new(Vec::new()), RefCell::new(vec![row]), Cell::new(true), Cell::default()));
            let (shared, _view, window) = window(cx, host.clone());
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            let (first, second) = (icon(cx, 0, 0, 2), icon(cx, 0, 1, 2));
            cx.simulate_mouse_down(first, MouseButton::Left, none);
            for position in [first, if turned { second } else { first }] {
                cx.simulate_event(ScrollEvent { position, delta: gpui::ScrollDelta::Lines(point(0.0, -1.0)), ..Default::default() });
            }
            if moved {
                cx.simulate_mouse_move(second, Some(MouseButton::Left), none);
            }
            cx.simulate_mouse_up(if away { second } else { first }, MouseButton::Left, none);
            let up = if away || turned { InputEvent::LeftUp { line: None, pin: None } } else { InputEvent::LeftUp { line: Some(0), pin: Some("a".into()) } };
            assert_eq!(host.0.borrow().last(), Some(&up), "{moved} {turned} {away}");
            assert_eq!(shared.drag.get(), None);
        }
    }

    /// The right button over another icon while the left one drags opens no menu, where no move was told too, and the
    /// drag goes on; pressed there and let go where the left one went down it opens none either. All of it there, it does.
    #[gpui::test]
    fn the_right_button_is_nothing_in_a_drag(cx: &mut TestAppContext) {
        let none = Modifiers::none();
        for (wheel, away, back) in [(false, true, false), (true, true, false), (false, true, true), (false, false, false)] {
            let row = Line::Pins { from: 0, across: 2, icons: ["a", "b"].map(pin).to_vec(), first: true, last: true };
            let host = Rc::new(StepHost(RefCell::new(Vec::new()), RefCell::new(vec![row]), Cell::new(true), Cell::default()));
            let (_shared, _view, window) = window(cx, host.clone());
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            let (first, second) = (icon(cx, 0, 0, 2), icon(cx, 0, 1, 2));
            let at = if away { second } else { first };
            let up = if back { first } else { at };
            cx.simulate_mouse_down(first, MouseButton::Left, none);
            if wheel {
                cx.simulate_event(ScrollEvent { position: first, delta: gpui::ScrollDelta::Lines(point(0.0, -1.0)), ..Default::default() });
            }
            cx.simulate_mouse_down(at, MouseButton::Right, none);
            cx.simulate_mouse_up(up, MouseButton::Right, none);
            assert_eq!(host.0.borrow().iter().any(|e| matches!(e, InputEvent::RightUp { .. })), !away, "{wheel} {back}");
            cx.simulate_mouse_up(up, MouseButton::Left, none);
            assert_eq!(host.0.borrow().iter().any(|e| matches!(e, InputEvent::PinDragged { .. })), away && !wheel && !back);
            assert_eq!(host.0.borrow().iter().any(|e| matches!(e, InputEvent::LeftUp { pin: Some(_), .. })), !away, "{wheel} {back}");
        }
    }

    /// Nor does it where the left button is let go first, whichever of the two went down first. The next right click opens
    /// one again.
    #[gpui::test]
    fn the_right_button_let_go_after_a_drag_is_nothing(cx: &mut TestAppContext) {
        let none = Modifiers::none();
        for right_first in [false, true] {
            let row = Line::Pins { from: 0, across: 2, icons: ["a", "b"].map(pin).to_vec(), first: true, last: true };
            let host = Rc::new(StepHost(RefCell::new(Vec::new()), RefCell::new(vec![row]), Cell::new(true), Cell::default()));
            let (_shared, _view, window) = window(cx, host.clone());
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            let (first, second) = (icon(cx, 0, 0, 2), icon(cx, 0, 1, 2));
            let menus = || host.0.borrow().iter().filter(|e| matches!(e, InputEvent::RightUp { .. })).count();
            if right_first {
                cx.simulate_mouse_down(first, MouseButton::Right, none);
            }
            cx.simulate_mouse_down(first, MouseButton::Left, none);
            cx.simulate_mouse_move(second, Some(MouseButton::Left), none);
            if !right_first {
                cx.simulate_mouse_down(second, MouseButton::Right, none);
            }
            cx.simulate_mouse_up(second, MouseButton::Left, none);
            cx.simulate_mouse_up(second, MouseButton::Right, none);
            assert_eq!(menus(), 0, "{right_first}");
            cx.simulate_mouse_down(second, MouseButton::Right, none);
            cx.simulate_mouse_up(second, MouseButton::Right, none);
            assert_eq!(menus(), 1, "{right_first}");
        }
    }

    /// A press in the input box that ends over a line is told as a press on no line and a release on that line: the
    /// host opens nothing for it.
    #[gpui::test]
    fn a_drag_from_the_box_onto_a_line_is_told_as_it_went(cx: &mut TestAppContext) {
        let host = Rc::new(StepHost(RefCell::default(), RefCell::default(), Cell::default(), Cell::default()));
        let (_shared, _view, window) = window(cx, host.clone());
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        cx.simulate_mouse_down(point(px(300.0), px(INPUT_HEIGHT / 2.0)), MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_up(point(px(300.0), px(INPUT_HEIGHT + 1.5 * LINE_HEIGHT)), MouseButton::Left, gpui::Modifiers::none());
        assert_eq!(*host.0.borrow(), [InputEvent::LeftDown { line: None, pin: None, double: false }, InputEvent::LeftUp { line: Some(1), pin: None }]);
    }

    /// A press on a result line or in the room below the lines stays a click until it moves past the drag threshold;
    /// then the window moves from the pointer and letting go opens nothing. A small move before the threshold is a
    /// click on the line it started on still.
    #[gpui::test]
    fn dragging_the_lines_moves_the_window(cx: &mut TestAppContext) {
        let none = gpui::Modifiers::none();
        let host = Rc::new(StepHost(RefCell::default(), RefCell::default(), Cell::default(), Cell::default()));
        let (_shared, _view, window) = window(cx, host.clone());
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        let line = point(px(200.0), px(INPUT_HEIGHT + 1.5 * LINE_HEIGHT));
        cx.simulate_mouse_down(line, MouseButton::Left, none);
        cx.simulate_mouse_move(line + point(px(DRAG_FROM - 1.0), px(0.0)), Some(MouseButton::Left), none);
        cx.simulate_mouse_up(line + point(px(DRAG_FROM - 1.0), px(0.0)), MouseButton::Left, none);
        assert_eq!(*host.0.borrow(), [InputEvent::LeftDown { line: Some(1), pin: None, double: false }, InputEvent::LeftUp { line: Some(1), pin: None }], "a short move is still a click");

        host.0.borrow_mut().clear();
        cx.simulate_mouse_down(line, MouseButton::Left, none);
        cx.simulate_mouse_move(line + point(px(DRAG_FROM), px(0.0)), Some(MouseButton::Left), none);
        cx.simulate_mouse_move(line + point(px(DRAG_FROM * 3.0), px(0.0)), Some(MouseButton::Left), none);
        cx.simulate_mouse_up(line + point(px(DRAG_FROM * 3.0), px(0.0)), MouseButton::Left, none);
        assert_eq!(*host.0.borrow(), [InputEvent::LeftDown { line: Some(1), pin: None, double: false }, InputEvent::WindowDrag, InputEvent::LeftUp { line: None, pin: None }], "one drag for the press");

        host.0.borrow_mut().clear();
        let room = point(px(200.0), px(INPUT_HEIGHT + 4.0 * LINE_HEIGHT));
        cx.simulate_mouse_down(room, MouseButton::Left, none);
        cx.simulate_mouse_move(room + point(px(0.0), px(DRAG_FROM)), Some(MouseButton::Left), none);
        cx.simulate_mouse_up(room + point(px(0.0), px(DRAG_FROM)), MouseButton::Left, none);
        assert_eq!(*host.0.borrow(), [InputEvent::LeftDown { line: None, pin: None, double: false }, InputEvent::WindowDrag, InputEvent::LeftUp { line: None, pin: None }], "the room below the lines moves it too");
    }

    /// A press on a confirm step's choice or in a plug-in panel stays that press even when the pointer moves: it is
    /// no window drag.
    #[gpui::test]
    fn a_confirm_step_and_a_panel_do_not_start_a_window_drag(cx: &mut TestAppContext) {
        let none = gpui::Modifiers::none();
        let host = Rc::new(StepHost(RefCell::default(), RefCell::default(), Cell::default(), Cell::new(true)));
        let (_shared, _view, window) = window(cx, host.clone());
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        let choice = point(px(200.0), px(INPUT_HEIGHT + 1.5 * LINE_HEIGHT));
        cx.simulate_mouse_down(choice, MouseButton::Left, none);
        cx.simulate_mouse_move(choice + point(px(DRAG_FROM * 2.0), px(0.0)), Some(MouseButton::Left), none);
        cx.simulate_mouse_up(choice + point(px(DRAG_FROM * 2.0), px(0.0)), MouseButton::Left, none);
        assert_eq!(*host.0.borrow(), [InputEvent::LeftDown { line: Some(1), pin: None, double: false }, InputEvent::LeftUp { line: Some(1), pin: None }]);
    }

    /// Letting go of another button while the left one is held and may drag the window does not end that drag.
    #[gpui::test]
    fn another_buttons_release_keeps_the_line_pull(cx: &mut TestAppContext) {
        let none = gpui::Modifiers::none();
        let host = Rc::new(StepHost(RefCell::default(), RefCell::default(), Cell::default(), Cell::default()));
        let (_shared, _view, window) = window(cx, host.clone());
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        let line = point(px(200.0), px(INPUT_HEIGHT + 1.5 * LINE_HEIGHT));
        cx.simulate_mouse_down(line, MouseButton::Left, none);
        cx.simulate_mouse_down(line, MouseButton::Right, none);
        cx.simulate_mouse_up(line, MouseButton::Right, none);
        cx.simulate_mouse_move(line + point(px(DRAG_FROM), px(0.0)), Some(MouseButton::Left), none);
        cx.simulate_mouse_up(line + point(px(DRAG_FROM), px(0.0)), MouseButton::Left, none);
        assert!(host.0.borrow().contains(&InputEvent::WindowDrag), "{:?}", *host.0.borrow());
    }

    use crate::plugin_panel::{PanelEvent, PanelScene, BUTTON_HEIGHT};
    use ft_plugin_core::protocol::PictureId;
    use ft_plugin_core::ui::{self as pui, Kind, ListRow, Node, RowButton, TextStyle, Tree};
    use gpui::{FileDropEvent, ExternalPaths, Modifiers};
    use std::path::PathBuf;

    /// A host with a plug-in panel open: the tree it shows, swapped by the test as a plug-in would, and what the
    /// window told it.
    struct PanelHost {
        tree: RefCell<Option<Rc<Tree>>>,
        pictures: RefCell<Vec<(pui::Picture, Picture)>>,
        gauges: RefCell<Vec<Gauge>>,
        stickers: RefCell<Option<Stickers>>,
        /// A confirm step shows over the panel.
        covered: Cell<bool>,
        /// There is no room for the plug-in's own window.
        no_room: Cell<bool>,
        travel: Cell<Option<Travel>>,
        /// How high the tree before it stood.
        least: Cell<f32>,
        /// The room of a large panel.
        room: Cell<Option<f32>>,
        lines: Cell<bool>,
        events: RefCell<Vec<InputEvent>>,
    }

    impl PanelHost {
        fn open(tree: Tree) -> Rc<PanelHost> {
            Rc::new(PanelHost { tree: RefCell::new(Some(Rc::new(tree))), pictures: RefCell::default(), gauges: RefCell::default(), stickers: RefCell::default(), covered: Cell::new(false), no_room: Cell::new(false), travel: Cell::new(None), least: Cell::new(0.0), room: Cell::new(None), lines: Cell::new(false), events: RefCell::new(Vec::new()) })
        }

        /// The panel's events told since the last call.
        fn told(&self) -> Vec<PanelEvent> {
            std::mem::take(&mut *self.events.borrow_mut()).into_iter().filter_map(|e| if let InputEvent::Panel(p) = e { Some(p) } else { None }).collect()
        }

        fn keys(&self) -> Vec<Key> {
            std::mem::take(&mut *self.events.borrow_mut()).into_iter().filter_map(|e| if let InputEvent::Key { key, .. } = e { Some(key) } else { None }).collect()
        }
    }

    impl InputHost for PanelHost {
        fn scene(&self, _: i32, _: i32, _: f32) -> Scene {
            let covered = self.covered.get();
            let tree = self.tree.borrow().clone().filter(|_| !covered);
            Scene {
                takes_lines: self.lines.get(),
                lines: vec![Line::Status("no panel".into())],
                extent: Extent::default(),
                chip: tree.as_ref().map(|_| "扩展".to_string()),
                chip_close: tree.is_some(),
                question: None,
                confirm: false,
                preview: None,
                info: None,
                hint: None,
                pins_stamp: 0,
                gauges: self.gauges.borrow().clone(),
                stickers: self.stickers.borrow().clone(),
                still: false,
                shown: Shown::default(),
                covered,
                panel: tree.map(|tree| PanelScene { tree, pictures: self.pictures.borrow().clone(), notice: None, wide: 860.0, room: self.room.get(), least: self.least.get() }),
                pin_look: PinLook::default(),
                footer: Footer { plugin: Some(("扩展".into(), None)), back: true, ..Footer::default() },
                travel: self.travel.get(),
                fresh: None,
            }
        }

        fn event(&self, event: InputEvent) {
            self.events.borrow_mut().push(event);
        }

        fn window_stands(&self) -> bool {
            !self.no_room.get()
        }

        fn clipboard_offers_files(&self) -> bool {
            false
        }

        fn logo(&self, _: u32) -> Option<Picture> {
            None
        }
    }

    fn node(id: &str, kind: Kind) -> Node {
        Node { id: id.into(), kind }
    }

    fn row(id: &str, title: &str, buttons: &[&str]) -> ListRow {
        ListRow {
            id: id.into(),
            icon: None,
            title: title.into(),
            subtitle: "sub".into(),
            right: "1 KB".into(),
            buttons: buttons.iter().map(|b| RowButton { id: (*b).into(), label: (*b).into() }).collect(),
        }
    }

    fn slider(id: &str, value: i32, enabled: bool) -> Node {
        node(id, Kind::Slider { value, min: 0, max: 100, step: 1, shown: true, unit: "%".into(), enabled, sounds: None, muted: false })
    }

    /// One of every component: the panel of the tests.
    fn every_kind(go_label: &str, field_value: &str, multiple: bool) -> Tree {
        Tree {
            root: node(
                "root",
                Kind::Column {
                    children: vec![
                        node("title", Kind::Text { text: "标题".into(), style: TextStyle::Title }),
                        node(
                            "bar",
                            Kind::Row {
                                children: vec![
                                    node("name", Kind::TextField { value: field_value.into(), placeholder: "名称".into(), masked: false }),
                                    node("go", Kind::Button { label: go_label.into(), enabled: true, strong: false }),
                                    node("off", Kind::Button { label: "停用".into(), enabled: false, strong: false }),
                                ],
                            },
                        ),
                        node("drop", Kind::DropZone { label: "拖图片到这里".into(), accept: vec!["png".into(), "jpg".into()], multiple, slim: false }),
                        node("files", Kind::List { rows: vec![row("f1", "a.png", &["remove", "open"]), row("f2", "b.png", &["remove"]), row("f3", "c.png", &[])] }),
                        node("p", Kind::Progress { value: Some(0.5) }),
                        node("busy", Kind::Progress { value: None }),
                        // Off, so that the list stays the last control.
                        slider("slide", 40, false),
                        node("pic", Kind::Picture { picture: pui::Picture::Sent { picture: PictureId(7) }, caption: "预览".into(), large: false, spots: vec![] }),
                        node("sep", Kind::Divider),
                        node("hint", Kind::Text { text: "一行\n两行".into(), style: TextStyle::Hint }),
                    ],
                },
            ),
        }
    }

    /// The window with the panel drawn once.
    fn panel_window(cx: &mut TestAppContext, host: Rc<PanelHost>) -> (Rc<Shared>, Entity<InputWindow>, gpui::AnyWindowHandle) {
        let (shared, view, window) = window(cx, host);
        // A key draws the frame the panel's boxes are read from; the letter goes into the box and is taken out.
        cx.simulate_keystrokes(window, "a backspace");
        (shared, view, window)
    }

    /// The host swapped the tree: the window draws it.
    fn redraw(cx: &mut TestAppContext, view: &Entity<InputWindow>, window: gpui::AnyWindowHandle) {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.update_window(window, |_, window, _| window.refresh()).expect("the window");
        cx.run_until_parked();
    }

    fn centre_of(cx: &mut TestAppContext, view: &Entity<InputWindow>, id: &str) -> gpui::Point<Pixels> {
        let b = view.read_with(cx, |v, _| v.panel.drawn(id)).unwrap_or_else(|| panic!("{id} was drawn"));
        assert!(b.size.width > px(0.0) && b.size.height > px(0.0), "{id} has a size: {b:?}");
        b.center()
    }

    fn focused_control(cx: &mut TestAppContext, view: &Entity<InputWindow>, window: gpui::AnyWindowHandle) -> Option<String> {
        cx.update_window(window, |_, window, cx| view.read(cx).panel.focused(window, cx)).expect("the window")
    }

    fn box_focused(cx: &mut TestAppContext, view: &Entity<InputWindow>, window: gpui::AnyWindowHandle) -> bool {
        cx.update_window(window, |_, window, cx| view.read(cx).field.read(cx).focus_handle(cx).is_focused(window)).expect("the window")
    }

    /// The options may be more lines than the panel has: the one an arrow goes to is brought into sight, and from one that was
    /// scrolled away the first key only brings it back.
    #[gpui::test]
    fn an_option_far_down_a_choice_comes_into_sight(cx: &mut TestAppContext) {
        let names: Vec<String> = (0..16).map(|i| i.to_string()).collect();
        let tree = |chosen: &str| {
            let options = names.iter().map(|id| RowButton { id: id.clone(), label: "很长的名字".repeat(12) }).collect();
            Rc::new(Tree { root: node("shape", Kind::Choice { label: "形状".into(), options, chosen: chosen.into(), enabled: true, arrows: false }) })
        };
        let host = PanelHost::open(Tree { root: tree("").root.clone() });
        let (_, view, window) = panel_window(cx, host.clone());
        gpui::VisualTestContext::from_window(window, cx).simulate_resize(gpui::size(px(500.0), px(260.0)));
        redraw(cx, &view, window);
        let place = |cx: &mut TestAppContext, id: &str| view.read_with(cx, |v, _| (v.panel.drawn(id).unwrap(), v.panel.view_bounds()));
        let (all, panel) = place(cx, "shape");
        assert!(all.size.height > panel.size.height, "{all:?} {panel:?}");
        host.told();
        cx.simulate_keystrokes(window, "tab");
        for name in &names {
            cx.simulate_keystrokes(window, "right");
            assert_eq!(host.told(), [PanelEvent::Component(pui::Event::Chosen { id: "shape".into(), option: name.clone() })]);
            *host.tree.borrow_mut() = Some(tree(name));
            redraw(cx, &view, window);
            let (option, panel) = place(cx, &format!("shape/{name}"));
            assert!(option.top() >= panel.top() - px(0.5) && option.bottom() <= panel.bottom() + px(0.5), "{name}: {option:?} {panel:?}");
        }
        view.read_with(cx, |v, _| v.panel.set_scroll_offset(point(px(0.0), px(0.0))));
        redraw(cx, &view, window);
        cx.simulate_keystrokes(window, "left");
        assert_eq!(host.told(), []);
        cx.simulate_keystrokes(window, "left");
        assert_eq!(host.told().len(), 1);
    }

    /// A gallery with none chosen shows the focus on all of it, and a slim zone keeps its label in its one line.
    #[gpui::test]
    fn a_gallery_with_none_chosen_shows_the_focus_and_a_slim_zone_is_one_line(cx: &mut TestAppContext) {
        let tree = |chosen: &str| {
            let zone = node("zone", Kind::DropZone { label: format!("一\n二\n{}", "很长".repeat(80)), accept: vec![], multiple: true, slim: true });
            Tree { root: node("root", Kind::Column { children: vec![gallery("g", &["1", "2"], 2, chosen), zone] }) }
        };
        let host = PanelHost::open(tree(""));
        let (_, view, window) = panel_window(cx, host.clone());
        let drawn = |cx: &mut TestAppContext, id: &str| view.read_with(cx, |v, _| v.panel.drawn(id));
        let (zone, label) = (drawn(cx, "zone").unwrap(), drawn(cx, "zone/label").unwrap());
        assert!(label.top() >= zone.top() && label.bottom() <= zone.bottom() && label.left() >= zone.left() && label.right() <= zone.right(), "{label:?} {zone:?}");
        // A place stays recorded once drawn, so the one with a tile chosen comes first.
        *host.tree.borrow_mut() = Some(Rc::new(tree("1")));
        cx.simulate_keystrokes(window, "tab");
        redraw(cx, &view, window);
        assert_eq!((focused_control(cx, &view, window).as_deref(), drawn(cx, "g/ring")), (Some("g"), None), "the chosen tile shows it");
        *host.tree.borrow_mut() = Some(Rc::new(tree("")));
        redraw(cx, &view, window);
        assert_eq!(drawn(cx, "g/1/picture").map(|p| p.size.height), Some(px(crate::plugin_panel::TILE_PICTURE)), "with a line under it");
        assert_eq!(drawn(cx, "g/ring").map(|r| r.size.width), drawn(cx, "g").map(|g| g.size.width - px(4.0)));
    }

    /// Every kind of component is drawn with a size, and a click on a button, a row or a row button is told with
    /// the ids the plug-in gave; a disabled button tells nothing.
    #[gpui::test]
    fn every_component_is_drawn_and_a_click_names_its_ids(cx: &mut TestAppContext) {
        let host = PanelHost::open(every_kind("开始", "", true));
        let (_shared, view, window) = panel_window(cx, host.clone());
        for id in ["title", "bar", "name", "go", "off", "drop", "files", "p", "busy", "slide", "slide/track", "pic", "sep", "hint", "files/f1", "files/f1/remove", "files/f1/open", "files/f2"] {
            centre_of(cx, &view, id);
        }
        let title = centre_of(cx, &view, "title");
        let go = centre_of(cx, &view, "go");
        assert!(go.y > title.y && go.y < title.y + px(2.0 * BUTTON_HEIGHT), "the row is under the title: {title:?} {go:?}");
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        host.told();
        cx.simulate_click(go, Modifiers::none());
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::Clicked { id: "go".into() })]);
        let off = view.read_with(cx, |v, _| v.panel.drawn("off")).unwrap().center();
        cx.simulate_click(off, Modifiers::none());
        assert_eq!(host.told(), [], "a disabled button");
        let f2 = view.read_with(cx, |v, _| v.panel.drawn("files/f2")).unwrap();
        cx.simulate_click(point(f2.origin.x + px(40.0), f2.center().y), Modifiers::none());
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::RowClicked { list: "files".into(), row: "f2".into() })]);
        let remove = view.read_with(cx, |v, _| v.panel.drawn("files/f1/remove")).unwrap().center();
        cx.simulate_click(remove, Modifiers::none());
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::RowButton { list: "files".into(), row: "f1".into(), button: "remove".into() })], "the button, not the row too");
        assert_eq!(view.read_with(cx, |v, _| v.panel.selected_row("files")), Some("f1".into()), "the click selected its row");
    }

    fn choice(id: &str, options: &[&str], chosen: &str, enabled: bool) -> Node {
        node(id, Kind::Choice { label: "形状".into(), options: options.iter().map(|o| RowButton { id: (*o).into(), label: (*o).into() }).collect(), chosen: chosen.into(), enabled, arrows: false })
    }

    fn gallery(id: &str, tiles: &[&str], columns: u8, chosen: &str) -> Node {
        let tile = |t: &&str| pui::Tile { id: (*t).into(), picture: None, label: (*t).into(), state: pui::TileState::Ready };
        node(id, Kind::Gallery { tiles: tiles.iter().map(tile).collect(), columns, chosen: chosen.into() })
    }

    /// A press on an option or a tile tells it; the arrows tell the one beside what the tree has as chosen, Up and Down leave
    /// a choice at once and a gallery at its edge; the option chosen already and a choice that is off tell nothing.
    #[gpui::test]
    fn options_and_tiles_are_chosen_by_a_press_and_by_the_arrows(cx: &mut TestAppContext) {
        let tree = |option: &str, tile: &str| Tree {
            root: node("root", Kind::Column { children: vec![choice("shape", &["a", "b", "c"], option, true), choice("off", &["x", "y"], "x", false), gallery("pictures", &["1", "2", "3", "4", "5"], 3, tile)] }),
        };
        let host = PanelHost::open(tree("a", "2"));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let place = |id: &str, cx: &mut TestAppContext| centre_of(cx, &view, id);
        let (a, b, off, five) = (place("shape/a", cx), place("shape/b", cx), place("off/y", cx), place("pictures/5", cx));
        assert!(place("pictures/4", cx).y > place("pictures/3", cx).y, "three side by side");
        let chosen = |option: &str| PanelEvent::Component(pui::Event::Chosen { id: "shape".into(), option: option.into() });
        let tile = |tile: &str| PanelEvent::Component(pui::Event::TileClicked { id: "pictures".into(), tile: tile.into() });
        host.told();
        {
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            for at in [b, a, off, five] {
                cx.simulate_click(at, Modifiers::none());
            }
        }
        assert_eq!(host.told(), [chosen("b"), tile("5")]);
        assert_eq!(focused_control(cx, &view, window).as_deref(), Some("pictures"));

        cx.simulate_keystrokes(window, "right down left enter");
        assert_eq!(host.told(), [tile("3"), tile("5"), tile("1"), tile("2")], "from the tile the tree says, each time");
        cx.simulate_keystrokes(window, "up");
        assert_eq!((host.told(), focused_control(cx, &view, window).as_deref()), (vec![], Some("shape")), "past the first row, and past the choice that is off");
        cx.simulate_keystrokes(window, "right left");
        assert_eq!(host.told(), [chosen("b")], "none before the first");

        *host.tree.borrow_mut() = Some(Rc::new(tree("c", "5")));
        redraw(cx, &view, window);
        cx.simulate_keystrokes(window, "right left down");
        assert_eq!((host.told(), focused_control(cx, &view, window).as_deref()), (vec![chosen("b")], Some("pictures")));
        cx.simulate_keystrokes(window, "right down");
        assert_eq!(host.told(), []);
        assert!(box_focused(cx, &view, window), "past the last row is the box again");
    }

    /// A choice that asks for the arrows has them from the box while the caret is at the end of the text: one option for each
    /// press. Anywhere else in the text they are the caret's.
    #[gpui::test]
    fn a_choice_takes_the_arrows_of_the_box_where_the_caret_has_no_use_for_them(cx: &mut TestAppContext) {
        let tree = |chosen: &str, enabled: bool, arrows: bool| {
            let mut who = choice("who", &["a", "b", "c"], chosen, enabled);
            if let Kind::Choice { arrows: its, .. } = &mut who.kind {
                *its = arrows;
            }
            Tree { root: node("root", Kind::Column { children: vec![choice("other", &["x", "y"], "x", true), who, slider("s", 5, true)] }) }
        };
        let host = PanelHost::open(tree("b", true, true));
        let (shared, view, window) = panel_window(cx, host.clone());
        let chosen = |option: &str| PanelEvent::Component(pui::Event::Chosen { id: "who".into(), option: option.into() });
        let slid = |value| PanelEvent::Component(pui::Event::Slid { id: "s".into(), value, done: true });
        let show = |cx: &mut TestAppContext, tree| {
            *host.tree.borrow_mut() = Some(Rc::new(tree));
            redraw(cx, &view, window);
            host.told();
        };
        cx.simulate_keystrokes(window, "right left");
        assert_eq!(host.told(), [chosen("c"), chosen("a")], "with nothing typed, before the slider");
        set_text(cx, &shared, &view, window, "xy");
        host.told();
        cx.simulate_keystrokes(window, "left right");
        assert_eq!(host.told(), [chosen("a"), chosen("c")], "after what was typed");
        assert!(box_focused(cx, &view, window) && view.read_with(cx, |v, cx| v.field.read(cx).at_end()));
        // Held on it is one press, and does not go into the text either, though the choice is off by then.
        let hold = |cx: &mut TestAppContext| {
            let held = KeyDownEvent { keystroke: gpui::Keystroke::parse("left").unwrap(), is_held: true, prefer_character_input: false };
            cx.update_window(window, |_, window, cx| window.dispatch_event(gpui::PlatformInput::KeyDown(held), cx)).unwrap();
        };
        cx.simulate_keystrokes(window, "left");
        assert_eq!(host.told(), [chosen("a")]);
        hold(cx);
        assert!(host.told().is_empty() && view.read_with(cx, |v, cx| v.field.read(cx).at_end()));
        show(cx, tree("a", false, true));
        hold(cx);
        assert!(host.told().is_empty() && view.read_with(cx, |v, cx| v.field.read(cx).at_end()));
        // Another press is the caret's then.
        cx.simulate_keystrokes(window, "left");
        assert!(view.read_with(cx, |v, cx| !v.field.read(cx).at_end()));
        cx.simulate_keystrokes(window, "end");
        // At the last option there is none beside it, and the caret stays.
        show(cx, tree("a", true, true));
        cx.simulate_keystrokes(window, "left");
        assert!(host.told().is_empty() && view.read_with(cx, |v, cx| v.field.read(cx).at_end()));

        cx.simulate_keystrokes(window, "home right");
        assert!(host.told().is_empty(), "in the text they are the caret's");
        assert!(view.read_with(cx, |v, cx| !v.field.read(cx).at_end()));
        cx.simulate_keystrokes(window, "right");
        assert!(host.told().is_empty() && view.read_with(cx, |v, cx| v.field.read(cx).at_end()));
        cx.simulate_keystrokes(window, "right shift-left");
        assert_eq!(host.told(), [chosen("b")], "Shift selects");
        cx.simulate_keystrokes(window, "right");
        assert!(host.told().is_empty(), "which leaves the selection");

        for (enabled, arrows) in [(false, true), (true, false)] {
            show(cx, tree("b", enabled, arrows));
            cx.simulate_keystrokes(window, "end left end");
            assert!(host.told().is_empty(), "off, or not asked for");
        }
        set_text(cx, &shared, &view, window, "");
        host.told();
        cx.simulate_keystrokes(window, "right");
        assert_eq!(host.told(), [slid(6)], "the slider's then, as before");
    }

    /// Enter takes only what is chosen and seen: with none chosen it tells nothing, and a chosen tile the wheel scrolled
    /// away is brought back first.
    #[gpui::test]
    fn enter_takes_no_tile_or_option_that_is_not_chosen_and_seen(cx: &mut TestAppContext) {
        let names: Vec<String> = (0..30).map(|i| i.to_string()).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let tree = |tile: &str| Tree { root: node("root", Kind::Column { children: vec![choice("shape", &["a", "b"], "", true), gallery("pictures", &names, 3, tile)] }) };
        let host = PanelHost::open(tree(""));
        let (_shared, view, window) = panel_window(cx, host.clone());
        cx.simulate_keystrokes(window, "tab enter");
        assert_eq!(focused_control(cx, &view, window).as_deref(), Some("shape"));
        cx.simulate_keystrokes(window, "tab enter");
        assert_eq!((host.told(), focused_control(cx, &view, window).as_deref()), (vec![], Some("pictures")));

        *host.tree.borrow_mut() = Some(Rc::new(tree("0")));
        view.read_with(cx, |v, _| v.panel.set_scroll_offset(point(px(0.0), px(-10_000.0))));
        redraw(cx, &view, window);
        cx.simulate_keystrokes(window, "enter");
        assert_eq!(host.told(), [], "only brought back");
        redraw(cx, &view, window);
        cx.simulate_keystrokes(window, "enter");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::TileClicked { id: "pictures".into(), tile: "0".into() })]);
    }

    /// A label and an option longer than the panel is wide are cut off, and the options stay where they can be pressed.
    #[gpui::test]
    fn a_choice_with_long_names_stays_in_the_panel(cx: &mut TestAppContext) {
        let long = "很长的名字".repeat(200);
        let option = |id: &str, label: &str| RowButton { id: id.into(), label: label.into() };
        let shape = |label: &str| Kind::Choice { label: label.into(), options: vec![option("a", "短"), option("b", &long)], chosen: "a".into(), enabled: true, arrows: false };
        let host = PanelHost::open(Tree { root: node("root", Kind::Column { children: vec![node("one", shape(&long)), node("row", Kind::Row { children: vec![node("two", shape(&long))] })] }) });
        let (_shared, view, window) = panel_window(cx, host.clone());
        let whole = view.read_with(cx, |v, _| v.panel.drawn("root")).unwrap();
        host.told();
        for id in ["one", "two"] {
            for part in ["a", "b"] {
                let b = view.read_with(cx, |v, _| v.panel.drawn(&format!("{id}/{part}"))).unwrap();
                assert!(b.left() >= whole.left() && b.right() <= whole.right() && b.size.width > px(16.0), "{id}/{part}: {b:?} in {whole:?}");
            }
            let at = centre_of(cx, &view, &format!("{id}/b"));
            gpui::VisualTestContext::from_window(window, cx).simulate_click(at, Modifiers::none());
            assert_eq!(host.told(), [PanelEvent::Component(pui::Event::Chosen { id: id.into(), option: "b".into() })]);
        }
    }

    /// The cards are of one height, side by side. A button on one is pressed with the pointer, and with Tab and Enter; one that
    /// is not enabled is passed over.
    #[gpui::test]
    fn the_buttons_of_dials_are_pressed(cx: &mut TestAppContext) {
        use ft_plugin_core::protocol::{Glow, GlowLook, Level, Ring};
        let glow = |step, look| Some(Glow { step, left: 24, of: 72, look });
        let button = |id: &str, enabled, glow| pui::DialButton { id: id.into(), label: "用".into(), enabled, strong: false, glow };
        let dial = |id: &str, buttons| pui::Dial { id: id.into(), rings: vec![Ring { value: 40, level: Level::Warning, mark: Some(60) }], title: "x".into(), value: "40".into(), buttons, ..pui::Dial::default() };
        let tree = |n: usize| {
            let dials = [dial("a", vec![button("use", true, glow(3, GlowLook::Stripes))]), dial("b", vec![button("use", false, glow(2, GlowLook::Dust))]), dial("c", vec![button("no", true, glow(1, GlowLook::Fuse)), button("use", true, None)])];
            Tree { root: node("d", Kind::Dials { dials: dials[..n].to_vec(), rest: vec![], stays: false }) }
        };
        let press = |dial: &str, button: &str| PanelEvent::Component(pui::Event::RowButton { list: "d".into(), row: dial.into(), button: button.into() });
        let host = PanelHost::open(tree(3));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let drawn = |id: &str, cx: &mut TestAppContext| view.read_with(cx, |v, _| v.panel.drawn(id)).unwrap();
        let [a, b, c] = ["d/a", "d/b", "d/c"].map(|id| drawn(id, cx));
        assert!(a.right() < b.left() && b.right() < c.left() && a.size == b.size && b.size == c.size, "{a:?} {b:?} {c:?}");
        assert!(drawn("d/c/use", cx).bottom() < c.bottom(), "all of it is on its card");
        for (key, wanted) in [("d/a/use", vec![press("a", "use")]), ("d/b/use", vec![]), ("d/c/no", vec![press("c", "no")])] {
            let at = drawn(key, cx).center();
            gpui::VisualTestContext::from_window(window, cx).simulate_click(at, Modifiers::none());
            assert_eq!(host.told(), wanted, "{key}");
        }
        assert_eq!(focused_control(cx, &view, window).as_deref(), Some("d/c/no"));
        cx.simulate_keystrokes(window, "tab enter");
        assert_eq!(host.told(), [press("c", "use")]);
        cx.simulate_keystrokes(window, "tab tab enter");
        assert_eq!(host.told(), [press("a", "use")], "round again, past the box");

        // Two lie: their buttons are beside each other.
        *host.tree.borrow_mut() = Some(Rc::new(tree(2)));
        cx.update_window(window, |_, window, _| window.refresh()).unwrap();
        cx.run_until_parked();
        let (a, b) = (drawn("d/a", cx), drawn("d/b", cx));
        assert!(a.size == b.size && a.size.width > a.size.height, "{a:?}");
    }

    /// Small cards stand under the others, four side by side, and each is pressed with the pointer, and with Tab and Enter.
    #[gpui::test]
    fn small_dials_are_pressed(cx: &mut TestAppContext) {
        use ft_plugin_core::protocol::{Level, Ring};
        let dial = |id: &str| pui::Dial { id: id.into(), rings: vec![Ring { value: 40, ..Ring::default() }], title: "很长的名字".repeat(4), value: "40".into(), unit: "%".into(), note: "9 小时后重置，还剩很多".into(), halo: Some(Level::Info), ..pui::Dial::default() };
        let of = |ids: &[&str]| ids.iter().map(|id| dial(id)).collect::<Vec<_>>();
        let host = PanelHost::open(Tree { root: node("d", Kind::Dials { dials: of(&["a", "b", "c"]), rest: of(&["p", "q", "r", "s", "t"]), stays: false }) });
        let (_shared, view, window) = panel_window(cx, host.clone());
        let drawn = |id: &str, cx: &mut TestAppContext| view.read_with(cx, |v, _| v.panel.drawn(id)).unwrap();
        let [a, p, s, t] = ["d/a", "d/p", "d/s", "d/t"].map(|id| drawn(id, cx));
        assert!(a.bottom() < p.top() && p.top() == s.top() && p.right() < s.left() && t.top() > p.bottom() && t.left() == p.left(), "{a:?} {p:?} {s:?} {t:?}");
        let press = |row: &str| PanelEvent::Component(pui::Event::RowClicked { list: "d".into(), row: row.into() });
        gpui::VisualTestContext::from_window(window, cx).simulate_click(s.center(), Modifiers::none());
        assert_eq!(host.told(), [press("s")]);
        cx.simulate_keystrokes(window, "tab enter");
        assert_eq!(host.told(), [press("t")]);
        gpui::VisualTestContext::from_window(window, cx).simulate_click(a.center(), Modifiers::none());
        assert_eq!(host.told(), [], "a large one is no button");
    }

    /// A switch is pressed with the pointer and the box keeps the focus. The arrows of the empty box go from one to the next, which
    /// the plug-in is told, and Tab stops at each and at each of its choices.
    #[gpui::test]
    fn switches_are_pressed_and_gone_through(cx: &mut TestAppContext) {
        let choice = |id: &str| pui::SwitchChoice { id: id.into(), label: "很长的名字".repeat(4), on: id == "60" };
        let plain = |id: &str| pui::Switch { id: id.into(), title: "很长的名字".repeat(8), note: "x".into(), ..pui::Switch::default() };
        let large = pui::Switch { value: "42".into(), unit: "分钟".into(), on: true, left: Some(70), choices: vec![choice("30"), choice("60")], ..plain("awake") };
        let tree = |at: &str| {
            let all = node("s", Kind::Switches { switches: vec![large.clone(), plain("dark"), pui::Switch { enabled: false, ..plain("mic") }], at: at.into(), hint: "输入 45".into() });
            let go = pui::Action { id: "go".into(), label: "x".into(), shortcut: String::new(), enabled: true, danger: false };
            Tree { root: node("root", Kind::Column { children: vec![all, node("do", Kind::Actions { actions: vec![go] })] }) }
        };
        let host = PanelHost::open(tree(""));
        let (shared, view, window) = panel_window(cx, host.clone());
        assert_eq!(view.read_with(cx, |v, cx| v.field.read(cx).placeholder().to_string()), "输入 45");
        let drawn = |id: &str, cx: &mut TestAppContext| view.read_with(cx, |v, _| v.panel.drawn(id)).unwrap();
        let [all, awake, half, hour, dark, mic] = ["s", "s/awake", "s/awake/30", "s/awake/60", "s/dark", "s/mic"].map(|id| drawn(id, cx));
        assert!(awake.right() < dark.left() && dark.bottom() < mic.top() && dark.size == mic.size && dark.right() <= all.right(), "{awake:?} {dark:?} {mic:?} in {all:?}");
        assert!(awake.center().y < half.top() && half.bottom() < awake.bottom() && half.right() < hour.left() && hour.right() < awake.right() && (half.size.width - hour.size.width).abs() < px(1.0), "{awake:?} {half:?} {hour:?}");
        let card = |row: &str| PanelEvent::Component(pui::Event::RowClicked { list: "s".into(), row: row.into() });
        let set = |button: &str| PanelEvent::Component(pui::Event::RowButton { list: "s".into(), row: "awake".into(), button: button.into() });
        let between = gpui::point((half.right() + hour.left()) / 2.0, half.center().y);
        let under = gpui::point(half.center().x, awake.bottom() - px(4.0));
        for (at, wanted) in [(awake.center(), vec![card("awake")]), (between, vec![card("awake")]), (under, vec![card("awake")]), (half.center(), vec![set("30")]), (dark.center(), vec![card("dark")]), (mic.center(), vec![])] {
            gpui::VisualTestContext::from_window(window, cx).simulate_click(at, Modifiers::none());
            assert_eq!(host.told(), wanted);
            assert_eq!(focused_control(cx, &view, window), None, "the box keeps the focus");
        }
        let goes = |to: &str| PanelEvent::Component(pui::Event::Chosen { id: "s".into(), option: to.into() });
        cx.simulate_keystrokes(window, "right");
        assert_eq!(host.told(), [goes("awake")], "none was marked");
        *host.tree.borrow_mut() = Some(Rc::new(tree("awake")));
        redraw(cx, &view, window);
        cx.simulate_keystrokes(window, "right left down");
        assert_eq!(host.told(), [goes("dark")], "nothing is left of it or under it");
        // What was typed goes once it was for something, by Enter or a press.
        let enter = PanelEvent::Component(pui::Event::Acted { id: "do".into(), action: "go".into() });
        for (what, wanted) in [(None, enter), (Some(dark), card("dark"))] {
            cx.simulate_keystrokes(window, "4 5");
            redraw(cx, &view, window);
            assert_eq!(shared.text.borrow().as_str(), "45");
            match what {
                None => cx.simulate_keystrokes(window, "enter"),
                Some(at) => gpui::VisualTestContext::from_window(window, cx).simulate_click(at.center(), Modifiers::none()),
            }
            redraw(cx, &view, window);
            assert_eq!((host.told(), shared.text.borrow().as_str()), (vec![wanted], ""));
        }
        // Also where the plug-in shows something else by then. What an input method has begun meanwhile is not lost, and while it
        // has, the text waits: taken back, the text goes.
        let field = view.read_with(cx, |v, _| v.field.clone());
        let compose = |text: &str, cx: &mut TestAppContext| {
            cx.update_window(window, |_, window, cx| field.update(cx, |f, cx| gpui::EntityInputHandler::replace_and_mark_text_in_range(f, None, text, None, window, cx))).expect("the window");
        };
        let press = |cx: &mut TestAppContext| gpui::VisualTestContext::from_window(window, cx).simulate_click(dark.center(), Modifiers::none());
        cx.simulate_keystrokes(window, "4 5");
        press(cx);
        *host.tree.borrow_mut() = Some(Rc::new(Tree { root: node("t", Kind::Text { text: "x".into(), style: pui::TextStyle::Body }) }));
        redraw(cx, &view, window);
        assert_eq!(shared.text.borrow().as_str(), "");
        *host.tree.borrow_mut() = Some(Rc::new(tree("awake")));
        redraw(cx, &view, window);
        cx.simulate_keystrokes(window, "4 5");
        compose("ni", cx);
        press(cx);
        redraw(cx, &view, window);
        assert_eq!((shared.text.borrow().as_str(), field.read_with(cx, |f, _| f.composing())), ("45", true));
        compose("", cx);
        redraw(cx, &view, window);
        assert_eq!((shared.text.borrow().as_str(), field.read_with(cx, |f, _| f.text().to_string())), ("", String::new()));
        host.told();
        cx.simulate_keystrokes(window, "tab tab enter tab tab enter");
        assert_eq!(host.told(), [set("30"), card("dark")]);
        // The focus was on a card: a press gives it back to the box.
        assert_eq!(focused_control(cx, &view, window).as_deref(), Some("s/dark"));
        gpui::VisualTestContext::from_window(window, cx).simulate_click(half.center(), Modifiers::none());
        assert_eq!((host.told(), focused_control(cx, &view, window)), (vec![set("30")], None));
    }

    /// What is too long is cut off: a line's right part, and two buttons side by side on each of two cards.
    #[gpui::test]
    fn what_is_on_a_dial_stays_on_it(cx: &mut TestAppContext) {
        use ft_plugin_core::protocol::{Glow, GlowLook};
        let long = "很长的字".repeat(8);
        let button = |id: &str| pui::DialButton { id: id.into(), label: long.clone(), enabled: true, strong: false, glow: Some(Glow { step: 3, left: 9, of: 72, look: GlowLook::Stripes }) };
        let dial = |id: &str| pui::Dial { id: id.into(), title: "x".into(), lines: vec![pui::DialLine { left: "左".into(), right: long.clone(), level: Default::default() }], buttons: vec![button("a"), button("b")], ..pui::Dial::default() };
        for n in 1..=3 {
            let host = PanelHost::open(Tree { root: node("d", Kind::Dials { dials: ["p", "q", "r"][..n].iter().map(|id| dial(id)).collect(), rest: vec![], stays: false }) });
            let (_shared, view, window) = panel_window(cx, host);
            let drawn = |id: &str, cx: &mut TestAppContext| view.read_with(cx, |v, _| v.panel.drawn(id)).unwrap();
            let card = drawn("d/p", cx);
            let [a, b] = ["d/p/a", "d/p/b"].map(|id| drawn(id, cx));
            for part in [a, b] {
                assert!(part.left() > card.left() && part.right() < card.right() && part.size.width > px(30.0), "{n}: {part:?} in {card:?}");
            }
            assert!(a.right() < b.left() || a.bottom() < b.top(), "{n}: {a:?} {b:?}");
            let right = gpui::VisualTestContext::from_window(window, cx).debug_bounds("ft-plugin-dial-right").expect("a line");
            let last = drawn(&format!("d/{}", ["p", "q", "r"][n - 1]), cx);
            assert!(right.left() > last.left() && right.right() < last.right(), "{n}: {right:?} in {last:?}");
        }
    }

    /// A card that is about one of those before it has the height they had.
    #[gpui::test]
    fn a_card_that_stays_fills_the_height_there_was(cx: &mut TestAppContext) {
        let tree = |stays| Tree { root: node("d", Kind::Dials { dials: vec![pui::Dial { id: "a".into(), title: "x".into(), ..pui::Dial::default() }], rest: vec![], stays }) };
        let host = PanelHost::open(tree(false));
        host.least.set(330.0);
        let (_shared, view, window) = panel_window(cx, host.clone());
        let high = |cx: &mut TestAppContext| f32::from(view.read_with(cx, |v, _| v.panel.drawn("d/a")).unwrap().size.height);
        let own = high(cx);
        assert!(own < 200.0, "{own}");
        *host.tree.borrow_mut() = Some(Rc::new(tree(true)));
        redraw(cx, &view, window);
        assert_eq!(high(cx), 330.0 - 2.0 * crate::plugin_panel::PAD - 2.0, "inside its one pixel edge");
        assert_eq!(crate::plugin_panel::wanted_height(&host.scene(0, 0, 1.0).panel.unwrap()), 330.0);
        // Two of them have what is left once.
        host.least.set(500.0);
        let Kind::Dials { dials, .. } = tree(true).root.kind else { unreachable!() };
        let two = ["d", "e"].map(|id| node(id, Kind::Dials { dials: dials.clone(), rest: vec![], stays: true }));
        *host.tree.borrow_mut() = Some(Rc::new(Tree { root: node("c", Kind::Column { children: two.to_vec() }) }));
        redraw(cx, &view, window);
        let other = f32::from(view.read_with(cx, |v, _| v.panel.drawn("e/a")).unwrap().size.height);
        assert!(other == own && high(cx) > own && high(cx) + other < 500.0, "{} {other} of {own}", high(cx));
    }

    /// While the window is on its way what is in it has the place it ends with, and each frame is told.
    #[gpui::test]
    fn what_is_in_a_window_on_its_way_is_laid_out_once(cx: &mut TestAppContext) {
        let button = Node { id: "b".into(), kind: Kind::Progress { value: Some(0.5) } };
        let host = PanelHost::open(Tree { root: node("c", Kind::Column { children: vec![button.clone(), Node { id: "d".into(), kind: Kind::Dials { dials: vec![pui::Dial { id: "a".into(), title: "x".into(), ..pui::Dial::default() }], rest: vec![], stays: false } }] }) });
        let (_shared, view, window) = panel_window(cx, host.clone());
        let size_to = |w: f32, h: f32, cx: &mut TestAppContext| {
            gpui::VisualTestContext::from_window(window, cx).simulate_resize(size(px(w), px(h)));
            redraw(cx, &view, window);
            view.read_with(cx, |v, _| v.panel.drawn("d/a")).unwrap()
        };
        let there = size_to(980.0, 600.0, cx);
        assert!(!host.events.borrow().contains(&InputEvent::Frame));
        let scale = cx.update_window(window, |_, window, _| window.scale_factor()).unwrap();
        host.travel.set(Some(Travel { width_px: (980.0 * scale) as i32, height_px: (600.0 * scale) as i32, seen: 0.4 }));
        assert_eq!([size_to(640.0, 120.0, cx), size_to(800.0, 400.0, cx)], [there, there]);
        // The bar is at the edge the window has now.
        let bar = gpui::VisualTestContext::from_window(window, cx).debug_bounds("ft-footer").unwrap();
        assert_eq!((bar.bottom(), bar.size.width), (px(400.0), px(800.0)));
        cx.update_window(window, |_, window, cx| window.simulate_next_frame(cx)).unwrap();
        assert!(host.events.borrow().contains(&InputEvent::Frame));
    }

    /// What a gauge says that has a card is the host's to show: it is told which and where, again while the pointer moves
    /// there, and once when it is on none any more.
    #[gpui::test]
    fn a_gauge_with_a_card_is_told_while_the_pointer_is_on_it(cx: &mut TestAppContext) {
        let host = PanelHost::open(Tree { root: node("t", Kind::Divider) });
        *host.tree.borrow_mut() = None;
        let gauge = |k: usize| Gauge { plugin: format!("p{k}"), text: "说明".into(), card: (k == 1).then(Default::default), ..Gauge::default() };
        *host.gauges.borrow_mut() = (0..2).map(gauge).collect();
        let (_, _, window) = window(cx, host.clone());
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        cx.simulate_resize(size(px(640.0), px(400.0)));
        cx.run_until_parked();
        let at = ["ft-gauge-0", "ft-gauge-1"].map(|n| cx.debug_bounds(n).expect("a gauge").center());
        let mut to = |p: gpui::Point<Pixels>| {
            cx.simulate_mouse_move(p, None, Modifiers::none());
            cx.run_until_parked();
            let told = std::mem::take(&mut *host.events.borrow_mut()).into_iter().filter_map(|e| if let InputEvent::GaugeOver(on) = e { Some(on) } else { None }).collect::<Vec<_>>();
            (told, cx.debug_bounds("ft-gauge-says").is_some())
        };
        to(point(px(100.0), px(200.0)));
        assert_eq!(to(at[0]), (vec![], true), "it has none: said here");
        let on = Some(GaugeAt { which: 1, plugin: "p1".into(), middle: f32::from(at[1].x) });
        assert!(matches!(to(at[1]), (told, false) if told.last() == Some(&on)));
        assert!(matches!(to(at[1] + point(px(3.0), px(2.0))), (told, false) if told.last() == Some(&on)));
        assert_eq!(to(point(px(100.0), px(200.0))), (vec![None], false));
        assert_eq!(to(point(px(120.0), px(200.0))), (vec![], false));
    }

    /// Cards of one name in two components turn each to its own number, and a ring that went is forgotten.
    #[gpui::test]
    fn a_ring_is_its_component_s(cx: &mut TestAppContext) {
        use ft_plugin_core::protocol::Ring;
        let dials = |id: &str, names: std::ops::Range<usize>, value| node(id, Kind::Dials { dials: names.map(|k| pui::Dial { id: k.to_string(), title: "x".into(), rings: vec![Ring { value, ..Ring::default() }; 2], ..pui::Dial::default() }).collect(), rest: vec![], stays: false });
        let tree = |children| Some(Rc::new(Tree { root: node("root", Kind::Column { children }) }));
        let host = PanelHost::open(Tree { root: node("none", Kind::Divider) });
        *host.tree.borrow_mut() = tree((0..7).map(|k| dials(&format!("d{k}"), 0..5, 10 * k as u8)).collect());
        let (_shared, view, window) = panel_window(cx, host.clone());
        let known = |cx: &mut TestAppContext| view.read_with(cx, |v, _| v.panel.rings());
        let now = known(cx);
        assert_eq!(now.len(), 70);
        assert_eq!((now["d1/0/0"], now["d6/0/0"]), (0.1, 0.6));
        *host.tree.borrow_mut() = tree(vec![dials("d1", 4..6, 50)]);
        cx.update_window(window, |_, window, _| window.refresh()).unwrap();
        cx.run_until_parked();
        let mut now: Vec<_> = known(cx).into_iter().collect();
        now.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(now, ["d1/4/0", "d1/4/1", "d1/5/0", "d1/5/1"].map(|k| (k.to_string(), 0.5)));
    }

    /// A tile that failed is marked whether it has a picture or not.
    #[gpui::test]
    fn a_failed_tile_with_a_picture_says_that_it_failed(cx: &mut TestAppContext) {
        let picture = pui::Picture::Sent { picture: PictureId(7) };
        let tile = |id: &str, picture, state| pui::Tile { id: id.into(), picture, label: String::new(), state };
        let tiles = vec![tile("with", Some(picture), pui::TileState::Failed), tile("without", None, pui::TileState::Failed), tile("well", Some(picture), pui::TileState::Ready)];
        let host = PanelHost::open(Tree { root: node("g", Kind::Gallery { tiles, columns: 3, chosen: String::new() }) });
        host.pictures.borrow_mut().push((picture, Picture::from_premultiplied_bgra(1, 1, &[0; 4]).expect("a picture")));
        let (_shared, view, _window) = panel_window(cx, host);
        let marked = |id: &str| view.read_with(cx, |v, _| v.panel.drawn(&format!("g/{id}/failed"))).is_some();
        assert_eq!([marked("with"), marked("without"), marked("well")], [true, true, false]);
    }

    /// A spot lies on the picture as it is drawn, not on the room beside it. It is pressed with the pointer, which has to be let
    /// go on it, and with Tab and Enter; a press beside it, or in the corner of a round one, is none.
    #[gpui::test]
    fn a_spot_of_a_picture_is_a_button(cx: &mut TestAppContext) {
        let picture = pui::Picture::Sent { picture: PictureId(7) };
        let tree = |ids: &[&str]| {
            let spot = |(i, id): (usize, &&str)| pui::Spot { id: (*id).into(), x: 0.5 * i as f32, y: 0.0, width: 0.5, height: 1.0, round: i == 0 };
            Tree { root: node("pic", Kind::Picture { picture, caption: String::new(), large: true, spots: ids.iter().enumerate().map(spot).collect() }) }
        };
        let host = PanelHost::open(tree(&["go", "past"]));
        {
            // Nowhere, until the picture is there.
            let (_shared, view, window) = panel_window(cx, host.clone());
            host.told();
            assert_eq!(view.read_with(cx, |v, _| v.panel.drawn("pic/go")), None);
            let room = view.read_with(cx, |v, _| v.panel.drawn("pic")).unwrap();
            gpui::VisualTestContext::from_window(window, cx).simulate_click(room.center() - point(px(20.0), px(0.0)), Modifiers::none());
            cx.simulate_keystrokes(window, "tab");
            assert_eq!(focused_control(cx, &view, window).as_deref(), Some("pic/go"));
            cx.simulate_keystrokes(window, "enter");
            assert_eq!(host.told(), []);
        }
        // Twice as large as there is room for: 300 by 300 in the middle.
        host.pictures.borrow_mut().push((picture, Picture::from_premultiplied_bgra(600, 600, &[0; 600 * 600 * 4]).expect("a picture")));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let drawn = |id: &str, cx: &mut TestAppContext| view.read_with(cx, |v, _| v.panel.drawn(id)).unwrap();
        let (room, go, past) = (drawn("pic", cx), drawn("pic/go", cx), drawn("pic/past", cx));
        assert_eq!((go.size, past.size), (gpui::size(px(150.0), px(300.0)), gpui::size(px(150.0), px(300.0))));
        assert_eq!((go.right(), past.left()), (room.center().x, room.center().x));
        {
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            let picture = cx.debug_bounds("ft-plugin-picture").expect("the picture");
            assert_eq!((picture.size.height, picture.center()), (px(300.0), room.center()), "the picture is where its spots are");
        }
        let clicked = |spot: &str| PanelEvent::Component(pui::Event::SpotClicked { id: "pic".into(), spot: spot.into() });
        host.told();
        {
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            let inside = px(4.0);
            let mut told = |at| {
                cx.simulate_click(at, Modifiers::none());
                host.told()
            };
            assert_eq!(told(go.center()), [clicked("go")]);
            assert_eq!(told(point(go.left() + inside, go.center().y)), [clicked("go")], "its edge");
            assert_eq!(told(point(go.left() + inside, go.top() + inside)), [], "the corner of a round one");
            assert_eq!(told(go.origin + point(px(20.0), px(40.0))), [], "beside an ellipse, which a rounded box would hold");
            assert_eq!(told(point(past.right() - inside, past.top() + inside)), [clicked("past")], "the corner of one that is not");
            assert_eq!(told(point(room.left() + inside, room.center().y)), [], "beside the picture");
            cx.simulate_mouse_down(go.center(), MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_up(past.center(), MouseButton::Left, Modifiers::none());
            assert_eq!(host.told(), [], "let go on another");
        }
        assert_eq!(focused_control(cx, &view, window).as_deref(), Some("pic/go"), "a press takes the focus");
        cx.simulate_keystrokes(window, "enter tab enter");
        assert_eq!(host.told(), [clicked("go"), clicked("past")]);
        // The pictures of a dial that moves come with trees: what is pressed stays so, as long as it is there.
        let hold = |cx: &mut TestAppContext, then: &[&str]| {
            gpui::VisualTestContext::from_window(window, cx).simulate_mouse_down(go.center(), MouseButton::Left, Modifiers::none());
            *host.tree.borrow_mut() = Some(Rc::new(tree(then)));
            redraw(cx, &view, window);
            gpui::VisualTestContext::from_window(window, cx).simulate_mouse_up(go.center(), MouseButton::Left, Modifiers::none());
            host.told()
        };
        assert_eq!(hold(cx, &["go"]), [clicked("go")]);
        assert_eq!(hold(cx, &["other"]), [], "another took its place");
        assert!(box_focused(cx, &view, window), "and the focus went back to the box");
    }

    fn slice(id: &str, within: Option<u32>, share: u32) -> pui::Slice {
        pui::Slice { id: id.into(), within, share, label: format!("{id} 的名字"), value: "1 GB".into(), ..pui::Slice::default() }
    }

    /// `a` is a half and holds `b`, `many` is small things together, and the first ring's last quarter is empty.
    fn some_rings(back: bool) -> pui::Rings {
        let slices = vec![slice("a", None, 500_000), slice("b", Some(0), 300_000), pui::Slice { rest: true, ..slice("many", None, 250_000) }];
        pui::Rings { title: "系统盘".into(), value: "934 GB".into(), note: "共 1.86 TB".into(), slices, back, ..pui::Rings::default() }
    }

    fn rings_node(rings: pui::Rings) -> Node {
        node("r", Kind::Rings(Box::new(rings)))
    }

    /// A slice is pressed with the pointer, which has to be let go on it, and so is the middle where it leads back. Many things
    /// together are none, and neither is a place without a slice.
    #[gpui::test]
    fn a_slice_of_rings_and_their_middle_are_buttons(cx: &mut TestAppContext) {
        let host = PanelHost::open(Tree { root: rings_node(some_rings(true)) });
        let (_shared, view, window) = panel_window(cx, host.clone());
        cx.executor().advance_clock(std::time::Duration::from_millis(500));
        redraw(cx, &view, window);
        let at = |cx: &TestAppContext, slice: Option<&str>| view.read_with(cx, |v, _| v.panel.ring_point("r", slice));
        let (a, b, many, middle) = (at(cx, Some("a")), at(cx, Some("b")), at(cx, Some("many")), at(cx, None));
        let circle = view.read_with(cx, |v, _| v.panel.drawn("r/circle")).unwrap();
        let clicked = |slice: &str| PanelEvent::Component(pui::Event::SliceClicked { id: "r".into(), slice: slice.into() });
        let back = PanelEvent::Component(pui::Event::Clicked { id: "r".into() });
        host.told();
        {
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            let mut told = |at| {
                cx.simulate_click(at, Modifiers::none());
                host.told()
            };
            assert_eq!((told(a), told(b)), (vec![clicked("a")], vec![clicked("b")]));
            assert_eq!(told(middle), std::slice::from_ref(&back));
            assert_eq!((told(many), told(circle.origin + point(px(3.0), px(3.0)))), (vec![], vec![]));
            // Left of the top nothing is, though it is in the first ring.
            assert_eq!(told(point(middle.x - (many.x - middle.x).abs(), middle.y - (many.y - middle.y).abs())), []);
            cx.simulate_mouse_down(a, MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_up(b, MouseButton::Left, Modifiers::none());
            assert_eq!(host.told(), [], "let go on another");
        }
        assert_eq!(focused_control(cx, &view, window), None, "the box has the focus again");
        cx.simulate_keystrokes(window, "q");
        assert_eq!(view.read_with(cx, |v, cx| v.field.read(cx).text().to_string()), "q");
        cx.simulate_keystrokes(window, "backspace");
        host.told();
        // What is pressed stays so while trees come, as long as it is there.
        let hold = |cx: &mut TestAppContext, on, then: pui::Rings| {
            gpui::VisualTestContext::from_window(window, cx).simulate_mouse_down(on, MouseButton::Left, Modifiers::none());
            *host.tree.borrow_mut() = Some(Rc::new(Tree { root: rings_node(then) }));
            redraw(cx, &view, window);
            gpui::VisualTestContext::from_window(window, cx).simulate_mouse_up(on, MouseButton::Left, Modifiers::none());
            host.told()
        };
        assert_eq!(hold(cx, a, pui::Rings { busy: true, ..some_rings(true) }), [clicked("a")]);
        assert_eq!(hold(cx, middle, some_rings(false)), [], "it leads nowhere any more");
    }

    /// A double press goes one step, not two: the second is on what the first brought there. A press while the slices still move takes only
    /// what is drawn there and stays.
    #[gpui::test]
    fn a_double_press_on_rings_goes_one_step(cx: &mut TestAppContext) {
        let host = PanelHost::open(Tree { root: rings_node(some_rings(true)) });
        let (_shared, view, window) = panel_window(cx, host.clone());
        let at = |cx: &TestAppContext, slice: Option<&str>| view.read_with(cx, |v, _| v.panel.ring_point("r", slice));
        let press = |cx: &mut TestAppContext, position, click_count| {
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            cx.simulate_event(MouseDownEvent { position, modifiers: Modifiers::none(), button: MouseButton::Left, click_count, first_mouse: false });
            cx.simulate_event(MouseUpEvent { position, modifiers: Modifiers::none(), button: MouseButton::Left, click_count });
            host.told()
        };
        let slice = |id: &str| [PanelEvent::Component(pui::Event::SliceClicked { id: "r".into(), slice: id.into() })];
        let back = [PanelEvent::Component(pui::Event::Clicked { id: "r".into() })];
        let later = |cx: &mut TestAppContext| {
            cx.executor().advance_clock(std::time::Duration::from_millis(500));
            redraw(cx, &view, window);
        };
        later(cx);
        host.told();
        let (a, middle) = (at(cx, Some("a")), at(cx, None));
        assert_eq!((press(cx, a, 1), press(cx, a, 2)), (slice("a").to_vec(), slice("a").to_vec()), "no other tree came");
        assert_eq!((press(cx, middle, 1), press(cx, middle, 2)), (back.to_vec(), vec![]));
        let inside = pui::Rings { slices: vec![pui::Slice { within: None, ..self::slice("b", None, 900_000) }], ..some_rings(true) };
        press(cx, a, 1);
        *host.tree.borrow_mut() = Some(Rc::new(Tree { root: rings_node(inside) }));
        redraw(cx, &view, window);
        let b = at(cx, Some("b"));
        assert_eq!(press(cx, b, 1), [], "it is not there yet");
        later(cx);
        press(cx, middle, 1);
        assert_eq!(press(cx, b, 2), [], "the first was on something else");
        assert_eq!(press(cx, b, 1), slice("b"));
    }

    /// So does one on a row of a list: the row that comes in its place by the second press is not pressed.
    #[gpui::test]
    fn a_double_press_on_a_row_goes_one_step(cx: &mut TestAppContext) {
        let of = |id: &str, ids: &[&str]| node(id, Kind::List { rows: ids.iter().map(|id| row(id, id, &[])).collect() });
        let list = |ids: &[&str]| Tree { root: of("l", ids) };
        let host = PanelHost::open(list(&["a", "b"]));
        let (_shared, view, window) = panel_window(cx, host.clone());
        redraw(cx, &view, window);
        let at = centre_of(cx, &view, "l/a");
        let press = |cx: &mut TestAppContext, click_count| {
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            cx.simulate_event(MouseDownEvent { position: at, modifiers: Modifiers::none(), button: MouseButton::Left, click_count, first_mouse: false });
            cx.simulate_event(MouseUpEvent { position: at, modifiers: Modifiers::none(), button: MouseButton::Left, click_count });
            host.told()
        };
        let clicked = |id: &str| [PanelEvent::Component(pui::Event::RowClicked { list: "l".into(), row: id.into() })];
        host.told();
        assert_eq!((press(cx, 1), press(cx, 2)), (clicked("a").to_vec(), clicked("a").to_vec()), "no other tree came");
        press(cx, 1);
        *host.tree.borrow_mut() = Some(Rc::new(list(&["in a", "b"])));
        redraw(cx, &view, window);
        assert_eq!((press(cx, 2), press(cx, 3)), (vec![], vec![]), "the first was on something else");
        assert_eq!(press(cx, 1), clicked("in a"));
        // Nor is it the row that a press long before was on: another list is there, then a button.
        *host.tree.borrow_mut() = Some(Rc::new(Tree { root: of("m", &["x"]) }));
        redraw(cx, &view, window);
        press(cx, 1);
        *host.tree.borrow_mut() = Some(Rc::new(list(&["in a"])));
        redraw(cx, &view, window);
        assert_eq!(press(cx, 2), vec![], "the first was in another list");
        press(cx, 1);
        *host.tree.borrow_mut() = Some(Rc::new(Tree { root: node("wide", Kind::Text { text: "一".into(), style: TextStyle::Body }) }));
        redraw(cx, &view, window);
        assert_eq!(press(cx, 1), vec![]);
        *host.tree.borrow_mut() = Some(Rc::new(list(&["in a"])));
        redraw(cx, &view, window);
        assert_eq!(press(cx, 2), vec![], "the first was on no row");
    }

    /// A list beside something leaves what is typed next to the box, after a press that is not taken too.
    #[gpui::test]
    fn a_double_press_on_a_row_of_a_side_list_leaves_the_box_the_focus(cx: &mut TestAppContext) {
        let tree = |id: &str| {
            let beside = node("c", Kind::Column { children: vec![node("t", Kind::Text { text: "一".into(), style: TextStyle::Body })] });
            Tree { root: node("root", Kind::Row { children: vec![node("l", Kind::List { rows: vec![row(id, id, &[])] }), beside] }) }
        };
        let host = PanelHost::open(tree("a"));
        host.room.set(Some(552.0));
        let (_shared, view, window) = panel_window(cx, host.clone());
        redraw(cx, &view, window);
        let position = centre_of(cx, &view, "l/a");
        let press = |cx: &mut TestAppContext, click_count| {
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            cx.simulate_event(MouseDownEvent { position, modifiers: Modifiers::none(), button: MouseButton::Left, click_count, first_mouse: false });
            cx.simulate_event(MouseUpEvent { position, modifiers: Modifiers::none(), button: MouseButton::Left, click_count });
            host.told()
        };
        host.told();
        assert_eq!(press(cx, 1), [PanelEvent::Component(pui::Event::RowClicked { list: "l".into(), row: "a".into() })]);
        assert!(box_focused(cx, &view, window));
        *host.tree.borrow_mut() = Some(Rc::new(tree("in a")));
        redraw(cx, &view, window);
        assert_eq!(press(cx, 2), []);
        assert!(box_focused(cx, &view, window), "a press that is not taken");
    }

    /// A column with a text over its rings is beside what else is in the row only where the text has room for its line there. Else it
    /// is under that, as wide as the row: the text is never broken for what it stands beside, which is what its height is told from.
    #[gpui::test]
    fn a_text_over_rings_in_a_row_has_the_width_of_the_row(cx: &mut TestAppContext) {
        let button = || node("b", Kind::Button { label: "x".repeat(20), enabled: true, strong: false });
        let over = |n: usize| node("d", Kind::Document { text: "字".repeat(n) });
        let host = PanelHost::open(column(vec![over(1)]));
        host.room.set(Some(552.0));
        let (_, view, window) = panel_window(cx, host.clone());
        let mut seen = |n: usize| {
            let rings = node("c", Kind::Column { children: vec![over(n), rings_node(some_rings(true))] });
            *host.tree.borrow_mut() = Some(Rc::new(Tree { root: node("root", Kind::Row { children: vec![button(), rings] }) }));
            resize(cx, &view, window, (980.0, 640.0));
            ["b", "c", "d"].map(|id| view.read_with(cx, |v, _| v.panel.drawn(id)).unwrap())
        };
        let [b, c, d] = seen(1);
        let line = d.size.height;
        assert!(c.left() > b.right(), "{b:?} {c:?}");
        // As much as there is room for beside the button, then more than that and less than the row, then more than the row.
        let (left, row) = (px(980.0 - MARGIN) - c.left(), px(980.0 - 2.0 * MARGIN));
        let [b, c, d] = seen(90);
        assert!(c.left() > b.right() && d.size.height == line && c.size.width < left, "{b:?} {c:?} {d:?}");
        let [b, c, d] = seen(110);
        assert!(c.top() >= b.bottom() && d.size.height == line && c.size.width > left && c.size.width < row, "{b:?} {c:?} {d:?}");
        let [b, c, d] = seen(200);
        assert!(c.top() >= b.bottom() && d.size.height == line * 2.0 && c.size.width == row, "{b:?} {c:?} {d:?}");
    }

    /// The rings are one stop. The arrows go round and from ring to ring, Enter and Space press, and Backspace is the middle, where
    /// that leads back; the box has its own.
    #[gpui::test]
    fn rings_are_used_with_the_keyboard(cx: &mut TestAppContext) {
        let host = PanelHost::open(column(vec![rings_node(some_rings(true)), node("go", Kind::Button { label: "x".into(), enabled: true, strong: false })]));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let on = |cx: &TestAppContext| view.read_with(cx, |v, cx| v.panel.ring_state("r", cx.background_executor().now()).0);
        let is = |id: &str| Some(crate::plugin_panel::RingsAt::Slice(id.into()));
        let clicked = PanelEvent::Component(pui::Event::Clicked { id: "r".into() });
        let slice = |id: &str| PanelEvent::Component(pui::Event::SliceClicked { id: "r".into(), slice: id.into() });
        assert_eq!(on(cx), None);
        host.told();
        let press = |cx: &mut TestAppContext, keys: &str| {
            cx.simulate_keystrokes(window, keys);
            redraw(cx, &view, window);
            (on(cx), host.told())
        };
        assert_eq!(press(cx, "tab"), (is("a"), vec![]));
        assert_eq!(press(cx, "enter"), (is("a"), vec![slice("a")]));
        assert_eq!(press(cx, "up space"), (is("b"), vec![slice("b")]));
        assert_eq!(press(cx, "up"), (is("b"), vec![]), "there is nothing further out");
        assert_eq!(press(cx, "down right enter"), (is("many"), vec![]), "many things together are no button");
        assert_eq!(press(cx, "right"), (is("a"), vec![]), "round and round");
        assert_eq!(press(cx, "down enter"), (Some(crate::plugin_panel::RingsAt::Middle), vec![clicked.clone()]));
        assert_eq!(press(cx, "up backspace"), (is("a"), vec![clicked]));
        assert_eq!(press(cx, "tab").0, None);
        assert_eq!(focused_control(cx, &view, window).as_deref(), Some("go"));
        // Nowhere to go back to: the key is nobody's, and does not leave the panel.
        *host.tree.borrow_mut() = Some(Rc::new(Tree { root: rings_node(some_rings(false)) }));
        redraw(cx, &view, window);
        cx.simulate_keystrokes(window, "tab backspace backspace backspace");
        assert_eq!((host.told(), host.keys()), (vec![], vec![]));
        assert_eq!(focused_control(cx, &view, window).as_deref(), Some("r"));
    }

    /// The pointer on a row of the list has the slice of the same thing on, and the other way round. A row without a slice has none.
    #[gpui::test]
    fn a_list_and_the_rings_beside_it_show_the_same_thing(cx: &mut TestAppContext) {
        let row = |id: &str| ListRow { id: id.into(), icon: None, title: id.into(), subtitle: String::new(), right: String::new(), buttons: vec![] };
        let rings = pui::Rings { list: "l".into(), ..some_rings(true) };
        let beside = node("c", Kind::Column { children: vec![rings_node(rings)] });
        let host = PanelHost::open(Tree { root: node("root", Kind::Row { children: vec![node("l", Kind::List { rows: vec![row("a"), row("other")] }), beside] }) });
        host.room.set(Some(552.0));
        let (_, view, window) = window(cx, host.clone());
        gpui::VisualTestContext::from_window(window, cx).simulate_resize(size(px(980.0), px(640.0)));
        cx.simulate_keystrokes(window, "a backspace");
        cx.executor().advance_clock(std::time::Duration::from_millis(500));
        redraw(cx, &view, window);
        let circle = view.read_with(cx, |v, _| v.panel.drawn("r/circle")).unwrap();
        assert_eq!((circle.size.width, circle.size.height), (px(460.0), px(460.0)));
        let state = |cx: &TestAppContext| view.read_with(cx, |v, cx| v.panel.ring_state("r", cx.background_executor().now()));
        let lit = |cx: &TestAppContext| view.read_with(cx, |v, _| v.panel.row_of_rings(&host.tree.borrow().clone().unwrap(), "l"));
        let is = |id: &str| Some(crate::plugin_panel::RingsAt::Slice(id.into()));
        let to = |cx: &mut TestAppContext, at| {
            gpui::VisualTestContext::from_window(window, cx).simulate_mouse_move(at, None, Modifiers::none());
            cx.run_until_parked();
            (state(cx).0, lit(cx).unwrap())
        };
        let (first, other) = (centre_of(cx, &view, "l/a"), centre_of(cx, &view, "l/other"));
        assert_eq!(to(cx, first), (is("a"), Some("a".into())));
        assert_eq!(to(cx, other), (None, None));
        let (a, b) = (view.read_with(cx, |v, _| v.panel.ring_point("r", Some("a"))), view.read_with(cx, |v, _| v.panel.ring_point("r", Some("b"))));
        assert_eq!(to(cx, a), (is("a"), Some("a".into())));
        assert_eq!(to(cx, b), (is("b"), Some("a".into())), "the row of what it is in, for it has none");
        assert_eq!(to(cx, circle.origin + point(px(3.0), px(3.0))), (None, None));
        let marked = |chosen: &str| {
            let mut tree = Tree::clone(host.tree.borrow().as_ref().unwrap());
            let Kind::Row { children } = &mut tree.root.kind else { panic!() };
            let Kind::Column { children } = &mut children[1].kind else { panic!() };
            let Kind::Rings(rings) = &mut children[0].kind else { panic!() };
            rings.chosen = chosen.into();
            crate::plugin_panel::Panel::chosen_row(&tree, "l")
        };
        assert_eq!(["", "a", "b", "many"].map(marked), [None, Some("a".into()), Some("a".into()), None]);
        // What comes to be under a pointer that rests after a press is there by chance.
        gpui::VisualTestContext::from_window(window, cx).simulate_click(first, Modifiers::none());
        redraw(cx, &view, window);
        assert_eq!(state(cx).0, None);
        assert_eq!(to(cx, first + point(px(1.0), px(0.0))).0, is("a"));
    }

    /// Two circles may be of one list's things: the row is that of whichever of them the pointer is on, or that has something chosen.
    #[gpui::test]
    fn each_of_two_circles_shows_its_thing_in_their_list(cx: &mut TestAppContext) {
        let circle = |id: &str, slice_id: &str, chosen: &str| {
            let rings = pui::Rings { list: "l".into(), chosen: chosen.into(), slices: vec![slice(slice_id, None, 500_000)], ..some_rings(false) };
            node(id, Kind::Rings(Box::new(rings)))
        };
        let rows = vec![row("a", "一", &[]), row("b", "二", &[])];
        let host = PanelHost::open(Tree { root: node("root", Kind::Column { children: vec![node("l", Kind::List { rows }), circle("r", "a", ""), circle("s", "b", "b")] }) });
        host.room.set(Some(552.0));
        let (_, view, window) = window(cx, host.clone());
        gpui::VisualTestContext::from_window(window, cx).simulate_resize(size(px(980.0), px(1400.0)));
        cx.simulate_keystrokes(window, "a backspace");
        cx.executor().advance_clock(std::time::Duration::from_millis(500));
        redraw(cx, &view, window);
        let tree = host.tree.borrow().clone().unwrap();
        assert_eq!(crate::plugin_panel::Panel::chosen_row(&tree, "l").as_deref(), Some("b"));
        for (circle, id) in [("r", "a"), ("s", "b")] {
            let at = view.read_with(cx, |v, _| v.panel.ring_point(circle, Some(id)));
            gpui::VisualTestContext::from_window(window, cx).simulate_mouse_move(at, None, Modifiers::none());
            cx.run_until_parked();
            assert_eq!(view.read_with(cx, |v, _| v.panel.row_of_rings(&tree, "l")), Some(Some(id.into())), "{circle}");
        }
        assert_eq!(view.read_with(cx, |v, _| v.panel.row_of_rings(&tree, "none")), None);
    }

    /// The row the keyboard is on stays in sight when the rings have another one chosen, which is shown once the list is left.
    #[gpui::test]
    fn a_marked_row_does_not_scroll_the_one_the_keyboard_is_on_away(cx: &mut TestAppContext) {
        let tree = |chosen: &str| {
            let rows = (0..40).map(|i| row(&format!("r{i}"), &format!("第 {i} 行"), &[])).collect();
            let slices = (0..40).map(|i| slice(&format!("r{i}"), None, 20_000)).collect();
            let rings = rings_node(pui::Rings { list: "l".into(), chosen: chosen.into(), slices, ..some_rings(false) });
            Tree { root: node("root", Kind::Row { children: vec![node("l", Kind::List { rows }), node("c", Kind::Column { children: vec![rings] })] }) }
        };
        let host = PanelHost::open(tree(""));
        host.room.set(Some(552.0));
        let (_, view, window) = window(cx, host.clone());
        gpui::VisualTestContext::from_window(window, cx).simulate_resize(size(px(980.0), px(640.0)));
        redraw(cx, &view, window);
        let seen = |cx: &mut TestAppContext, i: usize| {
            redraw(cx, &view, window);
            view.read_with(cx, |v, _| v.panel.row_seen("l", i))
        };
        cx.simulate_keystrokes(window, "down");
        assert_eq!((focused_control(cx, &view, window).as_deref(), seen(cx, 0), seen(cx, 39)), (Some("l"), true, false));
        *host.tree.borrow_mut() = Some(Rc::new(tree("r39")));
        assert_eq!((seen(cx, 0), seen(cx, 39)), (true, false), "the keyboard's stays");
        cx.simulate_keystrokes(window, "tab");
        assert_ne!(focused_control(cx, &view, window).as_deref(), Some("l"));
        assert!(seen(cx, 39), "and then the marked one comes");
        *host.tree.borrow_mut() = Some(Rc::new(tree("r1")));
        assert!(seen(cx, 1), "and at once while the list is not used");
    }

    /// As many slices as there may be are drawn, move to the next tree and are found where they are; then no more pictures are asked for.
    #[gpui::test]
    fn six_hundred_slices_move_and_come_to_rest(cx: &mut TestAppContext) {
        let many = |turned: u32| {
            let of = |i: u32| slice(&format!("s{}", (i + turned) % 150 + i / 150 * 150), i.checked_sub(150), pui::WHOLE / 150);
            pui::Rings { slices: (0..pui::MAX_SLICES as u32).map(of).collect(), ..some_rings(true) }
        };
        let tree = |turned| Tree { root: rings_node(many(turned)) };
        assert_eq!(tree(0).check(), Ok(()));
        let host = PanelHost::open(tree(0));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let moves = |cx: &TestAppContext| view.read_with(cx, |v, cx| v.panel.ring_state("r", cx.background_executor().now()).1);
        let rest = |cx: &mut TestAppContext| {
            cx.executor().advance_clock(std::time::Duration::from_millis(500));
            redraw(cx, &view, window);
        };
        let rests = |cx: &TestAppContext| view.read_with(cx, |v, _| v.panel.ring_rests("r"));
        assert!(moves(cx));
        rest(cx);
        assert!(!moves(cx) && rests(cx));
        let before = view.read_with(cx, |v, _| v.panel.ring_point("r", Some("s599")));
        *host.tree.borrow_mut() = Some(Rc::new(tree(40)));
        redraw(cx, &view, window);
        assert!(moves(cx) && !rests(cx));
        // The picture after the first of the movement comes when it is over.
        rest(cx);
        assert!(!moves(cx) && rests(cx), "drawn where they are to be");
        let after = view.read_with(cx, |v, _| v.panel.ring_point("r", Some("s599")));
        assert!((after - before).magnitude() > 50.0);
        host.told();
        gpui::VisualTestContext::from_window(window, cx).simulate_click(after, Modifiers::none());
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::SliceClicked { id: "r".into(), slice: "s599".into() })]);
    }

    /// Many options with little room go on under each other and stay in the panel.
    #[gpui::test]
    fn a_long_choice_goes_on_in_the_next_line(cx: &mut TestAppContext) {
        let names: Vec<String> = (0..14).map(|i| format!("option-number-{i}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let host = PanelHost::open(Tree { root: node("root", Kind::Column { children: vec![choice("shape", &names, "", true)] }) });
        let (_shared, view, _window) = panel_window(cx, host);
        let whole = view.read_with(cx, |v, _| v.panel.drawn("root")).unwrap();
        let all: Vec<_> = names.iter().map(|n| view.read_with(cx, |v, _| v.panel.drawn(&format!("shape/{n}"))).unwrap()).collect();
        assert!(all.iter().all(|b| b.right() <= whole.right()), "{whole:?} {all:?}");
        assert!(all.last().unwrap().top() > all[0].top());
    }

    /// A slider goes where the pointer presses its track and follows it outside, stays where it was left while trees come,
    /// and tells the last number once more when it is let go.
    #[gpui::test]
    fn a_slider_follows_the_pointer_until_it_is_let_go(cx: &mut TestAppContext) {
        let tree = |a, b| Tree { root: node("root", Kind::Column { children: vec![slider("a", a, true), slider("b", b, false), node("f", Kind::TextField { value: String::new(), placeholder: String::new(), masked: false })] }) };
        let host = PanelHost::open(tree(40, 10));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        let track = |id: &str, cx: &mut gpui::VisualTestContext| view.read_with(cx, |v, _| v.panel.drawn(&format!("{id}/track"))).unwrap();
        let at = |id: &str, cx: &mut gpui::VisualTestContext| view.read_with(cx, |v, _| v.panel.slid(id)).unwrap();
        let slid = |value, done| PanelEvent::Component(pui::Event::Slid { id: "a".into(), value, done });
        let a = track("a", cx);
        let place = |part: f32| point(a.left() + px(8.0) + (a.size.width - px(16.0)) * part, a.center().y);
        let (left, none) = (Some(MouseButton::Left), Modifiers::none());
        host.told();
        cx.simulate_mouse_down(place(0.7), MouseButton::Left, none);
        assert_eq!(host.told(), [slid(70, false)]);
        assert_eq!(focused_control(cx, &view, window), Some("a".into()));
        // The keys leave the one that is held alone, and move another that has the focus.
        cx.simulate_keystrokes("right");
        assert_eq!((host.told().len(), at("a", cx)), (0, 70));
        // Far outside the slider, and past its end.
        cx.simulate_mouse_move(point(place(0.55).x, a.bottom() + px(200.0)), left, none);
        cx.simulate_mouse_move(point(a.right() + px(500.0), a.top()), left, none);
        assert_eq!(host.told(), [slid(55, false), slid(100, false)]);
        // The plug-in's own numbers meanwhile are not taken for the pointer's.
        *host.tree.borrow_mut() = Some(Rc::new(tree(56, 20)));
        redraw(cx, &view, window);
        assert_eq!((at("a", cx), at("b", cx)), (100, 20));
        cx.simulate_mouse_move(place(0.6), left, none);
        cx.simulate_mouse_up(place(0.6), MouseButton::Left, none);
        assert_eq!(host.told(), [slid(60, false), slid(60, true)]);
        cx.simulate_mouse_move(place(0.1), None, none);
        assert_eq!((host.told(), at("a", cx)), (vec![], 60));
        // It stays while the tree says what it said, and goes with the next number.
        *host.tree.borrow_mut() = Some(Rc::new(tree(56, 30)));
        redraw(cx, &view, window);
        assert_eq!((at("a", cx), at("b", cx)), (60, 30));
        *host.tree.borrow_mut() = Some(Rc::new(tree(61, 30)));
        redraw(cx, &view, window);
        assert_eq!(at("a", cx), 61);

        // The thumb taken off its middle moves with the pointer, not to it; pressed and let go it tells nothing.
        let off = place(0.61).x + px(5.0);
        cx.simulate_mouse_down(point(off, a.center().y), MouseButton::Left, none);
        cx.simulate_mouse_up(point(off, a.center().y), MouseButton::Left, none);
        assert_eq!(host.told(), []);
        cx.simulate_mouse_down(point(off, a.center().y), MouseButton::Left, none);
        cx.simulate_mouse_move(point(place(0.8).x + px(5.0), a.center().y), left, none);
        // The release went to another window.
        cx.simulate_mouse_move(place(0.2), None, none);
        assert_eq!(host.told(), [slid(80, false), slid(80, true)]);
        // Let go where no move told of.
        cx.simulate_mouse_down(place(0.8), MouseButton::Left, none);
        cx.simulate_mouse_up(place(0.5), MouseButton::Left, none);
        assert_eq!(host.told(), [slid(50, false), slid(50, true)]);

        // A number between two steps stays until the thumb goes to a side.
        let coarse = Kind::Slider { value: 3, min: 0, max: 7, step: 50, shown: false, unit: String::new(), enabled: true, sounds: None, muted: false };
        *host.tree.borrow_mut() = Some(Rc::new(Tree { root: node("root", Kind::Column { children: vec![node("a", coarse)] }) }));
        redraw(cx, &view, window);
        // With no number beside it, its track is longer.
        let wide = track("a", cx);
        let on = point(wide.left() + px(8.0) + (wide.size.width - px(16.0)) * (3.0 / 7.0), wide.center().y);
        cx.simulate_mouse_down(on, MouseButton::Left, none);
        cx.simulate_mouse_move(point(on.x, on.y + px(40.0)), left, none);
        cx.simulate_mouse_up(point(on.x, on.y + px(50.0)), MouseButton::Left, none);
        assert_eq!(host.told(), []);
        cx.simulate_mouse_down(on, MouseButton::Left, none);
        cx.simulate_mouse_move(point(on.x - px(20.0), on.y), left, none);
        cx.simulate_mouse_up(on, MouseButton::Left, none);
        assert_eq!(host.told(), [slid(0, false), slid(0, true)]);

        // Its number comes out beside it, which makes the track shorter, while the pointer stays where it is.
        let alone = |shown| Tree { root: node("root", Kind::Column { children: vec![node("a", Kind::Slider { value: 20, min: 0, max: 100, step: 1, shown, unit: String::new(), enabled: true, sounds: None, muted: false })] }) };
        *host.tree.borrow_mut() = Some(Rc::new(alone(false)));
        redraw(cx, &view, window);
        let middle = track("a", cx).center();
        cx.simulate_mouse_down(middle, MouseButton::Left, none);
        *host.tree.borrow_mut() = Some(Rc::new(alone(true)));
        redraw(cx, &view, window);
        assert!(track("a", cx).size.width < wide.size.width);
        cx.simulate_mouse_up(middle, MouseButton::Left, none);
        assert_eq!(host.told(), [slid(50, false), slid(50, true)]);

        // The keys move another slider while this one is held.
        let two = Tree { root: node("root", Kind::Column { children: vec![slider("b", 10, true), slider("a", 40, true)] }) };
        *host.tree.borrow_mut() = Some(Rc::new(two));
        redraw(cx, &view, window);
        let held = track("a", cx).center();
        cx.simulate_mouse_down(held, MouseButton::Left, none);
        host.told();
        cx.simulate_keystrokes("shift-tab right");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::Slid { id: "b".into(), value: 11, done: true })]);
        cx.simulate_mouse_up(held, MouseButton::Left, none);
        assert_eq!(host.told(), [slid(50, true)]);

        // The release went to another window, and the next that is heard is a press on the other slider.
        cx.simulate_mouse_down(point(place(0.3).x, held.y), MouseButton::Left, none);
        let other = track("b", cx).center();
        cx.simulate_mouse_down(other, MouseButton::Left, none);
        cx.simulate_mouse_up(other, MouseButton::Left, none);
        let of_b = |done| PanelEvent::Component(pui::Event::Slid { id: "b".into(), value: 50, done });
        assert_eq!(host.told(), [slid(30, false), slid(30, true), of_b(false), of_b(true)]);

        // Beside the round thumb, a little lower than its middle, is the track.
        let fine = node("a", Kind::Slider { value: 500, min: 0, max: 1000, step: 1, shown: false, unit: String::new(), enabled: true, sounds: None, muted: false });
        *host.tree.borrow_mut() = Some(Rc::new(Tree { root: node("root", Kind::Column { children: vec![fine] }) }));
        redraw(cx, &view, window);
        let middle = track("a", cx).center();
        cx.simulate_click(point(middle.x + px(7.0), middle.y + px(2.0)), none);
        assert_eq!(host.told(), [], "on the thumb");
        cx.simulate_click(point(middle.x + px(8.0), middle.y + px(2.0)), none);
        assert_eq!(host.told(), [slid(504, false), slid(504, true)]);

        // The slider goes no further than here any more: it is where the plug-in has it, which hears of no number the
        // person did not choose.
        let to = |max| Tree { root: node("root", Kind::Column { children: vec![node("a", Kind::Slider { value: 0, min: 0, max, step: 1, shown: true, unit: "%".into(), enabled: true, sounds: None, muted: false })] }) };
        *host.tree.borrow_mut() = Some(Rc::new(to(100)));
        redraw(cx, &view, window);
        cx.simulate_mouse_down(place(0.0), MouseButton::Left, none);
        cx.simulate_mouse_move(place(0.8), left, none);
        assert_eq!(host.told(), [slid(80, false)]);
        *host.tree.borrow_mut() = Some(Rc::new(to(50)));
        redraw(cx, &view, window);
        assert_eq!(at("a", cx), 0);
        cx.simulate_mouse_up(place(0.8), MouseButton::Left, none);
        assert_eq!(host.told(), []);

        // On a long scale the number is exact to the step: 90 of 100 units along.
        let long = node("a", Kind::Slider { value: 0, min: 0, max: 2_000_000_000, step: 1, shown: false, unit: String::new(), enabled: true, sounds: None, muted: false });
        *host.tree.borrow_mut() = Some(Rc::new(Tree { root: node("root", Kind::Column { children: vec![long] }) }));
        redraw(cx, &view, window);
        let long = track("a", cx);
        let along = ((f32::from(long.size.width) - 16.0) * 0.9).round();
        cx.simulate_click(point(long.left() + px(8.0 + along), long.center().y), none);
        let exact = (f64::from(along) / f64::from(f32::from(long.size.width) - 16.0) * 2e9).round() as i32;
        assert_eq!(host.told(), [slid(exact, false), slid(exact, true)]);
        // Taken there, a place further and back again, it is the same number.
        let thumb = point(long.left() + px(8.0 + along), long.center().y);
        cx.simulate_mouse_down(thumb, MouseButton::Left, none);
        cx.simulate_mouse_move(point(thumb.x + px(1.0), thumb.y), left, none);
        cx.simulate_mouse_up(thumb, MouseButton::Left, none);
        let further = (f64::from(along + 1.0) / f64::from(f32::from(long.size.width) - 16.0) * 2e9).round() as i32;
        assert_eq!(host.told(), [slid(further, false), slid(exact, false), slid(exact, true)]);

        // From a number between two steps it goes the pointer's way or stays, never the other.
        let between = node("a", Kind::Slider { value: 70, min: 0, max: 100, step: 30, shown: false, unit: String::new(), enabled: true, sounds: None, muted: false });
        *host.tree.borrow_mut() = Some(Rc::new(Tree { root: node("root", Kind::Column { children: vec![between] }) }));
        redraw(cx, &view, window);
        let long = track("a", cx);
        let thumb = |part: f32| point(long.left() + px(8.0) + (long.size.width - px(16.0)) * part, long.center().y);
        cx.simulate_mouse_down(thumb(0.7), MouseButton::Left, none);
        cx.simulate_mouse_move(point(thumb(0.7).x + px(1.0), long.center().y), left, none);
        cx.simulate_mouse_move(thumb(0.74), left, none);
        assert_eq!((host.told().len(), at("a", cx)), (0, 70));
        cx.simulate_mouse_move(thumb(0.76), left, none);
        cx.simulate_mouse_move(thumb(0.74), left, none);
        cx.simulate_mouse_up(thumb(0.74), MouseButton::Left, none);
        assert_eq!(host.told(), [slid(90, false), slid(60, false), slid(60, true)]);

        // A track that gets shorter, or a scale that gets longer, under a thumb that is held: it goes on from its number, the
        // way the pointer goes.
        for (shown, max) in [(true, 100), (false, 200)] {
            *host.tree.borrow_mut() = Some(Rc::new(alone(false)));
            redraw(cx, &view, window);
            let middle = track("a", cx).center();
            cx.simulate_mouse_down(middle, MouseButton::Left, none);
            assert_eq!(host.told(), [slid(50, false)]);
            let mut other = alone(shown);
            let Kind::Column { children } = &mut other.root.kind else { panic!() };
            let Kind::Slider { max: to, .. } = &mut children[0].kind else { panic!() };
            *to = max;
            *host.tree.borrow_mut() = Some(Rc::new(other));
            redraw(cx, &view, window);
            let step = (track("a", cx).size.width - px(16.0)) / max as f32;
            cx.simulate_mouse_move(point(middle.x - step, middle.y), left, none);
            cx.simulate_mouse_up(point(middle.x - step * 3.0, middle.y), MouseButton::Left, none);
            assert_eq!(host.told(), [slid(49, false), slid(47, false), slid(47, true)], "{shown} {max}");
        }

        // Held while the plug-in puts it elsewhere, the release lost, and pressed again before the next frame: the thumb is
        // still where it is seen, so it is held, not sent there; and it goes to the plug-in's number in the end.
        let of = |value| Tree { root: node("root", Kind::Column { children: vec![slider("a", value, true)] }) };
        *host.tree.borrow_mut() = Some(Rc::new(of(40)));
        redraw(cx, &view, window);
        let thumb = place(0.4);
        cx.simulate_mouse_down(thumb, MouseButton::Left, none);
        *host.tree.borrow_mut() = Some(Rc::new(of(80)));
        redraw(cx, &view, window);
        cx.simulate_mouse_down(point(thumb.x + px(5.0), thumb.y), MouseButton::Left, none);
        assert_eq!((host.told().len(), at("a", cx)), (0, 40));
        cx.simulate_mouse_up(point(thumb.x + px(5.0), thumb.y), MouseButton::Left, none);
        redraw(cx, &view, window);
        assert_eq!((host.told().len(), at("a", cx)), (0, 80));

        // Taken and let go where it was, while the plug-in puts it elsewhere.
        *host.tree.borrow_mut() = Some(Rc::new(tree(41, 30)));
        redraw(cx, &view, window);
        cx.simulate_mouse_down(place(0.41), MouseButton::Left, none);
        *host.tree.borrow_mut() = Some(Rc::new(tree(61, 30)));
        redraw(cx, &view, window);
        assert_eq!(at("a", cx), 41);
        cx.simulate_mouse_up(place(0.41), MouseButton::Left, none);
        assert_eq!((host.told().len(), at("a", cx)), (0, 61));

        // One that is switched off, or gone, under the pointer is held no more.
        cx.simulate_mouse_down(place(0.3), MouseButton::Left, none);
        host.told();
        *host.tree.borrow_mut() = Some(Rc::new(Tree { root: node("root", Kind::Column { children: vec![slider("a", 61, false)] }) }));
        redraw(cx, &view, window);
        cx.simulate_mouse_move(place(0.5), left, none);
        cx.simulate_mouse_up(place(0.5), MouseButton::Left, none);
        cx.simulate_mouse_down(place(0.9), MouseButton::Left, none);
        cx.simulate_mouse_up(place(0.9), MouseButton::Left, none);
        assert_eq!((host.told(), at("a", cx)), (vec![], 61));
    }

    /// The longest numbers and units beside sliders that share a row leave each a track to be dragged on.
    #[gpui::test]
    fn a_slider_with_little_room_still_has_its_track(cx: &mut TestAppContext) {
        let long = |id: &str| node(id, Kind::Slider { value: i32::MIN, min: i32::MIN, max: i32::MAX, step: 1, shown: true, unit: "WWWWWWWW".into(), enabled: true, sounds: None, muted: false });
        let host = PanelHost::open(Tree { root: node("root", Kind::Row { children: ["a", "b", "c", "d", "e", "f", "g", "h"].map(long).to_vec() }) });
        let (_shared, view, window) = panel_window(cx, host.clone());
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        host.told();
        for id in ["a", "h"] {
            let place = |of: &str| view.read_with(cx, |v, _| v.panel.drawn(of)).unwrap();
            let (track, whole) = (place(&format!("{id}/track")), place(id));
            assert!(whole.size.width < px(260.0) && track.size.width >= px(64.0) && track.right() <= whole.right(), "{track:?} in {whole:?}");
            cx.simulate_click(track.center(), Modifiers::none());
            assert_eq!(host.told().len(), 2);
        }
    }

    /// More sliders than fit side by side go on under the others, in a row within a row too: each has its whole track, and
    /// none lies on another.
    #[gpui::test]
    fn sliders_with_no_room_go_under_the_others(cx: &mut TestAppContext) {
        let ids: Vec<String> = (0..60).map(|i| format!("s{i}")).collect();
        let row = |id: &str, of: &[String]| node(id, Kind::Row { children: of.iter().map(|i| node(i, Kind::Slider { value: 50, min: 0, max: 100, step: 1, shown: false, unit: String::new(), enabled: true, sounds: None, muted: false })).collect() });
        for root in [row("root", &ids), node("root", Kind::Row { children: vec![row("one", &ids[..29]), row("two", &ids[29..])] })] {
            let host = PanelHost::open(Tree { root });
            let (_shared, view, window) = panel_window(cx, host.clone());
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            let whole = view.read_with(cx, |v, _| v.panel.drawn("root")).unwrap();
            let tracks: Vec<_> = ids.iter().map(|id| view.read_with(cx, |v, _| v.panel.drawn(&format!("{id}/track"))).unwrap()).collect();
            for (i, t) in tracks.iter().enumerate() {
                assert!(t.size.width >= px(64.0) && t.left() >= whole.left() && t.right() <= whole.right(), "{i}: {t:?} in {whole:?}");
                assert!(tracks[..i].iter().all(|o| !o.intersects(t)), "{i}: {t:?}");
            }
            host.told();
            for i in [0, 28, 29, 59] {
                for (x, value) in [(tracks[i].left() + px(1.0), 0), (tracks[i].right() - px(1.0), 100)] {
                    cx.simulate_click(point(x, tracks[i].center().y), Modifiers::none());
                    let slid = |done| PanelEvent::Component(pui::Event::Slid { id: ids[i].clone(), value, done });
                    assert_eq!(host.told(), [slid(false), slid(true)]);
                }
            }
        }
    }

    /// Where the sliders of a row take all of its width but nothing, what else stretches there goes under them.
    #[gpui::test]
    fn a_field_among_sliders_keeps_its_width(cx: &mut TestAppContext) {
        let field = |id: &str| node(id, Kind::TextField { value: String::new(), placeholder: String::new(), masked: false });
        for sliders in 20..32 {
            let mut children: Vec<_> = (0..sliders).map(|i| slider(&format!("s{i}"), 50, true)).collect();
            children.insert(3, field("early"));
            children.extend([field("late"), node("text", Kind::Text { text: "名称".into(), style: TextStyle::Body })]);
            let ids: Vec<String> = children.iter().map(|c| c.id.clone()).collect();
            let host = PanelHost::open(Tree { root: node("root", Kind::Row { children }) });
            let (_shared, view, _) = panel_window(cx, host);
            let drawn = |id: &str| view.read_with(cx, |v, _| v.panel.drawn(id)).unwrap();
            let whole = drawn("root");
            for id in ids {
                let at = drawn(&id);
                assert!(at.size.width >= px(64.0) && at.right() <= whole.right(), "{sliders} {id}: {at:?} in {whole:?}");
            }
        }
    }

    /// The keys move the slider that has the focus, each telling its number once, and go past one that is switched off;
    /// one out of sight is brought back first.
    #[gpui::test]
    fn the_keys_move_the_focused_slider(cx: &mut TestAppContext) {
        let mut children = vec![slider("a", 40, true), slider("off", 10, false)];
        children.extend((0..40).map(|i| node(&format!("t{i}"), Kind::Text { text: "x".into(), style: TextStyle::Body })));
        children.push(node("last", Kind::Button { label: "x".into(), enabled: true, strong: false }));
        let host = PanelHost::open(Tree { root: node("root", Kind::Column { children }) });
        let (_shared, view, window) = panel_window(cx, host.clone());
        let keys = |keys: &str, cx: &mut TestAppContext| {
            host.told();
            cx.simulate_keystrokes(window, keys);
            let slid = |e| if let PanelEvent::Component(pui::Event::Slid { id, value, done: true }) = e { (id, value) } else { panic!("{e:?}") };
            host.told().into_iter().map(slid).map(|(id, value)| { assert_eq!(id, "a"); value }).collect::<Vec<_>>()
        };
        assert_eq!(keys("tab", cx), [0i32; 0]);
        assert_eq!(focused_control(cx, &view, window), Some("a".into()));
        assert_eq!(keys("left right right pagedown pageup pageup", cx), [39, 40, 41, 31, 41, 51]);
        assert_eq!(keys("end right end home left home enter", cx), [100, 0], "nothing is told where nothing moves");
        view.read_with(cx, |v, _| v.panel.set_scroll_offset(point(px(0.0), px(-10_000.0))));
        redraw(cx, &view, window);
        assert_eq!(keys("right", cx), [0i32; 0]);
        redraw(cx, &view, window);
        assert_eq!(view.read_with(cx, |v, _| v.panel.scroll_offset()).y, px(-crate::plugin_panel::PAD), "only brought into sight, by the least amount");
        assert_eq!(keys("right down", cx), [1]);
        assert_eq!(focused_control(cx, &view, window), Some("last".into()), "past the one that is switched off");
        assert_eq!(keys("home", cx), [0i32; 0], "a button's no key");
    }

    /// Icons take a box of one size, there or not yet, so that what stands beside them lines up.
    #[gpui::test]
    fn an_icon_takes_its_box_and_the_rest_goes_beside_it(cx: &mut TestAppContext) {
        let line = |n: u32| {
            let picture = pui::Picture::Sent { picture: PictureId(n) };
            let text = Kind::Text { text: "x".repeat(n as usize * 9), style: TextStyle::Body };
            node(&format!("row{n}"), Kind::Row { children: vec![node(&format!("icon{n}"), Kind::Icon { picture }), node(&format!("name{n}"), text), slider(&format!("s{n}"), 40, true)] })
        };
        let host = PanelHost::open(Tree { root: node("root", Kind::Column { children: vec![line(1), line(2)] }) });
        let (_, view, window) = panel_window(cx, host);
        redraw(cx, &view, window);
        let drawn = |id: &str| view.read_with(cx, |v, _| v.panel.drawn(id).expect("drawn"));
        let (icon, name) = (drawn("icon1"), drawn("name1"));
        assert_eq!((icon.size.width, icon.size.height), (px(40.0), px(24.0)));
        assert!(name.left() >= icon.right(), "{icon:?} {name:?}");
        assert_eq!((drawn("s1").left(), drawn("s1").right()), (drawn("s2").left(), drawn("s2").right()));
    }

    /// Enter leaves the text selected, so that the arrows are the slider's at once and what is typed takes its place; so does
    /// a panel that opens with text. Without a slider the text stays as it is.
    #[gpui::test]
    fn after_enter_the_arrows_are_the_sliders_and_typing_begins_anew(cx: &mut TestAppContext) {
        let with = |id: &str| Tree { root: node("root", Kind::Column { children: vec![slider(id, 40, id == "a")] }) };
        let host = PanelHost::open(with("a"));
        let (shared, view, window) = panel_window(cx, host.clone());
        let slid = |value| PanelEvent::Component(pui::Event::Slid { id: "a".into(), value, done: true });
        host.told();
        cx.simulate_keystrokes(window, "3 0 enter right right");
        assert_eq!((host.told(), shared.text.borrow().as_str()), (vec![slid(41), slid(42)], "30"));
        cx.simulate_keystrokes(window, "5");
        assert_eq!(shared.text.borrow().as_str(), "5");
        cx.simulate_keystrokes(window, "0 ctrl-a left");
        assert_eq!(host.told(), [], "selected by the person, for the caret");
        // Also one that Enter was pressed on and that the person then selected again, by a key or by the pointer.
        cx.simulate_keystrokes(window, "enter end ctrl-a left enter ctrl-a right enter shift-right left enter end shift-home left");
        assert_eq!(host.told(), []);
        cx.simulate_keystrokes(window, "enter right");
        assert_eq!(host.told(), [slid(43)]);
        cx.simulate_keystrokes(window, "end left backspace");
        assert_eq!((host.told(), shared.text.borrow().as_str()), (vec![], "0"));

        *host.tree.borrow_mut() = Some(Rc::new(with("off")));
        redraw(cx, &view, window);
        cx.simulate_keystrokes(window, "enter 7");
        assert_eq!(shared.text.borrow().as_str(), "70");
        // As at an opening: the text is there before the first slider is.
        *shared.pending_text.borrow_mut() = Some("30".into());
        cx.update_window(window, |_, window, cx| view.update(cx, |v, cx| v.apply_pending(window, cx))).expect("the window");
        *host.tree.borrow_mut() = Some(Rc::new(with("a")));
        redraw(cx, &view, window);
        cx.simulate_keystrokes(window, "right");
        assert_eq!(host.told(), [slid(41)]);
    }

    /// A button in whose place a text field comes hands it the focus, and gets it back; one that is on takes none and tells
    /// nothing.
    #[gpui::test]
    fn the_focus_stays_with_an_id_that_changes_its_kind(cx: &mut TestAppContext) {
        let button = |id: &str, enabled| node(id, Kind::Button { label: "x".into(), enabled, strong: true });
        let tree = |first: Node| Tree { root: node("root", Kind::Row { children: vec![first, button("on", false), button("go", true)] }) };
        let host = PanelHost::open(tree(button("name", true)));
        let (_, view, window) = panel_window(cx, host.clone());
        let at = centre_of(cx, &view, "name");
        let on = centre_of(cx, &view, "on");
        host.told();
        let clicked = |id: &str| PanelEvent::Component(pui::Event::Clicked { id: id.into() });
        gpui::VisualTestContext::from_window(window, cx).simulate_click(on, Modifiers::none());
        gpui::VisualTestContext::from_window(window, cx).simulate_click(at, Modifiers::none());
        assert_eq!(host.told(), [clicked("name")]);
        let field = node("name", Kind::TextField { value: "a".into(), placeholder: String::new(), masked: false });
        *host.tree.borrow_mut() = Some(Rc::new(tree(field)));
        redraw(cx, &view, window);
        cx.simulate_keystrokes(window, "b enter");
        let event = |e| PanelEvent::Component(e);
        let (id, value) = (String::from("name"), String::from("ab"));
        assert_eq!(host.told(), [event(pui::Event::Changed { id: id.clone(), value: value.clone() }), event(pui::Event::Submitted { id, value })]);
        *host.tree.borrow_mut() = Some(Rc::new(tree(button("name", true))));
        redraw(cx, &view, window);
        assert_eq!(focused_control(cx, &view, window), Some("name".into()));
        cx.simulate_keystrokes(window, "down enter down");
        assert_eq!(host.told(), [clicked("go")], "past the one that is on");
        assert!(box_focused(cx, &view, window));
    }

    /// Left and Right in the empty box move the first slider that is on, and the focus stays in the box: what is typed next
    /// goes there, and from then on they are the caret's.
    #[gpui::test]
    fn the_arrows_in_the_empty_box_move_the_first_slider(cx: &mut TestAppContext) {
        let sliders = vec![slider("off", 10, false), slider("a", 40, true), slider("b", 60, true)];
        let host = PanelHost::open(Tree { root: node("root", Kind::Row { children: sliders }) });
        let (shared, view, window) = panel_window(cx, host.clone());
        let slid = |value| PanelEvent::Component(pui::Event::Slid { id: "a".into(), value, done: true });
        host.told();
        cx.simulate_keystrokes(window, "right right left");
        assert_eq!(host.told(), [slid(41), slid(42), slid(41)]);
        assert!(box_focused(cx, &view, window));
        cx.simulate_keystrokes(window, "shift-right home pageup");
        assert_eq!(host.told(), [], "no other key is");
        cx.simulate_keystrokes(window, "3 left 0 right left");
        assert_eq!((host.told(), shared.text.borrow().as_str()), (vec![], "03"));
        *host.tree.borrow_mut() = Some(Rc::new(Tree { root: slider("off", 10, false) }));
        cx.simulate_keystrokes(window, "right backspace backspace");
        redraw(cx, &view, window);
        cx.simulate_keystrokes(window, "left");
        assert_eq!(host.told(), [], "none is on");
    }

    /// The × beside the plug-in's name closes the plug-in: a click on it is told once, with the box's text kept for the
    /// host to clear; with no plug-in there is no ×.
    #[gpui::test]
    fn the_plugin_chips_close_is_told(cx: &mut TestAppContext) {
        let host = PanelHost::open(every_kind("开始", "", true));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let vcx = &mut gpui::VisualTestContext::from_window(window, cx);
        let close = vcx.debug_bounds("ft-chip-close").expect("a × on the plug-in's chip");
        assert!(close.bottom() < px(INPUT_HEIGHT), "in the input row: {close:?}");
        host.events.borrow_mut().clear();
        vcx.simulate_click(close.center(), Modifiers::none());
        let told = std::mem::take(&mut *host.events.borrow_mut());
        assert_eq!(told, [InputEvent::LeftDown { line: None, pin: None, double: false }, InputEvent::LeftUp { line: None, pin: None }, InputEvent::ChipClosed]);
        *host.tree.borrow_mut() = None;
        redraw(vcx, &view, window);
        assert!(vcx.debug_bounds("ft-chip-close").is_none());
    }

    /// A confirm step over an open panel hides the panel and keeps what the person typed in it; a panel that closed
    /// leaves nothing behind, under a step or not.
    #[gpui::test]
    fn a_covered_panel_comes_back_as_it_was(cx: &mut TestAppContext) {
        let host = PanelHost::open(every_kind("开始", "", true));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let name = centre_of(cx, &view, "name");
        let vcx = &mut gpui::VisualTestContext::from_window(window, cx);
        vcx.simulate_click(name, Modifiers::none());
        vcx.simulate_keystrokes("a b");
        let typed = |vcx: &mut gpui::VisualTestContext| view.read_with(vcx, |v, cx| v.panel.field_text("name", cx));
        host.covered.set(true);
        redraw(vcx, &view, window);
        assert!(box_focused(vcx, &view, window), "the step's keys are the box's");
        host.keys();
        vcx.simulate_keystrokes("enter");
        assert_eq!(host.keys(), [Key::Enter], "told to the host, not to the panel");
        redraw(vcx, &view, window);
        host.covered.set(false);
        redraw(vcx, &view, window);
        assert_eq!(typed(vcx), Some("ab".into()));
        host.covered.set(true);
        redraw(vcx, &view, window);
        *host.tree.borrow_mut() = None;
        host.covered.set(false);
        redraw(vcx, &view, window);
        assert_eq!(typed(vcx), None, "closed under the step");
    }

    /// Typing in a panel text field tells each change and Enter the submission, and leaves the input box alone.
    #[gpui::test]
    fn a_panel_field_tells_changes_and_enter_submits(cx: &mut TestAppContext) {
        let host = PanelHost::open(every_kind("开始", "", true));
        let (shared, view, window) = panel_window(cx, host.clone());
        let name = centre_of(cx, &view, "name");
        let vcx = &mut gpui::VisualTestContext::from_window(window, cx);
        vcx.simulate_click(name, Modifiers::none());
        host.told();
        vcx.simulate_keystrokes("a b");
        assert_eq!(
            host.told(),
            [PanelEvent::Component(pui::Event::Changed { id: "name".into(), value: "a".into() }), PanelEvent::Component(pui::Event::Changed { id: "name".into(), value: "ab".into() })]
        );
        vcx.simulate_keystrokes("enter");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::Submitted { id: "name".into(), value: "ab".into() })]);
        assert_eq!(*shared.text.borrow(), "", "the input box got nothing");
        assert!(host.keys().is_empty(), "Enter in a panel field is the field's");
    }

    /// `every_kind` with its field `name` masked or not.
    fn with_masked_name(mut tree: Tree, on: bool) -> Tree {
        if let Kind::Column { children } = &mut tree.root.kind {
            if let Kind::Row { children: bar } = &mut children[1].kind {
                if let Some(Kind::TextField { masked, .. }) = bar.iter_mut().find(|n| n.id == "name").map(|n| &mut n.kind) {
                    *masked = on;
                }
            }
        }
        tree
    }

    /// A masked field draws dots while the plug-in still gets what was typed; a new tree that unmasks it shows the
    /// text, the typed text kept.
    #[gpui::test]
    fn a_masked_panel_field_draws_dots_and_still_tells_the_value(cx: &mut TestAppContext) {
        let host = PanelHost::open(with_masked_name(every_kind("开始", "", true), true));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let name = centre_of(cx, &view, "name");
        let vcx = &mut gpui::VisualTestContext::from_window(window, cx);
        vcx.simulate_click(name, Modifiers::none());
        host.told();
        vcx.simulate_keystrokes("k 1");
        assert_eq!(host.told().last(), Some(&PanelEvent::Component(pui::Event::Changed { id: "name".into(), value: "k1".into() })));
        assert_eq!(view.read_with(vcx, |v, cx| v.panel.field_shown("name", cx)), Some("••".into()));
        *host.tree.borrow_mut() = Some(Rc::new(with_masked_name(every_kind("开始", "", true), false)));
        redraw(vcx, &view, window);
        assert_eq!(view.read_with(vcx, |v, cx| v.panel.field_shown("name", cx)), Some("k1".into()));
    }

    /// A plug-in may do something that costs at each press, so an Enter held down is one.
    #[gpui::test]
    fn an_enter_held_down_presses_once(cx: &mut TestAppContext) {
        let host = PanelHost::open(every_kind("开始", "", true));
        let (_shared, view, window) = panel_window(cx, host.clone());
        cx.simulate_keystrokes(window, "tab tab");
        assert_eq!(focused_control(cx, &view, window), Some("go".into()));
        host.told();
        let vcx = &mut gpui::VisualTestContext::from_window(window, cx);
        let enter = |is_held| gpui::KeyDownEvent { keystroke: gpui::Keystroke::parse("enter").unwrap(), is_held, prefer_character_input: false };
        vcx.simulate_event(enter(false));
        vcx.simulate_event(enter(true));
        vcx.simulate_event(enter(true));
        let pressed = || PanelEvent::Component(pui::Event::Clicked { id: "go".into() });
        assert_eq!(host.told(), [pressed()]);
        vcx.simulate_event(enter(false));
        assert_eq!(host.told(), [pressed()], "let go and pressed again");
    }

    /// Files dropped on a zone are told as the drop gave them, every path, whatever the zone accepts or how many it
    /// takes: the window's thread looks at none of them (the host filters them off it). A drop anywhere else on the panel
    /// is the only zone's; with two zones it is nobody's.
    #[gpui::test]
    fn dropped_files_are_told_as_dropped_on_a_zone(cx: &mut TestAppContext) {
        let host = PanelHost::open(every_kind("开始", "", true));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let zone = centre_of(cx, &view, "drop");
        let title = centre_of(cx, &view, "title");
        let paths = || ExternalPaths([PathBuf::from(r"C:\pics\a.png"), PathBuf::from(r"C:\docs\b.txt"), PathBuf::from(r"C:\pics\c.JPG")].into_iter().collect());
        let drop = |cx: &mut gpui::VisualTestContext, at: gpui::Point<Pixels>| {
            cx.simulate_event(FileDropEvent::Entered { position: at, paths: paths() });
            cx.simulate_event(FileDropEvent::Pending { position: at });
            cx.simulate_event(FileDropEvent::Submit { position: at });
            cx.simulate_event(FileDropEvent::Exited);
            cx.simulate_event(FileDropEvent::Ended);
        };
        let vcx = &mut gpui::VisualTestContext::from_window(window, cx);
        host.told();
        let all = || vec![PathBuf::from(r"C:\pics\a.png"), PathBuf::from(r"C:\docs\b.txt"), PathBuf::from(r"C:\pics\c.JPG")];
        drop(vcx, zone);
        assert_eq!(host.told(), [PanelEvent::Dropped { id: "drop".into(), paths: all() }]);
        drop(vcx, title);
        assert_eq!(host.told(), [PanelEvent::Dropped { id: "drop".into(), paths: all() }], "the panel's one zone takes it, once");
        let mut two = every_kind("开始", "", true);
        if let Kind::Column { children } = &mut two.root.kind {
            children.push(node("other", Kind::DropZone { label: "x".into(), accept: vec![], multiple: true, slim: false }));
        }
        *host.tree.borrow_mut() = Some(Rc::new(two));
        redraw(vcx, &view, window);
        drop(vcx, title);
        assert_eq!(host.told(), [], "either zone could be meant");
        *host.tree.borrow_mut() = Some(Rc::new(every_kind("开始", "", false)));
        redraw(vcx, &view, window);
        drop(vcx, zone);
        assert_eq!(host.told(), [PanelEvent::Dropped { id: "drop".into(), paths: all() }], "a zone that takes one file: the host keeps the first it takes");
    }

    /// Esc anywhere in the panel is the host's; when the host closes the panel and empties the box, the window
    /// forgets the panel and the box has the focus again.
    #[gpui::test]
    fn escape_goes_to_the_host_and_a_closed_panel_gives_the_box_the_focus(cx: &mut TestAppContext) {
        let host = PanelHost::open(every_kind("开始", "", true));
        let (shared, view, window) = panel_window(cx, host.clone());
        cx.simulate_keystrokes(window, "tab tab");
        assert_eq!(focused_control(cx, &view, window), Some("go".into()));
        host.events.borrow_mut().clear();
        cx.simulate_keystrokes(window, "escape");
        assert_eq!(host.keys(), [Key::Escape]);
        assert_eq!(focused_control(cx, &view, window), Some("go".into()), "the window itself changes nothing on Esc");
        // The host's answer: the panel closes and the box is emptied.
        *host.tree.borrow_mut() = None;
        set_text(cx, &shared, &view, window, "");
        redraw(cx, &view, window);
        assert!(box_focused(cx, &view, window), "the box has the focus");
        assert!(view.read_with(cx, |v, _| v.panel_tree.is_none()));
        assert_eq!(focused_control(cx, &view, window), None, "nothing of the panel is left");
        cx.simulate_keystrokes(window, "escape");
        assert_eq!(host.keys(), [Key::Escape], "the next Esc is the box's, for the host to hide the window");
    }

    /// A tree that replaces the one before keeps the focused control, a list's selected row, what the person typed
    /// in a field whose value did not change, and the panel's scroll; a field whose value changed shows the new
    /// value, and a focused control that went gives the focus back to the box.
    #[gpui::test]
    fn a_new_tree_keeps_focus_selection_text_and_scroll(cx: &mut TestAppContext) {
        let host = PanelHost::open(every_kind("开始", "", true));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let name = centre_of(cx, &view, "name");
        let vcx = &mut gpui::VisualTestContext::from_window(window, cx);
        vcx.simulate_click(name, Modifiers::none());
        vcx.simulate_keystrokes("x y");
        vcx.simulate_keystrokes("tab");
        assert_eq!(focused_control(vcx, &view, window), Some("go".into()));
        vcx.simulate_keystrokes("tab down");
        assert_eq!(focused_control(vcx, &view, window), Some("files".into()));
        assert_eq!(view.read_with(vcx, |v, _| v.panel.selected_row("files")), Some("f2".into()));
        vcx.simulate_keystrokes("tab");
        assert!(box_focused(vcx, &view, window), "Tab from the last control is the box");
        vcx.simulate_keystrokes("tab");
        assert_eq!(focused_control(vcx, &view, window), Some("name".into()), "and from the box the first control");
        vcx.simulate_keystrokes("shift-tab");
        assert!(box_focused(vcx, &view, window), "Shift+Tab from the first control is the box");
        vcx.simulate_keystrokes("shift-tab");
        assert_eq!(focused_control(vcx, &view, window), Some("files".into()), "and from the box the last");
        vcx.simulate_keystrokes("tab tab");
        assert_eq!(focused_control(vcx, &view, window), Some("name".into()));

        // The plug-in redraws with another label and the same field value: everything stays.
        *host.tree.borrow_mut() = Some(Rc::new(every_kind("再来", "", true)));
        redraw(vcx, &view, window);
        assert_eq!(focused_control(vcx, &view, window), Some("name".into()));
        assert_eq!(view.read_with(vcx, |v, cx| v.panel_field_text("name", cx)), Some("xy".into()), "what was typed stays");
        assert_eq!(view.read_with(vcx, |v, _| v.panel.selected_row("files")), Some("f2".into()));

        // A value the plug-in changed replaces the typed text.
        *host.tree.borrow_mut() = Some(Rc::new(every_kind("再来", "zz", true)));
        redraw(vcx, &view, window);
        assert_eq!(view.read_with(vcx, |v, cx| v.panel_field_text("name", cx)), Some("zz".into()));

        // The focused control goes: the box has the focus.
        vcx.simulate_keystrokes("tab");
        assert_eq!(focused_control(vcx, &view, window), Some("go".into()));
        let mut without_go = every_kind("再来", "zz", true);
        if let Kind::Column { children } = &mut without_go.root.kind {
            if let Kind::Row { children: bar } = &mut children[1].kind {
                bar.retain(|n| n.id != "go");
            }
        }
        *host.tree.borrow_mut() = Some(Rc::new(without_go));
        redraw(vcx, &view, window);
        assert!(box_focused(vcx, &view, window));
        assert_eq!(focused_control(vcx, &view, window), None);
    }

    /// The panel's scroll offset survives a new tree.
    #[gpui::test]
    fn the_scroll_survives_a_new_tree(cx: &mut TestAppContext) {
        let tall = |label: &str| Tree {
            root: node("root", Kind::Column { children: (0..80).map(|i| node(&format!("t{i}"), Kind::Text { text: format!("{label} {i}"), style: TextStyle::Body })).collect() }),
        };
        let host = PanelHost::open(tall("行"));
        let (_shared, view, window) = panel_window(cx, host.clone());
        view.read_with(cx, |v, _| v.panel.set_scroll_offset(point(px(0.0), px(-200.0))));
        redraw(cx, &view, window);
        cx.simulate_keystrokes(window, "a backspace");
        let before = view.read_with(cx, |v, _| v.panel.scroll_offset());
        assert!(before.y <= px(-100.0), "scrolled down: {before:?}");
        *host.tree.borrow_mut() = Some(Rc::new(tall("列")));
        redraw(cx, &view, window);
        cx.simulate_keystrokes(window, "a backspace");
        assert_eq!(view.read_with(cx, |v, _| v.panel.scroll_offset()), before);
    }

    /// The keys work the controls: Down from the box walks the controls, moves the row in a list, Left and Right
    /// choose a row button, Enter takes the row, the row button or presses the button.
    #[gpui::test]
    fn the_keyboard_works_the_controls_and_the_list(cx: &mut TestAppContext) {
        let host = PanelHost::open(every_kind("开始", "", true));
        let (_shared, view, window) = panel_window(cx, host.clone());
        host.events.borrow_mut().clear();
        cx.simulate_keystrokes(window, "down down");
        assert_eq!(focused_control(cx, &view, window), Some("go".into()));
        cx.simulate_keystrokes(window, "enter");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::Clicked { id: "go".into() })]);
        cx.simulate_keystrokes(window, "down");
        assert_eq!(focused_control(cx, &view, window), Some("files".into()));
        assert_eq!(view.read_with(cx, |v, _| v.panel.selected_row("files")), Some("f1".into()), "the first row to begin with");
        cx.simulate_keystrokes(window, "down down down");
        assert_eq!(view.read_with(cx, |v, _| v.panel.selected_row("files")), Some("f3".into()), "no further than the last row");
        cx.simulate_keystrokes(window, "up up");
        assert_eq!(view.read_with(cx, |v, _| v.panel.selected_row("files")), Some("f1".into()));
        cx.simulate_keystrokes(window, "right enter");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::RowButton { list: "files".into(), row: "f1".into(), button: "remove".into() })]);
        cx.simulate_keystrokes(window, "right right enter");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::RowButton { list: "files".into(), row: "f1".into(), button: "open".into() })], "no further than the last button");
        cx.simulate_keystrokes(window, "left left left enter");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::RowClicked { list: "files".into(), row: "f1".into() })]);
        cx.simulate_keystrokes(window, "down enter");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::RowClicked { list: "files".into(), row: "f2".into() })], "Down moves the row and the choice is the row again");
        cx.simulate_keystrokes(window, "down down");
        assert_eq!(focused_control(cx, &view, window), Some("files".into()), "Down in a list stays in the list");
        assert_eq!(view.read_with(cx, |v, _| v.panel.selected_row("files")), Some("f3".into()));
        cx.simulate_keystrokes(window, "tab");
        assert!(box_focused(cx, &view, window), "Tab past the last control is the box");
        cx.simulate_keystrokes(window, "up");
        assert_eq!(focused_control(cx, &view, window), Some("files".into()), "Up from the box is the last control");
        assert!(host.keys().is_empty(), "none of these keys reached the host as the box's");
        cx.simulate_keystrokes(window, "tab enter");
        assert_eq!(host.keys(), [Key::Enter], "Enter in the box with the panel open is told to the host");
    }

    /// Round 2, item 4: Enter on a list takes its selected row only while that row itself is wholly in sight, not
    /// the list around it. A list taller than the panel still takes its seen row at the first Enter; a row the keys
    /// move to is brought into sight; one scrolled out of the list's sight with the wheel is brought back by Enter,
    /// which takes nothing until it is seen.
    #[gpui::test]
    fn enter_takes_a_list_row_only_while_the_row_itself_is_seen(cx: &mut TestAppContext) {
        let rows: Vec<ListRow> = (0..30).map(|i| row(&format!("r{i}"), &format!("第 {i} 行"), &[])).collect();
        let host = PanelHost::open(Tree { root: node("root", Kind::Column { children: vec![node("list", Kind::List { rows })] }) });
        let (_shared, view, window) = panel_window(cx, host.clone());
        gpui::VisualTestContext::from_window(window, cx).simulate_resize(gpui::size(px(800.0), px(220.0)));
        redraw(cx, &view, window);
        let (list, panel) = view.read_with(cx, |v, _| (v.panel.drawn("list").unwrap(), v.panel.view_bounds()));
        assert!(list.size.height > panel.size.height, "the list is taller than the panel: {list:?} {panel:?}");
        let key = |cx: &mut TestAppContext, k: &str| {
            cx.simulate_keystrokes(window, k);
            redraw(cx, &view, window);
        };
        key(cx, "down");
        assert_eq!(focused_control(cx, &view, window), Some("list".into()));
        host.events.borrow_mut().clear();
        assert!(view.read_with(cx, |v, _| v.panel.row_seen("list", 0)));
        key(cx, "enter");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::RowClicked { list: "list".into(), row: "r0".into() })], "a list taller than the panel takes its seen row");
        for _ in 0..8 {
            key(cx, "down");
        }
        assert_eq!(view.read_with(cx, |v, _| v.panel.selected_row("list")), Some("r8".into()));
        assert!(view.read_with(cx, |v, _| v.panel.row_seen("list", 8)), "the keys bring the row they move to into sight");
        key(cx, "enter");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::RowClicked { list: "list".into(), row: "r8".into() })]);
        // The wheel scrolls the list so the selected row is out of its sight.
        view.read_with(cx, |v, _| v.panel.set_list_offset("list", point(px(0.0), px(-1000.0))));
        redraw(cx, &view, window);
        assert!(!view.read_with(cx, |v, _| v.panel.row_seen("list", 8)));
        key(cx, "enter");
        assert_eq!(host.told(), [], "an unseen row is not taken");
        assert!(view.read_with(cx, |v, _| v.panel.row_seen("list", 8)), "Enter brought it into sight");
        key(cx, "enter");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::RowClicked { list: "list".into(), row: "r8".into() })]);
        // The panel scrolled so the list's rows are above its view: the same.
        view.read_with(cx, |v, _| v.panel.set_scroll_offset(point(px(0.0), px(-10_000.0))));
        redraw(cx, &view, window);
        if !view.read_with(cx, |v, _| v.panel.row_seen("list", 8)) {
            key(cx, "enter");
            assert_eq!(host.told(), [], "not taken while the panel hides it");
            assert!(view.read_with(cx, |v, _| v.panel.row_seen("list", 8)));
        }
        key(cx, "enter");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::RowClicked { list: "list".into(), row: "r8".into() })]);
    }

    /// A large panel that is a row of a list and a column: the list stands at the side as high as the panel, and only the column
    /// scrolls. The keys work both.
    #[gpui::test]
    fn a_list_stands_at_the_side_of_a_large_panel(cx: &mut TestAppContext) {
        let rows: Vec<ListRow> = (0..30).map(|i| row(&format!("r{i}"), &format!("第 {i} 行"), &[])).collect();
        let button = |id: &str| node(id, Kind::Button { label: id.into(), enabled: true, strong: false });
        let long = node("long", Kind::Text { text: vec!["一行"; 60].join("\n"), style: TextStyle::Body });
        let main = node("main", Kind::Column { children: vec![button("top"), long, button("end")] });
        let host = PanelHost::open(Tree { root: node("root", Kind::Row { children: vec![node("list", Kind::List { rows }), main] }) });
        host.room.set(Some(500.0));
        let (_shared, view, window) = panel_window(cx, host.clone());
        gpui::VisualTestContext::from_window(window, cx).simulate_resize(gpui::size(px(980.0), px(640.0)));
        redraw(cx, &view, window);
        let drawn = |cx: &mut TestAppContext, id: &str| view.read_with(cx, |v, _| v.panel.drawn(id)).unwrap_or_else(|| panic!("{id} was drawn"));
        let (list, main, panel) = (drawn(cx, "list"), drawn(cx, "main"), view.read_with(cx, |v, _| v.panel.view_bounds()));
        assert_eq!((list.size.width, list.size.height), (px(crate::plugin_panel::SIDE_WIDTH), panel.size.height - px(2.0 * crate::plugin_panel::PAD)));
        assert!(list.right() < main.left() && main.right() <= panel.right() && main.size.width > px(600.0), "{list:?} {main:?} {panel:?}");
        assert!(main.size.height > panel.size.height, "there is something to scroll");

        let key = |cx: &mut TestAppContext, k: &str| {
            cx.simulate_keystrokes(window, k);
            redraw(cx, &view, window);
        };
        key(cx, "shift-tab");
        assert_eq!(focused_control(cx, &view, window), Some("end".into()));
        let (end, moved) = (drawn(cx, "end"), drawn(cx, "main"));
        assert!(end.bottom() <= panel.bottom() && moved.top() < main.top(), "the column scrolled to it");
        assert_eq!(drawn(cx, "list"), list, "the list stays");
        let offset = view.read_with(cx, |v, _| v.panel.scroll_offset());

        for k in ["tab", "tab"] {
            key(cx, k);
        }
        assert_eq!(focused_control(cx, &view, window), Some("list".into()));
        for _ in 0..20 {
            key(cx, "down");
        }
        assert!(view.read_with(cx, |v, _| v.panel.row_seen("list", 20)));
        assert_eq!(view.read_with(cx, |v, _| v.panel.scroll_offset()), offset, "the list scrolls alone");
        host.events.borrow_mut().clear();
        key(cx, "enter");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::RowClicked { list: "list".into(), row: "r20".into() })]);

        // What is typed after a press on a row is the box's.
        let at = centre_of(cx, &view, "list/r20");
        gpui::VisualTestContext::from_window(window, cx).simulate_click(at, gpui::Modifiers::none());
        redraw(cx, &view, window);
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::RowClicked { list: "list".into(), row: "r20".into() })]);
        assert!(box_focused(cx, &view, window));
        assert_eq!(view.read_with(cx, |v, _| v.panel.selected_row("list")), Some("r20".into()));

        // Another column is seen from its top.
        let tree = host.tree.borrow().clone().expect("the tree");
        let mut other = (*tree).clone();
        let Kind::Row { children } = &mut other.root.kind else { unreachable!("a row") };
        children[1].id = "other".into();
        host.tree.replace(Some(Rc::new(other)));
        redraw(cx, &view, window);
        assert_eq!(view.read_with(cx, |v, _| v.panel.scroll_offset()), gpui::Point::default());

        // Any other panel has them as a row does.
        host.room.set(None);
        redraw(cx, &view, window);
        assert_eq!(drawn(cx, "list").size.height, px(6.0 * 44.0 + 2.0));
    }

    /// A talk with `asked` questions, of which `taken` were taken from the box.
    fn talk(who: &str, asked: usize, taken: u32) -> Tree {
        let colours = pui::ChatColours { ground: [219, 230, 255], lights: [[120, 168, 255]; 4], edge: [[66, 133, 244]; 4] };
        let options: Vec<RowButton> = ["a", "b", "c"].map(|id| RowButton { id: id.into(), label: id.into() }).into();
        let faces = options.iter().map(|o| pui::ChatFace { option: o.id.clone(), picture: None, colours }).collect();
        let text = |id: String, text: &str| node(&id, Kind::Text { text: text.into(), style: TextStyle::Body });
        let mut children = vec![
            node("who", Kind::Choice { label: String::new(), options: options.clone(), chosen: who.into(), enabled: true, arrows: true }),
            node("model", Kind::Select { label: String::new(), options, chosen: "a".into(), placeholder: String::new(), enabled: true }),
        ];
        let mut turns = Vec::new();
        for i in 0..asked {
            children.push(text(format!("q{i}"), &"很长的问题\n".repeat(20)));
            children.push(text(format!("a{i}"), &"回答\n".repeat(30)));
            turns.push(pui::ChatTurn { question: format!("q{i}"), answer: vec![format!("a{i}")] });
        }
        children.push(text("does".into(), "按 Enter 提问"));
        children.push(node("do", Kind::Actions { actions: vec![action("ask", "", true), action("copy", "ctrl+b", true)] }));
        let group = pui::ChatGroup { from: "r1".into(), label: "今天".into() };
        let chat = pui::Chat { who: "who".into(), faces, model: "model".into(), groups: vec![group], open: "r1".into(), waiting: vec!["r2".into()], turns, begins: asked == 0, busy: false, taken };
        children.push(node("chat", Kind::Chat(Box::new(chat))));
        let rows = (0..30).map(|i| row(&format!("r{i}"), &format!("第 {i} 行"), &[])).collect();
        let tree = Tree { root: node("root", Kind::Row { children: vec![node("list", Kind::List { rows }), node(&format!("talk.{who}"), Kind::Column { children })] }) };
        tree.check().expect("a tree");
        tree
    }

    /// A panel that is a ticket, with a list of stubs under it.
    fn ticket(torn: bool, on_it: bool) -> Tree {
        let text = |id: &str, style| node(id, Kind::Text { text: id.into(), style });
        let button = |id: &str, strong| node(id, Kind::Button { label: id.into(), enabled: true, strong });
        let days = vec![RowButton { id: "one".into(), label: "1 天".into() }, RowButton { id: "week".into(), label: "7 天".into() }];
        let mut children = vec![node("drop", Kind::DropZone { label: "x".into(), accept: vec![], multiple: true, slim: false })];
        if on_it {
            children.extend([
                text("name", TextStyle::Title),
                node("files", Kind::List { rows: (0..3).map(|i| row(&format!("f{i}"), "很长的文件名".repeat(9).as_str(), &["cross"])).collect() }),
                text("left", TextStyle::Hint),
                node("bar", Kind::Progress { value: Some(0.4) }),
                node("days", Kind::Select { label: "保留".into(), options: days, chosen: "week".into(), placeholder: String::new(), enabled: true }),
                button("go", true),
                button("stop", false),
                text("waits", TextStyle::Body),
            ]);
        }
        children.push(node("kept", Kind::List { rows: (0..23).map(|i| row(&format!("k{i}"), "海报", &["copy", "delete"])).collect() }));
        let ids = |ids: &[&str]| if on_it { ids.iter().map(|i| i.to_string()).collect() } else { Vec::new() };
        let ticket = pui::Ticket { paper: ids(&["name", "files", "left", "bar"]), stub: ids(&["days", "go", "stop"]), torn, stopped: false, next: ids(&["waits"]), kept: "kept".into(), soon: vec!["k1".into()], over: vec!["k2".into()] };
        children.push(node("ticket", Kind::Ticket(Box::new(ticket))));
        let tree = Tree { root: node("root", Kind::Column { children }) };
        tree.check().expect("a tree");
        tree
    }

    /// The parts of a ticket stand on it, are pressed as anywhere, and the stub goes off when it is torn.
    #[gpui::test]
    fn a_ticket_has_its_parts_on_it_and_loses_its_stub(cx: &mut TestAppContext) {
        let host = PanelHost::open(ticket(false, true));
        host.room.set(Some(500.0));
        let (_shared, view, window) = panel_window(cx, host.clone());
        gpui::VisualTestContext::from_window(window, cx).simulate_resize(gpui::size(px(980.0), px(640.0)));
        redraw(cx, &view, window);
        host.events.borrow_mut().clear();
        let drawn = |cx: &mut TestAppContext, id: &str| view.read_with(cx, |v, _| v.panel.drawn(id)).unwrap_or_else(|| panic!("{id} was drawn"));
        let row_button = |list: &str, row: &str, button: &str| [PanelEvent::Component(pui::Event::RowButton { list: list.into(), row: row.into(), button: button.into() })];
        let click = |cx: &mut TestAppContext, id: &str| {
            // The buttons of a row are there once the pointer is on it.
            let at = centre_of(cx, &view, id);
            gpui::VisualTestContext::from_window(window, cx).simulate_mouse_move(at, None, Modifiers::none());
            redraw(cx, &view, window);
            gpui::VisualTestContext::from_window(window, cx).simulate_click(at, Modifiers::none());
            redraw(cx, &view, window);
        };

        let (bar, left, files, go, days, waits, kept) = (drawn(cx, "bar"), drawn(cx, "left"), drawn(cx, "files"), drawn(cx, "go"), drawn(cx, "days"), drawn(cx, "waits"), drawn(cx, "kept"));
        assert!(files.bottom() <= left.top() && left.bottom() <= bar.top() && bar.bottom() < waits.top() && waits.bottom() < kept.top(), "{files:?} {left:?} {bar:?} {waits:?} {kept:?}");
        assert!(bar.right() < go.left() && days.bottom() < go.top() && go.size.width > px(180.0), "{bar:?} {days:?} {go:?}");
        assert!(view.read_with(cx, |v, _| v.panel.drawn("drop")).is_none(), "the whole panel takes files");
        let (first, second, third) = (drawn(cx, "files/f0"), drawn(cx, "files/f1"), drawn(cx, "files/f2"));
        assert!(first.right() <= second.left() + px(0.5) && first.top() == second.top() && third.top() >= first.bottom() && second.right() < go.left(), "two side by side: {first:?} {second:?} {third:?}");
        let (one, five, six) = (drawn(cx, "kept/k0"), drawn(cx, "kept/k4"), drawn(cx, "kept/k5"));
        assert!(one.top() == five.top() && six.top() > one.bottom() && five.right() <= px(980.0), "{one:?} {five:?} {six:?}");

        click(cx, "files/f1/cross");
        assert_eq!(host.told(), row_button("files", "f1", "cross"));
        click(cx, "go");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::Clicked { id: "go".into() })]);
        // A select is its words, and opens a menu as any does.
        click(cx, "days/box");
        let menu = drawn(cx, "days/menu/week");
        assert!(menu.right() <= px(980.0) && menu.bottom() <= px(640.0), "{menu:?}");
        cx.simulate_keystrokes(window, "up enter");
        redraw(cx, &view, window);
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::Chosen { id: "days".into(), option: "one".into() })]);

        // The keys go through the stubs, which are scrolled to, and to their buttons.
        click(cx, "kept/k0");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::RowClicked { list: "kept".into(), row: "k0".into() })]);
        cx.simulate_keystrokes(window, "shift-tab tab");
        redraw(cx, &view, window);
        while focused_control(cx, &view, window) != Some("kept".into()) {
            cx.simulate_keystrokes(window, "tab");
            redraw(cx, &view, window);
        }
        for _ in 0..22 {
            cx.simulate_keystrokes(window, "down");
            redraw(cx, &view, window);
        }
        redraw(cx, &view, window);
        let (last, panel) = (drawn(cx, "kept/k22"), view.read_with(cx, |v, _| v.panel.view_bounds()));
        assert!(last.top() >= panel.top() && last.bottom() <= panel.bottom(), "{last:?} {panel:?}");
        cx.simulate_keystrokes(window, "right enter");
        assert_eq!(host.told(), row_button("kept", "k22", "copy"));

        // Torn, the stub goes; a new ticket has its own.
        let before = drawn(cx, "go").left() - drawn(cx, "bar").right();
        let settle = |cx: &mut TestAppContext| {
            for _ in 0..12 {
                std::thread::sleep(std::time::Duration::from_millis(45));
                redraw(cx, &view, window);
            }
        };
        host.tree.replace(Some(Rc::new(ticket(true, true))));
        settle(cx);
        assert_eq!(drawn(cx, "go").left() - drawn(cx, "bar").right(), before + px(20.0));
        host.tree.replace(Some(Rc::new(ticket(false, true))));
        settle(cx);
        assert_eq!(drawn(cx, "go").left() - drawn(cx, "bar").right(), before);

        // In a narrow window the stub is narrower too, and nothing on it is on the paper.
        gpui::VisualTestContext::from_window(window, cx).simulate_resize(gpui::size(px(420.0), px(640.0)));
        redraw(cx, &view, window);
        let (bar, go) = (drawn(cx, "bar"), drawn(cx, "go"));
        assert!(bar.right() < go.left() && bar.size.width > px(100.0) && go.right() < px(420.0), "{bar:?} {go:?}");
        gpui::VisualTestContext::from_window(window, cx).simulate_resize(gpui::size(px(980.0), px(640.0)));
        redraw(cx, &view, window);

        // With nothing on the ticket the stubs have the panel, and one that is not large has all of it one under the other.
        host.tree.replace(Some(Rc::new(ticket(false, false))));
        redraw(cx, &view, window);
        redraw(cx, &view, window);
        assert!(drawn(cx, "kept/k22").bottom() <= px(640.0 - footer::HEIGHT));
        host.tree.replace(Some(Rc::new(ticket(false, true))));
        host.room.set(None);
        redraw(cx, &view, window);
        assert!(drawn(cx, "drop").bottom() <= drawn(cx, "name").top() && drawn(cx, "bar").bottom() <= drawn(cx, "days").top());
    }

    fn type_in(cx: &mut TestAppContext, window: gpui::AnyWindowHandle, text: &str) {
        gpui::VisualTestContext::from_window(window, cx).simulate_input(text);
    }

    fn talk_window(cx: &mut TestAppContext) -> (Rc<PanelHost>, Rc<Shared>, Entity<InputWindow>, gpui::AnyWindowHandle) {
        let host = PanelHost::open(talk("b", 0, 0));
        host.room.set(Some(500.0));
        host.lines.set(true);
        let (shared, view, window) = panel_window(cx, host.clone());
        gpui::VisualTestContext::from_window(window, cx).simulate_resize(gpui::size(px(980.0), px(640.0)));
        redraw(cx, &view, window);
        host.events.borrow_mut().clear();
        (host, shared, view, window)
    }

    #[gpui::test]
    fn a_talk_has_the_signs_in_the_middle_and_then_the_last_question_at_the_top(cx: &mut TestAppContext) {
        let (host, _shared, view, window) = talk_window(cx);
        let drawn = |cx: &mut TestAppContext, id: &str| view.read_with(cx, |v, _| v.panel.drawn(id)).unwrap_or_else(|| panic!("{id} was drawn"));
        let sign = |cx: &mut TestAppContext, id: &str| drawn(cx, &format!("who/{id}/sign")).center();
        let (a, b, c) = (sign(cx, "a"), sign(cx, "b"), sign(cx, "c"));
        let list = drawn(cx, "list");
        assert!(a.x < b.x && b.x < c.x && (b.x - a.x - (c.x - b.x)).abs() < px(1.0) && b.x > list.right() + px(300.0), "{a:?} {b:?} {c:?} {list:?}");
        assert!(list.top() > px(INPUT_HEIGHT) && list.bottom() < px(640.0 - footer::HEIGHT), "the list is under the input row");

        // The arrows are for whom to ask, and a press on a sign too.
        cx.simulate_keystrokes(window, "right");
        let chosen = |id: &str| [PanelEvent::Component(pui::Event::Chosen { id: "who".into(), option: id.into() })];
        assert_eq!(host.told(), chosen("c"));
        gpui::VisualTestContext::from_window(window, cx).simulate_click(a, Modifiers::none());
        assert_eq!(host.told(), chosen("a"));
        assert!(box_focused(cx, &view, window));
        gpui::VisualTestContext::from_window(window, cx).simulate_click(centre_of(cx, &view, "list/r3"), Modifiers::none());
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::RowClicked { list: "list".into(), row: "r3".into() })]);
        assert!(box_focused(cx, &view, window));

        // Another talk is seen at once from its last question on.
        host.tree.replace(Some(Rc::new(talk("c", 3, 0))));
        for _ in 0..4 {
            redraw(cx, &view, window);
        }
        let (panel, last, first) = (view.read_with(cx, |v, _| v.panel.view_bounds()), drawn(cx, "q2"), drawn(cx, "q0"));
        assert!((last.top() - panel.top()).abs() < px(24.0), "{last:?} {panel:?}");
        assert!(first.bottom() < panel.top(), "the older ones are above");
        // The long one is cut short until it is pressed.
        let more = centre_of(cx, &view, "q2/whole");
        gpui::VisualTestContext::from_window(window, cx).simulate_click(more, Modifiers::none());
        redraw(cx, &view, window);
        assert!(drawn(cx, "q2").size.height > last.size.height + px(100.0));
    }

    /// In a window that is narrow and low the signs are beside the name of the model, and go with what is scrolled under them.
    #[gpui::test]
    fn a_talk_in_a_small_window_has_nothing_on_the_signs(cx: &mut TestAppContext) {
        let (host, _shared, view, window) = talk_window(cx);
        let drawn = |cx: &mut TestAppContext, id: &str| view.read_with(cx, |v, _| v.panel.drawn(id)).unwrap_or_else(|| panic!("{id} was drawn"));
        gpui::VisualTestContext::from_window(window, cx).simulate_resize(gpui::size(px(716.0), px(330.0)));
        redraw(cx, &view, window);
        let (sign, model) = (drawn(cx, "who/b/sign"), drawn(cx, "model/box"));
        gpui::VisualTestContext::from_window(window, cx).simulate_mouse_move(point(px(300.0), px(150.0)), None, Modifiers::none());
        redraw(cx, &view, window);
        gpui::VisualTestContext::from_window(window, cx).simulate_event(gpui::ScrollEvent {
            position: point(px(300.0), px(150.0)),
            delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-40.0))),
            ..Default::default()
        });
        redraw(cx, &view, window);
        let (now, under) = (drawn(cx, "who/b/sign").top() - sign.top(), drawn(cx, "model/box").top() - model.top());
        assert!(now < px(-10.0) && (now - under).abs() < px(0.5), "{now:?} {under:?} {sign:?} {model:?} {:?}", view.read_with(cx, |v, _| (v.panel.view_bounds(), v.panel.scroll_offset())));

        let mut tree = talk("b", 1, 0);
        let Kind::Row { children } = &mut tree.root.kind else { unreachable!() };
        let Kind::Column { children } = &mut children[1].kind else { unreachable!() };
        let Kind::Select { options, .. } = &mut children[1].kind else { unreachable!() };
        options[0].label = "很长的模型名".repeat(10);
        host.tree.replace(Some(Rc::new(tree)));
        for _ in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(4));
            redraw(cx, &view, window);
        }
        let (sign, model) = (drawn(cx, "who/a/sign"), drawn(cx, "model/box"));
        assert!(sign.left() >= model.right() && model.size.width > px(80.0), "{sign:?} {model:?}");
    }

    /// The box of a plug-in that takes line breaks: it grows, a long text that is pasted is a card, and all of it is gone
    /// when the question is.
    #[gpui::test]
    fn the_box_of_a_talk_has_lines_and_cards(cx: &mut TestAppContext) {
        let (host, shared, view, window) = talk_window(cx);
        let typed = |host: &PanelHost| host.events.borrow_mut().drain(..).filter_map(|e| if let InputEvent::TextChanged(t) = e { Some(t) } else { None }).next_back();
        let top = |cx: &mut TestAppContext| view.read_with(cx, |v, _| v.panel.drawn("list")).expect("the list").top();
        let one = top(cx);
        type_in(cx, window, "一");
        cx.simulate_keystrokes(window, "shift-enter");
        type_in(cx, window, "二");
        redraw(cx, &view, window);
        assert_eq!(typed(&host).as_deref(), Some("一\n二"));
        assert_eq!(top(cx), one + px(cards::LINE));
        // Up is the box's while there is a line to go to.
        cx.simulate_keystrokes(window, "up");
        assert!(host.told().is_empty() && box_focused(cx, &view, window));

        let long: String = (0..12).map(|i| format!("    第 {i} 行\n")).collect();
        cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(long.clone())));
        cx.simulate_keystrokes(window, "ctrl-v");
        redraw(cx, &view, window);
        assert_eq!(typed(&host), Some(format!("{long}\n\n一\n二")));
        assert_eq!(top(cx), one + px(cards::LINE + cards::ROW));
        // Pressed, it is in the box, which shows six lines of it.
        let mut visual = gpui::VisualTestContext::from_window(window, cx);
        let card = visual.debug_bounds("ft-card-0").expect("the card");
        visual.simulate_click(card.center() - point(px(20.0), px(0.0)), Modifiers::none());
        redraw(cx, &view, window);
        assert_eq!(top(cx), one + px(5.0 * cards::LINE));
        assert!(typed(&host).is_some_and(|t| t.contains("第 11 行") && t.starts_with('一')));

        // The question went: the box is empty.
        cx.simulate_keystrokes(window, "enter");
        host.events.borrow_mut().clear();
        host.tree.replace(Some(Rc::new(talk("b", 1, 1))));
        redraw(cx, &view, window);
        redraw(cx, &view, window);
        assert_eq!(typed(&host).as_deref(), Some(""));
        assert_eq!((shared.text.borrow().as_str(), top(cx)), ("", one));
        // What is typed after the press stays.
        type_in(cx, window, "三");
        cx.simulate_keystrokes(window, "enter");
        type_in(cx, window, "四");
        // So does it where the person only puts the caret elsewhere in it.
        let mut visual = gpui::VisualTestContext::from_window(window, cx);
        visual.simulate_click(point(px(400.0), px(INPUT_HEIGHT / 2.0)), Modifiers::none());
        // Or has another action done.
        cx.simulate_keystrokes(window, "ctrl-b");
        assert!(host.told().contains(&PanelEvent::Component(pui::Event::Acted { id: "do".into(), action: "copy".into() })));
        host.tree.replace(Some(Rc::new(talk("b", 2, 2))));
        redraw(cx, &view, window);
        assert_eq!(shared.text.borrow().as_str(), "三四");
        // A press on the action sends it as Enter does.
        let send = centre_of(cx, &view, "do/ask");
        gpui::VisualTestContext::from_window(window, cx).simulate_click(send, Modifiers::none());
        host.tree.replace(Some(Rc::new(talk("b", 3, 3))));
        redraw(cx, &view, window);
        assert_eq!(shared.text.borrow().as_str(), "");

        // A card alone goes with Backspace.
        set_text(cx, &shared, &view, window, "");
        cx.simulate_keystrokes(window, "ctrl-v");
        assert_eq!(shared.text.borrow().as_str(), long);
        cx.simulate_keystrokes(window, "backspace");
        assert_eq!(shared.text.borrow().as_str(), "");
    }

    /// What was pasted before the plug-in is open has its breaks when it is, and is a card where it is long.
    #[gpui::test]
    fn a_text_pasted_before_keeps_its_lines(cx: &mut TestAppContext) {
        let host = PanelHost::open(talk("b", 0, 0));
        let (shared, view, window) = panel_window(cx, host.clone());
        let long: String = (0..12).map(|i| format!("第 {i} 行\n")).collect();
        cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(long.clone())));
        type_in(cx, window, "ai 看看 ");
        cx.simulate_keystrokes(window, "ctrl-v");
        let is = shared.text.borrow().clone();
        assert!(!is.contains('\n') && is.contains("第 11 行"));
        let whole = shared.pasted.borrow().restore(&is).trim_start_matches("ai ").trim().to_string();
        assert_eq!(whole, format!("看看 {}", long.trim_end()));
        // The host opens the plug-in with it.
        view.update(cx, |v, cx| v.field.update(cx, |f, cx| f.set_text(&whole, cx)));
        *shared.text.borrow_mut() = whole;
        host.room.set(Some(500.0));
        host.lines.set(true);
        redraw(cx, &view, window);
        assert_eq!(shared.text.borrow().as_str(), format!("{}\n\n看看", long.trim_end()));
        assert_eq!(view.read_with(cx, |v, cx| v.field.read(cx).text().to_string()), "看看");
    }

    /// Fix round 1, item 6: a long panel scrolls to the control Tab moves to, so the button below the fold is in
    /// sight before Enter presses it; one scrolled out of sight since it took the focus is brought back by Enter,
    /// which presses nothing until it is seen.
    #[gpui::test]
    fn the_focus_scrolls_into_sight_and_enter_presses_only_what_is_seen(cx: &mut TestAppContext) {
        let mut children: Vec<Node> = vec![node("top", Kind::Button { label: "上".into(), enabled: true, strong: false })];
        children.extend((0..40).map(|i| node(&format!("t{i}"), Kind::Text { text: format!("行 {i}"), style: TextStyle::Body })));
        children.push(node("far", Kind::Button { label: "下面的按钮".into(), enabled: true, strong: false }));
        let host = PanelHost::open(Tree { root: node("root", Kind::Column { children }) });
        let (_shared, view, window) = panel_window(cx, host.clone());
        let in_sight = |cx: &mut TestAppContext, id: &str| {
            let (b, v) = view.read_with(cx, |v, _| (v.panel.drawn(id).unwrap(), v.panel.view_bounds()));
            b.top() >= v.top() - px(0.5) && b.bottom() <= v.bottom() + px(0.5)
        };
        assert!(in_sight(cx, "top") && !in_sight(cx, "far"), "the far button starts out of sight");
        host.events.borrow_mut().clear();
        cx.simulate_keystrokes(window, "shift-tab");
        assert_eq!(focused_control(cx, &view, window), Some("far".into()));
        redraw(cx, &view, window);
        assert!(view.read_with(cx, |v, _| v.panel.scroll_offset()).y < px(0.0), "scrolled down");
        assert!(in_sight(cx, "far"), "the focused button is in sight");
        cx.simulate_keystrokes(window, "enter");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::Clicked { id: "far".into() })]);
        // Tab round to the first: it scrolls back up.
        cx.simulate_keystrokes(window, "tab tab");
        assert_eq!(focused_control(cx, &view, window), Some("top".into()));
        redraw(cx, &view, window);
        assert!(in_sight(cx, "top"));
        // Scrolled away with the focus left on it (the wheel): Enter brings it back and presses nothing.
        view.read_with(cx, |v, _| v.panel.set_scroll_offset(point(px(0.0), px(-10_000.0))));
        redraw(cx, &view, window);
        assert!(!in_sight(cx, "top"));
        host.events.borrow_mut().clear();
        cx.simulate_keystrokes(window, "enter");
        assert_eq!(host.told(), [], "not pressed while out of sight");
        redraw(cx, &view, window);
        assert!(in_sight(cx, "top"));
        cx.simulate_keystrokes(window, "enter");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::Clicked { id: "top".into() })]);
    }

    /// A list's chosen row button is kept by its id: a tree that reorders the row's buttons leaves the same button
    /// chosen, and one whose button went makes the row the choice again.
    #[gpui::test]
    fn the_chosen_row_button_is_kept_by_its_id(cx: &mut TestAppContext) {
        let list = |buttons: &[&str]| Tree { root: node("root", Kind::Column { children: vec![node("files", Kind::List { rows: vec![row("f1", "a.png", buttons)] })] }) };
        let host = PanelHost::open(list(&["remove", "open"]));
        let (_shared, view, window) = panel_window(cx, host.clone());
        cx.simulate_keystrokes(window, "tab right");
        *host.tree.borrow_mut() = Some(Rc::new(list(&["open", "share", "remove"])));
        redraw(cx, &view, window);
        host.events.borrow_mut().clear();
        cx.simulate_keystrokes(window, "enter");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::RowButton { list: "files".into(), row: "f1".into(), button: "remove".into() })]);
        *host.tree.borrow_mut() = Some(Rc::new(list(&["open"])));
        redraw(cx, &view, window);
        cx.simulate_keystrokes(window, "enter");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::RowClicked { list: "files".into(), row: "f1".into() })]);
    }

    #[gpui::test]
    fn a_replacement_row_does_not_inherit_the_previous_rows_button(cx: &mut TestAppContext) {
        let list = |id: &str| column(vec![node("files", Kind::List { rows: vec![row(id, id, &["remove"])] })]);
        let host = PanelHost::open(list("a"));
        let (_shared, view, window) = panel_window(cx, host.clone());
        cx.simulate_keystrokes(window, "tab right");
        *host.tree.borrow_mut() = Some(Rc::new(list("b")));
        redraw(cx, &view, window);
        host.events.borrow_mut().clear();
        cx.simulate_keystrokes(window, "enter");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::RowClicked { list: "files".into(), row: "b".into() })]);
    }

    #[test]
    fn marks_become_joined_byte_ranges() {
        assert_eq!(mark_ranges("微信", &[0, 1]), vec![0..6]);
        assert_eq!(mark_ranges("Visual Studio Code", &[0, 7, 14]), vec![0..1, 7..8, 14..15]);
        assert_eq!(mark_ranges("QQ音乐", &[0, 1, 2, 3]), vec![0..8]);
        assert_eq!(mark_ranges("abc", &[9]), Vec::<Range<usize>>::new());
    }

    fn toggle(id: &str, on: bool, check: bool, enabled: bool) -> Node {
        node(id, Kind::Toggle { label: "声音".into(), on, check, enabled })
    }

    fn select(id: &str, options: &[&str], chosen: &str, enabled: bool) -> Node {
        node(id, Kind::Select { label: "语言".into(), options: options.iter().map(|o| RowButton { id: (*o).into(), label: (*o).into() }).collect(), chosen: chosen.into(), placeholder: "选一个".into(), enabled })
    }

    fn area(id: &str, value: &str) -> Node {
        node(id, Kind::TextArea { value: value.into(), placeholder: "写点什么".into(), lines: 3 })
    }

    fn action(id: &str, shortcut: &str, enabled: bool) -> pui::Action {
        pui::Action { id: id.into(), label: id.into(), shortcut: shortcut.into(), enabled, danger: false }
    }

    fn column(children: Vec<Node>) -> Tree {
        Tree { root: node("root", Kind::Column { children }) }
    }

    fn click(cx: &mut TestAppContext, view: &Entity<InputWindow>, window: gpui::AnyWindowHandle, id: &str) {
        let at = centre_of(cx, view, id);
        gpui::VisualTestContext::from_window(window, cx).simulate_click(at, Modifiers::none());
    }

    fn menu(cx: &TestAppContext, view: &Entity<InputWindow>) -> (Option<String>, Option<String>) {
        view.read_with(cx, |v, _| (v.panel.menu_of().map(str::to_string), v.panel.menu_at().map(str::to_string)))
    }

    /// A toggle says what it is to be by a press anywhere on it, Space or Enter, and is drawn as the tree has it.
    #[gpui::test]
    fn a_toggle_is_flipped_by_a_press_and_by_the_keys(cx: &mut TestAppContext) {
        let host = PanelHost::open(column(vec![toggle("a", false, false, true), toggle("b", true, true, true), toggle("off", true, false, false)]));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let switched = |id: &str, on| PanelEvent::Component(pui::Event::Switched { id: id.into(), on });
        host.told();
        for id in ["a", "b", "off"] {
            click(cx, &view, window, id);
        }
        assert_eq!(host.told(), [switched("a", true), switched("b", false)]);
        assert_eq!(focused_control(cx, &view, window).as_deref(), Some("b"));
        cx.simulate_keystrokes(window, "space enter up space");
        assert_eq!(host.told(), [switched("b", false), switched("b", false), switched("a", true)], "until the tree says another");
        cx.simulate_keystrokes(window, "down tab");
        assert!(box_focused(cx, &view, window), "one that is off is no stop");
    }

    /// A select opens under a press or a key and tells an option other than the chosen one; Esc and a press beside it close
    /// the menu alone.
    #[gpui::test]
    fn a_select_opens_its_options_and_tells_another_one(cx: &mut TestAppContext) {
        let tree = |options: &[&str], chosen: &str| column(vec![select("lang", options, chosen, true), select("off", &["x"], "", false), node("go", Kind::Button { label: "开始".into(), enabled: true, strong: false })]);
        let host = PanelHost::open(tree(&["a", "b", "c"], "b"));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let chosen = |option: &str| PanelEvent::Component(pui::Event::Chosen { id: "lang".into(), option: option.into() });
        host.told();
        click(cx, &view, window, "off/box");
        assert_eq!(menu(cx, &view), (None, None));
        click(cx, &view, window, "lang/box");
        assert_eq!(menu(cx, &view), (Some("lang".into()), Some("b".into())), "on the chosen one");
        click(cx, &view, window, "lang/menu/c");
        assert_eq!((host.told(), menu(cx, &view).0), (vec![chosen("c")], None));
        assert_eq!(focused_control(cx, &view, window).as_deref(), Some("lang"));

        cx.simulate_keystrokes(window, "enter up up enter");
        assert_eq!(host.told(), [chosen("a")], "no further than the first");
        cx.simulate_keystrokes(window, "space enter");
        assert_eq!((host.told(), menu(cx, &view).0), (vec![], None), "the chosen one again is nothing new");
        cx.simulate_keystrokes(window, "space escape");
        assert_eq!((host.keys(), menu(cx, &view).0), (vec![], None), "the panel stays open");
        assert_eq!(focused_control(cx, &view, window).as_deref(), Some("lang"));

        // A press beside the menu closes it and presses nothing.
        cx.simulate_keystrokes(window, "space");
        let go = centre_of(cx, &view, "go");
        let bottom = view.read_with(cx, |v, _| v.panel.view_bounds()).bottom() - px(2.0);
        gpui::VisualTestContext::from_window(window, cx).simulate_click(point(go.x, bottom), Modifiers::none());
        assert_eq!((host.told(), menu(cx, &view).0), (vec![], None));

        // The options changed under the menu: it stays, on one that is there; with the select gone it goes, and the box has
        // the keys.
        cx.simulate_keystrokes(window, "space");
        *host.tree.borrow_mut() = Some(Rc::new(tree(&["c", "d"], "")));
        redraw(cx, &view, window);
        assert_eq!(menu(cx, &view), (Some("lang".into()), Some("c".into())));
        *host.tree.borrow_mut() = Some(Rc::new(column(vec![])));
        redraw(cx, &view, window);
        assert_eq!(menu(cx, &view).0, None);
        assert!(box_focused(cx, &view, window));
    }

    /// The menu of a select far down in a small window is inside the window, and shows the option the keys go to.
    #[gpui::test]
    fn a_long_menu_stays_in_the_window_and_scrolls(cx: &mut TestAppContext) {
        let names: Vec<String> = (0..200).map(|i| format!("option{i}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let host = PanelHost::open(column(vec![select("many", &names, "", true)]));
        let (_shared, view, window) = panel_window(cx, host.clone());
        cx.simulate_keystrokes(window, "tab space end");
        redraw(cx, &view, window);
        let last = view.read_with(cx, |v, _| v.panel.drawn("many/menu/option199")).unwrap();
        let room = cx.update_window(window, |_, window, _| window.viewport_size()).unwrap();
        assert!(last.top() >= px(0.0) && last.bottom() <= room.height && last.right() <= room.width, "{last:?} in {room:?}");
        host.told();
        cx.simulate_keystrokes(window, "enter");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::Chosen { id: "many".into(), option: "option199".into() })]);
    }

    /// A tree that comes while the menu is open: the item the keys are on is brought back into sight when it is elsewhere, and
    /// the menu of another kind with the same id is not this one.
    #[gpui::test]
    fn an_open_menu_follows_the_tree(cx: &mut TestAppContext) {
        let names: Vec<String> = (0..40).map(|i| format!("option{i}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let host = PanelHost::open(column(vec![select("m", &names, "", true)]));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let inside = |cx: &mut TestAppContext, item: &str| {
            let place = |id: &str| view.read_with(cx, |v, _| v.panel.drawn(id)).unwrap();
            let (item, first) = (place(&format!("m/menu/{item}")), place("m/box"));
            // Eight at most are in sight, under the box.
            item.top() >= first.bottom() && item.bottom() <= first.bottom() + px(8.0 * 30.0 + 14.0)
        };
        cx.simulate_keystrokes(window, "tab space end");
        redraw(cx, &view, window);
        assert!(inside(cx, "option39") && !inside(cx, "option0"));
        *host.tree.borrow_mut() = Some(Rc::new(column(vec![select("m", &names[..39], "", true)])));
        redraw(cx, &view, window);
        assert_eq!(menu(cx, &view).1.as_deref(), Some("option0"));
        assert!(inside(cx, "option0"), "the last one went, and the first is seen");
        let turned: Vec<&str> = names.iter().rev().copied().collect();
        *host.tree.borrow_mut() = Some(Rc::new(column(vec![select("m", &turned, "", true)])));
        redraw(cx, &view, window);
        assert_eq!(menu(cx, &view).1.as_deref(), Some("option0"));
        assert!(inside(cx, "option0"), "it is the last now");

        host.told();
        let bar = Kind::Actions { actions: vec![action("option0", "", true), action("b", "", true)] };
        *host.tree.borrow_mut() = Some(Rc::new(column(vec![node("m", bar)])));
        redraw(cx, &view, window);
        assert_eq!((menu(cx, &view).0, host.told()), (None, vec![]));
    }

    /// In a text area Enter is a new line and the arrows are its own; Ctrl+Enter submits it, Tab leaves it.
    #[gpui::test]
    fn a_text_area_has_enter_and_the_arrows_for_itself(cx: &mut TestAppContext) {
        let host = PanelHost::open(column(vec![area("note", ""), node("go", Kind::Button { label: "开始".into(), enabled: true, strong: false })]));
        let (shared, view, window) = panel_window(cx, host.clone());
        cx.simulate_keystrokes(window, "tab a enter b up x");
        assert_eq!(view.read_with(cx, |v, cx| v.panel_field_text("note", cx)).as_deref(), Some("ax\nb"));
        assert_eq!(focused_control(cx, &view, window).as_deref(), Some("note"));
        host.told();
        cx.simulate_keystrokes(window, "ctrl-enter");
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::Submitted { id: "note".into(), value: "ax\nb".into() })]);
        cx.simulate_keystrokes(window, "left right");
        let enter = gpui::KeyDownEvent { keystroke: gpui::Keystroke::parse("enter").unwrap(), is_held: true, prefer_character_input: false };
        gpui::VisualTestContext::from_window(window, cx).simulate_event(enter);
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::Changed { id: "note".into(), value: "ax\n\nb".into() })], "a key held down writes on");
        cx.simulate_keystrokes(window, "tab");
        assert_eq!(focused_control(cx, &view, window).as_deref(), Some("go"));
        assert_eq!(*shared.text.borrow(), "");

        // The same id as another kind of field is another field, with the text that was typed where it can have it.
        // The plug-in is told of a text that had to change for it.
        for (kind, keys, text, told) in [
            (Kind::TextField { value: String::new(), placeholder: String::new(), masked: false }, "a b left", "ax ab b", Some("ax  b")),
            (Kind::TextArea { value: String::new(), placeholder: String::new(), lines: 2 }, "x enter", "ax ax\nb b", None),
            (Kind::TextField { value: String::new(), placeholder: String::new(), masked: false }, "c", "ax ax cb b", Some("ax ax b b")),
        ] {
            host.told();
            *host.tree.borrow_mut() = Some(Rc::new(column(vec![node("note", kind)])));
            redraw(cx, &view, window);
            let told = told.map(|t| PanelEvent::Component(pui::Event::Changed { id: "note".into(), value: t.into() }));
            assert_eq!(host.told(), Vec::from_iter(told));
            cx.simulate_keystrokes(window, "tab");
            if focused_control(cx, &view, window).is_none() {
                cx.simulate_keystrokes(window, "tab");
            }
            cx.simulate_keystrokes(window, keys);
            assert_eq!(view.read_with(cx, |v, cx| v.panel_field_text("note", cx)).as_deref(), Some(text));
        }
        *host.tree.borrow_mut() = Some(Rc::new(column(vec![node("note", Kind::TextField { value: "一行".into(), placeholder: String::new(), masked: false })])));
        redraw(cx, &view, window);
        assert_eq!(view.read_with(cx, |v, cx| v.panel_field_text("note", cx)).as_deref(), Some("一行"));
    }

    /// The key that took something in a menu or pressed a button writes nothing in the text area that has the focus then,
    /// however long it is held; the next press does.
    #[gpui::test]
    fn a_key_held_after_it_did_something_writes_nothing(cx: &mut TestAppContext) {
        let key = |keys: &'static str, is_held| gpui::KeyDownEvent { keystroke: gpui::Keystroke::parse(keys).unwrap(), is_held, prefer_character_input: false };
        let bar = node("bar", Kind::Actions { actions: vec![action("a", "", true), action("b", "ctrl+d", true)] });
        let host = PanelHost::open(column(vec![area("note", ""), bar]));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let note = |cx: &TestAppContext| view.read_with(cx, |v, cx| v.panel_field_text("note", cx)).unwrap();
        cx.simulate_keystrokes(window, "tab x ctrl-k");
        let menu_open = menu(cx, &view).0;
        assert_eq!(menu_open.as_deref(), Some("bar"));
        // The keys as they come when Ctrl is let go of first are there too.
        for (first, then) in [("enter", "enter"), ("ctrl-enter", "enter"), ("ctrl-d", "d")] {
            let mut window_cx = gpui::VisualTestContext::from_window(window, cx);
            window_cx.simulate_event(key(first, false));
            window_cx.simulate_event(key(then, true));
            window_cx.simulate_event(key(then, true));
            assert_eq!(note(cx), "x", "{first}");
            assert_eq!(focused_control(cx, &view, window).as_deref(), Some("note"));
        }
        cx.simulate_keystrokes(window, "enter");
        gpui::VisualTestContext::from_window(window, cx).simulate_event(key("enter", true));
        assert_eq!(note(cx), "x\n\n");

        // A button that a text area takes the place of.
        *host.tree.borrow_mut() = Some(Rc::new(column(vec![node("go", Kind::Button { label: "开始".into(), enabled: true, strong: false })])));
        redraw(cx, &view, window);
        cx.simulate_keystrokes(window, "tab");
        assert_eq!(focused_control(cx, &view, window).as_deref(), Some("go"));
        gpui::VisualTestContext::from_window(window, cx).simulate_event(key("enter", false));
        *host.tree.borrow_mut() = Some(Rc::new(column(vec![area("go", "")])));
        redraw(cx, &view, window);
        assert_eq!(focused_control(cx, &view, window).as_deref(), Some("go"));
        gpui::VisualTestContext::from_window(window, cx).simulate_event(key("enter", true));
        assert_eq!(view.read_with(cx, |v, cx| v.panel_field_text("go", cx)).as_deref(), Some(""));
    }

    /// The first action is taken by its button, by Ctrl+Enter anywhere and by Enter in the box; the others by their keys and
    /// in the menu, which passes over one that is off.
    #[gpui::test]
    fn actions_are_taken_from_the_bar_the_menu_and_by_their_keys(cx: &mut TestAppContext) {
        let tree = |first: bool| column(vec![area("note", ""), node("do", Kind::Actions { actions: vec![action("send", "", first), action("copy", "ctrl+shift+c", true), action("off", "ctrl+d", false), action("drop", "ctrl+shift+k", true)] })]);
        let host = PanelHost::open(tree(true));
        let (shared, view, window) = panel_window(cx, host.clone());
        let acted = |action: &str| PanelEvent::Component(pui::Event::Acted { id: "do".into(), action: action.into() });
        host.told();
        click(cx, &view, window, "do/send");
        cx.simulate_keystrokes(window, "enter ctrl-enter ctrl-shift-c ctrl-d ctrl-c");
        assert_eq!(host.told(), [acted("send"), acted("send"), acted("send"), acted("copy")]);
        assert_eq!(host.keys(), []);
        cx.simulate_keystrokes(window, "tab a ctrl-enter ctrl-shift-k");
        assert_eq!(host.told()[1..], [acted("send"), acted("drop")], "in a text area too, and nothing is submitted");

        cx.simulate_keystrokes(window, "ctrl-k");
        assert_eq!(menu(cx, &view), (Some("do".into()), Some("send".into())));
        cx.simulate_keystrokes(window, "x down down enter");
        assert_eq!((host.told(), focused_control(cx, &view, window).as_deref()), (vec![acted("drop")], Some("note")), "the letter went nowhere");
        assert_eq!(*shared.text.borrow(), "");
        cx.simulate_keystrokes(window, "ctrl-k ctrl-d");
        assert_eq!((host.told(), menu(cx, &view).0.as_deref()), (vec![], Some("do")), "the keys of one that is off");
        for (keys, action) in [("ctrl-shift-k", "drop"), ("ctrl-k ctrl-enter", "send")] {
            cx.simulate_keystrokes(window, keys);
            assert_eq!((host.told(), menu(cx, &view).0), (vec![acted(action)], None), "the keys the menu shows");
        }
        click(cx, &view, window, "do/menu");
        click(cx, &view, window, "do/menu/off");
        assert_eq!((host.told(), menu(cx, &view).0.as_deref()), (vec![], Some("do")), "one that is off is not taken");
        click(cx, &view, window, "do/menu/copy");
        assert_eq!((host.told(), menu(cx, &view).0), (vec![acted("copy")], None));

        *host.tree.borrow_mut() = Some(Rc::new(tree(false)));
        redraw(cx, &view, window);
        cx.simulate_keystrokes(window, "ctrl-enter tab enter");
        click(cx, &view, window, "do/send");
        assert_eq!((host.told(), host.keys()), (vec![], vec![]));

        // From the menu of a select Ctrl+K goes on to the one of the actions, and closes that.
        let bar = |all: Vec<pui::Action>| node("do", Kind::Actions { actions: all });
        *host.tree.borrow_mut() = Some(Rc::new(column(vec![select("lang", &["a", "b"], "", true), bar(vec![action("send", "", true), action("copy", "", true)])])));
        redraw(cx, &view, window);
        click(cx, &view, window, "lang/box");
        for open in [Some("do"), None] {
            cx.simulate_keystrokes(window, "ctrl-k");
            assert_eq!(menu(cx, &view).0.as_deref(), open);
        }
        assert_eq!((host.told(), focused_control(cx, &view, window).as_deref()), (vec![], Some("lang")));

        // Enter in the box is the action's, and leaves the text as it does where the plug-in is told it was entered.
        let bar = node("do", Kind::Actions { actions: vec![action("send", "", true)] });
        *host.tree.borrow_mut() = Some(Rc::new(column(vec![slider("a", 40, true), bar])));
        redraw(cx, &view, window);
        gpui::VisualTestContext::from_window(window, cx).simulate_click(point(px(300.0), px(INPUT_HEIGHT / 2.0)), Modifiers::none());
        cx.simulate_keystrokes(window, "3 enter right 5");
        let slid = PanelEvent::Component(pui::Event::Slid { id: "a".into(), value: 41, done: true });
        assert_eq!((host.told(), host.keys(), shared.text.borrow().as_str()), (vec![acted("send"), slid], vec![], "5"));
        let bar = node("do", Kind::Actions { actions: vec![action("send", "", false)] });
        *host.tree.borrow_mut() = Some(Rc::new(column(vec![slider("a", 40, true), bar])));
        redraw(cx, &view, window);
        cx.simulate_keystrokes(window, "enter 6");
        assert_eq!((host.told(), shared.text.borrow().as_str()), (vec![], "56"), "nothing took the text");
    }

    /// A shortcut that was just set by pressing it does nothing in the box while it is still held.
    #[gpui::test]
    fn a_key_a_window_took_is_done_until_it_is_let_go(cx: &mut TestAppContext) {
        let tree = |keys| Rc::new(Tree { root: node("w", Kind::Window { window: 7, height: 300, back: false, keys, action: None }) });
        let host = PanelHost::open((*tree(true)).clone());
        let (shared, view, window) = window(cx, host.clone());
        set_text(cx, &shared, &view, window, "one two");
        redraw(cx, &view, window);
        host.told();
        let press = |cx: &mut TestAppContext, is_held| gpui::VisualTestContext::from_window(window, cx).simulate_event(gpui::KeyDownEvent { keystroke: gpui::Keystroke::parse("backspace").unwrap(), is_held, prefer_character_input: false });
        press(cx, false);
        assert_eq!(host.told().len(), 1);
        *host.tree.borrow_mut() = Some(tree(false));
        redraw(cx, &view, window);
        press(cx, true);
        press(cx, true);
        assert_eq!((host.told(), shared.text.borrow().as_str()), (vec![], "one two"));
        press(cx, false);
        press(cx, true);
        assert_eq!((host.told(), shared.text.borrow().as_str()), (vec![], "one t"));
        // Without a place there is nothing to be seen that the keys could be for.
        *host.tree.borrow_mut() = Some(tree(true));
        host.no_room.set(true);
        redraw(cx, &view, window);
        press(cx, false);
        assert_eq!((host.told(), shared.text.borrow().as_str()), (vec![], "one "));
    }

    /// An action may cost something, so keys held down are one press, in the box, with Ctrl and in the menu.
    #[gpui::test]
    fn an_action_is_taken_once_while_its_keys_are_held(cx: &mut TestAppContext) {
        let host = PanelHost::open(column(vec![node("do", Kind::Actions { actions: vec![action("send", "", true), action("copy", "ctrl+d", true)] })]));
        let (_shared, _view, window) = panel_window(cx, host.clone());
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        host.told();
        for keys in ["enter", "ctrl-enter", "ctrl-d"] {
            for is_held in [false, true, true] {
                cx.simulate_event(gpui::KeyDownEvent { keystroke: gpui::Keystroke::parse(keys).unwrap(), is_held, prefer_character_input: false });
            }
            assert_eq!(host.told().len(), 1, "{keys}");
        }
        // The Enter that opened something is not the one that takes an item of it.
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_event(gpui::KeyDownEvent { keystroke: gpui::Keystroke::parse("enter").unwrap(), is_held: true, prefer_character_input: false });
        assert_eq!(host.told(), []);
    }

    /// The menu is over when a step covers the panel, and when the box takes the focus.
    #[gpui::test]
    fn a_menu_does_not_outlast_its_focus(cx: &mut TestAppContext) {
        let host = PanelHost::open(column(vec![node("do", Kind::Actions { actions: vec![action("send", "", true), action("copy", "", true)] })]));
        let (shared, view, window) = panel_window(cx, host.clone());
        cx.simulate_keystrokes(window, "ctrl-k");
        host.covered.set(true);
        redraw(cx, &view, window);
        host.covered.set(false);
        redraw(cx, &view, window);
        assert_eq!(menu(cx, &view).0, None);
        assert!(box_focused(cx, &view, window));
        cx.simulate_keystrokes(window, "ctrl-k");
        gpui::VisualTestContext::from_window(window, cx).simulate_click(point(px(300.0), px(INPUT_HEIGHT / 2.0)), Modifiers::none());
        redraw(cx, &view, window);
        assert_eq!(menu(cx, &view).0, None);
        cx.simulate_keystrokes(window, "q");
        assert_eq!(*shared.text.borrow(), "q");
    }

    /// A page is drawn from its blocks, a press on a link tells its address, and with no control in the panel the arrows and
    /// the page keys scroll it from the box.
    #[gpui::test]
    fn a_document_scrolls_and_tells_its_links(cx: &mut TestAppContext) {
        let text = format!("[去看看](https://example.com/a)\n\n# 标题\n- 一\n- **二**\n\n> 引\n\n```\nlet a = 1;\n```\n---\n{}", "长长的一段。\n\n".repeat(60));
        let host = PanelHost::open(column(vec![node("page", Kind::Document { text }), node("later", Kind::Unknown)]));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let page = view.read_with(cx, |v, _| v.panel.drawn("page")).unwrap();
        assert!(page.size.height > px(60.0 * 21.0), "{page:?}");
        centre_of(cx, &view, "later");
        host.told();
        gpui::VisualTestContext::from_window(window, cx).simulate_click(point(page.left() + px(6.0), page.top() + px(10.0)), Modifiers::none());
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::LinkClicked { id: "page".into(), link: "https://example.com/a".into() })]);
        let mut down = |keys: &str| {
            cx.simulate_keystrokes(window, keys);
            -f32::from(view.read_with(cx, |v, _| v.panel.scroll_offset()).y)
        };
        let line = down("down");
        assert!(line > 0.0);
        assert!(down("pagedown") > line + 21.0);
        assert_eq!(down("pageup pageup up"), 0.0);
    }

    /// The action for Esc stands on the bar with that key, after the others, and is neither what Enter does nor in the menu. The key itself
    /// goes to the host, which does it; an open menu has it first. One that is off leaves the bar and the key as they are without it.
    #[gpui::test]
    fn the_action_for_esc_is_on_the_bar_with_its_key(cx: &mut TestAppContext) {
        let of = |enabled| action("out", pui::ESC, enabled);
        let tree = |actions| column(vec![node("do", Kind::Actions { actions })]);
        let host = PanelHost::open(tree(vec![of(true), action("send", "", true), action("copy", "ctrl+d", true)]));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let place = |cx: &TestAppContext, id: &str| view.read_with(cx, |v, _| v.panel.drawn(id));
        let acted = |id: &str| PanelEvent::Component(pui::Event::Acted { id: "do".into(), action: id.into() });
        let (send, menu, out) = (place(cx, "do/send").unwrap(), place(cx, "do/menu").unwrap(), place(cx, "do/out").unwrap());
        assert!(send.right() < menu.left() && menu.right() < out.left(), "{send:?} {menu:?} {out:?}");
        host.told();
        gpui::VisualTestContext::from_window(window, cx).simulate_click(out.center(), Modifiers::none());
        assert_eq!(host.told(), [acted("out")]);
        cx.simulate_keystrokes(window, "ctrl-enter");
        assert_eq!(host.told(), [acted("send")]);
        cx.simulate_keystrokes(window, "ctrl-k");
        assert_eq!(view.read_with(cx, |v, _| (v.panel.menu_of().map(String::from), v.panel.menu_at().map(String::from))), (Some("do".into()), Some("send".into())));
        let escapes = || host.events.borrow().iter().filter(|e| matches!(e, InputEvent::Key { key: Key::Escape, .. })).count();
        let before = escapes();
        cx.simulate_keystrokes(window, "escape");
        assert_eq!((view.read_with(cx, |v, _| v.panel.menu_of().is_none()), escapes() - before), (true, 0), "the menu's");
        cx.simulate_keystrokes(window, "escape");
        assert_eq!(escapes() - before, 1);
        // Alone it is no action for Enter, and has no menu.
        let host = PanelHost::open(tree(vec![of(true)]));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let place = |cx: &TestAppContext, id: &str| view.read_with(cx, |v, _| v.panel.drawn(id));
        assert!(place(cx, "do/menu").is_none() && place(cx, "do/out").is_some());
        host.told();
        cx.simulate_keystrokes(window, "ctrl-k ctrl-enter");
        assert!(!host.told().contains(&acted("out")));
        let host = PanelHost::open(tree(vec![of(false)]));
        let (_shared, view, _) = panel_window(cx, host);
        assert_eq!(view.read_with(cx, |v, _| v.panel.drawn("do/out")), None);
    }

    /// The actions are in the bar at the bottom wherever they are in the tree, and leave no gap there.
    #[gpui::test]
    fn the_actions_are_under_the_panel(cx: &mut TestAppContext) {
        let button = |id: &str| node(id, Kind::Button { label: id.into(), enabled: true, strong: false });
        let host = PanelHost::open(column(vec![button("one"), node("do", Kind::Actions { actions: vec![action("send", "", true)] }), button("two")]));
        let (_shared, view, window) = panel_window(cx, host);
        let place = |id: &str| view.read_with(cx, |v, _| v.panel.drawn(id)).unwrap();
        assert_eq!(place("two").top() - place("one").bottom(), px(crate::plugin_panel::GAP));
        let (above, all, send) = (view.read_with(cx, |v, _| v.panel.view_bounds()), place("do"), place("do/send"));
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        let bar = cx.debug_bounds("ft-footer").expect("the bar");
        assert!(bar.top() >= above.bottom() && bar.size.height == px(footer::HEIGHT), "{bar:?} {above:?}");
        assert!(send.top() > bar.top() && send.bottom() < bar.bottom() && send.right() < bar.right(), "{send:?} {bar:?}");
        assert!(all.contains(&send.origin) && all.top() >= bar.top() && all.bottom() <= bar.bottom() && all.right() < bar.right(), "{all:?} {bar:?}");
        assert!(cx.debug_bounds("ft-footer-back").is_none(), "the actions stand there");
    }

    /// The one button of a plug-in's own window is beside 返回 and pressed with the pointer alone: every key is still the window's.
    #[gpui::test]
    fn a_window_s_button_is_beside_the_way_back(cx: &mut TestAppContext) {
        let tree = |enabled| Tree { root: node("w", Kind::Window { window: 7, height: 300, back: false, keys: false, action: Some(action("play", "", enabled)) }) };
        let host = PanelHost::open(tree(true));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let place = |cx: &TestAppContext, id: &str| view.read_with(cx, |v, _| v.panel.drawn(id));
        let (play, more) = (place(cx, "w/play").unwrap(), place(cx, "w/menu"));
        host.told();
        let seen = &mut gpui::VisualTestContext::from_window(window, cx);
        let (bar, back) = (seen.debug_bounds("ft-footer").unwrap(), seen.debug_bounds("ft-footer-back").expect("it says how to leave"));
        assert!(more.is_none() && play.top() > bar.top() && play.right() < back.left() && back.right() < bar.right(), "{play:?} {back:?} {bar:?}");
        seen.simulate_click(play.center(), Modifiers::none());
        assert_eq!(host.told(), [PanelEvent::Component(pui::Event::Acted { id: "w".into(), action: "play".into() })]);
        seen.simulate_keystrokes("enter ctrl-enter ctrl-k");
        let told = host.told();
        assert!(told.len() == 3 && told.iter().all(|e| matches!(e, PanelEvent::Component(pui::Event::Key { .. }))), "{told:?}");
        *host.tree.borrow_mut() = Some(Rc::new(tree(false)));
        redraw(cx, &view, window);
        gpui::VisualTestContext::from_window(window, cx).simulate_click(play.center(), Modifiers::none());
        assert_eq!(host.told(), []);
    }

    /// A clipboard with this number and mark, which another program `changes` right after each look at it.
    #[derive(Default)]
    struct Pastes {
        told: RefCell<Vec<InputEvent>>,
        number: Cell<u32>,
        marked: Cell<bool>,
        changes: Cell<bool>,
    }

    impl InputHost for Pastes {
        fn scene(&self, _: i32, _: i32, _: f32) -> Scene {
            Scene::default()
        }

        fn event(&self, event: InputEvent) {
            if matches!(event, InputEvent::PasteKey { .. } | InputEvent::TextChanged(_)) {
                self.told.borrow_mut().push(event);
            }
        }

        fn clipboard_offers_files(&self) -> bool {
            false
        }

        fn clipboard_state(&self) -> (u32, bool) {
            let now = (self.number.get(), self.marked.get());
            self.number.set(now.0 + u32::from(self.changes.get()));
            now
        }

        fn logo(&self, _: u32) -> Option<Picture> {
            None
        }
    }

    /// The host hears it before the text: the marks are those at the key, and where the clipboard changed since, they are not known to
    /// be those of the text.
    #[gpui::test]
    fn a_pasted_text_is_told_as_private_where_it_may_be(cx: &mut TestAppContext) {
        let host = Rc::new(Pastes::default());
        let (_shared, _view, window) = window(cx, host.clone());
        cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("a".into())));
        let key = |private| InputEvent::PasteKey { files: false, private };
        let mut text = String::new();
        for (marked, changes, told) in [(false, false, vec![key(false)]), (true, false, vec![key(true)]), (false, true, vec![key(false), key(true)])] {
            host.marked.set(marked);
            host.changes.set(changes);
            cx.simulate_keystrokes(window, "ctrl-v");
            text.push('a');
            let told: Vec<InputEvent> = told.into_iter().chain([InputEvent::TextChanged(text.clone())]).collect();
            assert_eq!(host.told.take(), told, "{marked} {changes}");
        }
        // What is typed later is no paste.
        host.changes.set(false);
        cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(String::new())));
        cx.simulate_keystrokes(window, "ctrl-v");
        host.number.set(100);
        host.told.take();
        cx.simulate_keystrokes(window, "backspace");
        assert_eq!(host.told.take(), [InputEvent::TextChanged("aa".into())]);
    }

    /// A host that shows this scene.
    struct Shows(RefCell<Scene>, RefCell<Vec<InputEvent>>);

    impl InputHost for Shows {
        fn scene(&self, _: i32, _: i32, _: f32) -> Scene {
            let s = self.0.borrow();
            Scene { lines: s.lines.clone(), extent: s.extent, footer: s.footer.clone(), pin_look: s.pin_look, question: s.question.clone(), preview: s.preview.clone(), info: s.info.clone(), hint: s.hint.clone(), gauges: s.gauges.clone(), ..Scene::default() }
        }

        fn event(&self, event: InputEvent) {
            self.1.borrow_mut().push(event);
        }

        fn clipboard_offers_files(&self) -> bool {
            false
        }

        fn logo(&self, _: u32) -> Option<Picture> {
            None
        }
    }

    /// An answer comes in the place of the plug-in's row and nothing moves; it is pressed as any line is, and what has no room is cut
    /// short inside it.
    #[gpui::test]
    fn an_answer_is_one_line_and_is_pressed_as_any(cx: &mut TestAppContext) {
        let row = |name: &str| Line::Row { selected: false, name: Marked::plain(name), second: Some(Marked::plain("扩展")), flag: None, icon: None, pinned: false };
        let answer = |title: &str, note: &str, text: &str| Line::Answer { selected: true, title: title.into(), note: note.into(), text: text.into(), icon: None, pinned: true };
        let host = Rc::new(Shows(RefCell::new(Scene { lines: vec![row("查词"), row("二")], ..Scene::default() }), RefCell::default()));
        let (_shared, view, window) = window(cx, host.clone());
        let frames = |cx: &mut TestAppContext| view.read_with(cx, |v, _| v.frames.borrow().clone());
        let before = frames(cx);
        let long = "很长".repeat(100);
        for (title, note, text) in [("love", "/lʌv/", "n. 爱；v. 爱，热爱"), ("love", "", ""), (&long[..240], &long[..240], long.as_str())] {
            host.0.borrow_mut().lines[0] = answer(title, note, text);
            redraw(cx, &view, window);
            assert_eq!(frames(cx), before);
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            let (line, pin) = (before[0], cx.debug_bounds("ft-pinned").expect("the pin"));
            assert_eq!(cx.debug_bounds("ft-answered-note").is_some(), !note.is_empty());
            let title = cx.debug_bounds("ft-answered-title").expect("what it is about");
            for id in ["ft-answered-title", "ft-answered-text"] {
                let Some(at) = cx.debug_bounds(id) else {
                    assert!(text.is_empty() && (title.center().y - line.center().y).abs() < px(0.6), "alone it stands in the middle: {title:?}");
                    continue;
                };
                assert!(at.left() == px(TEXT_LEFT) && at.right() <= pin.left(), "{id}: {at:?}");
                assert!(at.top() >= line.top() + px(glass::ROW_GAP) && at.bottom() <= line.bottom() - px(glass::ROW_GAP), "{id} is in the pill: {at:?}");
            }
        }
        let at = before[0].center();
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        host.1.borrow_mut().clear();
        cx.simulate_click(at, Modifiers::none());
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
        let (line, pin) = (Some(0), None);
        assert_eq!(*host.1.borrow(), [InputEvent::LeftDown { line, pin: pin.clone(), double: false }, InputEvent::LeftUp { line, pin: pin.clone() }, InputEvent::RightUp { line, pin }]);
    }

    /// 03's REQ-345: the card stands over its three lines and moves no other, the sum left of the result, each with what it is under
    /// it; all the lines are one to press.
    #[gpui::test]
    fn a_sum_is_a_card_over_its_three_lines(cx: &mut TestAppContext) {
        const PARTS: [&str; 6] = ["ft-sum", "ft-sum-text", "ft-sum-sign", "ft-sum-result", "ft-sum-left", "ft-sum-right"];
        let card = |sum: &str, result: &str, rounded| SumCard { selected: true, sum: sum.into(), result: result.into(), rounded };
        let last = || Line::Status("无".into());
        let shown = |card, above: usize| std::iter::once(Line::Sum { card, above }).chain((above..2).map(|_| Line::SumRest)).chain([last()]).collect::<Vec<_>>();
        let host = Rc::new(Shows(RefCell::new(Scene { lines: vec![last(), last(), last(), last()], ..Scene::default() }), RefCell::default()));
        let (_shared, view, window) = window(cx, host.clone());
        gpui::VisualTestContext::from_window(window, cx).simulate_resize(size(px(640.0), px(400.0)));
        redraw(cx, &view, window);
        let frames = |cx: &mut TestAppContext| view.read_with(cx, |v, _| v.frames.borrow().clone());
        let before = frames(cx);
        let digits = "9".repeat(40);
        let long = "1+".repeat(127) + "1";
        // In a window half as wide the longest result has more rows.
        let grouped = format!("-9{}", ",999".repeat(13));
        for (sum, result, width) in [("1200*1.5", "1,800", 640.0), (&long, "128", 640.0), ("20/3", &digits, 640.0), (&long, &digits, 640.0), (&long, &grouped, 320.0)] {
            host.0.borrow_mut().lines = shown(card(sum, result, sum == "20/3"), 0);
            gpui::VisualTestContext::from_window(window, cx).simulate_resize(size(px(width), px(400.0)));
            redraw(cx, &view, window);
            assert!(frames(cx).iter().zip(&before).all(|(a, b)| (a.origin, a.size.height) == (b.origin, b.size.height)));
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            let [whole, left, sign, right, says_left, says_right] = PARTS.map(|n| cx.debug_bounds(n).expect(n));
            assert!(whole.top() > before[0].top() && whole.bottom() < before[2].bottom() && whole.bottom() > before[2].top(), "{whole:?}");
            assert!(whole.left() < left.left() && left.right() <= sign.left() && sign.right() <= right.left() && right.right() < whole.right(), "{left:?} {sign:?} {right:?}");
            assert!([left, sign, right].iter().all(|p| (p.center().y - whole.center().y).abs() < px(1.0)));
            assert_eq!(right.size.height > px(44.0), width < 640.0, "more than one row: {right:?}");
            for (says, text) in [(says_left, left), (says_right, right)] {
                assert!(says.top() >= text.bottom() && says.bottom() < whole.bottom(), "{says:?} under {text:?}");
            }
            assert!(says_left.right() < sign.center().x && says_right.left() > sign.center().x);
        }
        gpui::VisualTestContext::from_window(window, cx).simulate_resize(size(px(640.0), px(400.0)));
        // However many of its lines are scrolled away it is as high, and each line that is left presses the first of them.
        for above in 0..3 {
            host.0.borrow_mut().lines = shown(card("20/3", "6.67", true), above);
            redraw(cx, &view, window);
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            let whole = cx.debug_bounds("ft-sum").expect("the card");
            let line = |k: usize| px(k as f32 * LINE_HEIGHT);
            assert_eq!((whole.top() - before[0].top() + line(above), whole.size.height), (px(6.0), px(108.0)), "{above}");
            let seen = cx.debug_bounds("ft-sum-seen").expect("what is in sight of it");
            assert_eq!((seen.top(), seen.bottom()), (before[0].top(), before[2 - above].bottom()), "{above}");
            assert!(["ft-sum-left", "ft-sum-right"].iter().all(|n| cx.debug_bounds(n).is_some_and(|b| b.top() >= seen.top() && b.bottom() <= seen.bottom())), "{above}");
            for (at, tells) in (0..4 - above).map(|k| (k, if k < 3 - above { 0 } else { k })) {
                host.1.borrow_mut().clear();
                cx.simulate_click(point(before[at].center().x, before[at].top() + px(4.0)), Modifiers::none());
                assert!(host.1.borrow().contains(&InputEvent::LeftUp { line: Some(tells), pin: None }), "{above}, {at}: {:?}", host.1.borrow());
            }
        }
    }

    /// A screen reader is told an answer's texts in their order, and whether it is the selected one.
    #[gpui::test]
    fn an_answer_has_a_name(cx: &mut TestAppContext) {
        let answer = |selected, note: &str, text: &str| Line::Answer { selected, title: "love".into(), note: note.into(), text: text.into(), icon: None, pinned: false };
        let lines = vec![answer(true, "/lʌv/", "n. 爱"), answer(false, "", "n. 爱"), Line::Status("无".into())];
        let host = Rc::new(Shows(RefCell::new(Scene { lines, ..Scene::default() }), RefCell::default()));
        let (_shared, view, window) = window(cx, host);
        gpui::VisualTestContext::from_window(window, cx).simulate_accessibility_activation();
        redraw(cx, &view, window);
        let told = cx.update_window(window, |_, window, _| window.debug_a11y_tree_json()).expect("the window is there").expect("a tree");
        assert!(told.contains("love, /lʌv/, n. 爱") && told.contains("\"love, n. 爱\""), "{told}");
        assert_eq!(told.matches("ListBoxOption").count(), 2, "{told}");
    }

    /// A question stands right over the bar and hides what is under it; each answer tells its place, and Enter is none.
    #[gpui::test]
    fn a_question_takes_a_press_and_no_key(cx: &mut TestAppContext) {
        let row = |name: &str| Line::Row { selected: false, name: Marked::plain(name), second: None, flag: None, icon: None, pinned: false };
        let question = Question { title: "可以搜索文件".into(), note: "说明".repeat(80), failed: None, answers: vec!["不搜索".into(), "改选…".into(), "开启".into()] };
        let lines = (0..20).map(|k| row(&k.to_string())).collect();
        let host = Rc::new(Shows(RefCell::new(Scene { lines, question: Some(question), ..Scene::default() }), RefCell::default()));
        let (_shared, _view, window) = window(cx, host.clone());
        let place = |cx: &mut TestAppContext, id: &'static str| gpui::VisualTestContext::from_window(window, cx).debug_bounds(id).unwrap_or_else(|| panic!("{id} is drawn"));
        let (all, bar) = (place(cx, "ft-question"), place(cx, "ft-footer"));
        assert_eq!((all.bottom(), all.size.height, all.size.width), (bar.top(), px(QUESTION_LINES as f32 * LINE_HEIGHT), bar.size.width));
        let note = place(cx, "ft-question-note");
        assert!(note.top() > all.top() && note.bottom() <= all.bottom(), "{note:?} in {all:?}");
        let mut right = note.right();
        for (k, id) in ["ft-answer/0", "ft-answer/1", "ft-answer/2"].into_iter().enumerate() {
            let at = place(cx, id);
            assert!(at.left() > right && at.right() < all.right() && at.top() > all.top() && at.bottom() < all.bottom(), "{id}: {at:?}");
            right = at.right();
            host.1.borrow_mut().clear();
            gpui::VisualTestContext::from_window(window, cx).simulate_click(at.center(), Modifiers::none());
            let told = host.1.borrow().clone();
            assert!(told.contains(&InputEvent::Answered(k)) && !told.iter().any(|e| matches!(e, InputEvent::LeftDown { line: Some(_), .. })), "{told:?}");
        }
        host.1.borrow_mut().clear();
        cx.simulate_keystrokes(window, "enter");
        assert_eq!(*host.1.borrow(), [InputEvent::Key { key: Key::Enter, composing: false, held: false }]);
    }

    fn file(times: usize) -> preview::FileCard {
        preview::FileCard { name: format!("{}.pdf", "报告2026final".repeat(times)), folder: format!(r"D:\{}", r"资料\Quarterly\".repeat(times)), detail: "1.2 MB  2026/12/30".into(), icon: None }
    }

    /// A file's row, the wheel's bar, a hint, a gauge and a question, in a window as large as it is with a preview.
    fn beside(cx: &mut TestAppContext, preview: Option<preview::Preview>) -> (Rc<Shows>, Entity<InputWindow>, gpui::AnyWindowHandle) {
        let row = |k: usize| Line::Row { selected: k == 0, name: Marked::plain(k.to_string()), second: None, flag: None, icon: None, pinned: true };
        let scene = Scene {
            lines: (0..9).map(row).collect(),
            extent: Extent { top: 0, shown: 9, total: 30 },
            hint: Some(("Ctrl+Enter", "问".into())),
            gauges: vec![Gauge { plugin: "p".into(), ..Gauge::default() }],
            footer: Footer { enter: Some("打开".into()), more: true, ..Footer::default() },
            preview,
            ..Scene::default()
        };
        let host = Rc::new(Shows(RefCell::new(scene), RefCell::default()));
        let (_shared, view, window) = window(cx, host.clone());
        (host, view, window)
    }

    const LARGE: (f32, f32) = (860.0, 568.0);
    /// The input window with a file beside its lines, in the other two widths.
    const LESS: [(f32, f32); 2] = [(760.0, 568.0), (640.0, 568.0)];

    fn drawn(cx: &mut TestAppContext, window: gpui::AnyWindowHandle, id: &'static str) -> Option<Bounds<Pixels>> {
        gpui::VisualTestContext::from_window(window, cx).debug_bounds(id)
    }

    fn resize(cx: &mut TestAppContext, view: &Entity<InputWindow>, window: gpui::AnyWindowHandle, (w, h): (f32, f32)) {
        gpui::VisualTestContext::from_window(window, cx).simulate_resize(size(px(w), px(h)));
        redraw(cx, view, window);
    }

    /// 14's REQ-1435: the row, the question and the bar are where they are without a preview, and the lines are as high and as far
    /// down, but narrower: they are their names alone, and the bar says where the selected file is.
    #[gpui::test]
    fn only_the_lines_get_narrower_for_a_preview(cx: &mut TestAppContext) {
        let (host, view, window) = beside(cx, None);
        let question = Question { title: "可以搜索文件".into(), note: "说明".repeat(80), failed: None, answers: vec!["不搜索".into(), "开启".into()] };
        if let Line::Row { second, .. } = &mut host.0.borrow_mut().lines[0] {
            *second = Some(Marked::plain(r"D:\资料"));
        }
        for asks in [None, Some(question)] {
            host.0.borrow_mut().question = asks;
            let mut seen = |preview, info| {
                host.0.borrow_mut().preview = preview;
                host.0.borrow_mut().info = info;
                resize(cx, &view, window, LARGE);
                let frames = view.read_with(cx, |v, _| v.frames.borrow().clone());
                let stays = ["ft-hint", "ft-gauge-0", "ft-footer", "ft-footer-menu", "ft-footer-more", "ft-question", "ft-answer/0", "ft-answer/1"].map(|id| drawn(cx, window, id));
                (frames.iter().map(|b| (b.origin, b.size.height)).collect::<Vec<_>>(), frames[0].size.width, stays)
            };
            let before = seen(None, None);
            assert!(before.1 == px(LARGE.0) && before.2[..5].iter().all(Option::is_some));
            for (info, wide) in [(None, 300.0), (Some(preview::Info::default()), 240.0)] {
                let after = seen(Some(preview::Preview::Nothing), info);
                assert_eq!((&after.0, after.1, &after.2), (&before.0, px(wide), &before.2));
            }
        }
        assert!(drawn(cx, window, "ft-footer-place").is_none());
        host.0.borrow_mut().footer.place = Some(r"D:\资料\Quarterly".repeat(40));
        redraw(cx, &view, window);
        let (at, menu, enter) = (drawn(cx, window, "ft-footer-place").unwrap(), drawn(cx, window, "ft-footer-menu").unwrap(), drawn(cx, window, "ft-footer-enter").unwrap());
        assert!(at.left() >= menu.right() && at.right() <= enter.left(), "{at:?}");
    }

    /// Where the plug-in's window goes is where the place is drawn, over the bar and the question, beside the lines.
    #[gpui::test]
    fn the_place_of_a_preview_is_the_one_told(cx: &mut TestAppContext) {
        let (host, view, window) = beside(cx, Some(preview::Preview::Window));
        for (asks, info) in [(false, false), (true, false), (false, true), (true, true)] {
            host.0.borrow_mut().question = asks.then(Question::default);
            host.0.borrow_mut().info = info.then(preview::Info::default);
            for (w, h) in [LARGE, LESS[0], LESS[1], (1000.0, 400.0), (900.5, 333.0)] {
                resize(cx, &view, window, (w, h));
                let at = drawn(cx, window, "ft-preview").expect("the place");
                assert_eq!(at, preview::place(w, h, foot(asks), info), "{w} by {h}");
                let under = drawn(cx, window, if asks { "ft-question" } else { "ft-footer" }).expect("what is under it");
                assert!(at.left() > px(preview::lines(w, info)) && at.right() < px(w) && at.top() > px(INPUT_HEIGHT) && at.bottom() < under.top(), "{at:?} {under:?}");
            }
        }
        // A window with no room for it still draws.
        for (w, h) in [(640.0, 300.0), (300.0, 60.0), (860.0, 48.0)] {
            resize(cx, &view, window, (w, h));
        }
    }

    /// Each state says what it is, in its place however long the names are, with its two buttons or with none.
    #[gpui::test]
    fn every_state_of_a_preview_is_drawn_in_its_place(cx: &mut TestAppContext) {
        use preview::{Offer, Preview};
        let long = "文件正在被其他程序使用，暂时读不了。".repeat(20);
        let (host, view, window) = beside(cx, None);
        assert!(drawn(cx, window, "ft-preview").is_none());
        let parts = ["ft-preview-nothing", "ft-preview-reading", "ft-preview-name", "ft-preview-folder", "ft-preview-detail", "ft-preview-getting", "ft-preview-why", "ft-preview-decline", "ft-preview-take"];
        let card = ["ft-preview-name", "ft-preview-folder", "ft-preview-detail"];
        let with = |more: &[&'static str]| card.iter().chain(more).copied().collect::<Vec<_>>();
        let buttons = ["ft-preview-decline", "ft-preview-take"];
        for times in [1, 40] {
            for (preview, says) in [
                (Preview::Nothing, vec!["ft-preview-nothing"]),
                (Preview::Window, vec![]),
                (Preview::Reading(file(times)), vec!["ft-preview-reading", "ft-preview-name"]),
                (Preview::Trouble(file(times), long.clone()), with(&["ft-preview-why"])),
                (Preview::Offer(file(times), Offer::Install), with(&buttons)),
                (Preview::Offer(file(times), Offer::Getting(None)), with(&["ft-preview-getting"])),
                (Preview::Offer(file(times), Offer::Getting(Some(0.4))), with(&["ft-preview-getting"])),
                (Preview::Offer(file(times), Offer::Failed(long.clone())), with(&["ft-preview-why", "ft-preview-decline", "ft-preview-take"])),
                (Preview::Offer(file(times), Offer::Enable), with(&buttons)),
                (Preview::Offer(file(times), Offer::Update), with(&buttons)),
            ] {
                host.0.borrow_mut().preview = Some(preview.clone());
                resize(cx, &view, window, LARGE);
                let place = drawn(cx, window, "ft-preview").expect("the place");
                for id in parts {
                    let at = drawn(cx, window, id);
                    assert_eq!(at.is_some(), says.contains(&id), "{id} in {preview:?}");
                    if let Some(at) = at {
                        assert!(at.size.height > px(0.0) && at.left() >= place.left() && at.right() <= place.right() && at.top() >= place.top() && at.bottom() <= place.bottom(), "{id}: {at:?} in {place:?}, {preview:?}");
                    }
                }
                // In a low window it is the words that are cut, and a line of what is said of the file is there all the same.
                resize(cx, &view, window, (LARGE.0, 200.0));
                let place = drawn(cx, window, "ft-preview").expect("the place");
                for at in buttons.iter().filter_map(|id| drawn(cx, window, id)) {
                    assert!(at.top() >= place.top() && at.bottom() <= place.bottom(), "{at:?} in {place:?}");
                }
                let said = match &preview {
                    Preview::Trouble(..) => Some("ft-preview-why"),
                    Preview::Reading(_) => Some("ft-preview-reading"),
                    Preview::Offer(_, Offer::Getting(_)) => Some("ft-preview-getting"),
                    _ => None,
                };
                if let Some(id) = said {
                    let at = drawn(cx, window, id).expect("what is said of the file");
                    assert!(at.top() >= place.top() && at.top() + px(19.0) <= place.bottom() - px(8.0), "{at:?} in {place:?}, {preview:?}");
                }
            }
        }
    }

    /// 信息 is right of the place and inside the window, with as many rows as there are however long they are; nothing of it is said
    /// in the place as well.
    #[gpui::test]
    fn what_is_known_of_a_file_is_right_of_its_preview(cx: &mut TestAppContext) {
        use preview::{Info, Preview};
        let (host, view, window) = beside(cx, Some(Preview::Trouble(file(1), "读不了".into())));
        for times in [1, 40] {
            let rows = [("类型", "PDF 文件"), ("大小", "1.2 MB"), ("修改时间", "2026/12/30 18:12"), ("页数", "5")].map(|(k, v)| (k.to_string(), v.repeat(times)));
            host.0.borrow_mut().info = Some(Info { name: file(times).name, rows: rows.to_vec(), folder: file(times).folder });
            resize(cx, &view, window, LARGE);
            let place = drawn(cx, window, "ft-preview").expect("the place");
            let all = drawn(cx, window, "ft-info").expect("what is known");
            assert!(all.left() > place.right() && all.right() < px(LARGE.0) && (all.top(), all.bottom()) == (place.top(), place.bottom()), "{all:?} {place:?}");
            let parts = ["ft-info/0", "ft-info/1", "ft-info/2", "ft-info/3", "ft-info-folder"].map(|id| drawn(cx, window, id).expect(id));
            assert!(parts.windows(2).all(|w| w[0].bottom() <= w[1].top()), "{parts:?}");
            assert!(parts.iter().all(|p| p.left() >= all.left() && p.right() <= all.right() && p.bottom() <= all.bottom()), "{parts:?} in {all:?}");
            assert!(drawn(cx, window, "ft-preview-folder").is_none() && drawn(cx, window, "ft-preview-detail").is_none());
        }
        // In a window with room for three lines the wheel brings the last of it, and the next file begins at the top again.
        resize(cx, &view, window, (LARGE.0, 208.0));
        let ends = |cx: &mut TestAppContext| (drawn(cx, window, "ft-info").expect("what is known"), drawn(cx, window, "ft-info/0").expect("the first"), drawn(cx, window, "ft-info-folder").expect("the last"));
        let (all, first, last) = ends(cx);
        assert!(first.top() >= all.top() && last.bottom() > all.bottom(), "{first:?} {last:?} in {all:?}");
        gpui::VisualTestContext::from_window(window, cx).simulate_event(gpui::ScrollEvent { position: all.center(), delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-100_000.0))), ..Default::default() });
        redraw(cx, &view, window);
        let (all, first, last) = ends(cx);
        assert!(first.top() < all.top() && last.top() >= all.top() && last.bottom() <= all.bottom(), "{first:?} {last:?} in {all:?}");
        if let Some(info) = &mut host.0.borrow_mut().info {
            info.name = "下一个.pdf".into();
        }
        redraw(cx, &view, window);
        let (all, first, _) = ends(cx);
        assert!(first.top() >= all.top(), "{first:?} in {all:?}");
        resize(cx, &view, window, LARGE);
        // No file is selected: what is said of that has the room of both.
        let (was, all_right) = (drawn(cx, window, "ft-preview"), drawn(cx, window, "ft-info").expect("what is known").right());
        host.0.borrow_mut().preview = Some(Preview::Nothing);
        host.0.borrow_mut().info = Some(Info::default());
        redraw(cx, &view, window);
        let (was, is) = (was.expect("the place"), drawn(cx, window, "ft-preview").expect("the place"));
        assert!(is.origin == was.origin && is.right() == all_right && drawn(cx, window, "ft-info/0").is_none(), "{is:?} {was:?}");
    }

    /// 14's REQ-1438: the buttons, Alt+P and Alt+I tell what they are for and nothing else, a press there is on no line, and the box
    /// keeps the focus and what an input method has in it.
    #[gpui::test]
    fn a_preview_is_worked_without_taking_the_focus(cx: &mut TestAppContext) {
        use preview::{Offer, Preview, PreviewAct};
        let (host, view, window) = beside(cx, Some(Preview::Offer(file(1), Offer::Install)));
        resize(cx, &view, window, LARGE);
        let field = view.read_with(cx, |v, _| v.field.clone());
        cx.simulate_input(window, "a");
        cx.update_window(window, |_, window, cx| field.update(cx, |f, cx| gpui::EntityInputHandler::replace_and_mark_text_in_range(f, None, "ni", None, window, cx))).expect("the window");
        let place = drawn(cx, window, "ft-preview").expect("the place");
        for (id, act) in [("ft-preview-decline", Some(PreviewAct::Decline)), ("ft-preview-take", Some(PreviewAct::Take)), ("ft-preview", None)] {
            let at = match act {
                Some(_) => drawn(cx, window, id).expect("a button").center(),
                None => place.origin + point(px(4.0), px(4.0)),
            };
            host.1.borrow_mut().clear();
            gpui::VisualTestContext::from_window(window, cx).simulate_click(at, Modifiers::none());
            let told = host.1.borrow().clone();
            assert!(!told.iter().any(|e| matches!(e, InputEvent::LeftDown { line: Some(_), .. } | InputEvent::LeftUp { line: Some(_), .. })), "{told:?}");
            assert_eq!(told.iter().find_map(|e| if let InputEvent::Preview(act) = e { Some(*act) } else { None }), act);
            assert!(box_focused(cx, &view, window) && field.read_with(cx, |f, _| f.composing()), "{id}");
        }
        // The key is the input method's while it composes.
        host.1.borrow_mut().clear();
        cx.simulate_keystrokes(window, "alt-p alt-i");
        assert!(host.1.borrow().is_empty());
        cx.update_window(window, |_, window, cx| field.update(cx, |f, cx| gpui::EntityInputHandler::replace_text_in_range(f, None, "你", window, cx))).expect("the window");
        cx.simulate_input(window, "b");
        assert_eq!(field.read_with(cx, |f, _| f.committed()), "a你b");

        // Beside a preview and without one; held down it is one press, and with other keys it is another.
        for preview in [Some(Preview::Window), None] {
            host.0.borrow_mut().preview = preview;
            redraw(cx, &view, window);
            host.1.borrow_mut().clear();
            cx.simulate_keystrokes(window, "alt-p ctrl-alt-p alt-i ctrl-alt-i");
            for key in ["alt-p", "alt-i"] {
                let held = KeyDownEvent { keystroke: gpui::Keystroke::parse(key).unwrap(), is_held: true, prefer_character_input: false };
                gpui::VisualTestContext::from_window(window, cx).simulate_event(held);
            }
            assert_eq!(*host.1.borrow(), [InputEvent::Preview(PreviewAct::Toggle), InputEvent::Preview(PreviewAct::Info)]);
            assert_eq!(field.read_with(cx, |f, _| f.committed()), "a你b");
        }
    }

    /// The wheel is the lines' only over them.
    #[gpui::test]
    fn the_wheel_over_a_preview_moves_no_line(cx: &mut TestAppContext) {
        let (host, view, window) = beside(cx, Some(preview::Preview::Nothing));
        resize(cx, &view, window, LARGE);
        for (x, moves) in [(800.0, false), (200.0, true)] {
            host.1.borrow_mut().clear();
            let wheel = ScrollEvent { position: point(px(x), px(120.0)), delta: gpui::ScrollDelta::Lines(point(0.0, -3.0)), ..Default::default() };
            gpui::VisualTestContext::from_window(window, cx).simulate_event(wheel);
            assert_eq!(host.1.borrow().iter().any(|e| matches!(e, InputEvent::Scrolled(_))), moves, "{x}");
        }
    }

    /// 14's REQ-1451: a long name leaves the date whole, and the date stands at the end of the line.
    #[gpui::test]
    fn a_date_is_there_whole_beside_a_long_name(cx: &mut TestAppContext) {
        let file = |name: &str, at: &str| Line::Dated { selected: false, name: Marked::plain(name), second: None, icon: None, glyph: '\u{E8A5}', at: at.into() };
        let host = Rc::new(Shows(RefCell::new(Scene { lines: vec![file("a.pdf", "2025-11-02")], ..Scene::default() }), RefCell::default()));
        let (_shared, _view, window) = window(cx, host.clone());
        let place = |cx: &mut TestAppContext| gpui::VisualTestContext::from_window(window, cx).debug_bounds("ft-dated").unwrap();
        let short = place(cx);
        assert!(short.size.width > px(30.0), "{short:?}");
        host.0.borrow_mut().lines = vec![file(&"很长的名称".repeat(60), "2025-11-02")];
        cx.update(|cx| cx.refresh_windows());
        cx.run_until_parked();
        assert_eq!(place(cx), short);
    }

    /// 15's REQ-1520: a picture keeps its shape, a recording has its mark, and neither the line nor its texts move when the
    /// picture comes.
    #[gpui::test]
    fn a_picture_comes_into_room_that_was_there(cx: &mut TestAppContext) {
        let shot = |picture: Option<Picture>, film| Line::Shot { selected: false, name: Marked::plain("a"), second: Marked::plain("b"), picture, glyph: '\u{E8B9}', film };
        let after = Line::Explains("说明".repeat(80));
        let host = Rc::new(Shows(RefCell::new(Scene { lines: vec![shot(None, true), after.clone()], ..Scene::default() }), RefCell::default()));
        let (_shared, _view, window) = window(cx, host.clone());
        let place = |cx: &mut TestAppContext, id: &'static str| gpui::VisualTestContext::from_window(window, cx).debug_bounds(id);
        let (room, under) = (place(cx, "ft-thumb-room").unwrap(), place(cx, "ft-explains").unwrap());
        assert_eq!((room.size.width, room.size.height), (px(THUMB.0), px(THUMB.1)));
        assert!(place(cx, "ft-thumb").is_none() && place(cx, "ft-film").is_none());
        assert!(under.size.height <= px(LINE_HEIGHT), "{under:?}");
        for (width, height, film) in [(400, 200, true), (100, 1000, false), (8, 8, false)] {
            let picture = Picture::from_straight_bgra(width, height, &vec![255; (width * height * 4) as usize]).unwrap();
            host.0.borrow_mut().lines = vec![shot(Some(picture), film), after.clone()];
            cx.update(|cx| cx.refresh_windows());
            cx.run_until_parked();
            let at = place(cx, "ft-thumb").unwrap();
            assert_eq!((place(cx, "ft-thumb-room"), place(cx, "ft-explains")), (Some(room), Some(under)));
            assert_eq!(place(cx, "ft-film").is_some(), film);
            let (w, h) = (f32::from(at.size.width), f32::from(at.size.height));
            assert!(w <= THUMB.0 && h <= THUMB.1 && w <= width as f32, "{at:?}");
            assert!((w / h - width as f32 / height as f32).abs() < 0.05, "{at:?} is not {width} x {height}");
            assert!((at.center().x - room.center().x).abs() < px(1.0));
        }
    }

    /// Each part of the bar at the bottom tells what was pressed, Ctrl+K is its 操作, and a part with nothing to do is not
    /// there.
    #[gpui::test]
    fn the_bar_at_the_bottom_tells_what_was_pressed(cx: &mut TestAppContext) {
        let footer = Footer { enter: Some("打开".into()), more: true, ..Footer::default() };
        let host = Rc::new(Shows(RefCell::new(Scene { lines: vec![Line::Status("无".into())], footer, ..Scene::default() }), RefCell::default()));
        let (_shared, view, window) = window(cx, host.clone());
        let press = |id: &'static str| {
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            let at = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id} is drawn")).center();
            host.1.borrow_mut().clear();
            cx.simulate_click(at, Modifiers::none());
            host.1.borrow().iter().filter(|e| !matches!(e, InputEvent::LeftDown { line: None, .. } | InputEvent::LeftUp { line: None, .. })).cloned().collect::<Vec<_>>()
        };
        assert_eq!(press("ft-footer-menu"), [InputEvent::FooterMenu]);
        assert_eq!(press("ft-footer-enter"), [InputEvent::FooterEnter]);
        assert_eq!(press("ft-footer-more"), [InputEvent::MoreMenu]);
        host.1.borrow_mut().clear();
        cx.simulate_keystrokes(window, "ctrl-k");
        assert_eq!(*host.1.borrow(), [InputEvent::MoreMenu]);
        // An update stands beside the mark, and takes a press only while it is offered.
        let mark = |cx: &mut TestAppContext, id: &'static str| gpui::VisualTestContext::from_window(window, cx).debug_bounds(id);
        assert!(mark(cx, "ft-footer-renewal").is_none());
        for (renewal, told) in [
            (footer::Renewal::Offer { verb: "更新并重启".into(), what: "0.14.0 + 2 个扩展".into(), restarts: true }, vec![InputEvent::RenewClicked(7)]),
            (footer::Renewal::Failed { says: "更新失败".into(), verb: Some("重试".into()), why: "下载失败".into() }, vec![InputEvent::RenewClicked(7)]),
            (footer::Renewal::Failed { says: "更新失败".into(), verb: None, why: "下载失败".into() }, vec![]),
            (footer::Renewal::Tells { says: "上次意外退出了".into(), verb: "查看".into() }, vec![InputEvent::RenewClicked(7)]),
            (footer::Renewal::Under { says: "正在重启…".into(), part: None }, vec![]),
            (footer::Renewal::Under { says: "下载更新".into(), part: Some(0.4) }, vec![]),
            (footer::Renewal::Done { says: "已更新到 0.14.0".into(), at: 0.2 }, vec![]),
        ] {
            host.0.borrow_mut().footer.renewal = Some(renewal);
            host.0.borrow_mut().footer.asks = 7;
            redraw(cx, &view, window);
            let (menu, at) = (mark(cx, "ft-footer-menu").unwrap(), mark(cx, "ft-footer-renewal").unwrap());
            assert!(at.left() >= menu.right() && at.right() <= mark(cx, "ft-footer-enter").unwrap().left(), "{menu:?} {at:?}");
            host.1.borrow_mut().clear();
            gpui::VisualTestContext::from_window(window, cx).simulate_click(at.center(), Modifiers::none());
            let heard: Vec<_> = host.1.borrow().iter().filter(|e| !matches!(e, InputEvent::LeftDown { .. } | InputEvent::LeftUp { .. })).cloned().collect();
            assert_eq!(heard, told);
        }
        host.0.borrow_mut().footer = Footer { plugin: Some(("扩展".into(), None)), back: true, ..Footer::default() };
        redraw(cx, &view, window);
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        assert!(cx.debug_bounds("ft-footer-enter").is_none() && cx.debug_bounds("ft-footer-more").is_none());
        let at = cx.debug_bounds("ft-footer-back").expect("it says how to leave").center();
        cx.simulate_click(at, Modifiers::none());
        assert!(host.1.borrow().contains(&InputEvent::ChipClosed));
    }

    /// Entries side by side: a press is on the one drawn under it and nowhere between two, and the left and right keys go
    /// through them while the box is empty.
    #[gpui::test]
    fn entries_side_by_side_are_picked_by_a_press_and_by_the_keys(cx: &mut TestAppContext) {
        let cell = |key: &str, selected: bool| Pin { key: key.into(), selected, name: key.into(), detail: None, face: Face::Icon(None), gone: false };
        let lines = vec![Line::Header("最近".into()), Line::Cells { columns: 2, cells: vec![cell("a", true), cell("b", false)] }, Line::Cells { columns: 2, cells: vec![cell("c", false)] }];
        let host = Rc::new(Shows(RefCell::new(Scene { lines, extent: Extent { top: 0, shown: 3, total: 3 }, ..Scene::default() }), RefCell::default()));
        let (_shared, _view, window) = window(cx, host.clone());
        cx.simulate_keystrokes(window, "right");
        assert_eq!(*host.1.borrow(), [InputEvent::Key { key: Key::Right, composing: false, held: false }]);
        let cx = &mut gpui::VisualTestContext::from_window(window, cx);
        let width = f32::from(cx.debug_bounds("ft-footer").expect("the bar").size.width);
        let mut on = |x: f32, line: usize| {
            host.1.borrow_mut().clear();
            cx.simulate_click(point(px(x), px(INPUT_HEIGHT + (line as f32 + 0.5) * LINE_HEIGHT)), Modifiers::none());
            host.1.borrow().iter().find_map(|e| if let InputEvent::LeftUp { line, pin } = e { Some((*line, pin.clone())) } else { None }).expect("a release")
        };
        let centre = |k: usize| cell_at(k, 2, width).0 + cell_at(k, 2, width).1 / 2.0;
        assert_eq!(on(centre(0), 1), (Some(1), Some("a".into())));
        assert_eq!(on(centre(1), 1), (Some(1), Some("b".into())));
        assert_eq!(on(centre(0), 2), (Some(2), Some("c".into())));
        assert_eq!(on(centre(1), 2), (None, None), "nothing stands there");
        assert_eq!(on(width / 2.0, 1), (None, None), "between two");
    }

    /// 焦点: the name of the icon the keys went to stands in the middle under it, and not in the input row too.
    #[gpui::test]
    fn the_name_stands_under_the_icon_in_focus(cx: &mut TestAppContext) {
        let pin = |key: &str, selected: bool| Pin { key: key.into(), selected, name: key.into(), detail: None, face: Face::Icon(None), gone: false };
        let icons = vec![pin("one", false), pin("two", true), pin("three", false)];
        let lines = vec![Line::Pins { from: 0, across: 3, icons, first: true, last: true }, Line::PinName];
        let host = Rc::new(Shows(RefCell::new(Scene { lines, extent: Extent { top: 0, shown: 2, total: 2 }, pin_look: PinLook::Focus, ..Scene::default() }), RefCell::default()));
        let (_shared, view, window) = window(cx, host.clone());
        let seen = |cx: &mut TestAppContext| {
            redraw(cx, &view, window);
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            (cx.debug_bounds("ft-pin-name"), cx.debug_bounds("ft-hint"), cx.debug_bounds("ft-pins"), cx.debug_bounds("ft-footer").expect("the bar"))
        };
        let (name, hint, ..) = seen(cx);
        assert!(name.is_none() && hint.is_some(), "nothing is marked yet, and the row says what Enter opens");
        cx.simulate_keystrokes(window, "right");
        let (name, hint, tray, bar) = seen(cx);
        let name = name.expect("the name");
        let middle = f32::from(bar.size.width) / 2.0;
        assert!((f32::from(name.center().x) - middle).abs() < 1.5, "{name:?}");
        assert!(f32::from(name.top()) >= INPUT_HEIGHT + LINE_HEIGHT && name.bottom() <= bar.top());
        assert!(hint.is_none() && tray.is_none());
        host.0.borrow_mut().pin_look = PinLook::Tray;
        let (name, hint, tray, _) = seen(cx);
        assert!(name.is_none() && hint.is_some() && tray.is_some());
        // Only the icons have room over the bar: the name is in the input row, and not on the bar.
        host.0.borrow_mut().pin_look = PinLook::Focus;
        let low = INPUT_HEIGHT + LINE_HEIGHT + footer::HEIGHT;
        gpui::VisualTestContext::from_window(window, cx).simulate_resize(size(px(640.0), px(low)));
        let (name, hint, _, _) = seen(cx);
        assert!(name.is_none() && hint.is_some());
    }

    /// All icons are alike until the keys go among them or the pointer is on one, in every look. The mark goes with whichever
    /// was last, and the keys go on from where the pointer was.
    #[gpui::test]
    fn the_mark_is_where_the_pointer_is_or_the_keys_went(cx: &mut TestAppContext) {
        let pin = |key: &str, selected: bool| Pin { key: key.into(), selected, name: key.into(), detail: None, face: Face::Icon(None), gone: false };
        for look in [PinLook::Tray, PinLook::Plain, PinLook::Focus] {
            let icons = vec![pin("one", true), pin("two", false), pin("three", false)];
            let lines = vec![Line::Pins { from: 0, across: 3, icons, first: true, last: true }, Line::PinName];
            let host = Rc::new(Shows(RefCell::new(Scene { lines, extent: Extent { top: 0, shown: 2, total: 2 }, pin_look: look, ..Scene::default() }), RefCell::default()));
            let (_shared, _view, window) = window(cx, host.clone());
            let cx = &mut gpui::VisualTestContext::from_window(window, cx);
            let width = f32::from(cx.debug_bounds("ft-footer").expect("the bar").size.width);
            let middle = |k: usize| pins_left(width, 3) + (k as f32 + 0.5) * PIN_CELL;
            // The dot under it, or its name.
            let marked = |cx: &mut gpui::VisualTestContext| {
                let mark = cx.debug_bounds(if look == PinLook::Focus { "ft-pin-name" } else { "ft-pin-marked" })?;
                (0..3).find(|k| (f32::from(mark.center().x) - middle(*k)).abs() < 1.5)
            };
            let goes = |cx: &mut gpui::VisualTestContext, x: f32, y: f32| {
                for x in [x - 1.0, x] {
                    cx.simulate_mouse_move(point(px(x), px(y)), None, Modifiers::none());
                }
            };
            let on = INPUT_HEIGHT + PIN_TOP + PIN_BOX / 2.0;
            assert_eq!(marked(cx), None, "{look:?}");
            goes(cx, middle(1), on);
            assert_eq!(marked(cx), Some(1), "{look:?}");
            assert!(host.1.borrow().contains(&InputEvent::PinPointed("two".into())));
            goes(cx, 4.0, on);
            assert_eq!(marked(cx), None, "{look:?}: it is on none");
            cx.simulate_keystrokes("right");
            assert_eq!(marked(cx), Some(0), "{look:?}: the one the host says is selected");
            goes(cx, middle(2), on);
            assert_eq!(marked(cx), Some(2), "{look:?}");
        }
    }

    /// The Backspace that emptied the box is easily pressed once too often: the first on an empty box only says what the next
    /// one does.
    #[gpui::test]
    fn a_panel_is_left_with_the_second_backspace(cx: &mut TestAppContext) {
        let host = PanelHost::open(column(vec![node("a", Kind::Divider)]));
        let (_shared, view, window) = panel_window(cx, host.clone());
        let press = |cx: &mut TestAppContext, keys: &str| {
            cx.simulate_keystrokes(window, keys);
            redraw(cx, &view, window);
            let says = gpui::VisualTestContext::from_window(window, cx).debug_bounds("ft-chip-leaves").is_some();
            (says, host.keys().contains(&Key::Backspace))
        };
        assert_eq!(press(cx, "a b backspace backspace"), (false, false));
        assert_eq!(press(cx, "backspace"), (true, false));
        assert_eq!(press(cx, "backspace"), (false, true));
        // Whatever comes between begins it anew.
        for between in ["left", "a backspace", "ctrl-backspace", "alt-backspace"] {
            assert_eq!(press(cx, "backspace"), (true, false));
            assert_eq!(press(cx, between), (false, false), "{between}");
            assert_eq!(press(cx, "backspace"), (true, false));
            press(cx, "escape");
        }
        // So does a press on something in the panel, which has the keys then.
        let focus = |cx: &mut TestAppContext, on: &gpui::FocusHandle| {
            cx.update_window(window, |_, window, cx| window.focus(on, cx)).expect("the window");
            redraw(cx, &view, window);
        };
        let (own, other) = view.update(cx, |v, cx| (v.field.read(cx).focus_handle(cx), cx.focus_handle()));
        assert_eq!(press(cx, "backspace"), (true, false));
        focus(cx, &other);
        focus(cx, &own);
        assert_eq!(press(cx, "backspace"), (true, false));
    }
}
