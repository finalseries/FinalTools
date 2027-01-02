//! The management centre (04-preferences' settings centre, grown into one window for every function): the input window
//! grown larger. At its top lies the input window's own row, with the box searching the settings; under it a column
//! of every page, in named groups, and beside that the page shown, its settings on cards.
//!
//! As the input window, this window draws what its host says and decides nothing. A page is a list of plain
//! [`Item`]s: texts, switches, choices, text fields, lists, buttons; how they come to lie on cards is this module's
//! ([`parts`]). Each frame asks the host for the [`Scene`]; what the person does goes back as an [`Event`]. The host
//! places, shows and hides the native window; the window is made hidden once and kept for the life of the program.

use ft_common::lang::Text;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    canvas, div, img, point, prelude::*, px, relative, size, uniform_list, AnyElement, App, AsyncApp, Bounds, BoxShadow, Context, Div, DragMoveEvent, Entity, ExternalPaths, FocusHandle,
    FontWeight, Focusable, Hsla, ImageId, ImageSource, KeyDownEvent, MouseButton, Pixels, Point, ScrollHandle, ScrollStrategy, SharedString, Stateful, Subscription, TitlebarOptions,
    UniformListScrollHandle, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions,
};

use crate::bar;
use crate::glass::{self, Backdrop, Glassy};
use crate::listing;
use crate::picture::Picture;
use crate::scenery::{self, Around};
use crate::text_field::{TextField, TextFieldEvent};
use crate::theme::{Theme, GLYPH_FONT, UI_FONT};

mod goods;
mod news;
mod offers;
mod roster;
mod setting;
mod shop;
pub(crate) mod sign;
mod sketch;
mod usage;

pub use goods::{Banner, Cell, Shelf, Tabs};
pub use news::{Board, Cover, Tale, Together, Told, TOLD_SHAPE};
pub use offers::Offer;
pub use roster::{Entering, Member, PickRow, Roster, RosterLine, Token};
pub use setting::{Bar, Comes, Group, Set, Setting, Sketch, Sought, Stage, View};
pub use shop::{Act, Block, Fact, Hero, Sheet, Shot, Ware, SHEET};
pub use sign::Sign;
pub use usage::{Share, Usage, Verdict, Zones, COLOURS};

/// The column of pages: its width, a row's height (a row with a second line is higher) and a group's name's.
pub const NAV: f32 = 196.0;
const NAV_ROW: f32 = 30.0;
const NAV_ROW_TWO: f32 = 42.0;
const NAV_NAME: f32 = 28.0;
/// What a page lists under its row: where the icons begin, and their side.
const LEAF_IN: f32 = 18.0;
const LEAF_ICON: f32 = 20.0;
/// The column's foot, as high as the top row; the person's picture and the gear in it.
const FOOT: f32 = bar::HEIGHT;
const PERSON: f32 = 40.0;
const FACE: f32 = 26.0;
const GEAR: f32 = 32.0;
/// The space around the page, and the widest its cards get.
const PAGE_PAD: f32 = 22.0;
const PAGE_WIDE: f32 = 760.0;
/// The window's size when first shown, and its smallest: the input window's row included, no frame.
pub const DEFAULT_SIZE: (f32, f32) = (980.0, 640.0);
pub const MIN_SIZE: (f32, f32) = (680.0, 420.0);

const FONT: f32 = 13.0;
const SMALL: f32 = 12.0;
const LINE: f32 = 20.0;
/// A note under a setting, and a button on a card.
const NOTE: f32 = 12.0;
const NOTE_LINE: f32 = 18.0;
const CONTROL: f32 = 28.0;
const ROW: f32 = 28.0;
const ROW_TWO: f32 = 42.0;
/// The icon before a row's text, in a list of one line a row and of two.
const ICON: f32 = 18.0;
const ICON_TWO: f32 = 26.0;
const FIELD_WIDTH: f32 = 220.0;
/// Inside a card: the space beside its rows, above and below each, and the height of a button on a row's line.
const CARD_PAD: f32 = 14.0;
const CARD_ROW_PAD: f32 = 8.0;
const CARD_BUTTON: f32 = 26.0;
/// The widest a hint may be to stand on its field's line, estimated as the options below are.
const HINT_WIDE: f32 = 190.0;
/// How many rows high an empty list is, at the most: room for the line that says so.
const EMPTY_ROWS: u8 = 2;
/// The most a choice's options may take, in logical units as estimated from their labels, to lie in one capsule on
/// the setting's own line.
const SEGMENTS_WIDE: f32 = 400.0;
/// The corners of a field: a card's would be a capsule's at its height.
const FIELD_RADIUS: f32 = 9.0;

/// What names a control of a page to the host.
pub type Id = u32;

/// The box at the top of the window, as the host hears of it: [`Event::Focus`], [`Event::Blur`] and [`Event::Enter`]
/// carry it. No page's control has this number.
pub const SEARCH: Id = Id::MAX;

/// What the column says when the box's text finds no page.
const NOTHING_FOUND: Text = Text::new("没有匹配的设置", "No matching settings");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Text,
    /// A note: a range, a hint, a readout.
    Secondary,
    /// Why something was refused.
    Warning,
}

/// One option of a [`Item::Choice`]; `swatch` draws a dot of that colour before the label.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Opt {
    pub label: String,
    pub swatch: Option<(u8, u8, u8)>,
}

impl Opt {
    pub fn plain(label: impl Into<String>) -> Opt {
        Opt { label: label.into(), swatch: None }
    }
}

/// What stands before a row's text in an [`Item::List`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowIcon {
    /// The picture the host has under this name ([`CentreHost::icon`]); a plain tile while it has none.
    Picture(String),
    /// A glyph of the system's icon font.
    Glyph(char),
    /// Such a glyph on a tile, among rows that have pictures.
    Tile(char),
}

/// One row of a [`Item::List`]: its text, a second line under it (two-line lists), a mark after the text that is
/// never cut, and an icon before it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub first: String,
    pub second: String,
    pub mark: String,
    pub icon: Option<RowIcon>,
}

impl Row {
    pub fn plain(first: impl Into<String>) -> Row {
        Row { first: first.into(), ..Row::default() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Button {
    pub id: Id,
    pub label: String,
    pub enabled: bool,
    /// What the page is there for: filled with the accent.
    pub strong: bool,
    /// Drawn in the label's place, which then comes up under the pointer.
    pub sign: Option<Sign>,
}

impl Button {
    pub fn new(id: Id, label: impl Into<String>) -> Button {
        Button { id, label: label.into(), enabled: true, strong: false, sign: None }
    }
}

/// One thing on a page, top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// A block's title.
    Heading(String),
    /// A text that wraps; an empty one takes no room.
    Text { text: String, tone: Tone },
    /// Space between blocks.
    Gap,
    Switch { id: Id, label: String, on: bool, enabled: bool },
    /// One of a few options, all shown.
    Choice { id: Id, label: String, options: Vec<Opt>, selected: Option<usize>, enabled: bool },
    /// A one-line text field. The window puts `value` in it when it is made and whenever `epoch` changes; what the
    /// person types in between stays (the host hears it as [`Event::Typed`]). `hint` stands beside it. `limit` is
    /// the field's length in UTF-16 units: an insertion past it is refused whole and told as [`Event::Cut`].
    Field { id: Id, label: String, value: String, epoch: u32, placeholder: String, hint: String, wide: bool, limit: Option<u32> },
    /// A hotkey field: a click (or Enter on it) is [`Event::Click`]; the host records the keys itself.
    Hotkey { id: Id, label: String, text: String, recording: bool },
    Buttons(Vec<Button>),
    /// A list with its own scrolling, `visible` rows high. With no row it shows `empty`. A `sortable` list lets a
    /// row be dragged to another place: a line between the rows shows where it would land, and letting go there is
    /// [`Event::Dragged`]. Esc, letting go outside the list, the rows changing under the drag, the window going
    /// inactive, or the pointer seen moving with its button up (the release went elsewhere), each drops nothing.
    List { id: Id, rows: Vec<Row>, selected: Option<usize>, visible: u8, two_lines: bool, empty: String, sortable: bool },
    /// Things to choose from, each a row. It scrolls with the page. A press on a row (or Enter or Space on it) is
    /// [`Event::Select`], one on its button [`Event::Press`]; the arrows, Home and End walk the rows. With no row it shows
    /// `empty`: texts and buttons.
    Shelf { id: Id, rows: Vec<Ware>, empty: Vec<Item> },
    /// What the store has, in two columns where there is room. The rows are numbered through all the shelves, and are
    /// pressed and walked as those of an [`Item::Shelf`]. With no row it shows `empty`.
    Goods { id: Id, shelves: Vec<Shelf>, empty: Vec<Item> },
    Banner(Banner),
    /// What is new, one large card at a time.
    Board(Board),
    /// The same on small cards, two side by side where there is room. They are pressed and walked as an [`Item::Goods`]; those
    /// that come into sight and go out of it are told ([`Event::Seen`]).
    Tales { id: Id, title: String, tales: Vec<Tale> },
    /// What a page is about, on a card that leads nowhere.
    Opening(Box<Tale>),
    /// Cards that lead to what goes together: a press on one is [`Event::Select`].
    Sets { id: Id, sets: Vec<Together> },
    /// The name of a page of the store's that no other part says, and a few words about it.
    Name { title: String, note: String },
    /// How something was and how it is, each under a name.
    Change([(String, String); 2]),
    Told { title: String, told: Vec<Told> },
    /// What to do, one after the other.
    Steps { title: String, steps: Vec<String> },
    /// A few facts side by side.
    Cells(Vec<Cell>),
    Hero(Hero),
    /// Whether all is well, what is used, and where something stands between normal and unhealthy.
    Verdict(Verdict),
    Usage(Box<Usage>),
    Zones(Zones),
    /// Screenshots side by side: a press on one is [`Event::Choose`].
    Shots { id: Id, shots: Vec<Shot> },
    /// What a thing does and the like, two side by side where there is room.
    About { title: String, blocks: Vec<Block> },
    Facts { title: String, facts: Vec<Fact> },
    /// What a setting was given, each a token on its line: a press on one is [`Event::Select`], on its cross
    /// [`Event::Press`], a right click [`Event::Menu`]. `entering` is the token being made or changed, with its place among them; `button` makes one.
    Tokens { id: Id, label: String, tokens: Vec<Token>, entering: Option<(usize, Entering)>, button: Option<Button> },
    /// Something about the page's thing that is not set here, whole.
    Fact { label: String, text: String },
    /// A text to read, in a box `rows` lines high that scrolls.
    Box { text: String, rows: u8 },
    /// Settings, each a row, with what they come to over them.
    Group(Group),
}

impl Item {
    /// The buttons it shows that the host can give the keyboard to.
    fn all_buttons(&self) -> Vec<&Button> {
        match self {
            Item::Buttons(buttons) => buttons.iter().collect(),
            Item::Hero(hero) => hero.buttons.iter().collect(),
            Item::Usage(usage) => usage.back.iter().collect(),
            Item::Tokens { button, .. } => button.iter().collect(),
            Item::Group(group) => group.all_buttons(),
            Item::Banner(banner) => banner.button.iter().collect(),
            Item::Board(board) => board.all.iter().collect(),
            Item::Shelf { rows, empty, .. } if rows.is_empty() => empty.iter().flat_map(Item::all_buttons).collect(),
            Item::Goods { shelves, empty, .. } if shelves.iter().all(|s| s.rows.is_empty()) => empty.iter().flat_map(Item::all_buttons).collect(),
            Item::Goods { shelves, .. } => shelves.iter().filter_map(|s| s.more.as_ref()).collect(),
            _ => Vec::new(),
        }
    }

    /// The number of a shelf or of cards, and the keys of what the keyboard goes to there.
    fn wares(&self) -> Option<(Id, Box<dyn Iterator<Item = &str> + '_>)> {
        Some(match self {
            Item::Shelf { id, rows, .. } => (*id, Box::new(rows.iter().map(|r| r.key.as_str()))),
            Item::Goods { id, shelves, .. } => (*id, Box::new(shelves.iter().flat_map(|s| &s.rows).map(|r| r.key.as_str()))),
            Item::Board(board) => (board.id, Box::new(board.tales.iter().take(1).map(|_| news::BOARD))),
            Item::Tales { id, tales, .. } => (*id, Box::new(tales.iter().map(|t| t.key.as_str()))),
            Item::Sets { id, sets } => (*id, Box::new(sets.iter().map(|s| s.key.as_str()))),
            _ => return None,
        })
    }
}

/// One page in the column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavPage {
    /// What names the page to the host ([`Event::Page`]).
    pub key: u32,
    /// A glyph of the system's icon font.
    pub glyph: char,
    pub label: String,
    /// A second line: what on the page the box's text found. Empty when there is nothing to say.
    pub note: String,
    /// How much on the page waits for the person: a number at the row's end, none when it is 0.
    pub count: usize,
    /// What the page is about, one at a time: listed under its row.
    pub fold: Option<Fold>,
    pub selected: bool,
}

/// The things a page shows one of, under the page's row in the column. A mark at the end of that row says whether they are
/// listed; a press on it is the page's own ([`Event::Page`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fold {
    /// A row pressed, or gone to with the arrows, is [`Event::Select`] with its place.
    pub id: Id,
    pub open: bool,
    pub rows: Vec<Leaf>,
    /// The one the page shows: it is marked in the page's place.
    pub selected: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Leaf {
    pub picture: Option<Picture>,
    pub name: String,
    /// A second line; empty when there is nothing to say.
    pub note: String,
}

impl NavPage {
    /// The row that is marked under its own while its things are listed.
    fn leaf(&self) -> Option<usize> {
        self.fold.as_ref().filter(|f| f.open).and_then(|f| f.selected.filter(|&r| r < f.rows.len()))
    }
}

/// Pages of one kind under the name of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NavGroup {
    pub name: String,
    pub pages: Vec<NavPage>,
}

/// Who uses the program, at the foot of the column.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Person {
    pub name: String,
    pub note: String,
    /// Their picture; without one a figure stands for them.
    pub picture: Option<Picture>,
    /// Their page is the one shown.
    pub selected: bool,
}

/// Over all of the window: takes what is let go anywhere on it, and while files are held there says what comes of that. It
/// is in front, so a button under the pointer, which keeps what is behind it from the pointer, does not keep files from it.
fn files_held(says: &str, radius: f32, t: &Theme) -> Div {
    div()
        .absolute()
        .inset_0()
        .p(px(14.0))
        .rounded(px(radius))
        .bg(gpui::Hsla::from(t.background).opacity(0.94))
        .opacity(0.0)
        .drag_over::<ExternalPaths>(|s, _, _, _| s.opacity(1.0))
        .child(
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(13.0))
                .border_2()
                .border_dashed()
                .border_color(t.accent.1)
                .text_size(px(16.0))
                .line_height(px(22.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(shared(says)),
        )
}

/// Everything one frame draws.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scene {
    /// What the chip in the top row says is open.
    pub chip: String,
    /// The chip leads back there, instead of saying what is open.
    pub back: bool,
    /// What the empty box says; empty, there is no box.
    pub search: String,
    /// What the host last put in the box: put there again whenever the number changes.
    pub typed: (String, u32),
    /// Between the column of pages and the page: things of many kinds, of which the page shows the one chosen.
    pub roster: Option<Roster>,
    /// The name of the side that is home, on a row above the pages of the other.
    pub home: Option<String>,
    /// The pages are the settings: the gear at the foot of the column is lit.
    pub in_settings: bool,
    pub person: Person,
    /// The pages there are to choose from, or those the box's text finds.
    pub nav: Vec<NavGroup>,
    /// Which page this is: text fields and scroll positions belong to one page and go with it. A number shown before
    /// comes back scrolled as it was left, with the keyboard on the same row.
    pub page: u32,
    pub title: String,
    /// At the end of the title's line.
    pub lead: Vec<Button>,
    /// Over the page: what of it is shown. The box in the top row is this page's own then, and Esc empties it from anywhere.
    pub tabs: Option<Tabs>,
    pub items: Vec<Item>,
    /// Under the page, not scrolled with it: texts, and buttons beside them.
    pub foot: Vec<Item>,
    /// What lies over it all.
    pub sheet: Option<Sheet>,
    /// The button, the text field or the column's rows to give the keyboard to and bring into view, once for each new number: a
    /// question's 取消, as it is asked.
    pub focus: Option<(Id, u32)>,
    /// This row of a [`Group`] is brought into sight and lit for a moment, once for each new number: what the
    /// box's text found on the page.
    pub seek: Option<(Sought, u32)>,
    /// Over the page and not scrolled with it.
    pub bar: Option<Bar>,
    /// How this page takes the place of the one before.
    pub comes: Comes,
    /// Files let go anywhere over the window are this page's ([`Event::Dropped`]), and while they are held over it this says
    /// what comes of it. Empty, only a page's own place takes them, without a word.
    pub drops: String,
}

impl Scene {
    fn fields(&self) -> impl Iterator<Item = &Item> {
        let entered = self.items.iter().filter_map(|i| match i {
            Item::Tokens { entering: Some((_, Entering::Word(field))), .. } => Some(&**field),
            _ => None,
        });
        let over = match &self.sheet {
            Some(Sheet::Pick { field, .. }) => field.as_ref(),
            _ => None,
        };
        let set = self.groups().flat_map(Group::fields);
        self.items.iter().chain(self.roster.iter().filter_map(|r| r.field.as_ref())).chain(entered).chain(over).chain(set).filter(|i| matches!(i, Item::Field { .. }))
    }

    fn groups(&self) -> impl Iterator<Item = &Group> {
        self.items.iter().filter_map(|i| if let Item::Group(group) = i { Some(group) } else { None })
    }

    /// The lists on the page: those by themselves and those on a group's card.
    fn lists(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().chain(self.groups().flat_map(Group::lists)).filter(|i| matches!(i, Item::List { .. }))
    }

    /// Whether shelf `id` has a row with this key.
    fn has_ware(&self, id: Id, key: &str) -> bool {
        self.items.iter().filter_map(Item::wares).any(|(shelf, mut keys)| shelf == id && keys.any(|k| k == key))
    }

    /// Whether button `id` is there and can be pressed.
    fn has_button(&self, id: Id) -> bool {
        let there = |b: &Button| b.id == id && b.enabled;
        match &self.sheet {
            // What lies over the window keeps the keyboard.
            Some(Sheet::Ask { buttons, .. } | Sheet::Pick { buttons, .. }) => buttons.iter().any(there),
            Some(Sheet::Look { .. }) => false,
            None => {
                let own = self.lead.iter().chain(self.roster.iter().flat_map(Roster::all_buttons));
                self.items.iter().chain(&self.foot).flat_map(Item::all_buttons).chain(own).any(there)
            }
        }
    }
}

/// The window on its way between the input window's place and its own: what is under the top row is laid out at the
/// size it has at its own place and shows through as much of the window as there is, so nothing on it reflows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Travel {
    /// The size of the window at its own place, in physical pixels.
    pub width_px: i32,
    pub height_px: i32,
    /// How much of the pages is seen, 0 to 1.
    pub seen: f32,
}

/// What the person did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A frame drawn while the window is on its way ([`CentreHost::travel`]) is on the screen: time for the next.
    Frame,
    /// A page of the column, by its key.
    Page(u32),
    /// The page this many places down (or up, below 0) in the column: an arrow key in the box.
    Step(i32),
    /// To the side that is home: the brand logo in the top row, or the row above the other side's pages.
    Home,
    /// The gear at the foot of the column.
    Settings,
    /// The person at the foot of the column.
    Account,
    /// The committed text of the box, after the person changed it.
    Search(String),
    /// One step back, to the page before or to where the centre was opened from: the × of the chip, or Esc that nothing
    /// else took.
    Leave,
    /// The window's close button.
    Close,
    /// A switch, a button or a hotkey field.
    Click(Id),
    /// Option `usize` of a choice, or one of a row of screenshots.
    Choose(Id, usize),
    /// Row `usize` of a list, a shelf, the column beside the page, or of what a page of the column lists under it.
    Select(Id, usize),
    /// Card `usize` of an [`Item::Tales`] came into sight, or is out of it again.
    Seen(Id, usize, bool),
    /// The button at the end of row `usize` of a shelf, the cross of a token; Delete on a row of a
    /// [`Roster`].
    Press(Id, usize),
    /// A menu is asked for: about row `row`, or by a button that brings one up. `at` is where it comes up, in physical
    /// pixels of the window.
    Menu { id: Id, row: usize, at: (i32, i32) },
    /// Row `from` of a sortable list let go so that it stands at `to` (the list's indices after the move), with
    /// `was`, the first line of every row as the list stood when the drag began: the host checks that it still
    /// shows that list before it moves anything. Never told for a drag that ends where it began, nor for one whose
    /// rows changed under it.
    Dragged { id: Id, from: usize, to: usize, was: Vec<String> },
    /// The committed text of a field, after the person changed it.
    Typed(Id, String),
    /// A field refused an insertion that would have taken its text past its length (as a Win32 edit control's
    /// `EN_MAXTEXT` told of one); the text is as it was.
    Cut(Id),
    /// Enter in a field, outside a composition.
    Enter(Id),
    /// Esc in a field, outside a composition, or on what lies over the window ([`SHEET`]).
    Escape(Id),
    /// A field got the keyboard.
    Focus(Id),
    /// A field lost the keyboard.
    Blur(Id),
    /// Files or folders dropped on the page.
    Dropped(Vec<String>),
}

/// The other side of the window.
pub trait CentreHost {
    /// What to draw now.
    fn scene(&self) -> Rc<Scene>;
    /// Called from inside GPUI's handling of an input message: the host must not show, hide, move, size or
    /// activate a window, or open a dialog, before it returns (queue the event and act on it from its own message).
    fn event(&self, event: Event);
    /// The brand logo for a box `side_px` physical pixels wide.
    fn logo(&self, side_px: u32) -> Option<Picture>;
    /// The picture of a list row's [`RowIcon::Picture`], for a box `side_px` physical pixels wide. Asked for the rows
    /// being drawn only, on every draw, so a host may start to load it here and draw the window again once it is
    /// there. The same limits as [`CentreHost::event`]'s.
    fn icon(&self, _name: &str, _side_px: u32) -> Option<Picture> {
        None
    }
    /// Where the window is on its way to or from the input window's place; `None` when it is not on it.
    fn travel(&self) -> Option<Travel> {
        None
    }
    /// The window draws a picture; for a host that counts them. The same limits as [`CentreHost::event`]'s.
    fn drawn(&self) {}
}

struct FieldSlot {
    field: Entity<TextField>,
    epoch: u32,
    _listeners: [Subscription; 3],
}

/// A row of a sortable list under the pointer: which list, which row, and its first line for the picture that
/// follows the pointer.
#[derive(Clone)]
struct DragRow {
    id: Id,
    from: usize,
    text: SharedString,
}

/// A drag in progress: the row it took, and the rows of the list as they stood when it began (rows that change under
/// the drag end it). The slot it would land in is read from the pointer and the list's layout whenever it is wanted
/// ([`Centre::slot_at`]), so a list scrolled under a still pointer moves it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Dragging {
    id: Id,
    from: usize,
    rows: Vec<Row>,
}

/// Where a drag over the list that scrolls by `handle`, `count` rows long, would land with the pointer at `at`:
/// between rows `slot - 1` and `slot`, by the list's layout as the handle last recorded it (its place in the window
/// and how far it is scrolled; the place is this frame's when read while the list lays out its rows, the last
/// frame's before that). The upper half of a row is the slot before it, the lower half the one after, the space
/// under the last row the slot after it; none outside the list.
fn slot_in(handle: &UniformListScrollHandle, count: usize, at: Point<Pixels>) -> Option<usize> {
    let state = handle.0.borrow();
    let bounds = state.base_handle.bounds();
    // What the list recorded at its last layout: `item` is its padded viewport, `contents` all its rows.
    let row = f32::from(state.last_item_size?.contents.height) / count.max(1) as f32;
    if !bounds.contains(&at) || row <= 0.0 {
        return None;
    }
    let y = f32::from(at.y - bounds.origin.y - state.base_handle.offset().y);
    let r = (y / row).floor().max(0.0) as usize;
    let within = y - (r as f32) * row;
    Some(if r >= count {
        count
    } else if within < row / 2.0 {
        r
    } else {
        r + 1
    })
}

/// The colours of the line that marks the slot a dragged row would land in: the text's, between two hairlines of
/// the page's background. The page's colour against the selected row's accent and the text's against the page keep
/// it in sight on either, in the light theme and the dark one (the accent itself would vanish on the selected row).
fn marker_colours(t: &Theme) -> (Hsla, Hsla) {
    (Hsla::from(t.text), Hsla::from(t.background))
}

/// The picture of the row that follows the pointer.
struct Ghost {
    text: SharedString,
    look: Look,
}

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.look.t;
        div()
            .h(px(ROW))
            .px(px(10.0))
            .flex()
            .items_center()
            .rounded(px(glass::ROW_RADIUS))
            .border_1()
            .border_color(self.look.accent)
            .bg(t.background)
            .font_family(UI_FONT)
            .text_size(px(FONT))
            .line_height(px(LINE))
            .text_color(t.text)
            .whitespace_nowrap()
            .child(self.text.clone())
    }
}

/// How a page was left: its number, how far it was scrolled, and what had the keyboard.
struct Left {
    page: u32,
    offset: Point<Pixels>,
    keyboard: Option<Place>,
}

/// Where the keyboard was on a page left.
enum Place {
    Box,
    /// A row of a shelf, by its key.
    Row(Id, String),
}

/// The pages left that are remembered: more than there are steps back, and the store's categories among them.
const MAX_LEFT: usize = 16;

/// The buttons of one place are of one size.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// On a page's ground.
    Ground,
    Card,
    /// In the head of a pane.
    Small,
    /// In the head of a page.
    Large,
    /// On what lies over the window.
    Sheet,
}

/// A page of the column as it was drawn: its key, whether it is the one shown, how many rows it lists, and which is marked.
type Shown = (u32, bool, usize, Option<usize>);

pub struct Centre {
    host: Rc<dyn CentreHost>,
    page: u32,
    fields: HashMap<Id, FieldSlot>,
    lists: HashMap<Id, (UniformListScrollHandle, Option<usize>)>,
    /// The buttons of the page, so that the host can name one to give the keyboard to.
    buttons: HashMap<Id, FocusHandle>,
    /// The keyboard's place on each row of a shelf, by the row's key.
    heads: HashMap<Id, HashMap<String, FocusHandle>>,
    /// The shelf's row to bring into sight in the frame being made, by its key.
    follow: Option<(Id, String)>,
    /// The last [`Scene::focus`] carried out: its number and its button, which draws as the one the keyboard is on
    /// for as long as it is.
    focus_given: Option<(Id, u32)>,
    scroll: ScrollHandle,
    left: Vec<Left>,
    /// The number of the last [`Scene::typed`] put in the box.
    typed: u32,
    /// The keyboard's place on a page with nothing else for it.
    ground: FocusHandle,
    /// Has the keyboard while nothing else does: the keys that lead on or out go on working.
    nowhere: FocusHandle,
    /// The same of a [`Roster`], the keyboard's place on its rows, and whether the page shows in its place.
    roster_scroll: ScrollHandle,
    roster_shown: Option<usize>,
    roster_focus: FocusHandle,
    roster_open: bool,
    /// The keyboard's place on what lies over the window, and where it was before that came.
    sheet_focus: FocusHandle,
    under_sheet: Option<Option<FocusHandle>>,
    /// The screenshot looked at, while it is the first or the last.
    look_end: Option<usize>,
    nav_scroll: ScrollHandle,
    /// The page the column last showed as selected, and every page it showed.
    nav_shown: Vec<Shown>,
    /// The button to bring into sight in the frame being made.
    reveal: Option<Id>,
    logo: Option<(u32, Picture)>,
    /// The pictures drawn before list rows, which are in GPUI's atlas until they are dropped from it.
    icons: Rc<RefCell<HashMap<ImageId, Picture>>>,
    /// The box in the top row.
    search: Entity<TextField>,
    _search_heard: [Subscription; 3],
    /// The system rounds the native window's corners.
    rounded: bool,
    /// What the rows of [`Item::Group`]s keep.
    rows: setting::Rows,
    /// The large card in hand, and the pictures of cards.
    turns: news::Turns,
    covers: news::Covers,
    /// A row of a sortable list being dragged.
    drag: Option<Dragging>,
    backdrop: Backdrop,
    /// The window's activation watched: a drag ends when it goes.
    _activation: Subscription,
    _astray: Subscription,
}

/// The host's hold on the window. Main thread only.
#[derive(Clone)]
pub struct CentreHandle {
    window: WindowHandle<Centre>,
    cx: AsyncApp,
    hwnd: isize,
}

impl CentreHandle {
    /// The native window, for the host's placing, showing and hiding.
    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    /// Draws the window again: the host's scene changed. Safe from anywhere on the main thread: when GPUI is in the
    /// middle of a message, the redraw is asked for right after it.
    pub fn refresh(&self) {
        let window = self.window;
        let apply = move |cx: &mut AsyncApp| window.update(cx, |_, _, cx| cx.notify()).is_ok();
        let mut cx = self.cx.clone();
        if !apply(&mut cx) {
            self.cx
                .spawn(async move |cx| {
                    apply(cx);
                })
                .detach();
        }
    }

    /// The window comes up now: the box is empty and has the keyboard, as the input window's.
    pub fn comes_up(&self) {
        self.soon(|this, window, cx| {
            this.search.update(cx, |f, cx| f.set_text("", cx));
            window.focus(&this.search.focus_handle(cx), cx);
        });
    }

    /// The window is hidden: the pictures of its list rows leave GPUI's atlas.
    pub fn drop_icons(&self) {
        self.soon(|this, window, _| this.drop_icons(window));
    }

    /// Whether what moves inside the window stands still: the person's own switch in the system.
    pub fn set_still(&self, still: bool) {
        self.soon(move |_, _, cx| cx.set_reduce_motion(still));
    }

    /// Whether the system rounds the native window's corners: the edge drawn follows them.
    pub fn set_rounded(&self, rounded: bool) {
        self.soon(move |this, _, cx| {
            this.rounded = rounded;
            cx.notify();
        });
    }

    /// Does `what` to the window right after the message in hand.
    fn soon(&self, what: impl FnOnce(&mut Centre, &mut Window, &mut Context<Centre>) + 'static) {
        let window = self.window;
        self.cx
            .spawn(async move |cx| {
                let _ = window.update(cx, what);
            })
            .detach();
    }

    /// Ends a drag of a list row with nothing dropped: the window lost the keyboard or the pointer's capture, so no
    /// release of the drag will reach it. Carried out right after the message in hand, never during it: the
    /// capture the window gives up as it handles a release must not take that release's drop with it.
    pub fn cancel_drag(&self) {
        self.soon(|this, window, cx| {
            this.cancel_drag(window, cx);
        });
    }
}

/// Makes the management centre, hidden: an ordinary window of the taskbar that can be sized, maximised and minimised,
/// with the input window's row where a title bar would be. As the input
/// window, it exists a moment later: `ready` gets the handle then, and the host shows the window with the native
/// handle. A close asked of it is the host's to take (the window is never closed by GPUI).
pub fn open(cx: &mut App, host: Rc<dyn CentreHost>, title: &str, ready: impl FnOnce(gpui::Result<CentreHandle>) + 'static) {
    let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(DEFAULT_SIZE.0), px(DEFAULT_SIZE.1)));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions { title: Some(SharedString::from(title.to_string())), appears_transparent: true, traffic_light_position: None }),
        focus: false,
        show: false,
        kind: WindowKind::Normal,
        is_movable: true,
        is_resizable: true,
        is_minimizable: true,
        window_min_size: Some(size(px(MIN_SIZE.0), px(MIN_SIZE.1))),
        ..crate::pace::options()
    };
    let opening = cx.open_window(options, move |window, cx| {
        window.on_window_should_close(cx, |_, _| false);
        cx.new(|cx| Centre::new(host, window, cx))
    });
    cx.spawn(async move |cx| {
        let opened = opening.await.and_then(|window| {
            let hwnd = window.update(cx, |_, window, _| crate::native::hwnd(window))?;
            let hwnd = hwnd.ok_or_else(|| gpui::private::anyhow::anyhow!("the management centre has no native handle"))?;
            Ok(CentreHandle { window, cx: cx.clone(), hwnd })
        });
        ready(opened);
    })
    .detach();
}

/// The colours one frame draws with.
#[derive(Clone, Copy)]
struct Look {
    t: Theme,
    accent: Hsla,
    on_accent: Hsla,
    hover: Hsla,
    raised_hover: Hsla,
}

impl Look {
    fn of(t: Theme) -> Look {
        Look { t, accent: t.selected_background.into(), on_accent: t.selected_text.into(), hover: t.hover, raised_hover: t.raised_hover }
    }
}

fn shared(text: &str) -> SharedString {
    SharedString::from(text.to_string())
}

/// A control the Tab key stops at and a click (or Enter, or Space) acts on.
fn pressable(id: (&'static str, usize), look: &Look, act: impl Fn(&mut App) + 'static) -> Stateful<Div> {
    pressable_at(id, look, move |_, _, cx| act(cx))
}

/// [`pressable`] for what opens where it was pressed: the click says where. From the keyboard, which GPUI makes a click
/// of too, that is the control's lower left corner.
fn pressable_at(id: (&'static str, usize), look: &Look, act: impl Fn(gpui::Point<Pixels>, &Window, &mut App) + 'static) -> Stateful<Div> {
    let accent = look.accent;
    div().id(id).tab_index(0).cursor_pointer().focus_visible(move |s| s.border_color(accent)).on_click(move |event, window, cx| act(event.position(), window, cx))
}

/// [`pressable`] for one of several of which one is selected. The selected one is filled with the accent, on which a
/// border of the accent shows nothing: the keyboard on it shows as a line in its text's colour, inside a ring of the
/// accent around it.
fn option(id: (&'static str, usize), look: &Look, selected: bool, act: impl Fn(&mut App) + 'static) -> Stateful<Div> {
    let (accent, on_accent) = (look.accent, look.on_accent);
    pressable(id, look, act).when(selected, |d| {
        d.focus_visible(move |s| s.border_color(on_accent).shadow(vec![BoxShadow::new(px(0.0), px(0.0), accent).spread_radius(px(2.0))]))
    })
}

/// The keyboard's place for a button: a Tab stop, as every pressable is.
fn button_focus(cx: &mut Context<Centre>) -> FocusHandle {
    cx.focus_handle().tab_index(0).tab_stop(true)
}

/// The keys of the box in the top row that are not text: Enter goes to the page found first, the arrows walk the
/// column, Esc empties the box and, once it is empty, is the window's.
fn search_key(event: &KeyDownEvent, field: &Entity<TextField>, host: &Rc<dyn CentreHost>, cx: &mut App) {
    // A key during a composition is the input method's.
    if field.read(cx).composing() || event.keystroke.modifiers.modified() {
        return;
    }
    match event.keystroke.key.as_str() {
        "enter" => host.event(Event::Enter(SEARCH)),
        "down" => host.event(Event::Step(1)),
        "up" => host.event(Event::Step(-1)),
        "escape" if !field.read(cx).text().is_empty() => {
            field.update(cx, |f, cx| f.set_text("", cx));
            host.event(Event::Search(String::new()));
        }
        _ => return,
    }
    cx.stop_propagation();
}

/// One line of a card: a setting (or a text that stands for one), the buttons that belong to it, and the notes under
/// it. All are places in [`Scene::items`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Line {
    main: Option<usize>,
    buttons: Option<usize>,
    notes: Vec<usize>,
}

/// Laid over a child of what `scroll` scrolls: once it is placed, the least scrolling that brings it whole into sight,
/// or its top when it is too high for that.
fn into_sight(scroll: &ScrollHandle) -> impl IntoElement {
    const ROOM: Pixels = px(8.0);
    let scroll = scroll.clone();
    canvas(
        move |at: Bounds<Pixels>, window, _| {
            let seen = scroll.bounds();
            let up = (seen.bottom() - ROOM - at.bottom()).min(px(0.0));
            let down = (seen.top() + ROOM - at.top() - up).max(px(0.0));
            let by = up + down;
            if by != px(0.0) {
                scroll.set_offset(scroll.offset() + point(px(0.0), by));
                // This frame is placed already.
                window.on_next_frame(|window, _| window.refresh());
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

/// How a page's items lie on it, top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    /// A block's title, on the ground.
    Title(usize),
    /// Settings, each a line of one card.
    Card(Vec<Line>),
    /// Texts and buttons with no setting among them, on the ground.
    Loose(Vec<usize>),
    /// A list, a box of text or a part of the plug-ins' pages, which stands by itself.
    Own(usize),
}

/// What a page is called, before the buttons beside it.
fn page_title(title: &str) -> Div {
    div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().pl(px(2.0)).text_size(px(17.0)).line_height(px(24.0)).font_weight(FontWeight::SEMIBOLD).child(shared(title))
}

/// The parts of a page, each with whether a new block begins at it. The items between two titles, gaps, lists or
/// boxes make one card when a setting is among them, or a text its buttons act on, with what comes before the first of
/// those above the card; nothing an item says is left out but an empty text.
fn parts(items: &[Item]) -> Vec<(bool, Part)> {
    fn flush(run: &mut Vec<usize>, apart: &mut bool, items: &[Item], out: &mut Vec<(bool, Part)>) {
        if run.is_empty() {
            return;
        }
        let mut run = std::mem::take(run);
        let is_text = |at: &usize| matches!(items[*at], Item::Text { .. });
        // A field with no name sets nothing: it is what the page is searched with, and lies on the ground.
        let setting = |at: &usize| match &items[*at] {
            Item::Field { label, .. } => !label.is_empty(),
            item => matches!(item, Item::Switch { .. } | Item::Choice { .. } | Item::Hotkey { .. } | Item::Tokens { .. } | Item::Fact { .. }),
        };
        let acted_on = |i: usize| is_text(&run[i]) && run.get(i + 1).is_some_and(|next| matches!(items[*next], Item::Buttons(_)));
        let Some(first) = (0..run.len()).find(|&i| setting(&run[i]) || acted_on(i)) else {
            out.push((std::mem::take(apart), Part::Loose(run)));
            return;
        };
        // What stands before the card's first setting belongs to none: buttons of the list above, a text about the block.
        let rest = run.split_off(first);
        if !run.is_empty() {
            out.push((std::mem::take(apart), Part::Loose(run)));
        }
        out.push((std::mem::take(apart), Part::Card(lines(&rest, items))));
    }
    let (mut out, mut run, mut apart) = (Vec::new(), Vec::new(), false);
    for (at, item) in items.iter().enumerate() {
        match item {
            Item::Text { text, .. } if text.is_empty() => {}
            Item::Heading(_) => {
                flush(&mut run, &mut apart, items, &mut out);
                out.push((true, Part::Title(at)));
                apart = false;
            }
            Item::Gap => {
                flush(&mut run, &mut apart, items, &mut out);
                apart = true;
            }
            Item::Group(_) => {
                flush(&mut run, &mut apart, items, &mut out);
                // Each has a name or a note of its own, which is to be seen to be its.
                let after = std::mem::take(&mut apart) || !out.is_empty();
                out.push((after, Part::Own(at)));
            }
            Item::List { .. } | Item::Box { .. } | Item::Shelf { .. } | Item::Goods { .. } | Item::Banner(_) | Item::Board(_) | Item::Tales { .. } | Item::Opening(_) | Item::Sets { .. } | Item::Name { .. } | Item::Change(_) | Item::Told { .. } | Item::Steps { .. } | Item::Cells(_) | Item::Hero(_) | Item::Verdict(_) | Item::Usage(_) | Item::Zones(_) | Item::Shots { .. } | Item::About { .. } | Item::Facts { .. } => {
                flush(&mut run, &mut apart, items, &mut out);
                out.push((std::mem::take(&mut apart), Part::Own(at)));
            }
            _ => run.push(at),
        }
    }
    flush(&mut run, &mut apart, items, &mut out);
    out
}

/// The lines of a card made of these items: a setting begins one, and so does a text right before buttons; the
/// buttons right after either are on its line, and the texts after that are its notes.
fn lines(run: &[usize], items: &[Item]) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    for (i, &at) in run.iter().enumerate() {
        let before_buttons = run.get(i + 1).is_some_and(|next| matches!(items[*next], Item::Buttons(_)));
        match (&items[at], out.last_mut()) {
            (Item::Text { .. }, Some(line)) if !before_buttons => line.notes.push(at),
            (Item::Buttons(_), Some(line)) if line.buttons.is_none() && line.notes.is_empty() => line.buttons = Some(at),
            (Item::Buttons(_), _) => out.push(Line { buttons: Some(at), ..Line::default() }),
            _ => out.push(Line { main: Some(at), ..Line::default() }),
        }
    }
    out
}

/// About how wide `label` is drawn at the page's font: a character of an East Asian script fills a square of it, any
/// other about half.
fn about_wide(label: &str) -> f32 {
    label.chars().map(|c| if c.is_ascii() { FONT * 0.56 } else { FONT }).sum()
}

/// Whether a choice's options lie in one capsule on the setting's own line: short ones without colours.
fn in_one_capsule(options: &[Opt]) -> bool {
    options.iter().all(|o| o.swatch.is_none()) && options.iter().map(|o| about_wide(&o.label) + 26.0).sum::<f32>() <= SEGMENTS_WIDE
}

impl Centre {
    pub fn new(host: Rc<dyn CentreHost>, window: &mut Window, cx: &mut Context<Centre>) -> Centre {
        let search = cx.new(|cx| TextField::new("", px(bar::FIELD_FONT), cx).tab_stop());
        let told = host.clone();
        let typed = cx.subscribe(&search, move |_: &mut Centre, field, event: &TextFieldEvent, cx| {
            if matches!(event, TextFieldEvent::Changed) {
                told.event(Event::Search(field.read(cx).committed()));
            }
        });
        let focus = search.focus_handle(cx);
        let told = host.clone();
        let got = cx.on_focus(&focus, window, move |_: &mut Centre, _, _| told.event(Event::Focus(SEARCH)));
        let told = host.clone();
        let lost = cx.on_blur(&focus, window, move |_: &mut Centre, _, _| told.event(Event::Blur(SEARCH)));
        // Another window taking the foreground during a drag: no release of it will reach this one.
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                // What stood still goes on.
                cx.notify();
            } else {
                this.cancel_drag(window, cx);
            }
        });
        // What had the keyboard is gone or off, such as the row that led to another page: without one that has it no key comes
        // to anything, not even Esc or Tab.
        let astray = cx.on_focus_lost(window, |this, window, cx| {
            let to = if this.under_sheet.is_some() { this.sheet_focus.clone() } else { this.nowhere.clone() };
            window.focus(&to, cx);
        });
        Centre {
            host,
            page: u32::MAX,
            fields: HashMap::new(),
            lists: HashMap::new(),
            buttons: HashMap::new(),
            heads: HashMap::new(),
            follow: None,
            focus_given: None,
            scroll: ScrollHandle::new(),
            left: Vec::new(),
            typed: 0,
            ground: cx.focus_handle(),
            nowhere: cx.focus_handle(),
            roster_scroll: ScrollHandle::new(),
            roster_shown: None,
            roster_focus: button_focus(cx),
            roster_open: false,
            sheet_focus: cx.focus_handle(),
            under_sheet: None,
            look_end: None,
            nav_scroll: ScrollHandle::new(),
            nav_shown: Vec::new(),
            reveal: None,
            logo: None,
            icons: Rc::default(),
            search,
            _search_heard: [typed, got, lost],
            rounded: false,
            rows: Default::default(),
            turns: Default::default(),
            covers: Default::default(),
            drag: None,
            backdrop: Backdrop::default(),
            _activation: activation,
            _astray: astray,
        }
    }

    /// GPUI made the drag of row `from` of list `id`: the pointer crossed its threshold. GPUI does so in the bubble
    /// phase of that move, after the capture-phase listeners ran, so the drag goes on record here, the moment it is
    /// made, with the rows as they stand: Esc, or a release before another move, find it on.
    fn drag_begun(&mut self, id: Id, from: usize, rows: Vec<Row>, cx: &mut Context<Self>) {
        self.drag = Some(Dragging { id, from, rows });
        cx.notify();
    }

    /// Where a drag over list `id` of `count` rows would land with the pointer at `at`, by the list's layout as it
    /// was last recorded ([`slot_in`]).
    fn slot_at(&self, id: Id, count: usize, at: Point<Pixels>) -> Option<usize> {
        let (handle, _) = self.lists.get(&id)?;
        slot_in(handle, count, at)
    }

    /// The rows list `id` has in `scene`.
    fn rows_of(scene: &Scene, id: Id) -> Option<&Vec<Row>> {
        scene.lists().find_map(|i| match i {
            Item::List { id: l, rows, .. } if *l == id => Some(rows),
            _ => None,
        })
    }

    /// Row `from` of list `id` let go over the list: the host hears where it lands, by the pointer and the list's
    /// layout as they are now, unless that is where it was, or the rows are no longer those the drag began on.
    fn dropped(&mut self, id: Id, from: usize, window: &Window, cx: &mut Context<Self>) {
        let taken = self.drag.take().filter(|d| d.id == id && d.from == from);
        cx.notify();
        let Some(d) = taken else { return };
        let scene = self.host.scene();
        if Self::rows_of(&scene, id) != Some(&d.rows) {
            return;
        }
        let count = d.rows.len();
        let Some(slot) = self.slot_at(id, count, window.mouse_position()) else { return };
        let to = if slot > from { slot - 1 } else { slot };
        if to != from && to < count {
            let was = d.rows.iter().map(|r| r.first.clone()).collect();
            self.host.event(Event::Dragged { id, from, to, was });
        }
    }

    /// Ends the drag on with nothing dropped: Esc, the rows changing under it, the window going inactive, or the
    /// pointer seen moving with its button up. False when no drag is on.
    fn cancel_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.drag.is_none() {
            return false;
        }
        self.drag = None;
        cx.stop_active_drag(window);
        cx.notify();
        true
    }

    /// The field that has the keyboard holds text its input method has not committed.
    fn composing(&self, window: &Window, cx: &App) -> bool {
        let fields = self.fields.values().map(|slot| &slot.field).chain([&self.search]);
        fields.map(|f| f.read(cx)).any(|f| f.composing() && f.focus_handle(cx).is_focused(window))
    }

    /// Every field of the scene exists and holds what the host last put in it.
    fn sync_fields(&mut self, scene: &Scene, window: &mut Window, cx: &mut Context<Self>) {
        for item in scene.fields() {
            let Item::Field { id, value, epoch, placeholder, limit, .. } = item else { continue };
            let id = *id;
            let masked = scene.groups().any(|g| g.masks(id));
            match self.fields.get_mut(&id) {
                Some(slot) => {
                    slot.field.update(cx, |f, cx| {
                        f.set_placeholder(placeholder, cx);
                        f.set_masked(masked, cx);
                    });
                    if slot.epoch != *epoch {
                        slot.epoch = *epoch;
                        slot.field.update(cx, |f, cx| f.set_text(value, cx));
                    }
                }
                None => {
                    let limit = *limit;
                    let field = cx.new(|cx| {
                        let mut f = TextField::new(shared(placeholder), px(FONT), cx).tab_stop();
                        if let Some(units) = limit {
                            f = f.limit(units as usize);
                        }
                        f.set_text(value, cx);
                        f.set_masked(masked, cx);
                        f
                    });
                    let host = self.host.clone();
                    let typed = cx.subscribe(&field, move |_: &mut Centre, field, event: &TextFieldEvent, cx| match event {
                        TextFieldEvent::Changed => host.event(Event::Typed(id, field.read(cx).committed())),
                        TextFieldEvent::Refused => host.event(Event::Cut(id)),
                        TextFieldEvent::Pasted(_) => {}
                    });
                    let focus = field.focus_handle(cx);
                    let host = self.host.clone();
                    let got = cx.on_focus(&focus, window, move |_: &mut Centre, _, _| host.event(Event::Focus(id)));
                    let host = self.host.clone();
                    let blur = cx.on_blur(&focus, window, move |_: &mut Centre, _, _| host.event(Event::Blur(id)));
                    self.fields.insert(id, FieldSlot { field, epoch: *epoch, _listeners: [typed, got, blur] });
                }
            }
        }
    }

    fn drop_icons(&mut self, window: &mut Window) {
        for icon in self.icons.take().into_values() {
            let _ = window.drop_image(icon.0);
        }
    }

    /// What stands before a list row's text, in a box `side` units wide. A picture drawn is put on record in `drawn`.
    fn row_icon(icon: &RowIcon, side: f32, colour: Hsla, t: &Theme, host: &Rc<dyn CentreHost>, drawn: &RefCell<HashMap<ImageId, Picture>>, scale: f32) -> AnyElement {
        let side_px = (side * scale).round().max(1.0) as u32;
        let glyph = match icon {
            RowIcon::Picture(name) => {
                let Some(picture) = host.icon(name, side_px) else {
                    return div().flex_none().size(px(side)).rounded(px(side * 0.25)).bg(t.blank).into_any_element();
                };
                let picture = picture.drawn_at(side_px);
                drawn.borrow_mut().entry(picture.0.id).or_insert_with(|| picture.clone());
                return img(ImageSource::Render(picture.0)).flex_none().size(px(side)).into_any_element();
            }
            RowIcon::Glyph(glyph) => *glyph,
            RowIcon::Tile(glyph) => return shop::glyph_tile(*glyph, side, t),
        };
        div()
            .flex_none()
            .size(px(side))
            .flex()
            .items_center()
            .justify_center()
            .font_family(GLYPH_FONT)
            .text_size(px((side * 0.65).round()))
            .line_height(px(side))
            .text_color(colour)
            .child(SharedString::from(glyph.to_string()))
            .into_any_element()
    }

    fn logo_for(&mut self, scale: f32) -> Option<Picture> {
        let side = (bar::LOGO * scale).round().max(1.0) as u32;
        if self.logo.as_ref().map(|(s, _)| *s) != Some(side) {
            self.logo = self.host.logo(side).map(|p| (side, p));
        }
        self.logo.as_ref().map(|(_, p)| p.clone())
    }

    /// The input window's row: the logo, what is open with the × that leaves it, the box, and the window's close.
    /// `seen` is how much of what the input window does not have is there: the chip opens and pushes the box along.
    fn top(&mut self, scene: &Scene, look: &Look, seen: f32, scale: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let t = look.t;
        let logo = self.logo_for(scale);
        let (for_logo, for_chip, for_close, for_keys) = (self.host.clone(), self.host.clone(), self.host.clone(), self.host.clone());
        let keys = self.search.clone();
        let first = scene.items.iter().filter_map(Item::wares).find_map(|(id, mut keys)| Some((id, keys.next()?)));
        let first = first.map(|(id, key)| (id, self.heads_of(id, std::iter::once(key), cx)[0].clone()));
        let view = cx.entity();
        bar::row(0.0)
            .child(glass::hairline(&t, bar::MARGIN).bottom_0())
            .children(logo.map(|p| bar::logo(&p, move || for_logo.event(Event::Home))))
            .child(div().flex_none().when(seen < 1.0, |d| d.max_w(px(bar::CHIP_MAX * seen)).overflow_hidden().opacity(seen)).child(if scene.back {
                bar::back_chip(&t, &scene.chip, move || for_chip.event(Event::Leave)).into_any_element()
            } else {
                bar::chip(&t, &scene.chip, false, Some(move || for_chip.event(Event::Leave))).into_any_element()
            }))
            .child(if scene.search.is_empty() {
                div().flex_1()
            } else {
                bar::field(&t, &self.search, 1, None, cx).on_key_down(move |event: &KeyDownEvent, window, cx| match &first {
                    // Down from the box is the first of what it searches.
                    Some((id, (key, first))) if event.keystroke.key == "down" && !event.keystroke.modifiers.modified() && !keys.read(cx).composing() => {
                        window.focus(first, cx);
                        cx.stop_propagation();
                        let follow = Some((*id, key.clone()));
                        view.update(cx, |this, cx| {
                            this.follow = follow;
                            cx.notify();
                        });
                    }
                    _ => search_key(event, &keys, &for_keys, cx),
                })
            })
            .child(
                pressable(("ft-close", 0), look, move |_| for_close.event(Event::Close))
                    .debug_selector(|| "ft-close".into())
                    .when(seen < 1.0, |d| d.opacity(seen))
                    .occlude()
                    .flex_none()
                    .ml(px(bar::GAP))
                    .size(px(CONTROL))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .font_family(GLYPH_FONT)
                    .text_size(px(11.0))
                    .hover(|s| glass::lit(s, &t, look.hover))
                    // ChromeClose.
                    .child("\u{E8BB}"),
            )
    }

    /// What a page of the column lists under its row.
    fn leaves(&self, fold: &Fold, reveal: bool, look: &Look, scale: f32) -> AnyElement {
        let t = look.t;
        let id = fold.id;
        let rows = fold.rows.iter().enumerate().map(|(r, leaf)| {
            let (host, chosen) = (self.host.clone(), fold.selected == Some(r));
            let (first, second): (Hsla, Hsla) = if chosen { (look.on_accent, look.on_accent) } else { (t.text.into(), t.secondary.into()) };
            div()
                .id(("ft-leaf", r))
                .debug_selector(move || format!("ft-leaf-{id}-{r}"))
                .relative()
                .children((chosen && reveal).then(|| into_sight(&self.nav_scroll)))
                .cursor_pointer()
                .on_click(move |_, _, _| host.event(Event::Select(id, r)))
                .h(px(if leaf.note.is_empty() { NAV_ROW } else { NAV_ROW_TWO }))
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .pl(px(LEAF_IN))
                .pr(px(8.0))
                .rounded(px(glass::ROW_RADIUS))
                .border_1()
                .border_color(gpui::transparent_black())
                .when(chosen, |d| d.accented(&t))
                .when(!chosen, |d| d.hover(|s| glass::lit(s, &t, look.hover)))
                .child(match &leaf.picture {
                    Some(_) => shop::tile(leaf.picture.as_ref(), LEAF_ICON, look, scale),
                    // Puzzle, with no tile round it: that is not seen on the accent.
                    None => div().w(px(LEAF_ICON)).flex_none().flex().justify_center().child(Self::glyph("\u{EA86}", 14.0).text_color(second)).into_any_element(),
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(shop::cut(&leaf.name).line_height(px(18.0)).text_color(first))
                        .children((!leaf.note.is_empty()).then(|| shop::cut(&leaf.note).text_size(px(SMALL)).line_height(px(16.0)).text_color(second))),
                )
        });
        let (host, selected, count) = (self.host.clone(), fold.selected, fold.rows.len());
        // One Tab stop: the arrows go from row to row.
        div()
            .id(("ft-leaves", id as usize))
            .debug_selector(move || format!("ft-item-{id}"))
            .tab_index(0)
            .flex_none()
            .rounded(px(glass::ROW_RADIUS))
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(|s| s.border_color(look.accent))
            .on_key_down(move |event: &KeyDownEvent, _, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let to = match (event.keystroke.key.as_str(), selected) {
                    ("home", _) | ("down", None) => 0,
                    ("down", Some(s)) => (s + 1).min(count - 1),
                    ("up", Some(s)) => s.saturating_sub(1),
                    ("end", _) => count - 1,
                    _ => return,
                };
                cx.stop_propagation();
                if selected != Some(to) {
                    host.event(Event::Select(id, to));
                }
            })
            .flex()
            .flex_col()
            .gap(px(2.0))
            .children(rows)
            .into_any_element()
    }

    /// The column of pages.
    fn nav(&mut self, scene: &Scene, look: &Look, scale: f32) -> impl IntoElement {
        let t = look.t;
        // A page newly selected is brought into sight, and so is the selected one when a search or its end leaves other
        // pages around it. Else the column stays where the person scrolled it.
        let shown: Vec<Shown> = scene.nav.iter().flat_map(|g| &g.pages).map(|p| (p.key, p.selected, p.fold.as_ref().map_or(0, |f| if f.open { f.rows.len() } else { 0 }), p.leaf())).collect();
        let reveal = self.nav_shown != shown;
        self.nav_shown = shown;
        let groups = scene.nav.iter().map(|g| {
            let rows = g.pages.iter().flat_map(|p| {
                let (host, key) = (self.host.clone(), p.key);
                // With the one it shows marked under it, the page's own row is not.
                let marked = p.selected && p.leaf().is_none();
                let (first, second): (Hsla, Hsla) = if marked { (look.on_accent, look.on_accent) } else { (t.text.into(), t.secondary.into()) };
                let row = option(("ft-nav", key as usize), look, marked, move |_| host.event(Event::Page(key)))
                    .debug_selector(move || format!("ft-nav-{key}"))
                    .relative()
                    .children((marked && reveal).then(|| into_sight(&self.nav_scroll)))
                    .h(px(if p.note.is_empty() { NAV_ROW } else { NAV_ROW_TWO }))
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(10.0))
                    .rounded(px(glass::ROW_RADIUS))
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .when(marked, |d| d.accented(&t))
                    .when(!marked, |d| d.hover(|s| glass::lit(s, &t, look.hover)))
                    .child(div().flex_none().font_family(GLYPH_FONT).text_size(px(16.0)).line_height(px(20.0)).text_color(second).child(SharedString::from(p.glyph.to_string())))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_nowrap()
                            .child(div().overflow_hidden().text_ellipsis().line_height(px(18.0)).text_color(first).child(shared(&p.label)))
                            .children((!p.note.is_empty()).then(|| div().overflow_hidden().text_ellipsis().text_size(px(SMALL)).line_height(px(16.0)).text_color(second).child(shared(&p.note)))),
                    )
                    .children((p.count > 0).then(|| div().flex_none().text_size(px(SMALL)).line_height(px(16.0)).text_color(if marked { look.on_accent } else { t.accent.0 }).child(shared(&p.count.to_string()))))
                    // ChevronUp and ChevronDown.
                    .children(p.fold.as_ref().map(|f| Self::glyph(if f.open { "\u{E70E}" } else { "\u{E70D}" }, 10.0).text_color(second)));
                let leaves = p.fold.as_ref().filter(|f| f.open && !f.rows.is_empty()).map(|f| self.leaves(f, reveal, look, scale));
                std::iter::once(row.into_any_element()).chain(leaves)
            });
            let name = (!g.name.is_empty()).then(|| div().h(px(NAV_NAME)).flex_none().flex().items_end().pb(px(4.0)).px(px(10.0)).text_size(px(SMALL)).line_height(px(16.0)).text_color(t.secondary).child(shared(&g.name)));
            div().flex_none().flex().flex_col().gap(px(2.0)).children(name).children(rows)
        });
        let nothing = scene.nav.iter().all(|g| g.pages.is_empty()).then(|| div().p(px(10.0)).text_color(t.secondary).child(NOTHING_FOUND.s()));
        let host = self.host.clone();
        let home = scene.home.as_ref().map(|name| {
            div().flex_none().p(px(8.0)).pb(px(0.0)).child(
                Self::place(pressable(("ft-home", 0), look, move |_| host.event(Event::Home)), false, look)
                    .debug_selector(|| "ft-home".into())
                    .h(px(NAV_ROW))
                    .gap(px(10.0))
                    .px(px(10.0))
                    // Back.
                    .child(Self::glyph("\u{E72B}", 16.0).text_color(t.secondary))
                    .child(shared(name)),
            )
        });
        let pages = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .id("ft-nav-column")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.nav_scroll)
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .p(px(8.0))
                    .pt(px(4.0))
                    .children(groups)
                    .children(nothing),
            )
            .child(listing::bar_of_scroll(self.nav_scroll.clone(), &t));
        div()
            .relative()
            .w(px(NAV))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .children(home)
            .child(pages)
            .child(self.foot(scene, look))
            .child(div().absolute().top_0().bottom_0().right_0().w(px(1.0)).bg(t.line))
    }

    /// A place to go to in the column's frame: a row's shape, filled when it is where the person is.
    fn place(d: Stateful<Div>, here: bool, look: &Look) -> Stateful<Div> {
        let t = look.t;
        d.flex()
            .items_center()
            .rounded(px(glass::ROW_RADIUS))
            .border_1()
            .border_color(gpui::transparent_black())
            .when(here, |d| d.accented(&t).text_color(look.on_accent))
            .when(!here, |d| d.text_color(t.text).hover(|s| glass::lit(s, &t, look.hover)))
    }

    fn glyph(glyph: &'static str, size: f32) -> Div {
        div().flex_none().font_family(GLYPH_FONT).text_size(px(size)).line_height(px(20.0)).child(glyph)
    }

    /// The foot of the column, which no scrolling moves: the person, and the gear beside them.
    fn foot(&self, scene: &Scene, look: &Look) -> impl IntoElement {
        let t = look.t;
        let (for_person, for_gear) = (self.host.clone(), self.host.clone());
        let Person { name, note, picture, selected } = &scene.person;
        let line = |text: &str| div().overflow_hidden().text_ellipsis().whitespace_nowrap().child(shared(text));
        let face = div()
            .size(px(FACE))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(if *selected { look.on_accent } else { t.edge })
            .child(match picture {
                Some(p) => gpui::img(p.0.clone()).size_full().rounded_full().object_fit(gpui::ObjectFit::Cover).into_any_element(),
                // Contact.
                None => Self::glyph("\u{E77B}", 14.0).into_any_element(),
            });
        let person = Self::place(option(("ft-person", 0), look, *selected, move |_| for_person.event(Event::Account)), *selected, look)
            .debug_selector(|| "ft-person".into())
            .flex_1()
            .min_w_0()
            .h(px(PERSON))
            .gap(px(8.0))
            .px(px(7.0))
            .child(face)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(line(name).text_size(px(13.0)).line_height(px(17.0)))
                    .child(line(note).text_size(px(SMALL)).line_height(px(15.0)).when(!*selected, |d| d.text_color(t.secondary))),
            );
        let gear = Self::place(option(("ft-gear", 0), look, scene.in_settings, move |_| for_gear.event(Event::Settings)), scene.in_settings, look)
            .debug_selector(|| "ft-gear".into())
            .flex_none()
            .size(px(GEAR))
            .justify_center()
            // Setting.
            .child(Self::glyph("\u{E713}", 16.0));
        div()
            .relative()
            .flex_none()
            .h(px(FOOT))
            .w_full()
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(8.0))
            .child(glass::hairline(&t, 12.0).top_0())
            .child(person)
            .child(gear)
    }

    /// The shape of a control: on the ground a piece of glass of its own; on a card, which is one already, an outline.
    fn shape<S: Styled + gpui::prelude::FluentBuilder>(shape: S, on_card: bool, t: &Theme) -> S {
        if on_card {
            shape.border_1().border_color(t.edge)
        } else {
            shape.raised(t)
        }
    }

    /// A text of the page: a note is smaller than what it is a note to.
    fn text(item: &Item, look: &Look) -> Option<AnyElement> {
        let Item::Text { text, tone } = item else { return None };
        let t = look.t;
        let made = div().w_full();
        let made = match tone {
            Tone::Text => made.text_color(t.text),
            Tone::Secondary => made.text_size(px(NOTE)).line_height(px(NOTE_LINE)).text_color(t.secondary),
            Tone::Warning => made.text_size(px(NOTE)).line_height(px(NOTE_LINE)).text_color(t.warning),
        };
        Some(made.child(shared(text)).into_any_element())
    }

    /// The look of the button a page is there for.
    fn strong(d: Stateful<Div>, look: &Look) -> Stateful<Div> {
        let on_accent = look.on_accent;
        d.accented(&look.t).text_color(on_accent).hover(move |s| s.border_color(on_accent.opacity(0.6)))
    }

    /// The buttons of one item.
    fn buttons(&mut self, item: &Item, on_card: bool, look: &Look, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Item::Buttons(buttons) = item else { return Vec::new() };
        self.buttons_as(buttons, if on_card { Kind::Card } else { Kind::Ground }, look, window, cx)
    }

    fn buttons_as(&mut self, buttons: &[Button], kind: Kind, look: &Look, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = look.t;
        // On something opaque an outline is all the shape a button needs.
        let on_card = matches!(kind, Kind::Card | Kind::Sheet);
        let mut made = Vec::with_capacity(buttons.len());
        for b in buttons {
            let host = self.host.clone();
            let id = b.id;
            if let Some(sign) = b.sign {
                let side = if kind == Kind::Large { 32.0 } else { CONTROL };
                let d = sign::button(("ft-button", id as usize), (sign, self.tells(&b.label)), side, (b.strong, b.enabled), look, move |_| host.event(Event::Click(id))).debug_selector(move || format!("ft-item-{id}"));
                made.push(if b.enabled {
                    let focus = self.buttons.entry(id).or_insert_with(|| button_focus(cx)).clone();
                    d.track_focus(&focus).relative().children((self.reveal == Some(id)).then(|| into_sight(&self.scroll))).into_any_element()
                } else {
                    d.into_any_element()
                });
                continue;
            }
            let base = |d: Stateful<Div>| {
                let d = d.debug_selector(move || format!("ft-item-{id}")).flex_none().flex().items_center().justify_center().rounded_full().whitespace_nowrap();
                match kind {
                    Kind::Card | Kind::Small => d.h(px(CARD_BUTTON)).px(px(11.0)).text_size(px(NOTE)).line_height(px(NOTE_LINE)),
                    Kind::Ground => d.h(px(CONTROL)).px(px(14.0)),
                    Kind::Large => d.h(px(30.0)).px(px(20.0)),
                    Kind::Sheet => d.h(px(CONTROL)).px(px(16.0)),
                }
            };
            made.push(if b.enabled {
                // Its own focus handle, a Tab stop as every pressable is: the host can name the button.
                let focus = self.buttons.entry(id).or_insert_with(|| button_focus(cx)).clone();
                // The button the host gave the keyboard to shows it, however the keyboard got there: Enter presses it.
                let named = self.focus_given.is_some_and(|(given, _)| given == id) && focus.is_focused(window);
                let made = base(option(("ft-button", id as usize), look, b.strong, move |_| host.event(Event::Click(id)))).track_focus(&focus).relative().children((self.reveal == Some(id)).then(|| into_sight(&self.scroll)));
                if b.strong {
                    Self::strong(made, look).child(shared(&b.label)).into_any_element()
                } else {
                    Self::shape(made, on_card, &t)
                    .when(named, |d| d.border_color(look.accent))
                    .text_color(t.text)
                    .hover(|s| glass::lit(s, &t, if on_card { look.hover } else { look.raised_hover }))
                    .child(shared(&b.label))
                    .into_any_element()
                }
            } else {
                base(div().id(("ft-button", id as usize))).border_1().border_color(t.line).text_color(t.disabled).child(shared(&b.label)).into_any_element()
            });
        }
        made
    }

    /// A switch's track with its knob.
    fn track(on: bool, look: &Look) -> Div {
        Self::track_at(on, f32::from(u8::from(on)), look)
    }

    /// The same with the knob on its way, from 0 (off) to 1.
    fn track_at(on: bool, at: f32, look: &Look) -> Div {
        let t = look.t;
        // On, the pair of a selected row, which reads in every accent. Off, an empty track: under high contrast an
        // outline alone, in the system's colours.
        let bead = if on { look.on_accent } else if t.high_contrast { t.text.into() } else { gpui::white() };
        let knob = div().size(px(16.0)).ml(px(18.0 * at)).rounded_full().bg(bead).shadow(vec![BoxShadow::new(px(0.0), px(1.0), t.shadow).blur_radius(px(2.0))]);
        div()
            .w(px(40.0))
            .h(px(22.0))
            .flex_none()
            .flex()
            .items_center()
            .px(px(2.0))
            .rounded_full()
            .border_1()
            .border_color(t.edge)
            .when(!on && !t.high_contrast, |d| d.bg(t.blank))
            .when(on, |d| d.accented(&t))
            .child(knob)
    }

    /// The options of a choice, on a card.
    fn options(&self, id: Id, options: &[Opt], selected: Option<usize>, enabled: bool, together: bool, look: &Look) -> AnyElement {
        let t = look.t;
        let pills = options.iter().enumerate().map(|(i, o)| {
            let host = self.host.clone();
            let chosen = selected == Some(i);
            let named = ("ft-choice", (id as usize) << 8 | i);
            if enabled { option(named, look, chosen, move |_| host.event(Event::Choose(id, i))) } else { div().id(named).opacity(0.5) }
                .debug_selector(move || format!("ft-option-{id}-{i}"))
                .h(px(if together { CONTROL - 6.0 } else { CONTROL }))
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .px(px(12.0))
                .rounded_full()
                .whitespace_nowrap()
                .border_1()
                .border_color(if together { gpui::transparent_black() } else { t.edge })
                .when(chosen, |d| d.accented(&t).text_color(look.on_accent))
                .when(!chosen, |d| d.text_color(t.text).when(enabled, |d| d.hover(|s| glass::lit(s, &t, look.hover))))
                .children(o.swatch.map(|(r, g, b)| {
                    // The chosen one lies on a pill of its own colour: a ring with a dot in it.
                    div()
                        .size(px(12.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .border_1()
                        .border_color(if chosen { look.on_accent } else { t.edge })
                        .bg(gpui::rgb(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)))
                        .when(chosen, |d| d.child(div().size(px(6.0)).rounded_full().bg(look.on_accent)))
                }))
                .child(shared(&o.label))
        });
        if together {
            div().flex_none().flex().flex_row().items_center().gap(px(2.0)).p(px(2.0)).rounded_full().border_1().border_color(t.edge).children(pills).into_any_element()
        } else {
            div().flex().flex_row().flex_wrap().gap(px(6.0)).children(pills).into_any_element()
        }
    }

    /// The box of a text field.
    fn field_box(&self, id: Id, wide: bool, on_card: bool, look: &Look, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let t = look.t;
        let field = self.fields.get(&id)?.field.clone();
        let focused = field.focus_handle(cx).is_focused(window);
        let (host, keys) = (self.host.clone(), field.clone());
        Some(
            div()
                .debug_selector(move || format!("ft-item-{id}"))
                .h(px(CONTROL))
                .flex()
                .items_center()
                .px(px(8.0))
                .rounded(px(FIELD_RADIUS))
                .map(|d| Self::shape(d, on_card, &t))
                .when(focused, |d| d.border_color(look.accent))
                .text_size(px(FONT))
                .line_height(px(20.0))
                .when(wide, |d| d.w_full())
                .when(!wide, |d| d.w(px(FIELD_WIDTH)).flex_none())
                .on_key_down(move |event: &KeyDownEvent, _, cx| {
                    // A key during a composition is the input method's.
                    if keys.read(cx).composing() || event.keystroke.modifiers.modified() {
                        return;
                    }
                    match event.keystroke.key.as_str() {
                        "enter" => host.event(Event::Enter(id)),
                        "escape" => host.event(Event::Escape(id)),
                        _ => return,
                    }
                    cx.stop_propagation();
                })
                .child(TextField::element(&field, t.field(), cx)),
        )
    }

    /// One line of a card: what is set on the left, how on the right, the notes under both. What takes the card's
    /// whole width (a long field, options that wrap) lies under its name.
    fn line(&mut self, line: &Line, scene: &Rc<Scene>, look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let items = &scene.items;
        let buttons = line.buttons.map(|at| self.buttons(&items[at], true, look, window, cx)).unwrap_or_default();
        let name = |label: &str| div().flex_1().min_w(px(96.0)).text_color(t.text).child(shared(label));
        let flat = |d: Div| d.w_full().flex().flex_row().flex_wrap().items_center().justify_end().gap(px(8.0)).min_h(px(CONTROL));
        let main = line.main.map(|at| &items[at]);
        let first: Option<AnyElement> = match main {
            None => (!buttons.is_empty()).then(|| flat(div()).justify_start().children(buttons).into_any_element()),
            Some(Item::Switch { id, label, on, enabled }) => {
                let (host, id, on, enabled) = (self.host.clone(), *id, *on, *enabled);
                let switch = |d: Stateful<Div>| d.debug_selector(move || format!("ft-item-{id}")).border_1().border_color(gpui::transparent_black());
                let named = ("ft-switch", id as usize);
                let base = if enabled { pressable(named, look, move |_| host.event(Event::Click(id))) } else { div().id(named) };
                let track = Self::track(on, look).when(!enabled, |d| d.opacity(0.5));
                Some(if buttons.is_empty() {
                    // The whole line switches. Room for the keyboard's border around it, outside the card's text edge.
                    switch(base)
                        .mx(px(-7.0))
                        .px(px(6.0))
                        .min_h(px(CONTROL))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
                        .rounded(px(glass::ROW_RADIUS))
                        .when(enabled, |d| d.hover(|s| glass::lit(s, &t, look.hover)))
                        .child(name(label).when(!enabled, |d| d.text_color(t.disabled)))
                        .child(track)
                        .into_any_element()
                } else {
                    let track = switch(base).p(px(2.0)).mr(px(-3.0)).rounded_full().child(track);
                    flat(div()).child(name(label)).children(buttons).child(track).into_any_element()
                })
            }
            Some(Item::Choice { id, label, options, selected, enabled }) => {
                let together = in_one_capsule(options);
                let made = self.options(*id, options, *selected, *enabled, together, look);
                let name = |label: &str| name(label).when(!enabled, |d| d.text_color(t.disabled));
                Some(if together {
                    flat(div()).when(!label.is_empty(), |d| d.child(name(label))).when(label.is_empty(), |d| d.justify_start()).children(buttons).child(made).into_any_element()
                } else {
                    let head = (!label.is_empty() || !buttons.is_empty()).then(|| flat(div()).child(name(label)).children(buttons));
                    div().flex().flex_col().gap(px(6.0)).children(head).child(made).into_any_element()
                })
            }
            Some(Item::Field { id, label, hint, wide, .. }) => self.field_box(*id, *wide, true, look, window, cx).map(|boxed| {
                let short = about_wide(hint) <= HINT_WIDE;
                let hint = (!hint.is_empty()).then(|| div().flex_none().text_size(px(NOTE)).line_height(px(NOTE_LINE)).text_color(t.secondary).child(shared(hint)));
                if *wide {
                    let below = (!buttons.is_empty()).then(|| flat(div()).children(buttons));
                    let named = (!label.is_empty()).then(|| div().text_color(t.text).child(shared(label)));
                    div().flex().flex_col().gap(px(6.0)).children(named).child(boxed).children(hint).children(below).into_any_element()
                } else {
                    // A short hint stands before the box; a long one would push the box off the line, and lies under it.
                    let (beside, under) = if short { (hint, None) } else { (None, hint) };
                    let first = flat(div()).when(!label.is_empty(), |d| d.child(name(label))).when(label.is_empty(), |d| d.justify_start()).children(beside).children(buttons).child(boxed);
                    div().flex().flex_col().gap(px(4.0)).child(first).children(under).into_any_element()
                }
            }),
            Some(Item::Hotkey { id, label, text, recording }) => {
                let (host, id) = (self.host.clone(), *id);
                let keys = pressable(("ft-hotkey", id as usize), look, move |_| host.event(Event::Click(id)))
                    .debug_selector(move || format!("ft-item-{id}"))
                    .w(px(FIELD_WIDTH))
                    .h(px(CONTROL))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(8.0))
                    .rounded(px(FIELD_RADIUS))
                    .border_1()
                    .border_color(if *recording { look.accent } else { t.edge })
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .when(*recording, |d| d.text_color(t.secondary))
                    .when(!*recording, |d| d.text_color(t.text).hover(|s| glass::lit(s, &t, look.hover)))
                    .child(shared(text));
                Some(flat(div()).child(name(label)).children(buttons).child(keys).into_any_element())
            }
            Some(Item::Tokens { id, label, tokens, entering, button }) => {
                let mut made = self.tokens(*id, tokens, entering.as_ref(), look, window, cx);
                made.extend(self.buttons_as(button.as_slice(), Kind::Card, look, window, cx));
                Some(flat(div()).child(name(label)).child(div().max_w_full().flex().flex_row().flex_wrap().items_center().justify_end().gap(px(6.0)).children(made)).into_any_element())
            }
            Some(Item::Fact { label, text }) => {
                Some(div().flex().flex_col().gap(px(2.0)).child(shared(label)).child(div().w_full().text_size(px(NOTE)).line_height(px(NOTE_LINE)).text_color(t.secondary).child(shared(text))).into_any_element())
            }
            // A text its buttons act on.
            Some(text) => Some(flat(div()).child(div().flex_1().min_w(px(180.0)).children(Self::text(text, look))).children(buttons).into_any_element()),
        };
        let notes = line.notes.iter().filter_map(|at| Self::text(&items[*at], look));
        div().w_full().flex().flex_col().gap(px(4.0)).px(px(CARD_PAD)).py(px(CARD_ROW_PAD)).children(first).children(notes).into_any_element()
    }

    /// A list with its own scrolling: a card of its own, or a part of one. One that is `off` still scrolls.
    fn list(&mut self, item: &Item, (on_card, off): (bool, bool), scene: &Rc<Scene>, look: &Look, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Item::List { id, rows, selected, visible, two_lines, empty, sortable } = item else { return None };
        let t = look.t;
        let host = self.host.clone();
        let (id, selected, two_lines, sortable) = (*id, *selected, *two_lines, *sortable && !off);
        let row_height = if two_lines { ROW_TWO } else { ROW };
        let shown = if rows.is_empty() { (*visible).min(EMPTY_ROWS) } else { *visible };
        let height = row_height * f32::from(shown.max(1)) + 2.0;
        let frame = |d: Stateful<Div>| d.debug_selector(move || format!("ft-item-{id}")).w_full().h(px(height)).flex_none().overflow_hidden().when(!on_card, |d| d.rounded(px(glass::CARD_RADIUS)).raised(&t));
        if rows.is_empty() {
            return Some(
                frame(div().id(("ft-list-empty", id as usize)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(t.secondary)
                    .child(shared(empty))
                    .into_any_element(),
            );
        }
        let count = rows.len();
        let (handle, shown) = self.lists.entry(id).or_insert_with(|| (UniformListScrollHandle::new(), None));
        // A selection that moved comes into view; one that stayed leaves the list where the person scrolled it.
        if *shown != selected {
            *shown = selected;
            if let Some(row) = selected {
                handle.scroll_to_item(row, ScrollStrategy::Nearest);
            }
        }
        let handle = handle.clone();
        let (for_rows, for_keys, for_icons) = (scene.clone(), host.clone(), host.clone());
        let look = *look;
        // The drag of this list, if one is on: the row it took. The slot it would land in is read as the rows
        // are laid out, when the list's place in this frame is known (the page may have scrolled with the
        // same wheel that scrolled the list), with the pointer where it is.
        let taken_row = self.drag.as_ref().filter(|d| d.id == id).map(|d| d.from);
        let view = cx.entity();
        let for_drop = view.clone();
        let for_slot = handle.clone();
        let drawn = self.icons.clone();
        let icon_side = if two_lines { ICON_TWO } else { ICON };
        let list = uniform_list(("ft-list-rows", id as usize), count, move |range, window, _| {
            let Some(rows) = Self::rows_of(&for_rows, id) else { return Vec::new() };
            let dragging = taken_row.map(|from| (from, slot_in(&for_slot, count, window.mouse_position())));
            range
                .filter_map(|r| {
                    let row = rows.get(r)?;
                    let host = host.clone();
                    let chosen = selected == Some(r);
                    let (first, second) = if chosen { (look.on_accent, look.on_accent) } else { (look.t.text.into(), look.t.secondary.into()) };
                    let line = |text: &str, colour: Hsla, size: f32| {
                        div().text_size(px(size)).text_color(colour).whitespace_nowrap().overflow_hidden().text_ellipsis().child(shared(text))
                    };
                    // Where the dragged row would land: a line along this row's top edge, or along the last
                    // row's bottom edge for the slot after it, in colours that show on the selected row too.
                    let marker = |top: bool| {
                        let (core, edge) = marker_colours(&look.t);
                        div().absolute().left_0().right_0().h(px(4.0)).border_y_1().border_color(edge).bg(core).when(top, |d| d.top_0()).when(!top, |d| d.bottom_0())
                    };
                    let lands_above = dragging.is_some_and(|(_, slot)| slot == Some(r));
                    let lands_below = r + 1 == count && dragging.is_some_and(|(_, slot)| slot == Some(count));
                    let taken = dragging.is_some_and(|(from, _)| from == r);
                    let (view, scene) = (view.clone(), for_rows.clone());
                    Some(
                        div()
                            .id(("ft-list-row", r))
                            .relative()
                            .w_full()
                            .h(px(row_height))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .px(px(14.0))
                            .rounded(px(glass::ROW_RADIUS))
                            .when(chosen, |d| d.child(glass::row_mark(&look.t)))
                            .when(!chosen && !taken && !off, |d| d.hover(|s| glass::lit(s, &look.t, look.hover)))
                            .when(taken, |d| glass::lit(d, &look.t, look.hover))
                            .when(!off, |d| d.cursor_pointer().on_click(move |_, _, _| host.event(Event::Select(id, r))))
                            .when(sortable, |d| {
                                // The picture that follows the pointer is made the moment GPUI makes the
                                // drag (the move past its threshold, in the bubble phase): the window puts
                                // the drag on record there, with the rows as they stand.
                                d.on_drag(DragRow { id, from: r, text: shared(&row.first) }, move |d, _, _, cx| {
                                    let rows = Centre::rows_of(&scene, id).cloned().unwrap_or_default();
                                    let (id, from) = (d.id, d.from);
                                    view.update(cx, |this, cx| this.drag_begun(id, from, rows, cx));
                                    cx.new(|_| Ghost { text: d.text.clone(), look })
                                })
                            })
                            .when(lands_above, |d| d.child(marker(true)))
                            .when(lands_below, |d| d.child(marker(false)))
                            .children(row.icon.as_ref().map(|icon| {
                                let made = Self::row_icon(icon, icon_side, second, &look.t, &for_icons, &drawn, window.scale_factor());
                                div().flex_none().debug_selector(move || format!("ft-list-icon-{id}-{r}")).child(made)
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .justify_center()
                                    .child(line(&row.first, first, FONT))
                                    .children((two_lines && !row.second.is_empty()).then(|| line(&row.second, second, SMALL))),
                            )
                            .children((!row.mark.is_empty()).then(|| div().flex_none().text_size(px(SMALL)).text_color(second).child(shared(&row.mark)))),
                    )
                })
                .collect()
        })
        .track_scroll(&handle)
        .size_full();
        let scrolled = handle.0.borrow().base_handle.clone();
        Some(
        frame(if off { div().id(("ft-list", id as usize)).opacity(0.5) } else { pressable(("ft-list", id as usize), &look, |_| {}) })
                .cursor_default()
                .when(sortable, |d| {
                    // The list takes the drop of its own row, where the pointer is then; outside the list no
                    // element takes it, so letting go there drops nothing.
                    d.can_drop(move |value, _, _| value.downcast_ref::<DragRow>().is_some_and(|d| d.id == id)).on_drop::<DragRow>(move |d, window, cx| {
                        let from = d.from;
                        for_drop.update(cx, |this, cx| this.dropped(id, from, window, cx));
                    })
                })
                .on_key_down(move |event: &KeyDownEvent, _, cx| {
                    let to = match (event.keystroke.key.as_str(), selected) {
                        _ if off => return,
                        ("down", None) | ("home", _) => 0,
                        ("down", Some(s)) => (s + 1).min(count - 1),
                        ("up", Some(s)) => s.saturating_sub(1),
                        ("end", _) => count - 1,
                        _ => return,
                    };
                    cx.stop_propagation();
                    if selected != Some(to) {
                        for_keys.event(Event::Select(id, to));
                    }
                })
                .child(list)
                .child(listing::bar_of_scroll(scrolled, &t))
                .into_any_element(),
        )
    }

    /// A list or a box of text: a card of its own.
    fn own(&mut self, at: usize, scene: &Rc<Scene>, look: &Look, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = look.t;
        let made = match &scene.items[at] {
            Item::List { .. } => return self.list(&scene.items[at], (false, false), scene, look, cx),
            Item::Box { text, rows } => div()
                .id(("ft-box", at))
                .w_full()
                .h(px(LINE * f32::from((*rows).max(1)) + 14.0))
                .flex_none()
                .p(px(6.0))
                .rounded(px(FIELD_RADIUS))
                .raised(&t)
                .overflow_y_scroll()
                .text_size(px(SMALL))
                .line_height(px(18.0))
                .text_color(t.secondary)
                .child(shared(text))
                .into_any_element(),
            _ => return None,
        };
        Some(made)
    }

    fn part(&mut self, part: &Part, scene: &Rc<Scene>, look: &Look, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = look.t;
        match part {
            Part::Title(at) => {
                let Item::Heading(text) = &scene.items[*at] else { return None };
                Some(div().px(px(2.0)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(shared(text)).into_any_element())
            }
            Part::Card(lines) => {
                let made: Vec<AnyElement> = lines
                    .iter()
                    .enumerate()
                    .map(|(i, l)| div().relative().w_full().when(i > 0, |d| d.child(glass::hairline(&t, CARD_PAD).top_0())).child(self.line(l, scene, look, window, cx)).into_any_element())
                    .collect();
                Some(div().w_full().flex().flex_col().py(px(4.0)).rounded(px(glass::CARD_RADIUS)).raised(&t).children(made).into_any_element())
            }
            Part::Loose(run) => {
                let mut run = run.iter().peekable();
                let made: Vec<AnyElement> = std::iter::from_fn(|| run.next().map(|at| (at, run.next_if(|next| matches!((&scene.items[*at], &scene.items[**next]), (Item::Field { .. }, Item::Buttons(_)))))))
                    .filter_map(|(at, beside)| match &scene.items[*at] {
                        Item::Field { id, .. } => {
                            let buttons = beside.map(|at| self.buttons(&scene.items[*at], false, look, window, cx)).unwrap_or_default();
                            let boxed = self.field_box(*id, true, false, look, window, cx)?;
                            Some(div().w_full().flex().flex_row().items_center().gap(px(8.0)).child(div().flex_1().min_w_0().child(boxed)).children(buttons).into_any_element())
                        }
                        item @ Item::Buttons(_) => Some(div().flex().flex_row().flex_wrap().gap(px(8.0)).children(self.buttons(item, false, look, window, cx)).into_any_element()),
                        text => Self::text(text, look),
                    })
                    .collect();
                Some(div().w_full().flex().flex_col().gap(px(6.0)).px(px(2.0)).children(made).into_any_element())
            }
            Part::Own(at) => match &scene.items[*at] {
                Item::Shelf { id, rows, empty } => Some(self.shelf(*id, rows, empty, look, window, cx)),
                Item::Goods { id, shelves, empty } => Some(self.goods(*id, shelves, empty, look, window, cx)),
                Item::Banner(banner) => Some(self.banner(banner, look, window, cx)),
                Item::Board(board) => Some(self.board(board, look, window, cx)),
                Item::Tales { id, title, tales } => Some(self.tales(*id, title, tales, look, window, cx)),
                Item::Opening(tale) => Some(self.opening(tale, look, window)),
                Item::Sets { id, sets } => Some(self.sets(*id, sets, look, window, cx)),
                Item::Name { title, note } => Some(Self::page_name(title, note, look)),
                Item::Change(change) => Some(self.change(change, look, window)),
                Item::Told { title, told } => Some(self.told(title, told, look, window, cx)),
                Item::Steps { title, steps } => Some(self.steps(title, steps, look, window, cx)),
                Item::Cells(cells) => Some(self.cells(cells, look, window)),
                Item::Group(group) => Some(self.group(group, scene, look, window, cx)),
                Item::Hero(hero) => Some(self.hero(hero, look, window, cx)),
                Item::Verdict(v) => Some(self.verdict(v, look)),
                Item::Usage(u) => Some(self.usage(u, look, window, cx)),
                Item::Zones(z) => Some(self.zones(z, look)),
                Item::Shots { id, shots } => Some(self.shots(*id, shots, look, window.scale_factor())),
                Item::About { title, blocks } => Some(self.about(title, blocks, look, window, cx)),
                Item::Facts { title, facts } => Some(self.facts(title, facts, look, cx)),
                _ => self.own(*at, scene, look, cx),
            },
        }
    }
}

impl Centre {
    /// The page of `scene` is another than the one shown: how that one is left is kept, and one shown before comes back as
    /// it was left.
    fn turn_to(&mut self, scene: &Scene, window: &mut Window, cx: &mut Context<Self>) {
        let on_box = self.search.focus_handle(cx).is_focused(window);
        let on_row = || self.heads.iter().find_map(|(id, heads)| heads.iter().find(|(_, f)| f.is_focused(window)).map(|(key, _)| Place::Row(*id, key.clone())));
        let keyboard = if on_box { Some(Place::Box) } else { on_row() };
        self.left.retain(|l| l.page != self.page);
        self.left.push(Left { page: self.page, offset: self.scroll.offset(), keyboard });
        if self.left.len() > MAX_LEFT {
            self.left.remove(0);
        }
        self.page = scene.page;
        self.scroll = ScrollHandle::new();
        self.roster_scroll = ScrollHandle::new();
        self.roster_shown = None;
        self.roster_open = false;
        self.heads.clear();
        let was = self.left.iter().position(|l| l.page == scene.page).map(|at| self.left.remove(at));
        let on_ground = self.ground.is_focused(window);
        let keyboard = was.and_then(|was| {
            self.scroll.set_offset(was.offset);
            was.keyboard
        });
        match keyboard {
            _ if scene.search.is_empty() => window.focus(&self.ground, cx),
            // The rows may be others by now: with that one gone the keyboard is the box's.
            Some(Place::Row(id, key)) if scene.has_ware(id, &key) => {
                let head = self.heads_of(id, std::iter::once(key.as_str()), cx)[0].1.clone();
                window.focus(&head, cx);
            }
            Some(_) => window.focus(&self.search.focus_handle(cx), cx),
            None if on_ground => window.focus(&self.search.focus_handle(cx), cx),
            None => {}
        }
    }

    /// What stands under the page and does not scroll with it: the buttons beside the texts.
    fn page_foot(&mut self, items: &[Item], look: &Look, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if items.is_empty() {
            return None;
        }
        let texts: Vec<AnyElement> = items.iter().filter_map(|item| Self::text(item, look)).collect();
        let buttons: Vec<AnyElement> = items.iter().flat_map(|item| self.buttons(item, false, look, window, cx)).collect();
        let texts = (!texts.is_empty()).then(|| div().min_w_0().flex_1().flex().flex_col().gap(px(2.0)).children(texts));
        Some(
            div()
                .relative()
                .flex_none()
                .w_full()
                .px(px(PAGE_PAD))
                .py(px(12.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .gap(px(14.0))
                .child(glass::hairline(&look.t, PAGE_PAD).top_0())
                .children(texts)
                .child(div().flex_none().flex().flex_row().justify_end().gap(px(14.0)).children(buttons))
                .into_any_element(),
        )
    }
}

impl Render for Centre {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = Look::of(Theme::of(cx));
        let t = look.t;
        self.backdrop.follow(&t, window);
        self.host.drawn();
        let scene = self.host.scene();
        // A drag that ended with nothing dropped (let go outside the list, or GPUI ended it) is over; so is one whose
        // rows are no longer those it began on (the host refreshed the list: a drop would move another row).
        if self.drag.is_some() && !cx.has_active_drag() {
            self.drag = None;
        }
        if self.drag.as_ref().is_some_and(|d| Self::rows_of(&scene, d.id) != Some(&d.rows)) {
            self.cancel_drag(window, cx);
        }
        if scene.page != self.page {
            // Another page: its fields are made new, and it starts at its top.
            self.fields.clear();
            self.lists.clear();
            self.buttons.clear();
            self.rows.page_turned();
            self.turns.page_turned();
            self.covers.page_turned();
            self.follow = None;
            self.turn_to(&scene, window, cx);
        }
        self.fields.retain(|id, _| scene.fields().any(|i| matches!(i, Item::Field { id: shown, .. } if shown == id)));
        self.sync_fields(&scene, window, cx);
        self.search.update(cx, |f, cx| {
            f.set_placeholder(&scene.search, cx);
            if self.typed != scene.typed.1 {
                f.set_text(&scene.typed.0, cx);
            }
        });
        self.typed = scene.typed.1;
        let travel = self.host.travel();
        let scale = window.scale_factor();
        if travel.is_some() {
            // The next frame starts after this one was put on the screen.
            let host = self.host.clone();
            crate::pace::next(window, move || host.event(Event::Frame));
        }
        let top = self.top(&scene, &look, travel.map_or(1.0, |t| t.seen), scale, cx);
        let nav = self.nav(&scene, &look, scale).into_any_element();
        let turned = self.turn(scene.roster.as_ref(), window, cx);
        self.follow_sheet(scene.sheet.as_ref(), window, cx);
        // A button the host names for the first time gets the keyboard before the items are made, so that it draws
        // with it in this frame.
        let asked = scene.focus.is_some_and(|(_, number)| self.focus_given.is_none_or(|(_, given)| given != number));
        if let (true, Some((id, number))) = (asked, scene.focus) {
            self.focus_given = Some((id, number));
            if let Some(slot) = self.fields.get(&id) {
                let focus = slot.field.focus_handle(cx);
                window.focus(&focus, cx);
            } else if scene.roster.as_ref().is_some_and(|r| r.id == id) {
                window.focus(&self.roster_focus, cx);
            } else if scene.has_button(id) {
                let focus = self.buttons.entry(id).or_insert_with(|| button_focus(cx)).clone();
                window.focus(&focus, cx);
            }
        }
        self.reveal = scene.focus.filter(|_| asked).map(|(id, _)| id);
        self.rows.seek(scene.seek.as_ref());
        // The page's children, top to bottom: the title, then each part that draws something.
        let lead = self.buttons_as(&scene.lead, Kind::Ground, &look, window, cx);
        let (bar, title) = match &scene.bar {
            Some(b) => (Some(self.page_bar(b, &scene.title, lead, &look, scale)), None),
            None if scene.title.is_empty() => (None, None),
            None => (None, Some(div().pb(px(4.0)).flex().flex_row().items_center().gap(px(8.0)).child(page_title(&scene.title)).children(lead).into_any_element())),
        };
        let back = scene.roster.as_ref().filter(|_| turned).map(|r| self.way_back(&r.back, &look, cx));
        let mut children: Vec<AnyElement> = back.into_iter().chain(title).collect();
        for (apart, part) in parts(&scene.items) {
            let Some(made) = self.part(&part, &scene, &look, window, cx) else { continue };
            // More room above a block than between the parts of one.
            let apart = apart && !children.is_empty();
            children.push(div().when(apart, |d| d.pt(px(10.0))).child(made).into_any_element());
        }
        self.rows.finish_frame(window);
        let gone = self.covers.finish_frame(window);
        if !gone.is_empty() {
            // Not while the page is being made.
            let host = self.host.clone();
            window.defer(cx, move |_, _| gone.into_iter().for_each(|(id, i)| host.event(Event::Seen(id, i, false))));
        }
        self.follow = None;
        // Rows bring their own space beside them.
        let rows = scene.items.iter().any(|i| matches!(i, Item::Shelf { .. }));
        let tabs = scene.tabs.as_ref().map(|tabs| self.tabs(tabs, &look));
        let (pad, pad_top) = if rows { (bar::MARGIN, 12.0) } else if tabs.is_some() { (PAGE_PAD, 6.0) } else if scene.bar.as_ref().is_some_and(|b| b.back.is_none()) { (PAGE_PAD, 8.0) } else { (PAGE_PAD, PAGE_PAD) };
        let foot = self.page_foot(&scene.foot, &look, window, cx);
        let wide = f32::from(window.viewport_size().width);
        let roster = scene.roster.as_ref().filter(|_| !turned).map(|r| self.roster(r, &look, window, cx));
        // The column has the page's place where there is no room for both.
        let covered = roster.is_some() && Roster::alone(wide);
        let sheet = scene.sheet.as_ref().map(|s| self.sheet(s, &look, window, cx));
        // Not under a question: it is answered first.
        let takes = !scene.drops.is_empty() && scene.sheet.is_none();
        let (host, scroll) = (self.host.clone(), self.scroll.clone());
        let page = div()
            .id(("ft-page", scene.page as usize))
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_drop(move |paths: &ExternalPaths, _, _| host.event(roster::dropped_paths(paths)))
            // With no box to have the keyboard the page has it, and the keys that move a page move it.
            .when(scene.search.is_empty(), |d| {
                d.track_focus(&self.ground).on_key_down(move |event: &KeyDownEvent, window, cx| {
                    let page = f32::from(scroll.bounds().size.height) - 40.0;
                    let by = match event.keystroke.key.as_str() {
                        _ if event.keystroke.modifiers.modified() => return,
                        "down" => -40.0,
                        "up" => 40.0,
                        "pagedown" => -page,
                        "pageup" => page,
                        "home" => f32::MAX,
                        "end" => f32::MIN,
                        _ => return,
                    };
                    let y = (f32::from(scroll.offset().y) + by).clamp(-f32::from(scroll.max_offset().y), 0.0);
                    scroll.set_offset(point(px(0.0), px(y)));
                    window.refresh();
                    cx.stop_propagation();
                })
            })
            .flex()
            .flex_col()
            .gap(px(10.0))
            .px(px(pad))
            .pt(px(pad_top))
            .pb(px(PAGE_PAD))
            .children(Self::coming(scene.page, scene.comes, children.into_iter().map(|child| div().w_full().max_w(px(PAGE_WIDE)).flex_none().child(child)).collect()));
        // Not from under a question, which is about the page it stands over.
        Self::goes_back(div().id("ft-centre"), scene.bar.as_ref().filter(|_| scene.sheet.is_none()), &self.host)
            .key_context("FtCentre")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .font_family(UI_FONT)
            .text_size(px(FONT))
            .line_height(px(LINE))
            .text_color(t.text)
            // The pointer moving with its button up during a drag: the release went to another window (the capture
            // was lost), so the drag ends, instead of landing on the next click.
            .on_drag_move::<DragRow>(cx.listener(|this, e: &DragMoveEvent<DragRow>, window, cx| {
                if e.event.pressed_button != Some(MouseButton::Left) {
                    this.cancel_drag(window, cx);
                }
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let m = event.keystroke.modifiers;
                if event.keystroke.key == "escape" && !m.modified() && this.cancel_drag(window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "escape" && !m.modified() {
                    // During a composition Esc is the input method's.
                    if !this.composing(window, cx) {
                        let scene = this.host.scene();
                        if scene.tabs.is_some() && !this.search.read(cx).text().is_empty() {
                            this.search.update(cx, |f, cx| f.set_text("", cx));
                            this.host.event(Event::Search(String::new()));
                        } else {
                            // From the page back to the column it took turns with, before out of the window.
                            let back = scene.roster.as_ref().filter(|_| this.roster_open).map(|r| r.back.id);
                            this.host.event(back.map_or(Event::Leave, Event::Click));
                        }
                    }
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "tab" && !m.control && !m.alt && !m.platform {
                    if m.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .child(div().absolute().size_0().track_focus(&self.nowhere))
            .child(scenery::ground(&t, |d| d.centre.as_ref(), Around { row: bar::HEIGHT, foot: 0.0, tallest: 0.0, by: scenery::CHARACTER_BY_CENTRE }, cx))
            .child(top)
            .child(div().flex_1().min_h_0().w_full().overflow_hidden().child(
                div()
                    .map(|d| match travel {
                        Some(t) => d.w(px(t.width_px as f32 / scale)).h(px((t.height_px as f32 / scale - bar::HEIGHT).max(0.0))).opacity(t.seen),
                        None => d.size_full(),
                    })
                    .flex()
                    .flex_row()
                    .child(nav)
                    .children(roster)
                    .children((!covered).then(|| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .relative()
                            .child(Self::pointer(cx))
                            .children(bar)
                            .children(tabs)
                            .child(div().relative().flex_1().min_h_0().w_full().flex().child(page).child(listing::bar_of_scroll(self.scroll.clone(), &t)))
                            .children(foot)
                    })),
            ))
            .when(takes, |d| {
                let host = self.host.clone();
                d.child(files_held(&scene.drops, glass::window_radius(self.rounded && !window.is_maximized()), &t).on_drop(move |paths: &ExternalPaths, _, _| host.event(roster::dropped_paths(paths))))
            })
            .children(sheet)
            .child(canvas(|_, _, _| {}, |_, _, window, _| crate::input_window::files_are_held_by_the_pointer(window)).absolute().size_0())
            // The window's edge, as the input window's; a maximised window has none.
            .child(glass::rim(&t, glass::window_radius(self.rounded && !window.is_maximized())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::cell::{Cell, RefCell};

    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    /// A host with two groups of pages. It shows what it is told to, as the program's host does.
    #[derive(Default)]
    struct Pages {
        shown: Cell<u32>,
        visit: Cell<u32>,
        found: Cell<bool>,
        on: Cell<bool>,
        /// The switch cannot be switched, and nothing chosen, now.
        fixed: Cell<bool>,
        /// The card has a choice as well.
        asks: Cell<bool>,
        focus: Cell<Option<(Id, u32)>>,
        /// More pages, and more settings on the card, than any window shows.
        long: Cell<bool>,
        /// 移除 is the button the page is there for.
        strong: Cell<bool>,
        /// So many things under 外观, listed or not, and the one its page shows.
        leaves: Cell<usize>,
        unfolded: Cell<bool>,
        leaf: Cell<usize>,
        /// The page takes files, over all of the window.
        drops: Cell<bool>,
        /// A question stands over it.
        sheet: Cell<bool>,
        told: RefCell<Vec<Event>>,
    }

    const LEAVES: Id = 12;
    const SWITCH: Id = 7;
    const FIELD: Id = 8;
    const CANCEL: Id = 9;
    const OK: Id = 10;
    const ASK: Id = 11;

    impl CentreHost for Pages {
        fn scene(&self) -> Rc<Scene> {
            let page = |key: u32, label: &str| NavPage { key, glyph: '\u{E713}', label: label.to_string(), note: String::new(), count: 0, fold: None, selected: key == self.shown.get() };
            let mut nav = vec![
                NavGroup { name: "设置".to_string(), pages: vec![page(0, "常规"), page(1, "外观")] },
                NavGroup { name: "扩展".to_string(), pages: vec![page(2, "商店")] },
            ];
            if self.leaves.get() > 0 {
                let rows = (0..self.leaves.get()).map(|r| Leaf { name: format!("扩展{r}"), ..Leaf::default() }).collect();
                nav[0].pages[1].fold = Some(Fold { id: LEAVES, open: self.unfolded.get(), rows, selected: (self.shown.get() == 1).then(|| self.leaf.get()) });
            }
            if self.long.get() {
                nav[1].pages.extend((3..90).map(|key| page(key, "更多")));
            }
            if self.found.get() {
                nav.iter_mut().for_each(|g| g.pages.retain(|p| p.key > 80));
                nav.retain(|g| !g.pages.is_empty());
            }
            let more = (0..if self.long.get() { 90 } else { 0 }).map(|i| Item::Switch { id: 100 + i, label: "更多".to_string(), on: false, enabled: true });
            let mut items = vec![
                Item::Field { id: FIELD, label: String::new(), value: String::new(), epoch: 0, placeholder: String::new(), hint: String::new(), wide: true, limit: Some(3) },
                Item::Switch { id: SWITCH, label: "开关".to_string(), on: self.on.get(), enabled: !self.fixed.get() },
                Item::Buttons(vec![Button::new(CANCEL, "取消"), Button { strong: self.strong.get(), ..Button::new(OK, "移除") }]),
            ];
            items.splice(1..1, more);
            if self.asks.get() {
                items.insert(1, Item::Choice { id: ASK, label: "选择".to_string(), options: ["甲", "乙"].map(Opt::plain).to_vec(), selected: Some(1), enabled: !self.fixed.get() });
            }
            Rc::new(Scene { chip: "设置".to_string(), search: "搜索".to_string(), home: Some("管理中心".to_string()), in_settings: true, nav, page: self.visit.get(), title: "页".to_string(), items, focus: self.focus.get(), drops: if self.drops.get() { "松手".to_string() } else { String::new() }, sheet: self.sheet.get().then(|| Sheet::Ask { icon: None, picture: None, title: "问".to_string(), note: String::new(), texts: Vec::new(), buttons: vec![Button::new(CANCEL, "取消")] }), ..Scene::default() })
        }

        fn event(&self, event: Event) {
            match &event {
                Event::Page(key) => {
                    self.shown.set(*key);
                    self.visit.set(self.visit.get() + 1);
                }
                Event::Search(text) => self.found.set(!text.is_empty()),
                Event::Select(LEAVES, r) => self.leaf.set(*r),
                Event::Click(SWITCH) => self.on.set(!self.on.get()),
                _ => {}
            }
            self.told.borrow_mut().push(event);
        }

        fn logo(&self, _: u32) -> Option<Picture> {
            Picture::from_premultiplied_bgra(1, 1, &[0, 0, 0, 255])
        }
    }

    impl Pages {
        fn told(&self) -> Vec<Event> {
            std::mem::take(&mut *self.told.borrow_mut())
        }
    }

    /// The middle of what is drawn under this selector.
    fn middle(cx: &mut VisualTestContext, selector: &'static str) -> Point<Pixels> {
        cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is not drawn")).center()
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let at = middle(cx, selector);
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    }

    /// A click on a page of the column, on the logo, on the chip's × and on the window's close each reach the host as
    /// that event.
    #[gpui::test]
    fn clicks_on_the_column_and_the_top_row_reach_the_host(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shown(cx);
        click(&mut cx, "ft-nav-2");
        assert_eq!(host.told(), [Event::Page(2)]);
        redraw(&view, &mut cx);
        click(&mut cx, "ft-nav-1");
        assert_eq!(host.told(), [Event::Page(1)]);
        redraw(&view, &mut cx);
        click(&mut cx, "ft-logo");
        assert_eq!(host.told(), [Event::Home]);
        click(&mut cx, "ft-chip-close");
        assert_eq!(host.told(), [Event::Leave]);
        click(&mut cx, "ft-close");
        assert_eq!(host.told(), [Event::Close]);
    }

    /// Files let go anywhere over the window are the page's that takes them so, once, over a button too; on any other only
    /// those let go over the page itself. Under a question none are.
    #[gpui::test]
    fn files_held_over_the_window_are_the_page_s(cx: &mut TestAppContext) {
        use gpui::FileDropEvent;
        let (host, view, mut cx) = shown(cx);
        let places = [middle(&mut cx, "ft-nav-1"), middle(&mut cx, "ft-close"), cx.update(|window, _| window.viewport_size()).center()];
        let paths = || ExternalPaths([std::path::PathBuf::from(r"C:\mine")].into_iter().collect());
        let held = |cx: &mut VisualTestContext, at: Point<Pixels>| {
            cx.simulate_event(FileDropEvent::Entered { position: at, paths: paths() });
            cx.simulate_event(FileDropEvent::Pending { position: at });
            cx.run_until_parked();
        };
        let let_go = |cx: &mut VisualTestContext, at: Point<Pixels>| {
            cx.simulate_event(FileDropEvent::Submit { position: at });
            cx.simulate_event(FileDropEvent::Exited);
            cx.run_until_parked();
        };
        for (drops, sheet) in [(false, false), (true, true), (true, false)] {
            host.drops.set(drops);
            host.sheet.set(sheet);
            redraw(&view, &mut cx);
            host.told();
            for (at, page) in places.into_iter().zip([false, false, true]) {
                // A key was the last thing pressed: the window is opened with one, mostly.
                cx.simulate_keystrokes("tab");
                host.told();
                held(&mut cx, at);
                let_go(&mut cx, at);
                let told: Vec<_> = host.told().into_iter().filter(|e| matches!(e, Event::Dropped(_))).collect();
                let all = vec![Event::Dropped(vec![r"C:\mine".to_string()])];
                assert_eq!(told, if (drops || page) && !sheet { all } else { Vec::new() }, "{drops} {sheet} {at:?}");
            }
        }
    }

    /// What a page lists under its row: there while it is unfolded, one Tab stop whose arrows go from row to row, and the one
    /// the page shows is brought into sight.
    #[gpui::test]
    fn a_page_lists_what_it_is_about_under_its_row(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shown(cx);
        host.leaves.set(40);
        host.shown.set(1);
        redraw(&view, &mut cx);
        assert!(cx.debug_bounds("ft-leaf-12-0").is_none(), "folded");
        host.unfolded.set(true);
        redraw(&view, &mut cx);
        let (page, first, second) = (cx.debug_bounds("ft-nav-1").unwrap(), cx.debug_bounds("ft-leaf-12-0").unwrap(), cx.debug_bounds("ft-leaf-12-1").unwrap());
        assert!(page.bottom() <= first.top() && first.bottom() <= second.top() && first.right() <= px(NAV), "{page:?} {first:?} {second:?}");
        click(&mut cx, "ft-leaf-12-2");
        redraw(&view, &mut cx);
        cx.simulate_keystrokes("down");
        redraw(&view, &mut cx);
        assert_eq!(host.told(), [Event::Select(LEAVES, 2), Event::Select(LEAVES, 3)]);
        cx.simulate_keystrokes("end");
        redraw(&view, &mut cx);
        redraw(&view, &mut cx);
        cx.simulate_keystrokes("down");
        assert_eq!(host.told(), [Event::Select(LEAVES, 39)], "there is none under the last");
        assert!(in_sight(&mut cx, "ft-leaf-12-39"));
        assert!(!in_sight(&mut cx, "ft-leaf-12-0"), "the column went to the one chosen");
    }

    /// The column's frame: the row to the side that is home, the person and the gear each reach the host, and stay in
    /// the window however many pages there are between them.
    #[gpui::test]
    fn the_column_s_frame_stays_and_reaches_the_host(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shown(cx);
        host.long.set(true);
        redraw(&view, &mut cx);
        let bottom = cx.update(|window, _| window.viewport_size().height);
        for (selector, event) in [("ft-home", Event::Home), ("ft-person", Event::Account), ("ft-gear", Event::Settings)] {
            assert!(cx.debug_bounds(selector).is_some_and(|b| b.bottom() <= bottom && b.right() <= px(NAV)), "{selector}");
            click(&mut cx, selector);
            assert_eq!(host.told(), [event]);
        }
    }

    /// The box in the top row: what is typed is told as a search, the arrows and Enter walk what it found, Esc empties
    /// it first and only then leaves the window.
    #[gpui::test]
    fn the_box_searches_and_escape_empties_it_before_it_leaves(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shown(cx);
        view.update_in(&mut cx, |this, window, cx| window.focus(&this.search.focus_handle(cx), cx));
        cx.run_until_parked();
        assert_eq!(host.told(), [Event::Focus(SEARCH)]);
        cx.simulate_input("外");
        assert_eq!(host.told(), [Event::Search("外".to_string())]);
        redraw(&view, &mut cx);
        assert!(cx.debug_bounds("ft-nav-0").is_none(), "the column shows what the host found: nothing");
        cx.simulate_keystrokes("down up enter");
        assert_eq!(host.told(), [Event::Step(1), Event::Step(-1), Event::Enter(SEARCH)]);
        cx.simulate_keystrokes("escape");
        assert_eq!(host.told(), [Event::Search(String::new())]);
        assert_eq!(view.read_with(&cx, |this, cx| this.search.read(cx).text().to_string()), "");
        cx.simulate_keystrokes("escape");
        assert_eq!(host.told(), [Event::Leave]);
    }

    /// A switch that cannot be switched now is drawn, and takes neither the mouse nor the keyboard.
    #[gpui::test]
    fn a_switch_that_is_not_enabled_does_nothing(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shown(cx);
        click(&mut cx, "ft-item-7");
        assert_eq!(host.told(), [Event::Click(SWITCH)]);
        host.fixed.set(true);
        redraw(&view, &mut cx);
        click(&mut cx, "ft-item-7");
        enter(&mut cx);
        assert_eq!(host.told(), []);
    }

    /// The same for a choice, whichever of its options is chosen.
    #[gpui::test]
    fn a_choice_that_is_not_enabled_does_nothing(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shown(cx);
        host.asks.set(true);
        redraw(&view, &mut cx);
        click(&mut cx, "ft-option-11-0");
        enter(&mut cx);
        assert_eq!(host.told(), [Event::Choose(ASK, 0), Event::Choose(ASK, 0)]);
        host.fixed.set(true);
        redraw(&view, &mut cx);
        for option in ["ft-option-11-0", "ft-option-11-1"] {
            click(&mut cx, option);
            enter(&mut cx);
        }
        assert_eq!(host.told(), []);
    }

    /// Esc in a text field of the page is the field's own: it does not leave the window.
    #[gpui::test]
    fn escape_in_a_field_stays_in_the_window(cx: &mut TestAppContext) {
        let (host, _view, mut cx) = shown(cx);
        click(&mut cx, "ft-item-8");
        host.told();
        cx.simulate_keystrokes("escape");
        assert_eq!(host.told(), [Event::Escape(FIELD)]);
    }

    /// Esc while an input method composes ends the composition: the window stays, whichever field has it.
    #[gpui::test]
    fn escape_during_a_composition_does_not_leave(cx: &mut TestAppContext) {
        use gpui::EntityInputHandler;
        let (host, view, mut cx) = shown(cx);
        let page_field = view.read_with(&cx, |this, _| this.fields[&FIELD].field.clone());
        let search = view.read_with(&cx, |this, _| this.search.clone());
        for field in [search, page_field] {
            field.update_in(&mut cx, |f, window, cx| {
                window.focus(&f.focus_handle(cx), cx);
                f.replace_and_mark_text_in_range(None, "wai", None, window, cx);
            });
            cx.run_until_parked();
            host.told();
            assert!(field.read_with(&cx, |f, _| f.composing()));
            cx.simulate_keystrokes("escape");
            assert_eq!(host.told(), []);
            field.update_in(&mut cx, |f, window, cx| f.unmark_text(window, cx));
        }
    }

    /// Whether what is drawn under `selector` is whole inside the window.
    fn in_sight(cx: &mut VisualTestContext, selector: &'static str) -> bool {
        let height = cx.update(|window, _| window.viewport_size().height);
        cx.debug_bounds(selector).is_some_and(|b| b.top() >= px(0.0) && b.bottom() <= height)
    }

    /// Longer than the window, the column follows the selected page, and the page the button the host names, wherever
    /// on its card that is; a column the person scrolled stays while the same page is selected.
    #[gpui::test]
    fn the_selected_page_and_the_named_button_are_brought_into_sight(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shown(cx);
        host.long.set(true);
        redraw(&view, &mut cx);
        assert!(!in_sight(&mut cx, "ft-nav-89") && !in_sight(&mut cx, "ft-item-10"));
        host.shown.set(89);
        host.focus.set(Some((OK, 1)));
        redraw(&view, &mut cx);
        redraw(&view, &mut cx);
        assert!(in_sight(&mut cx, "ft-nav-89") && in_sight(&mut cx, "ft-item-10"));
        view.update(&mut cx, |this, _| this.nav_scroll.set_offset(Point::default()));
        redraw(&view, &mut cx);
        redraw(&view, &mut cx);
        assert!(in_sight(&mut cx, "ft-nav-0") && !in_sight(&mut cx, "ft-nav-89"));
        host.shown.set(88);
        redraw(&view, &mut cx);
        redraw(&view, &mut cx);
        assert!(in_sight(&mut cx, "ft-nav-88"));
        // A search shows a few pages, the selected one among them; after it that one is far down again.
        for found in [true, false] {
            host.found.set(found);
            redraw(&view, &mut cx);
            redraw(&view, &mut cx);
            assert!(in_sight(&mut cx, "ft-nav-88"));
        }
    }

    /// The button a page is there for is brought into sight as any other the host names.
    #[gpui::test]
    fn a_strong_button_that_is_named_is_brought_into_sight(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shown(cx);
        host.long.set(true);
        host.strong.set(true);
        redraw(&view, &mut cx);
        assert!(!in_sight(&mut cx, "ft-item-10"));
        host.focus.set(Some((OK, 1)));
        redraw(&view, &mut cx);
        redraw(&view, &mut cx);
        assert!(in_sight(&mut cx, "ft-item-10"));
    }

    fn note(text: &str) -> Item {
        Item::Text { text: text.to_string(), tone: Tone::Secondary }
    }

    fn switch(id: Id) -> Item {
        Item::Switch { id, label: String::new(), on: false, enabled: true }
    }

    fn list(id: Id) -> Item {
        Item::List { id, rows: Vec::new(), selected: None, visible: 1, two_lines: false, empty: String::new(), sortable: false }
    }

    /// The two windows a person goes between do not jump in size.
    #[test]
    fn a_large_plugin_panel_is_as_large() {
        let s = ft_common::placement::LARGE_PANEL_SURFACE;
        assert_eq!((s.width_dip as f32, (s.input_height_dip + s.max_lines * s.line_height_dip + s.footer_height_dip) as f32), DEFAULT_SIZE);
    }

    /// How items come to lie on cards: a title and a gap begin a block, a setting takes the buttons right after it on
    /// its line and the texts after those as its notes, a text before buttons is what they act on, a list is a card of
    /// its own, and texts or buttons with no setting among them lie on the ground.
    #[test]
    fn items_lie_on_cards_by_what_they_belong_to() {
        let buttons = || Item::Buttons(vec![Button::new(1, "做")]);
        let line = |main: Option<usize>, buttons: Option<usize>, notes: &[usize]| Line { main, buttons, notes: notes.to_vec() };
        let items = [note("说明"), switch(2), buttons(), note("提示"), note(""), switch(3), Item::Gap, note("目录"), buttons()];
        assert_eq!(
            parts(&items),
            [
                (false, Part::Loose(vec![0])),
                (false, Part::Card(vec![line(Some(1), Some(2), &[3]), line(Some(5), None, &[])])),
                (true, Part::Card(vec![line(Some(7), Some(8), &[])])),
            ]
        );
        let items = [note("说明"), Item::Heading("名单".to_string()), note("说明"), list(4), buttons(), note("状态")];
        assert_eq!(
            parts(&items),
            [(false, Part::Loose(vec![0])), (true, Part::Title(1)), (false, Part::Loose(vec![2])), (false, Part::Own(3)), (false, Part::Loose(vec![4, 5]))]
        );
        assert_eq!(parts(&[list(4), buttons(), switch(5)]), [(false, Part::Own(0)), (false, Part::Loose(vec![1])), (false, Part::Card(vec![line(Some(2), None, &[])]))]);
        assert_eq!(parts(&[Item::Gap, note("")]), []);
        // A field with no name is what the page is searched with: on the ground, with its button and what is said of it.
        let search = Item::Field { id: 6, label: String::new(), value: String::new(), epoch: 0, placeholder: String::new(), hint: String::new(), wide: true, limit: None };
        let catalog = Item::Shelf { id: 7, rows: Vec::new(), empty: Vec::new() };
        assert_eq!(parts(&[search, buttons(), note("状态"), catalog, note("来源")]), [(false, Part::Loose(vec![0, 1, 2])), (false, Part::Own(3)), (false, Part::Loose(vec![4]))]);
    }

    /// Every item that says something is in exactly one part, in the page's order: a page loses nothing to its layout.
    #[test]
    fn no_item_is_left_out_of_the_parts() {
        let kinds = [note("甲"), switch(1), Item::Buttons(vec![Button::new(2, "乙")]), list(3), Item::Heading("丙".to_string()), Item::Gap];
        // Every page of five items of these six kinds.
        for n in 0..6usize.pow(5) {
            let items: Vec<Item> = (0..5).map(|i| kinds[n / 6usize.pow(i) % 6].clone()).collect();
            let mut placed = Vec::new();
            for (_, part) in parts(&items) {
                match part {
                    Part::Title(at) | Part::Own(at) => placed.push(at),
                    Part::Loose(run) => placed.extend(run),
                    Part::Card(lines) => lines.into_iter().for_each(|l| placed.extend(l.main.into_iter().chain(l.buttons).chain(l.notes))),
                }
            }
            let wanted: Vec<usize> = (0..5).filter(|at| items[*at] != Item::Gap).collect();
            assert_eq!(placed, wanted, "{items:?}");
        }
    }

    /// The window of the tests, on the first function (no page column), drawn once.
    fn shown(cx: &mut TestAppContext) -> (Rc<Pages>, gpui::Entity<Centre>, VisualTestContext) {
        cx.update(|cx| {
            crate::theme::install(cx);
            crate::text_field::bind_keys(cx);
        });
        let host = Rc::new(Pages::default());
        let for_view = host.clone() as Rc<dyn CentreHost>;
        let window = cx.add_window(move |window, cx| Centre::new(for_view, window, cx));
        let view = window.root(cx).expect("the window's view");
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        // In front, as a window in use is: a window that is not tells nobody where its keyboard went.
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (host, view, cx)
    }

    /// Enter, down and up: a button is pressed when the key is let go.
    fn enter(cx: &mut VisualTestContext) {
        cx.simulate_keystrokes("enter");
        cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").expect("a key") });
        cx.run_until_parked();
    }

    /// A text field that gets the keyboard tells the host (which ends a hotkey recording then, so that what is typed
    /// is the field's), and what is typed in it is told as its text.
    #[gpui::test]
    fn a_field_that_gets_the_keyboard_tells_the_host(cx: &mut TestAppContext) {
        let (host, _view, mut cx) = shown(cx);
        click(&mut cx, "ft-item-8");
        assert!(host.told().contains(&Event::Focus(FIELD)), "the field said it has the keyboard");
        cx.simulate_input("ab");
        assert_eq!(host.told().last(), Some(&Event::Typed(FIELD, "ab".to_string())));
        // The field is three units long: a paste that would make five is refused whole and told as a cut; a typed
        // character at the limit too, and the text stays.
        cx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("cde".to_string())));
        cx.simulate_keystrokes("ctrl-v");
        assert_eq!(host.told(), [Event::Cut(FIELD)]);
        cx.simulate_input("cd");
        assert_eq!(host.told(), [Event::Typed(FIELD, "abc".to_string()), Event::Cut(FIELD)]);
    }

    /// A store of so many rows, each with a page of its own.
    #[derive(Default)]
    struct Shop {
        rows: Cell<usize>,
        /// So many are in two shelves side by side instead, three in the first of them.
        goods: Cell<usize>,
        /// With a screenshot under each.
        shown: Cell<bool>,
        /// The row whose page is shown.
        page: Cell<Option<usize>>,
        ask: Cell<bool>,
        /// What asks has much to say: its name, and the rest, this many times over.
        wordy: Cell<(usize, usize)>,
        look: Cell<Option<usize>>,
        /// The screenshot made large, and its size.
        shot: Cell<Option<(u32, u32)>>,
        /// A button of the page the host names.
        named: Cell<Option<(Id, u32)>>,
        /// The rows' buttons, and the page's, are signs.
        sign: Cell<Option<Sign>>,
        told: RefCell<Vec<Event>>,
    }

    const TABS: Id = 19;
    const UPDATES: Id = 17;
    const MORE_OF: Id = 16;
    const SHELF: Id = 20;
    const YES: Id = 21;
    const NO: Id = 22;
    const SHOTS: Id = 23;
    const LINK: Id = 25;

    impl CentreHost for Shop {
        fn scene(&self) -> Rc<Scene> {
            let sheet = if self.ask.get() {
                let (name, rest) = self.wordy.get();
                let long = |text: &str| text.repeat(rest.max(1));
                Some(Sheet::Ask { picture: None, icon: None, title: "装？".repeat(name.max(1)), note: long("作者"), texts: vec![note(&long("说明")); 3], buttons: vec![Button::new(NO, "取消"), Button { strong: true, ..Button::new(YES, "安装") }] })
            } else {
                self.look.get().map(|at| Sheet::Look { shot: Shot { title: "图".to_string(), picture: self.shot.get().and_then(|(w, h)| Picture::from_premultiplied_bgra(w, h, &vec![255; (w * h * 4) as usize])) }, at, of: 2 })
            };
            let base = Scene { chip: "商店".to_string(), sheet, focus: self.named.get().or(self.ask.get().then_some((NO, 1))), ..Scene::default() };
            Rc::new(match self.page.get() {
                None if self.goods.get() > 0 => Scene {
                    search: "搜索".to_string(),
                    tabs: Some(Tabs { id: TABS, options: vec!["发现".to_string(), "文件".to_string()], selected: Some(0), button: Some(Button::new(18, "R")) }),
                    items: vec![
                        Item::Banner(Banner { pictures: vec![None; 9], name: "名".repeat(40), line: "说明".repeat(90), button: Some(Button::new(UPDATES, "全部更新")) }),
                        Item::Goods { id: SHELF, shelves: self.shelves(), empty: Vec::new() },
                    ],
                    ..base
                },
                None => Scene {
                    search: "搜索".to_string(),
                    items: vec![
                        Item::Shelf {
                            id: SHELF,
                            rows: (0..self.rows.get()).map(|r| Ware { key: r.to_string(), name: "名".repeat(90), line: "说明".repeat(90), end: Some(Act { label: if self.busy() { "下载中…" } else { "安装" }.to_string(), strong: true, enabled: !self.busy(), sign: self.sign.get() }), ..Ware::default() }).collect(),
                            empty: vec![note("没有"), Item::Buttons(vec![Button::new(NO, "清空")])],
                        },
                    ],
                    ..base
                },
                Some(r) => Scene {
                    back: true,
                    page: 1 + r as u32,
                    items: vec![
                        Item::Hero(Hero { name: "名".to_string(), large: true, buttons: vec![Button { sign: self.sign.get(), ..Button::new(YES, "安装") }], ..Hero::default() }),
                        Item::Shots { id: SHOTS, shots: vec![Shot::default(), Shot::default()] },
                        Item::Cells(vec![super::Cell { name: "打开方式".to_string(), text: "名".repeat(20), note: "说明".to_string() }; 4]),
                        Item::About { title: String::new(), blocks: vec![Block { lines: vec!["能".to_string(); 30], ..Block::default() }, Block { glyph: Some('G'), note: "1".to_string(), lines: vec!["能".to_string()], ..Block::default() }] },
                        Item::Facts { title: "信息".to_string(), facts: vec![Fact { keys: vec!["词".to_string()], ..Fact::default() }, Fact { text: "源代码".to_string(), link: Some(LINK), ..Fact::default() }] },
                    ],
                    ..base
                },
            })
        }

        fn event(&self, event: Event) {
            match event {
                Event::Select(SHELF, r) => self.page.set(Some(r)),
                Event::Leave => self.page.set(None),
                Event::Press(SHELF, _) => self.ask.set(true),
                Event::Choose(SHOTS | SHEET, at) => self.look.set(Some(at)),
                Event::Escape(SHEET) | Event::Click(NO | YES) => {
                    self.ask.set(false);
                    self.look.set(None);
                }
                _ => {}
            }
            self.told.borrow_mut().push(event);
        }

        fn logo(&self, _: u32) -> Option<Picture> {
            Picture::from_premultiplied_bgra(1, 1, &[0, 0, 0, 255])
        }
    }

    impl Shop {
        fn busy(&self) -> bool {
            matches!(self.sign.get(), Some(Sign::Busy | Sign::Part(_)))
        }

        fn shelves(&self) -> Vec<Shelf> {
            let end = || Some(Act { label: "安装".to_string(), enabled: true, sign: self.sign.get(), ..Act::default() });
            let ware = |r: usize| Ware { key: r.to_string(), name: "名".repeat(90), line: "说明".repeat(90), end: end(), shot: self.shown.get().then(Shot::default), ..Ware::default() };
            let shelf = |title: &str, rows: std::ops::Range<usize>| Shelf { title: title.to_string(), more: (rows.start == 0).then(|| Button::new(MORE_OF, "查看全部")), rows: rows.map(ware).collect() };
            vec![shelf("文件", 0..3), shelf("设备", 3..self.goods.get())]
        }

        fn told(&self) -> Vec<Event> {
            let told = std::mem::take(&mut *self.told.borrow_mut());
            told.into_iter().filter(|e| !matches!(e, Event::Focus(_) | Event::Blur(_))).collect()
        }
    }

    fn shop(cx: &mut TestAppContext, rows: usize) -> (Rc<Shop>, gpui::Entity<Centre>, VisualTestContext) {
        cx.update(|cx| {
            crate::theme::install(cx);
            crate::text_field::bind_keys(cx);
        });
        let host = Rc::new(Shop::default());
        host.rows.set(rows);
        let for_view = host.clone() as Rc<dyn CentreHost>;
        let window = cx.add_window(move |window, cx| Centre::new(for_view, window, cx));
        let view = window.root(cx).expect("the window's view");
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.simulate_resize(size(px(MIN_SIZE.0), px(MIN_SIZE.1)));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        host.told();
        (host, view, cx)
    }

    /// A page with a column of many things, tokens, hotkeys, and a list that comes over it.
    #[derive(Default)]
    struct Column {
        rows: Cell<usize>,
        chosen: Cell<usize>,
        open: Cell<bool>,
        typing: Cell<bool>,
        picking: Cell<bool>,
        off: Cell<bool>,
        focus: Cell<Option<(Id, u32)>>,
        told: RefCell<Vec<Event>>,
    }

    const ROWS: Id = 30;
    const FIND: Id = 31;
    const PLUS: Id = 32;
    const KINDS: Id = 33;
    const CLEAN: Id = 34;
    const ALL: Id = 35;
    const BACK: Id = 36;
    const TOKENS: Id = 37;
    const WORD: Id = 38;
    const MORE: Id = 39;
    const PICK: Id = 41;
    const PICK_FIND: Id = 42;
    const DONE: Id = 43;

    fn plain_field(id: Id) -> Item {
        Item::Field { id, label: String::new(), value: String::new(), epoch: 0, placeholder: String::new(), hint: String::new(), wide: true, limit: None }
    }

    impl CentreHost for Column {
        fn scene(&self) -> Rc<Scene> {
            let way = |id, label: &str| Button { enabled: !self.off.get(), ..Button::new(id, label) };
            let mut lines = vec![RosterLine::Group("需要处理".to_string(), Some(way(CLEAN, "全部移除…")))];
            lines.extend((0..self.rows.get()).map(|r| RosterLine::Row(Member { name: format!("{r}"), note: "说明".repeat(60), pinned: true, keys: vec!["Ctrl".to_string(), "K".to_string()], under: vec!["Ctrl".to_string(), "J".to_string()], more: 1, ..Member::default() })));
            let entering = self.typing.get().then(|| (1, Entering::Word(Box::new(plain_field(WORD)))));
            Rc::new(Scene {
                search: "搜索".to_string(),
                roster: Some(Roster {
                    id: ROWS,
                    field: Some(plain_field(FIND)),
                    add: Some(way(PLUS, "+")),
                    kinds: Some((KINDS, vec!["全部".to_string(), "我的".to_string()], 0)),
                    lines,
                    selected: Some(self.chosen.get()),
                    foot: Some(('A', way(ALL, "全部别名"))),
                    open: self.open.get(),
                    back: Button::new(BACK, "应用与动作"),
                    ..Roster::default()
                }),
                items: vec![
                    Item::Tokens { id: TOKENS, label: "别名".to_string(), tokens: vec![Token::Keys(vec!["F5".to_string()]), Token::Word("乙".to_string())], entering, button: Some(Button::new(MORE, "添加…")) },
                    Item::Fact { label: "位置".to_string(), text: "C:".to_string() },
                ],
                sheet: self.picking.get().then(|| Sheet::Pick {
                    id: PICK,
                    title: "选".to_string(),
                    field: Some(plain_field(PICK_FIND)),
                    rows: Rc::new((0..30).map(|r| PickRow { name: format!("{r}"), removes: true, ..PickRow::default() }).collect()),
                    selected: Some(0),
                    empty: String::new(),
                    said: "没有删除".to_string(),
                    buttons: vec![Button::new(DONE, "完成")],
                }),
                focus: self.focus.get(),
                ..Scene::default()
            })
        }

        fn event(&self, event: Event) {
            match event {
                Event::Select(ROWS, r) => self.chosen.set(r),
                Event::Enter(ROWS) => self.open.set(true),
                Event::Click(BACK) => self.open.set(false),
                Event::Escape(SHEET) => self.picking.set(false),
                _ => {}
            }
            self.told.borrow_mut().push(event);
        }

        fn logo(&self, _: u32) -> Option<Picture> {
            Picture::from_premultiplied_bgra(1, 1, &[0, 0, 0, 255])
        }
    }

    impl Column {
        fn told(&self) -> Vec<Event> {
            let told = std::mem::take(&mut *self.told.borrow_mut());
            told.into_iter().filter(|e| !matches!(e, Event::Focus(_) | Event::Blur(_))).collect()
        }
    }

    fn column(cx: &mut TestAppContext, rows: usize, wide: f32) -> (Rc<Column>, gpui::Entity<Centre>, VisualTestContext) {
        cx.update(|cx| {
            crate::theme::install(cx);
            crate::text_field::bind_keys(cx);
        });
        let host = Rc::new(Column::default());
        host.rows.set(rows);
        let for_view = host.clone() as Rc<dyn CentreHost>;
        let window = cx.add_window(move |window, cx| Centre::new(for_view, window, cx));
        let view = window.root(cx).expect("the window's view");
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.simulate_resize(size(px(wide), px(MIN_SIZE.1)));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        redraw(&view, &mut cx);
        host.told();
        (host, view, cx)
    }

    /// A press on a row goes to it and into it, the arrows go through the rows from the box as from the rows, and the row
    /// gone to is in sight; of a long column only what is in sight is made. Each other part tells what it is.
    #[gpui::test]
    fn the_roster_is_walked_and_pressed(cx: &mut TestAppContext) {
        let (host, view, mut cx) = column(cx, 300, 980.0);
        assert!(cx.debug_bounds("ft-item-37").is_none() && cx.debug_bounds("ft-item-39").is_some(), "the page lies beside the column");
        assert!(cx.debug_bounds("ft-member-30-200").is_none(), "a row out of sight is not made");
        click(&mut cx, "ft-member-30-2");
        assert_eq!(host.told(), [Event::Select(ROWS, 2), Event::Enter(ROWS)]);
        redraw(&view, &mut cx);
        cx.simulate_keystrokes("tab");
        view.update_in(&mut cx, |this, window, cx| window.focus(&this.roster_focus, cx));
        cx.simulate_keystrokes("end");
        assert_eq!(host.told(), [Event::Select(ROWS, 299)]);
        redraw(&view, &mut cx);
        redraw(&view, &mut cx);
        let (row, rows) = (cx.debug_bounds("ft-member-30-299").expect("in sight"), cx.debug_bounds("ft-item-30").unwrap());
        assert!(row.top() >= rows.top() && row.bottom() <= rows.bottom(), "{row:?} in {rows:?}");
        cx.simulate_keystrokes("up enter delete");
        assert_eq!(host.told()[..2], [Event::Select(ROWS, 298), Event::Enter(ROWS)]);
        redraw(&view, &mut cx);
        cx.simulate_keystrokes("shift-f10");
        assert!(matches!(host.told()[..], [Event::Menu { id: ROWS, row: 298, .. }]));
        click(&mut cx, "ft-item-31");
        cx.simulate_keystrokes("down");
        assert_eq!(host.told(), [Event::Select(ROWS, 299)], "from the box");
        click(&mut cx, "ft-strip-33-1");
        click(&mut cx, "ft-item-35");
        assert_eq!(host.told(), [Event::Choose(KINDS, 1), Event::Click(ALL)]);
        click(&mut cx, "ft-item-32");
        assert!(matches!(host.told()[..], [Event::Menu { id: PLUS, .. }]));
        host.chosen.set(0);
        redraw(&view, &mut cx);
        redraw(&view, &mut cx);
        click(&mut cx, "ft-item-34");
        assert_eq!(host.told(), [Event::Click(CLEAN)], "the first row brings its group's name with it");
        let at = middle(&mut cx, "ft-member-30-1");
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        cx.run_until_parked();
        assert!(matches!(host.told()[..], [Event::Menu { id: ROWS, row: 1, .. }]));
    }

    /// The row the keyboard is on comes back in sight when the wheel took it out: the arrows and Home on it, and what is
    /// asked of it, show it again.
    #[gpui::test]
    fn the_row_the_keyboard_stays_on_comes_back_in_sight(cx: &mut TestAppContext) {
        let (host, view, mut cx) = column(cx, 300, 980.0);
        view.update_in(&mut cx, |this, window, cx| window.focus(&this.roster_focus, cx));
        for key in ["home", "up", "delete", "shift-f10"] {
            view.update_in(&mut cx, |this, _, _| this.roster_scroll.set_offset(point(px(0.0), px(-4000.0))));
            redraw(&view, &mut cx);
            assert!(cx.debug_bounds("ft-member-30-0").is_none(), "the wheel goes where it likes");
            cx.simulate_keystrokes(key);
            redraw(&view, &mut cx);
            let (row, rows) = (cx.debug_bounds("ft-member-30-0").expect(key), cx.debug_bounds("ft-item-30").unwrap());
            assert!(row.top() >= rows.top() && row.bottom() <= rows.bottom(), "{key}: {row:?} in {rows:?}");
        }
        assert!(matches!(host.told()[..], [Event::Press(ROWS, 0), Event::Menu { id: ROWS, row: 0, .. }]));
    }

    /// The buttons of a column that are not enabled do nothing.
    #[gpui::test]
    fn the_buttons_of_a_column_can_be_off(cx: &mut TestAppContext) {
        let (host, view, mut cx) = column(cx, 3, 980.0);
        host.off.set(true);
        redraw(&view, &mut cx);
        for name in ["ft-item-34", "ft-item-32", "ft-item-35"] {
            click(&mut cx, name);
            assert_eq!(host.told(), [], "{name}");
            // The keyboard was not taken: it is on the rows still.
            enter(&mut cx);
            assert_eq!(host.told(), [Event::Enter(ROWS)], "{name}");
        }
        host.off.set(false);
        redraw(&view, &mut cx);
        click(&mut cx, "ft-item-34");
        assert_eq!(host.told(), [Event::Click(CLEAN)]);
    }

    /// In a narrow window the column and the page take turns, and the keyboard with them; Esc goes back to the column, and
    /// from there out of the window.
    #[gpui::test]
    fn in_a_narrow_window_the_roster_and_the_page_take_turns(cx: &mut TestAppContext) {
        let (host, view, mut cx) = column(cx, 3, MIN_SIZE.0);
        assert!(cx.debug_bounds("ft-member-30-0").is_some() && cx.debug_bounds("ft-item-39").is_none());
        click(&mut cx, "ft-member-30-1");
        redraw(&view, &mut cx);
        host.told();
        assert!(cx.debug_bounds("ft-member-30-0").is_none() && cx.debug_bounds("ft-item-39").is_some());
        enter(&mut cx);
        assert_eq!(host.told(), [Event::Click(BACK)], "the way back has the keyboard");
        redraw(&view, &mut cx);
        cx.simulate_keystrokes("down");
        assert_eq!(host.told(), [Event::Select(ROWS, 2)], "the rows have it again");
        cx.simulate_keystrokes("enter");
        redraw(&view, &mut cx);
        host.told();
        cx.simulate_keystrokes("escape");
        redraw(&view, &mut cx);
        cx.simulate_keystrokes("escape");
        assert_eq!(host.told(), [Event::Click(BACK), Event::Leave]);
    }

    /// A token and its cross are told apart, a right click and the menu key ask for a menu on the token itself, and the one
    /// being typed has a field in its place that can be given the keyboard.
    #[gpui::test]
    fn tokens_tell_their_parts(cx: &mut TestAppContext) {
        let (host, view, mut cx) = column(cx, 3, 980.0);
        click(&mut cx, "ft-token-37-0");
        click(&mut cx, "ft-token-cross-37-1");
        click(&mut cx, "ft-item-39");
        assert_eq!(host.told(), [Event::Select(TOKENS, 0), Event::Press(TOKENS, 1), Event::Click(MORE)]);
        let at = middle(&mut cx, "ft-token-37-0");
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        cx.run_until_parked();
        assert!(matches!(host.told()[..], [Event::Menu { id: TOKENS, row: 0, .. }]));
        click(&mut cx, "ft-token-37-1");
        host.told();
        cx.simulate_keystrokes("ctrl-shift-f10");
        assert_eq!(host.told(), [], "another key of its own");
        cx.simulate_keystrokes("shift-f10");
        let told = host.told();
        let [Event::Menu { id: TOKENS, row: 1, at }] = told[..] else { panic!("{told:?}") };
        let (token, scale) = (cx.debug_bounds("ft-token-37-1").unwrap(), cx.update(|window, _| window.scale_factor()));
        let under = (at.0 as f32 / scale, at.1 as f32 / scale);
        assert!((under.0 - f32::from(token.left())).abs() < 4.0 && (under.1 - f32::from(token.bottom())).abs() < 4.0, "{under:?} under {token:?}");
        host.typing.set(true);
        host.focus.set(Some((WORD, 1)));
        redraw(&view, &mut cx);
        assert!(cx.debug_bounds("ft-token-37-1").is_none(), "it stands in the token's place");
        cx.simulate_input("字");
        cx.simulate_keystrokes("enter");
        assert_eq!(host.told(), [Event::Typed(WORD, "字".to_string()), Event::Enter(WORD)]);
    }

    /// The list over the window: the arrows mark a row while the box keeps the keyboard, a row and its button are told
    /// apart, and Esc closes it and gives the keyboard back.
    #[gpui::test]
    fn a_list_over_the_window_is_chosen_from(cx: &mut TestAppContext) {
        let (host, view, mut cx) = column(cx, 3, MIN_SIZE.0);
        view.update_in(&mut cx, |this, window, cx| window.focus(&this.roster_focus, cx));
        host.picking.set(true);
        host.focus.set(Some((PICK_FIND, 1)));
        redraw(&view, &mut cx);
        redraw(&view, &mut cx);
        cx.simulate_keystrokes("down enter");
        assert_eq!(host.told(), [Event::Choose(PICK, 1), Event::Enter(PICK_FIND)]);
        click(&mut cx, "ft-pick-remove-41-1");
        assert_eq!(host.told(), [Event::Press(PICK, 1)], "and no press on the row");
        click(&mut cx, "ft-pick-41-2");
        click(&mut cx, "ft-item-43");
        assert_eq!(host.told(), [Event::Select(PICK, 2), Event::Click(DONE)]);
        let whole = cx.update(|window, _| window.viewport_size());
        assert!(cx.debug_bounds("ft-pick").is_some_and(|b| b.top() >= px(0.0) && b.bottom() <= whole.height && b.right() <= whole.width));
        cx.simulate_keystrokes("escape");
        host.told();
        redraw(&view, &mut cx);
        cx.simulate_keystrokes("down");
        assert_eq!(host.told(), [Event::Select(ROWS, 1)]);
    }

    /// The row of the shelf that has the keyboard, by its key.
    fn on_row(view: &gpui::Entity<Centre>, cx: &mut VisualTestContext) -> Option<String> {
        view.update_in(cx, |this, window, _| this.heads.get(&SHELF)?.iter().find(|(_, f)| f.is_focused(window)).map(|(k, _)| k.clone()))
    }

    /// Every row is as high as the others whatever it says, a press on it and one on its button are told apart, and with
    /// no row the buttons in their place act.
    #[gpui::test]
    fn a_shelf_tells_its_rows_from_their_buttons(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shop(cx, 3);
        assert_eq!(cx.debug_bounds("ft-item-20").unwrap().size.height, px(3.0 * 56.0));
        assert!(cx.debug_bounds("ft-gear").is_some(), "beside the column");
        click(&mut cx, "ft-ware-act-20-1");
        assert_eq!(host.told(), [Event::Press(SHELF, 1)], "and no press on the row");
        host.ask.set(false);
        redraw(&view, &mut cx);
        click(&mut cx, "ft-ware-20-1");
        assert_eq!(host.told(), [Event::Select(SHELF, 1)]);
        host.page.set(None);
        host.rows.set(0);
        redraw(&view, &mut cx);
        click(&mut cx, "ft-item-22");
        assert_eq!(host.told(), [Event::Click(NO)]);
    }

    /// What the store has stands in two columns where there is room and in one where there is not, each part of it telling
    /// itself from the others, and nothing pushed out of the page however much it says.
    #[gpui::test]
    fn goods_stand_side_by_side_where_there_is_room(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shop(cx, 0);
        host.goods.set(5);
        for (wide, two) in [(MIN_SIZE.0, false), (980.0, true), (1600.0, true)] {
            cx.simulate_resize(size(px(wide), px(2000.0)));
            redraw(&view, &mut cx);
            let at = |cx: &mut VisualTestContext, r: &'static str| cx.debug_bounds(r).unwrap_or_else(|| panic!("{r} at {wide}"));
            let (first, second, last) = (at(&mut cx, "ft-ware-20-0"), at(&mut cx, "ft-ware-20-1"), at(&mut cx, "ft-ware-20-4"));
            assert_eq!(first.top() == second.top(), two, "{wide}");
            assert_eq!(first.size, last.size, "{wide}: all alike");
            assert!(first.left() >= px(NAV) && second.right() <= px(wide), "{wide}: {second:?}");
            let button = at(&mut cx, "ft-ware-act-20-0");
            assert!(button.right() <= first.right() && button.size.width >= px(56.0), "{wide}: {button:?} in {first:?}");
            let (banner, all) = (at(&mut cx, "ft-banner"), at(&mut cx, "ft-item-17"));
            assert!(all.right() < banner.right() && banner.right() <= px(wide), "{wide}: {all:?} in {banner:?}");
            for name in ["ft-ware-20-4", "ft-ware-act-20-4", "ft-tab-19-1", "ft-item-18", "ft-item-17", "ft-item-16"] {
                click(&mut cx, name);
                host.ask.set(false);
                host.page.set(None);
                redraw(&view, &mut cx);
            }
            assert_eq!(host.told(), [Event::Select(SHELF, 4), Event::Press(SHELF, 4), Event::Choose(TABS, 1), Event::Click(18), Event::Click(UPDATES), Event::Click(MORE_OF)], "{wide}");
        }
        // A screenshot is as wide as its row, and leads where the row does.
        host.shown.set(true);
        redraw(&view, &mut cx);
        let (row, shot) = (cx.debug_bounds("ft-ware-20-1").unwrap(), cx.debug_bounds("ft-ware-shot-20-1").unwrap());
        assert!(shot.top() >= row.bottom() && shot.left() >= row.left() && shot.right() <= row.right(), "{shot:?} under {row:?}");
        click(&mut cx, "ft-ware-shot-20-1");
        assert_eq!(host.told(), [Event::Select(SHELF, 1)]);
    }

    /// The tabs stay where they are while the page scrolls under them; the arrows go through the columns, from the box and back to
    /// it; and Esc on a row empties the box before it leaves.
    #[gpui::test]
    fn the_tabs_stay_and_the_arrows_walk_the_columns(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shop(cx, 0);
        host.goods.set(9);
        cx.simulate_resize(size(px(980.0), px(MIN_SIZE.1)));
        redraw(&view, &mut cx);
        let tabs = cx.debug_bounds("ft-tabs").unwrap();
        view.update_in(&mut cx, |this, window, cx| window.focus(&this.search.focus_handle(cx), cx));
        for (key, at) in [("down", Some("0")), ("right", Some("1")), ("down", Some("2")), ("down", Some("3")), ("end", Some("8")), ("home", Some("0")), ("up", None), ("down", Some("0")), ("end", Some("8"))] {
            cx.simulate_keystrokes(key);
            redraw(&view, &mut cx);
            redraw(&view, &mut cx);
            assert_eq!(on_row(&view, &mut cx).as_deref(), at, "{key}");
        }
        assert!(view.update(&mut cx, |this, _| this.scroll.offset()).y < px(0.0));
        let (row, now) = (cx.debug_bounds("ft-ware-20-8").unwrap(), cx.debug_bounds("ft-tabs").unwrap());
        assert!(now == tabs && row.top() >= tabs.bottom() && in_sight(&mut cx, "ft-ware-20-8"));
        host.told();
        view.update(&mut cx, |this, cx| this.search.update(cx, |f, cx| f.set_text("词", cx)));
        cx.simulate_keystrokes("escape");
        assert_eq!(host.told(), [Event::Search(String::new())]);
        cx.simulate_keystrokes("escape");
        assert_eq!(host.told(), [Event::Leave]);
    }

    /// The facts of a page are four in a row, or two and two in a narrow window.
    #[gpui::test]
    fn the_cells_fold_in_a_narrow_window(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shop(cx, 3);
        host.page.set(Some(0));
        for (wide, on_line) in [(MIN_SIZE.0, 2), (980.0, 4)] {
            cx.simulate_resize(size(px(wide), px(900.0)));
            redraw(&view, &mut cx);
            let all: Vec<_> = ["ft-cell-0", "ft-cell-1", "ft-cell-2", "ft-cell-3"].into_iter().map(|c| cx.debug_bounds(c).unwrap()).collect();
            assert_eq!(all.iter().filter(|c| c.top() == all[0].top()).count(), on_line, "{wide}");
            assert!(all.iter().all(|c| c.right() <= px(wide)), "{wide}: {all:?}");
        }
    }

    /// A button that is a sign acts as one with a label does, in a row and in a page's head; the label comes up only where
    /// the pointer rests, goes with it, and comes over a sign that is busy too, which does nothing.
    #[gpui::test]
    fn a_sign_is_a_button_whose_label_comes_up(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shop(cx, 3);
        for sign in [Sign::Get, Sign::Renew, Sign::Busy, Sign::Part(40)] {
            host.sign.set(Some(sign));
            redraw(&view, &mut cx);
            let bounds = cx.debug_bounds("ft-ware-act-20-1").unwrap();
            assert_eq!(bounds.size, size(px(CONTROL), px(CONTROL)));
            cx.simulate_mouse_move(bounds.center(), None, Modifiers::default());
            cx.executor().advance_clock(std::time::Duration::from_millis(200));
            redraw(&view, &mut cx);
            assert!(cx.debug_bounds("ft-tip").is_none(), "{sign:?}: the pointer only passes");
            cx.executor().advance_clock(std::time::Duration::from_millis(200));
            redraw(&view, &mut cx);
            let tip = cx.debug_bounds("ft-tip").unwrap();
            assert!((tip.center().x - bounds.center().x).abs() <= px(1.0) && tip.bottom() < bounds.top(), "{sign:?}: over the middle of its button");
            assert!(tip.top() > bounds.bottom() - px(56.0), "{sign:?}: and clear of the button of the row before");
            cx.simulate_mouse_move(point(px(300.0), px(5.0)), None, Modifiers::default());
            redraw(&view, &mut cx);
            assert!(cx.debug_bounds("ft-tip").is_none(), "{sign:?}: gone with the pointer");
            click(&mut cx, "ft-ware-act-20-1");
            let pressed: &[Event] = if matches!(sign, Sign::Busy | Sign::Part(_)) { &[] } else { &[Event::Press(SHELF, 1)] };
            assert_eq!(host.told(), pressed, "{sign:?}: and no press on the row");
            host.ask.set(false);
        }
        // What it does changes under a pointer that rests: the old label goes, and the new one comes with the next move.
        let at = cx.debug_bounds("ft-ware-act-20-1").unwrap().center();
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.executor().advance_clock(std::time::Duration::from_millis(400));
        redraw(&view, &mut cx);
        assert!(cx.debug_bounds("ft-tip").is_some());
        host.sign.set(Some(Sign::Get));
        redraw(&view, &mut cx);
        assert!(cx.debug_bounds("ft-tip").is_none(), "what it did before is not said of it now");
        cx.simulate_mouse_move(at + point(px(2.0), px(0.0)), None, Modifiers::default());
        cx.executor().advance_clock(std::time::Duration::from_millis(400));
        redraw(&view, &mut cx);
        assert!(cx.debug_bounds("ft-tip").is_some());
        cx.simulate_mouse_move(point(px(300.0), px(5.0)), None, Modifiers::default());
        host.page.set(Some(0));
        redraw(&view, &mut cx);
        click(&mut cx, "ft-item-21");
        assert_eq!(host.told(), [Event::Click(YES)]);
    }

    /// A list scrolled a little under a resting pointer takes the label that is up along with its button.
    #[gpui::test]
    fn a_label_goes_along_with_its_button(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shop(cx, 12);
        host.sign.set(Some(Sign::Get));
        redraw(&view, &mut cx);
        let was = cx.debug_bounds("ft-ware-act-20-2").unwrap();
        cx.simulate_mouse_move(was.center(), None, Modifiers::default());
        cx.executor().advance_clock(std::time::Duration::from_millis(400));
        redraw(&view, &mut cx);
        let tip = cx.debug_bounds("ft-tip").unwrap();
        view.update(&mut cx, |this, _| this.scroll.set_offset(point(px(0.0), px(-8.0))));
        redraw(&view, &mut cx);
        assert_eq!(cx.debug_bounds("ft-ware-act-20-2").unwrap().top(), was.top() - px(8.0));
        assert_eq!(cx.debug_bounds("ft-tip").unwrap().origin, tip.origin - point(px(0.0), px(8.0)));
    }

    /// A press before the label is up opens the confirm: the label does not come up over it, nor when it is gone again.
    #[gpui::test]
    fn no_label_comes_up_over_a_sheet(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shop(cx, 3);
        host.sign.set(Some(Sign::Get));
        redraw(&view, &mut cx);
        let at = cx.debug_bounds("ft-ware-act-20-1").unwrap().center();
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.executor().advance_clock(std::time::Duration::from_millis(100));
        click(&mut cx, "ft-ware-act-20-1");
        for open in [true, false] {
            host.ask.set(open);
            redraw(&view, &mut cx);
            cx.executor().advance_clock(std::time::Duration::from_millis(400));
            redraw(&view, &mut cx);
            assert_eq!((cx.debug_bounds("ft-ask").is_some(), cx.debug_bounds("ft-tip").is_some()), (open, false));
        }
        cx.simulate_mouse_move(at + point(px(2.0), px(0.0)), None, Modifiers::default());
        cx.executor().advance_clock(std::time::Duration::from_millis(400));
        redraw(&view, &mut cx);
        assert!(cx.debug_bounds("ft-tip").is_some(), "with the next move it does");
    }

    /// Down from the box is the first row, the arrows walk the rows and bring them into sight, and up from the first is
    /// the box again.
    #[gpui::test]
    fn the_keyboard_goes_from_the_box_into_the_shelf_and_back(cx: &mut TestAppContext) {
        let (_host, view, mut cx) = shop(cx, 12);
        view.update_in(&mut cx, |this, window, cx| window.focus(&this.search.focus_handle(cx), cx));
        for (key, at) in [("down", Some("0")), ("down", Some("1")), ("end", Some("11")), ("down", Some("11")), ("home", Some("0")), ("up", None), ("down", Some("0"))] {
            cx.simulate_keystrokes(key);
            redraw(&view, &mut cx);
            assert_eq!(on_row(&view, &mut cx).as_deref(), at, "{key}");
            if key == "end" {
                assert!(in_sight(&mut cx, "ft-ware-20-11"));
            }
        }
        // From the box of a page that was scrolled down as well.
        cx.simulate_keystrokes("up");
        view.update(&mut cx, |this, _| this.scroll.set_offset(point(px(0.0), px(-300.0))));
        redraw(&view, &mut cx);
        redraw(&view, &mut cx);
        assert!(!in_sight(&mut cx, "ft-ware-20-0"));
        cx.simulate_keystrokes("down");
        redraw(&view, &mut cx);
        redraw(&view, &mut cx);
        assert!(on_row(&view, &mut cx).as_deref() == Some("0") && in_sight(&mut cx, "ft-ware-20-0"));
    }

    /// The way back from a plug-in's page shows the store as it was left: scrolled as it was, the keyboard on the row.
    #[gpui::test]
    fn the_way_back_finds_the_shelf_as_it_was_left(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shop(cx, 12);
        view.update_in(&mut cx, |this, window, cx| window.focus(&this.search.focus_handle(cx), cx));
        cx.simulate_keystrokes("down end");
        redraw(&view, &mut cx);
        redraw(&view, &mut cx);
        let left = view.update(&mut cx, |this, _| this.scroll.offset());
        assert!(left.y < px(0.0));
        enter(&mut cx);
        assert_eq!(host.told(), [Event::Select(SHELF, 11)]);
        redraw(&view, &mut cx);
        assert!(cx.debug_bounds("ft-chip-back").is_some() && cx.debug_bounds("ft-chip-close").is_none());
        assert_eq!(view.update(&mut cx, |this, _| this.scroll.offset()), Point::default(), "a page starts at its top");
        // With no box the keyboard is the page's: its keys move it, and Esc still leaves.
        cx.simulate_keystrokes("pagedown");
        redraw(&view, &mut cx);
        assert!(view.update(&mut cx, |this, _| this.scroll.offset()).y < px(0.0));
        cx.simulate_keystrokes("escape");
        assert_eq!(host.told(), [Event::Leave]);
        redraw(&view, &mut cx);
        redraw(&view, &mut cx);
        assert_eq!(view.update(&mut cx, |this, _| this.scroll.offset()), left);
        assert_eq!(on_row(&view, &mut cx).as_deref(), Some("11"));
        // The row is gone when the page comes back: the keyboard is the box's, and the arrows go on from there.
        enter(&mut cx);
        redraw(&view, &mut cx);
        host.rows.set(3);
        cx.simulate_keystrokes("escape");
        redraw(&view, &mut cx);
        assert!(view.update_in(&mut cx, |this, window, cx| this.search.focus_handle(cx).is_focused(window)));
        cx.simulate_keystrokes("down");
        redraw(&view, &mut cx);
        assert_eq!(on_row(&view, &mut cx).as_deref(), Some("0"));
    }

    /// While something lies over the window nothing under it is pressed, Tab stays on it, and Esc or a press beside it
    /// is the host's to answer; the keyboard then is where it was.
    #[gpui::test]
    fn what_lies_over_the_window_takes_the_mouse_and_the_keyboard(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shop(cx, 3);
        view.update_in(&mut cx, |this, window, cx| window.focus(&this.search.focus_handle(cx), cx));
        cx.simulate_keystrokes("down down");
        let under = middle(&mut cx, "ft-ware-act-20-2");
        for close in ["escape", "enter", "beside"] {
            host.ask.set(true);
            view.update(&mut cx, |this, _| this.focus_given = None);
            redraw(&view, &mut cx);
            redraw(&view, &mut cx);
            for id in [NO, YES, NO, YES, NO] {
                assert!(view.update_in(&mut cx, |this, window, _| this.buttons[&id].is_focused(window)), "{id}");
                cx.simulate_keystrokes("tab");
            }
            cx.simulate_keystrokes("shift-tab");
            assert_eq!(host.told(), [], "nothing was pressed by that");
            match close {
                "escape" => cx.simulate_keystrokes("escape"),
                "enter" => enter(&mut cx),
                _ => {
                    // Not in the question, which lies in the middle.
                    assert!(!cx.debug_bounds("ft-ask").unwrap().contains(&under));
                    cx.simulate_click(under, Modifiers::default());
                }
            }
            assert_eq!(host.told(), [if close == "enter" { Event::Click(NO) } else { Event::Escape(SHEET) }], "{close}");
            redraw(&view, &mut cx);
            assert_eq!(on_row(&view, &mut cx).as_deref(), Some("1"), "{close}");
        }
    }

    /// A button of the page the host names while something lies over it does not take the keyboard from there.
    #[gpui::test]
    fn a_button_under_what_lies_over_the_window_is_not_given_the_keyboard(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shop(cx, 3);
        for n in [1, 2] {
            host.look.set((n == 1).then_some(0));
            host.ask.set(n == 2);
            redraw(&view, &mut cx);
            host.named.set(Some((18, n)));
            redraw(&view, &mut cx);
            assert!(view.update_in(&mut cx, |this, window, cx| this.sheet_focus.contains_focused(window, cx)), "{n}");
        }
    }

    /// However much it says, what asks is inside the smallest window whole, its buttons too.
    #[gpui::test]
    fn a_long_question_fits_the_smallest_window(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shop(cx, 3);
        host.ask.set(true);
        redraw(&view, &mut cx);
        let short = cx.debug_bounds("ft-ask").unwrap().size.height;
        // The name alone may be more than there is room for.
        for wordy in [(64, 64), (1000, 1)] {
            host.wordy.set(wordy);
            redraw(&view, &mut cx);
            assert!(cx.debug_bounds("ft-ask").unwrap().size.height > short);
            for part in ["ft-ask", "ft-item-21", "ft-item-22"] {
                assert!(in_sight(&mut cx, part), "{wordy:?} {part}: {:?}", cx.debug_bounds(part));
            }
            // What does not fit is reached by scrolling, down to the last line.
            let texts = cx.debug_bounds("ft-ask-texts").unwrap();
            assert!(texts.size.height > px(100.0), "{wordy:?}: {texts:?}");
            assert!(cx.debug_bounds("ft-ask-text").unwrap().bottom() > texts.bottom());
            cx.simulate_event(gpui::ScrollEvent { position: texts.center(), delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-100_000.0))), ..Default::default() });
            redraw(&view, &mut cx);
            assert!(cx.debug_bounds("ft-ask-text").unwrap().bottom() <= texts.bottom() + px(1.0), "{wordy:?}");
        }
    }

    /// A screenshot of any shape is inside the smallest window whole, the line under it too.
    #[gpui::test]
    fn a_long_screenshot_fits_the_smallest_window(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shop(cx, 3);
        host.look.set(Some(0));
        for shape in [(10, 400), (400, 10), (30, 20)] {
            host.shot.set(Some(shape));
            redraw(&view, &mut cx);
            assert!(in_sight(&mut cx, "ft-look-shot") && in_sight(&mut cx, "ft-look-on"), "{shape:?}");
            let drawn = cx.debug_bounds("ft-look-shot").unwrap().size;
            let (is, should) = (f32::from(drawn.width) / f32::from(drawn.height), shape.0 as f32 / shape.1 as f32);
            assert!((is / should - 1.0).abs() < 0.05, "{shape:?} is drawn {drawn:?}");
        }
    }

    /// A screenshot is made large by a press, and the arrows go to the next as far as there is one.
    #[gpui::test]
    fn a_screenshot_is_looked_at_and_the_next_one(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shop(cx, 3);
        host.page.set(Some(0));
        redraw(&view, &mut cx);
        click(&mut cx, "ft-shot-23-0");
        assert_eq!(host.told(), [Event::Choose(SHOTS, 0)]);
        redraw(&view, &mut cx);
        cx.simulate_keystrokes("left right");
        assert_eq!(host.told(), [Event::Choose(SHEET, 1)]);
        redraw(&view, &mut cx);
        cx.simulate_keystrokes("right");
        assert_eq!(host.told(), [], "that was the last");
        click(&mut cx, "ft-look-back");
        assert_eq!(host.told(), [Event::Choose(SHEET, 0)]);
        redraw(&view, &mut cx);
        cx.simulate_keystrokes("escape");
        assert_eq!(host.told(), [Event::Escape(SHEET)]);
        redraw(&view, &mut cx);
        assert!(cx.debug_bounds("ft-sheet").is_none());
        assert!(cx.debug_bounds("ft-item-25").is_some(), "the facts, under the rest");
    }

    /// A host with one long list whose rows have icons; it has the picture of the first row only.
    struct Iconed {
        first: Picture,
        asked: RefCell<Vec<(String, u32)>>,
    }

    impl CentreHost for Iconed {
        fn scene(&self) -> Rc<Scene> {
            let icon = |i: usize| if i == 1 { RowIcon::Glyph('\u{E72E}') } else { RowIcon::Picture(format!("k{i}")) };
            let rows = (0..100).map(|i| Row { icon: Some(icon(i)), ..Row::plain(format!("行{i}")) }).collect();
            let items = vec![Item::List { id: LIST, rows, selected: None, visible: 5, two_lines: true, empty: String::new(), sortable: false }];
            Rc::new(Scene { items, ..Scene::default() })
        }

        fn event(&self, _: Event) {}

        fn logo(&self, _: u32) -> Option<Picture> {
            None
        }

        fn icon(&self, name: &str, side_px: u32) -> Option<Picture> {
            self.asked.borrow_mut().push((name.to_string(), side_px));
            (name == "k0").then(|| self.first.clone())
        }
    }

    /// A row's icon takes the same box as a picture, a glyph or a tile without one; pictures are asked for by the rows
    /// drawn, at the size they are drawn at, and none of them is kept once the window is hidden.
    #[gpui::test]
    fn a_list_asks_for_the_icons_of_the_rows_it_draws(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::theme::install(cx);
            crate::text_field::bind_keys(cx);
        });
        let host = Rc::new(Iconed { first: Picture::from_premultiplied_bgra(2, 2, &[255; 16]).unwrap(), asked: RefCell::default() });
        let for_view = host.clone() as Rc<dyn CentreHost>;
        let window = cx.add_window(move |window, cx| Centre::new(for_view, window, cx));
        let view = window.root(cx).expect("the window's view");
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        let boxes = ["ft-list-icon-11-0", "ft-list-icon-11-1", "ft-list-icon-11-2"].map(|s| cx.debug_bounds(s).unwrap_or_else(|| panic!("{s} is not drawn")));
        assert!(boxes.iter().all(|b| b.size == size(px(ICON_TWO), px(ICON_TWO)) && b.left() == boxes[0].left()), "{boxes:?}");
        let side = cx.update(|window, _| (ICON_TWO * window.scale_factor()).round() as u32);
        let asked = host.asked.take();
        assert!(asked.contains(&("k0".to_string(), side)) && asked.contains(&("k4".to_string(), side)), "{asked:?}");
        assert!(asked.iter().all(|(name, px)| *px == side && name[1..].parse::<u32>().is_ok_and(|i| i < 10)), "rows out of sight ask for nothing: {asked:?}");
        assert_eq!(view.read_with(&cx, |this, _| this.icons.borrow().values().cloned().collect::<Vec<_>>()), std::slice::from_ref(&host.first), "on record once");
        view.update_in(&mut cx, |this, window, _| this.drop_icons(window));
        assert!(view.read_with(&cx, |this, _| this.icons.borrow().is_empty()));
    }

    /// A host with one sortable list, the only item of its page; it reorders the rows as it is told.
    struct Sorted {
        rows: RefCell<Vec<String>>,
        told: RefCell<Vec<Event>>,
    }

    const LIST: Id = 11;

    impl CentreHost for Sorted {
        fn scene(&self) -> Rc<Scene> {
            let rows = self.rows.borrow().iter().map(|r| Row::plain(r.clone())).collect();
            let items = vec![Item::List { id: LIST, rows, selected: None, visible: 5, two_lines: false, empty: String::new(), sortable: true }];
            Rc::new(Scene { chip: "设置".to_string(), nav: Vec::new(), page: 0, title: "页".to_string(), items, ..Scene::default() })
        }

        fn event(&self, event: Event) {
            if let Event::Dragged { id: LIST, from, to, .. } = &event {
                let mut rows = self.rows.borrow_mut();
                let row = rows.remove(*from);
                rows.insert(*to, row);
            }
            self.told.borrow_mut().push(event);
        }

        fn logo(&self, _: u32) -> Option<Picture> {
            Picture::from_premultiplied_bgra(1, 1, &[0, 0, 0, 255])
        }
    }

    impl Sorted {
        fn told(&self) -> Vec<Event> {
            std::mem::take(&mut *self.told.borrow_mut())
        }

        fn rows(&self) -> Vec<String> {
            self.rows.borrow().clone()
        }

        /// The rows as another writer leaves them: the host shows them at its next draw.
        fn put(&self, rows: &[&str]) {
            *self.rows.borrow_mut() = rows.iter().map(|r| (*r).to_string()).collect();
        }
    }

    /// The window of the sortable list's tests with these rows, drawn once; the list is the page's first item,
    /// under the title, inside the page's padding and the list's border.
    fn sorted_with(cx: &mut TestAppContext, rows: &[&str]) -> (Rc<Sorted>, gpui::Entity<Centre>, VisualTestContext) {
        cx.update(|cx| {
            crate::theme::install(cx);
            crate::text_field::bind_keys(cx);
        });
        let host = Rc::new(Sorted { rows: RefCell::new(rows.iter().map(|r| (*r).to_string()).collect()), told: RefCell::new(Vec::new()) });
        let for_view = host.clone() as Rc<dyn CentreHost>;
        let window = cx.add_window(move |window, cx| Centre::new(for_view, window, cx));
        let view = window.root(cx).expect("the window's view");
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (host, view, cx)
    }

    const FOUR: [&str; 4] = ["甲", "乙", "丙", "丁"];

    fn sorted(cx: &mut TestAppContext) -> (Rc<Sorted>, gpui::Entity<Centre>, VisualTestContext) {
        sorted_with(cx, &FOUR)
    }

    /// The top edge of row `r` of the sortable list, and a point `dy` below it: the list is the page's first item, under
    /// the title.
    fn row_point(r: usize, dy: f32) -> gpui::Point<gpui::Pixels> {
        point(px(NAV + PAGE_PAD + 100.0), px(bar::HEIGHT + PAGE_PAD + 32.0 + 10.0 + 1.0 + ROW * r as f32 + dy))
    }

    /// The left button pressed at `from` and moved past the drag threshold, then to `to`, held.
    fn drag(cx: &mut VisualTestContext, from: gpui::Point<gpui::Pixels>, to: gpui::Point<gpui::Pixels>) {
        cx.simulate_mouse_down(from, gpui::MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(point(from.x, from.y + px(6.0)), gpui::MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(to, gpui::MouseButton::Left, Modifiers::default());
    }

    fn release(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>) {
        cx.simulate_mouse_up(at, gpui::MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
    }

    /// Whether a drag is on record.
    fn on(view: &gpui::Entity<Centre>, cx: &mut VisualTestContext) -> bool {
        view.update(cx, |this, _| this.drag.is_some())
    }

    /// The slot the list marks for the drag on, with the pointer where the last event left it; none with no drag
    /// on or the pointer outside the list.
    fn slot(view: &gpui::Entity<Centre>, cx: &mut VisualTestContext) -> Option<usize> {
        let at = cx.update(|window, _| window.mouse_position());
        view.update(cx, |this, _| this.drag.as_ref().and_then(|d| this.slot_at(d.id, d.rows.len(), at)))
    }

    /// The host's list drawn again, as after an event that changed it.
    fn redraw(view: &gpui::Entity<Centre>, cx: &mut VisualTestContext) {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    }

    /// The event a drop of row `from` at `to` tells, over a list that read `was` when the drag began.
    fn dragged(from: usize, to: usize, was: &[&str]) -> Event {
        Event::Dragged { id: LIST, from, to, was: was.iter().map(|r| (*r).to_string()).collect() }
    }

    /// A row dragged to the upper half of another lands before it, one dragged below the last row lands last; the
    /// slot shows while the pointer is over the list; the host is told the row's index after the move and the rows
    /// the drag began on, and the list then draws the host's new order.
    #[gpui::test]
    fn a_row_dragged_to_another_place_is_placed_there(cx: &mut TestAppContext) {
        let (host, view, mut cx) = sorted(cx);
        // 丙 (row 2) to the upper half of 甲 (row 0).
        let above_first = row_point(0, 5.0);
        drag(&mut cx, row_point(2, 15.0), above_first);
        assert_eq!(slot(&view, &mut cx), Some(0), "the slot before 甲 is shown");
        release(&mut cx, above_first);
        assert_eq!(host.told(), [dragged(2, 0, &FOUR)]);
        assert_eq!(host.rows(), ["丙", "甲", "乙", "丁"]);
        assert!(!on(&view, &mut cx), "the drag is over");
        redraw(&view, &mut cx);
        // 丙 (now row 0) to the empty space under 丁 (row 3), still inside the list's five rows.
        let below_last = row_point(4, 15.0);
        drag(&mut cx, row_point(0, 15.0), below_last);
        assert_eq!(slot(&view, &mut cx), Some(4), "the slot after 丁");
        release(&mut cx, below_last);
        assert_eq!(host.told(), [dragged(0, 3, &["丙", "甲", "乙", "丁"])]);
        assert_eq!(host.rows(), ["甲", "乙", "丁", "丙"]);
        // The lower half of a row is the slot after it; a drop there that is where the row was tells nothing.
        redraw(&view, &mut cx);
        let under_first = row_point(0, 25.0);
        drag(&mut cx, row_point(1, 15.0), under_first);
        assert_eq!(slot(&view, &mut cx), Some(1));
        release(&mut cx, under_first);
        assert_eq!(host.told(), [], "乙 let go where it was");
    }

    /// Esc during a drag drops nothing, and so does letting go outside the list; the release after Esc is no click;
    /// a press and release on a row without a move is still a selection.
    #[gpui::test]
    fn escape_and_a_release_outside_the_list_drop_nothing(cx: &mut TestAppContext) {
        let (host, view, mut cx) = sorted(cx);
        let above_first = row_point(0, 5.0);
        drag(&mut cx, row_point(2, 15.0), above_first);
        assert!(on(&view, &mut cx), "a drag is on");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!on(&view, &mut cx), "Esc ended it");
        release(&mut cx, above_first);
        assert_eq!(host.told(), [], "nothing dropped, nothing clicked");
        assert_eq!(host.rows(), FOUR);
        // Out of the list (below its frame), the slot goes; letting go there drops nothing.
        let outside = row_point(8, 15.0);
        drag(&mut cx, row_point(2, 15.0), above_first);
        assert_eq!(slot(&view, &mut cx), Some(0));
        cx.simulate_mouse_move(outside, gpui::MouseButton::Left, Modifiers::default());
        assert!(on(&view, &mut cx), "the drag goes on outside the list");
        assert_eq!(slot(&view, &mut cx), None, "no slot outside the list");
        release(&mut cx, outside);
        assert_eq!(host.told(), []);
        assert_eq!(host.rows(), FOUR);
        assert!(!on(&view, &mut cx));
        // A click is a click.
        cx.simulate_click(row_point(1, 15.0), Modifiers::default());
        assert_eq!(host.told(), [Event::Select(LIST, 1)]);
    }

    /// GPUI makes the drag on the move that crosses its threshold, in the bubble phase, after the capture-phase
    /// listeners ran: the window has it on record from that very move, so a release right after it places the row
    /// where the pointer is, and Esc right after it drops nothing.
    #[gpui::test]
    fn the_drag_is_on_from_the_move_that_made_it(cx: &mut TestAppContext) {
        let (host, view, mut cx) = sorted(cx);
        let above_first = row_point(0, 5.0);
        // One move: past the threshold and at its target at once.
        cx.simulate_mouse_down(row_point(2, 15.0), gpui::MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(above_first, gpui::MouseButton::Left, Modifiers::default());
        assert_eq!(slot(&view, &mut cx), Some(0), "on record from the first move, at the pointer");
        release(&mut cx, above_first);
        assert_eq!(host.told(), [dragged(2, 0, &FOUR)]);
        assert_eq!(host.rows(), ["丙", "甲", "乙", "丁"]);
        // Esc right after the first move.
        redraw(&view, &mut cx);
        cx.simulate_mouse_down(row_point(2, 15.0), gpui::MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(above_first, gpui::MouseButton::Left, Modifiers::default());
        assert!(on(&view, &mut cx));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!on(&view, &mut cx), "Esc ended the drag made by the move before it");
        release(&mut cx, above_first);
        assert_eq!(host.told(), [], "nothing dropped after Esc");
        assert_eq!(host.rows(), ["丙", "甲", "乙", "丁"]);
    }

    /// The rows change under a drag (the host refreshed the list): the drag ends when the change is drawn, and a
    /// change the window has not drawn yet is still seen at the drop. Neither moves anything: the drop would have
    /// placed another row.
    #[gpui::test]
    fn a_list_that_changed_under_the_drag_drops_nothing(cx: &mut TestAppContext) {
        let (host, view, mut cx) = sorted(cx);
        let below_last = row_point(4, 15.0);
        // 甲 toward the end; meanwhile 乙 is put first, and the window draws it.
        drag(&mut cx, row_point(0, 15.0), below_last);
        assert_eq!(slot(&view, &mut cx), Some(4));
        host.put(&["乙", "甲", "丙", "丁"]);
        redraw(&view, &mut cx);
        assert!(!on(&view, &mut cx), "the drag ended with the rows");
        release(&mut cx, below_last);
        assert_eq!(host.told(), []);
        assert_eq!(host.rows(), ["乙", "甲", "丙", "丁"]);
        // The rows change after the last draw, right before the release.
        drag(&mut cx, row_point(0, 15.0), below_last);
        assert_eq!(slot(&view, &mut cx), Some(4));
        host.put(&FOUR);
        release(&mut cx, below_last);
        assert_eq!(host.told(), [], "the drop saw the rows change");
        assert_eq!(host.rows(), FOUR);
        assert!(!on(&view, &mut cx));
        // Rows that stay as they were place as ever.
        redraw(&view, &mut cx);
        drag(&mut cx, row_point(0, 15.0), below_last);
        release(&mut cx, below_last);
        assert_eq!(host.told(), [dragged(0, 3, &FOUR)]);
    }

    /// A list longer than its frame scrolled under a still pointer during a drag: the slot and the drop follow the
    /// rows as they lie after the scroll, not the row the pointer was last moved over.
    #[gpui::test]
    fn a_scroll_under_the_still_pointer_moves_the_slot(cx: &mut TestAppContext) {
        let eight = ["一", "二", "三", "四", "五", "六", "七", "八"];
        let (host, view, mut cx) = sorted_with(cx, &eight);
        // 一 (row 0) to the upper half of the fifth visible row, 五: the slot before it.
        let at = row_point(4, 5.0);
        drag(&mut cx, row_point(0, 15.0), at);
        assert_eq!(slot(&view, &mut cx), Some(4));
        // The wheel turns two rows down; the pointer stays. The fifth visible row is now 七.
        cx.simulate_event(gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-2.0 * ROW))),
            modifiers: Modifiers::default(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        assert_eq!(slot(&view, &mut cx), Some(6), "the slot follows the scroll");
        release(&mut cx, at);
        assert_eq!(host.told(), [dragged(0, 5, &eight)]);
        assert_eq!(host.rows(), ["二", "三", "四", "五", "六", "一", "七", "八"]);
    }

    /// A release the window never saw (the pointer's capture went elsewhere) shows as a move with the button up:
    /// the drag ends, and the release that follows drops nothing. So does the window going inactive during a drag.
    #[gpui::test]
    fn a_move_with_the_button_up_or_the_window_going_inactive_ends_the_drag(cx: &mut TestAppContext) {
        let (host, view, mut cx) = sorted(cx);
        let above_first = row_point(0, 5.0);
        drag(&mut cx, row_point(2, 15.0), above_first);
        assert!(on(&view, &mut cx));
        cx.simulate_mouse_move(above_first, None::<gpui::MouseButton>, Modifiers::default());
        assert!(!on(&view, &mut cx), "a move with no button down ended the drag");
        release(&mut cx, above_first);
        assert_eq!(host.told(), []);
        assert_eq!(host.rows(), FOUR);
        // Another window takes the foreground.
        drag(&mut cx, row_point(2, 15.0), above_first);
        assert!(on(&view, &mut cx));
        cx.deactivate_window();
        assert!(!on(&view, &mut cx), "the window going inactive ended the drag");
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        release(&mut cx, above_first);
        assert_eq!(host.told(), []);
        assert_eq!(host.rows(), FOUR);
        // And the list still sorts.
        drag(&mut cx, row_point(2, 15.0), above_first);
        release(&mut cx, above_first);
        assert_eq!(host.told(), [dragged(2, 0, &FOUR)]);
    }

    /// The line that marks the slot is in sight on the page and on the selected row alike, in the light theme and
    /// the dark one: its colour against the page's, and its edges against the selection's accent, each in contrast
    /// (the ratio of relative luminances, 3 and over).
    #[test]
    fn the_slot_marker_contrasts_with_the_page_and_the_selected_row() {
        fn luminance(c: Hsla) -> f32 {
            let c = gpui::Rgba::from(c);
            let f = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
        }
        fn contrast(a: Hsla, b: Hsla) -> f32 {
            let (a, b) = (luminance(a), luminance(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        }
        for dark in [false, true] {
            let system = ft_prefs_core::palette::System { dark, high_contrast: None, transparency: false };
            let prefs = ft_prefs_core::prefs::Prefs::default();
            let t = Theme::from(ft_prefs_core::palette::Palette::resolve(prefs.theme, prefs.accent, system));
            assert_eq!(t.dark, dark, "the theme follows the system");
            let (core, edge) = marker_colours(&t);
            let (page, accent) = (Hsla::from(t.background), Hsla::from(t.selected_background));
            assert_ne!(core, accent, "dark {dark}: the line is not the selection's colour");
            assert!(contrast(core, page) >= 4.5, "dark {dark}: the line against the page: {}", contrast(core, page));
            assert!(contrast(edge, accent) >= 3.0, "dark {dark}: the line's edges against the selected row: {}", contrast(edge, accent));
        }
    }

    /// The button the host names gets the keyboard, once for each ask: Enter then presses it (a confirm row's 取消
    /// is its default, SAFE-404), and an ask already carried out does not take the keyboard back.
    #[gpui::test]
    fn the_button_the_host_names_gets_the_keyboard(cx: &mut TestAppContext) {
        let (host, view, mut cx) = shown(cx);
        enter(&mut cx);
        assert_eq!(host.told(), [], "nothing has the keyboard yet");
        host.focus.set(Some((CANCEL, 1)));
        view.update(&mut cx, |_, cx| cx.notify());
        cx.run_until_parked();
        enter(&mut cx);
        assert_eq!(host.told(), [Event::Click(CANCEL)], "Enter presses 取消");
        // The next button by Tab; the same ask, drawn again, leaves the keyboard there.
        cx.simulate_keystrokes("tab");
        view.update(&mut cx, |_, cx| cx.notify());
        cx.run_until_parked();
        enter(&mut cx);
        assert_eq!(host.told(), [Event::Click(OK)]);
    }
}
