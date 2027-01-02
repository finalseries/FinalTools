//! A plug-in's panel (08-plugins): the interface tree a plug-in describes, drawn under the input row in place of
//! the result lines with this crate's own components in the person's theme. The plug-in says what is there and
//! what it says; everything about size, colour and font is decided here.
//!
//! The panel is a part of the input window. The host puts the tree in the window's [`crate::input_window::Scene`]
//! as a [`PanelScene`]; what the person does to a component comes back as [`PanelEvent`] inside
//! [`crate::input_window::InputEvent::Panel`], naming the component by the id the plug-in gave it.
//!
//! **Keyboard.** The focus is GPUI's own: the input box, or one of the panel's controls (an enabled button or slider, a
//! text field, a list with rows, an enabled choice, a gallery with tiles, a spot of a picture), each with a focus handle kept by its id. Tab and Shift+Tab move through the box and
//! the controls in the tree's order; Up and Down do the same from the box and from a button or a text field, and
//! move the row inside a list; Left and Right choose between a list row and its buttons; Enter presses a button,
//! submits a text field or takes the chosen row or row button; Left and Right move a slider one step, Page Down and Page Up
//! ten, Home and End to its ends; Left and Right choose the option beside in a choice; the arrows choose the tile beside, above
//! and below in a gallery, and Up and Down leave it at its first and last row; Esc is the window's and closes the panel. A list's
//! selected row and chosen button, a text field's text and caret, and the panel's scroll offset live in state kept by
//! id, so a tree that replaces the one before keeps all of them wherever the ids are still there.
//!
//! **Sliders.** A press on the track brings the thumb there, a press on the thumb takes it where it is, and it follows the
//! pointer, outside the slider too, until the button is let go. A tree that comes meanwhile does not move it. The wheel
//! scrolls the panel and moves no slider.
//!
//! **Spots.** A picture has places that are pressed as buttons are, with the pointer or with Enter ([`spots`]).
//!
//! **Rings.** The slices around a middle ([`rings`]) are one stop: Left and Right go round in a ring, Up outwards to the largest slice in
//! the one the keyboard is on, Down inwards and to the middle at last. Enter or Space press it, and Backspace the middle where that leads
//! back.
//!
//! **Switches.** The cards of what is on or off ([`switches`]) leave the focus in the input box. While nothing is typed there the arrows
//! go from card to card, and the plug-in is told and marks the one they are on; Tab stops at each card and each of its choices.
//!
//! **Forms.** Space or Enter turns a focused toggle and opens a focused select, whose options are a menu ([`menu`]). A text
//! area has every key but Tab for itself: Enter is a new line there. Ctrl+Enter submits it on a panel without actions.
//!
//! **Actions.** A panel's actions stand in the bar at the bottom of the window ([`crate::footer`]). The first is taken by Ctrl+Enter wherever the focus is, and by Enter in
//! the input box; Ctrl+K opens the menu of all; each may have keys of its own.
//!
//! **Tickets.** A large panel may be a ticket ([`ticket`]): its parts are drawn on paper, and work as they do anywhere else.
//!
//! **Pages.** With the focus in the box Page Up and Page Down scroll the panel, and Up and Down too when it has no control.
//!
//! **Drops.** A drop zone takes files dragged in from outside (File Explorer): the paths whose extension the zone
//! accepts are told as [`PanelEvent::Dropped`], the first one alone when the zone takes one file. The host gives them
//! their ids and sizes; nothing about a file is read here. With one drop zone in the tree the whole panel takes the drop
//! for it.

use ft_common::tr;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use ft_plugin_core::document::{self, Block};
use ft_plugin_core::protocol::Level;
use ft_plugin_core::ui::{self, Kind, ListRow, Node, RowButton, TextStyle, Tile, TileState, Tree};
use gpui::{
    canvas, div, img, prelude::*, px, relative, uniform_list, AnyElement, App, Bounds, BoxShadow, Context, DispatchPhase, ElementId, Entity, ExternalPaths,
    FocusHandle, Focusable, FontWeight, Hsla, ImageSource, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, Pixels, Point, RenderImage, ScrollHandle, ScrollStrategy, SharedString, Subscription,
    UniformListScrollHandle, Window,
};

use crate::input_window::{InputEvent, InputHost, InputWindow, MARGIN};
use crate::listing;
use crate::picture::Picture;
use crate::text_field::{Snapshot, TextField, TextFieldEvent};
use crate::glass::{self, Glassy};
use crate::theme::Theme;

pub(crate) mod chat;
mod dials;
mod menu;
mod parts;
mod rings;
mod sound;
mod spots;
mod switches;
mod ticket;

#[cfg(test)]
pub(crate) use rings::At as RingsAt;

/// The panel's inner margin and the gap between a column's children.
pub const PAD: f32 = 12.0;
pub const GAP: f32 = 8.0;
/// Heights of the components, in logical units: what [`wanted_height`] adds up and what the drawing uses.
pub const BUTTON_HEIGHT: f32 = 28.0;
pub const FIELD_HEIGHT: f32 = 28.0;
pub const ZONE_HEIGHT: f32 = 88.0;
pub const SLIM_ZONE_HEIGHT: f32 = 34.0;
pub const ROW_HEIGHT: f32 = 44.0;
/// A list shows at most this many rows at once and scrolls for the rest; in a large panel it may be more ([`list_rows`]).
pub const LIST_ROWS: usize = 6;
/// The list's frame line, outside its rows, so the rows it shows are shown whole.
pub const LIST_BORDER: f32 = 1.0;
pub const PROGRESS_HEIGHT: f32 = 6.0;
pub const SLIDER_HEIGHT: f32 = 30.0;
/// A slider's thumb, a circle.
const THUMB: f32 = 16.0;
/// The width of a list that stands at the side of a large panel ([`side`]).
pub const SIDE_WIDTH: f32 = 248.0;
/// The least width in a row of what stretches there, and of a slider's track: where there is no room for both, the number
/// beside it is cut off instead.
const LEAST: f32 = 64.0;
pub const PICTURE_HEIGHT: f32 = 160.0;
pub const LARGE_PICTURE_HEIGHT: f32 = 300.0;
/// A gallery's tile: the picture's place, the line under it, and the frame and the padding above and below.
pub const TILE_PICTURE: f32 = 104.0;
pub const TILE_HEIGHT: f32 = TILE_PICTURE + SMALL_LINE + 8.0;
/// The box of an icon in a row: wide enough that a name drawn as a logo can be read.
pub const ICON_BOX: (f32, f32) = (40.0, 24.0);
pub const DIVIDER_HEIGHT: f32 = 1.0;
/// The notice strip under the tree, when the plug-in sent one.
pub const NOTICE_HEIGHT: f32 = 24.0;
/// A panel that can open a menu is at least this high, so that the menu shows a few of its items at once.
pub const MENU_ROOM: f32 = 220.0;
const BODY_FONT: f32 = 13.0;
const BODY_LINE: f32 = 20.0;
const TITLE_FONT: f32 = 17.0;
const TITLE_LINE: f32 = 24.0;
/// The one text a panel is about ([`TextStyle::Display`]).
const DISPLAY_FONT: f32 = 32.0;
const DISPLAY_LINE: f32 = 42.0;
const SMALL_FONT: f32 = 12.0;
const SMALL_LINE: f32 = 17.0;
const ICON: f32 = 28.0;
const ROW_BUTTON_HEIGHT: f32 = 24.0;
/// One sweep of a progress bar that only moves, in milliseconds.
const SWEEP_MS: f32 = 1_400.0;
/// The panel, whose one drop zone lights up wherever over it files are dragged.
const PANEL_GROUP: &str = "ft-plugin-panel-group";

/// A key that is the plug-in's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ForWindow {
    /// Nothing to tell for one that is told once and is only still held.
    pub event: Option<ui::Event>,
    /// It is told once however long it is held.
    pub once: bool,
}

/// What a key in the input box is over the plug-in's own window ([`Kind::Window`]): `None` when it is the box's or the host's.
/// With `keys` in the tree all are the plug-in's but Alt+F4, and none is told again.
pub(crate) fn for_window(pressed: &KeyDownEvent, empty: bool, tree: &Tree) -> Option<ForWindow> {
    let Kind::Window { back, keys, .. } = tree.root.kind else { return None };
    let (stroke, held) = (&pressed.keystroke, pressed.is_held);
    let (m, key) = (stroke.modifiers, stroke.key.as_str());
    let (plain, with) = (!m.control && !m.alt, m.control || m.alt);
    let function = key.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=24).contains(&n));
    let theirs = match key {
        "f4" if m.alt && !m.control => false,
        _ if keys => true,
        // AltGr is Ctrl and Alt, and writes a character where the keyboard's layout has one there.
        _ if pressed.prefer_character_input => false,
        "up" | "down" | "pageup" | "pagedown" | "enter" | "tab" => true,
        "escape" => back,
        "backspace" => back && empty && plain,
        "space" | "left" | "right" | "home" | "end" | "delete" if empty => true,
        "left" | "right" | "home" | "end" | "delete" | "insert" => false,
        "a" | "c" | "v" | "x" | "y" | "z" if m.control && !m.alt => false,
        _ if function => true,
        _ => with && key.chars().count() == 1 || with && key == "space",
    };
    if !theirs || m.platform && !keys {
        return None;
    }
    // Only what moves something goes on while it is held.
    let once = keys || !matches!(key, "up" | "down" | "left" | "right" | "pageup" | "pagedown" | "home" | "end");
    let event = (!(held && once)).then(|| ui::Event::Key { key: key.into(), ctrl: m.control, alt: m.alt, shift: m.shift, win: m.platform, held });
    Some(ForWindow { event, once })
}

/// What the host puts in the scene while a plug-in's panel is open.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelScene {
    /// The plug-in's tree, as it passed [`Tree::check`].
    pub tree: Rc<Tree>,
    /// The pictures the tree names, as far as the host has them: a plug-in's picture once it arrived, a dropped
    /// file once it was decoded. A picture not here is drawn as a placeholder.
    pub pictures: Vec<(ui::Picture, Picture)>,
    /// The plug-in's last notice, shown under the tree.
    pub notice: Option<Notice>,
    /// How wide the launcher is, in logical units: what the panel's height is told from.
    pub wide: f32,
    /// A large panel: how high it may be under the input row, in logical units, where the window is.
    pub room: Option<f32>,
    /// What the panel is at least high, in logical units, where its cards fill what is left ([`Kind::Dials`]'s `stays`).
    pub least: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    pub level: Level,
}

/// What the person did in the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelEvent {
    /// A component's event as the protocol names it.
    Component(ui::Event),
    /// Files dropped on drop zone `id`, every path as the drop gave it: the window's thread looks at none of them.
    /// The host leaves out folders and paths that are gone, then the ones the zone's `accept` does not take, then
    /// keeps the first when the zone takes one file, off the window's thread, and gives each its id and size.
    Dropped { id: String, paths: Vec<PathBuf> },
}

/// The height the tree asks for under the input row, in logical units, without knowing how any text wraps: the
/// host sizes the window by it (up to the placement's limit) and the panel scrolls for the rest.
pub fn wanted_height(scene: &PanelScene) -> f32 {
    let actions = scene.tree.listed_actions().map_or(0, |(_, all)| all.len());
    let least = if actions > 1 || has_select(&scene.tree.root) { MENU_ROOM } else { 0.0 };
    panel_height(scene, list_rows(scene)).max(least).max(if staying(&scene.tree.root).is_some() { scene.least } else { 0.0 })
}

/// The cards that make the tree as high as the one before it: the first that are to. What is left goes to them alone, or the
/// tree would be higher than that.
fn staying(node: &Node) -> Option<&str> {
    match &node.kind {
        Kind::Column { children } | Kind::Row { children } => children.iter().find_map(staying),
        Kind::Dials { stays: true, .. } => Some(&node.id),
        _ => None,
    }
}

/// The same for what is there alone, with lists of at most `rows` rows.
fn panel_height(scene: &PanelScene, rows: usize) -> f32 {
    let notice = if scene.notice.is_some() { NOTICE_HEIGHT } else { 0.0 };
    2.0 * PAD + height_with(&scene.tree.root, Sizes { rows, rings: rings::high(scene) }, parts::room(scene.wide)) + notice
}

/// How high what grows with the panel is: how many rows a list shows at most, and the rings.
#[derive(Clone, Copy)]
struct Sizes {
    rows: usize,
    rings: f32,
}

/// The list at the side of a large panel and the column beside it: a tree that is a row of just these two. The list is as high as
/// the panel and stays where it is, and the column scrolls beside it.
fn side(scene: &PanelScene) -> Option<(&Node, &Node)> {
    scene.room?;
    let Kind::Row { children } = &scene.tree.root.kind else { return None };
    match &children[..] {
        [list, column] if matches!(list.kind, Kind::List { .. }) && matches!(column.kind, Kind::Column { .. }) => Some((list, column)),
        _ => None,
    }
}

/// How many rows a list shows at once. In a large panel the only list has the room that everything else leaves.
fn list_rows(scene: &PanelScene) -> usize {
    fn lists(node: &Node) -> usize {
        match &node.kind {
            Kind::Column { children } | Kind::Row { children } => children.iter().map(lists).sum(),
            kind => usize::from(matches!(kind, Kind::List { .. })),
        }
    }
    let Some(room) = scene.room.filter(|_| lists(&scene.tree.root) == 1) else { return LIST_ROWS };
    let most = (room / ROW_HEIGHT) as usize;
    (LIST_ROWS..=most).rev().find(|rows| panel_height(scene, *rows) <= room).unwrap_or(LIST_ROWS)
}

fn has_select(node: &Node) -> bool {
    match &node.kind {
        Kind::Column { children } | Kind::Row { children } => children.iter().any(has_select),
        kind => matches!(kind, Kind::Select { .. }),
    }
}

/// The children that are drawn where they are: the actions and what says that this is a talk or a ticket are not, and leave
/// no gap.
fn in_place(children: &[Node]) -> impl Iterator<Item = &Node> {
    children.iter().filter(|c| !matches!(c.kind, Kind::Actions { .. } | Kind::Chat(_) | Kind::Ticket(_)))
}

/// What takes the room in a row that the others leave.
fn stretches(kind: &Kind) -> bool {
    matches!(kind, Kind::TextField { .. } | Kind::TextArea { .. } | Kind::Select { .. } | Kind::Document { .. } | Kind::DropZone { .. } | Kind::List { .. } | Kind::Progress { .. } | Kind::Slider { .. } | Kind::Text { .. })
}

/// About how wide `node` is where nothing makes it wider or narrower. 0 for what has no width of its own, as a picture.
fn own_width(node: &Node) -> f32 {
    let longest = |text: &str, font: f32| text.split('\n').map(|line| parts::wide(line, font)).fold(0.0, f32::max);
    match &node.kind {
        Kind::Column { children } => in_place(children).map(own_width).fold(0.0, f32::max),
        Kind::Row { children } => {
            let (count, sum) = in_place(children).fold((0usize, 0.0), |(n, sum), c| (n + 1, sum + own_width(c).max(if stretches(&c.kind) { LEAST } else { 0.0 })));
            sum + count.saturating_sub(1) as f32 * GAP
        }
        Kind::Text { text, style } => longest(
            text,
            match style {
                TextStyle::Body => BODY_FONT,
                TextStyle::Title => TITLE_FONT,
                TextStyle::Display => DISPLAY_FONT,
                TextStyle::Hint => SMALL_FONT,
            },
        ),
        Kind::Button { label, .. } => parts::wide(label, BODY_FONT) + 28.0,
        Kind::Toggle { label, check, .. } => parts::toggle_width(label, *check),
        Kind::Choice { label, options, .. } => {
            let parts = options.iter().map(|o| parts::wide(&o.label, SMALL_FONT + 1.0) + 22.0).sum::<f32>() + 4.0;
            parts + if label.is_empty() { 0.0 } else { parts::wide(label, SMALL_FONT) + GAP }
        }
        Kind::Icon { .. } => ICON_BOX.0,
        _ => 0.0,
    }
}

/// About how much of a row `room` wide each of its children that stretch has.
fn share(children: &[Node], room: f32) -> f32 {
    let (count, stretch, fixed) = in_place(children).fold((0usize, 0usize, 0.0), |(count, stretch, fixed), c| {
        if stretches(&c.kind) {
            (count + 1, stretch + 1, fixed)
        } else {
            (count + 1, stretch, fixed + own_width(c))
        }
    });
    ((room - count.saturating_sub(1) as f32 * GAP - fixed) / stretch.max(1) as f32).max(LEAST)
}

/// In a panel that is not large.
#[cfg(test)]
fn node_height(node: &Node, rows: usize, room: f32) -> f32 {
    height_with(node, Sizes { rows, rings: rings::SMALL }, room)
}

/// About how high `node` is in a place `room` wide.
fn height_with(node: &Node, sizes: Sizes, room: f32) -> f32 {
    match &node.kind {
        Kind::Column { children } => {
            let gaps = in_place(children).count().saturating_sub(1) as f32 * GAP;
            in_place(children).map(|c| height_with(c, sizes, room)).sum::<f32>() + gaps
        }
        Kind::Row { children } => {
            let share = share(children, room);
            let wide = |c: &Node| if stretches(&c.kind) { share } else { own_width(c).min(room) };
            children.iter().map(|c| height_with(c, sizes, wide(c))).fold(0.0, f32::max)
        }
        Kind::Text { text, style } => {
            let lines = text.split('\n').count() as f32;
            match style {
                TextStyle::Body => lines * BODY_LINE,
                TextStyle::Title => lines * TITLE_LINE,
                TextStyle::Hint => lines * SMALL_LINE,
                // So large that a long word alone goes on in the next line.
                TextStyle::Display => parts::lines(text, DISPLAY_FONT, room) * DISPLAY_LINE,
            }
        }
        Kind::Button { .. } => BUTTON_HEIGHT,
        Kind::TextField { .. } => FIELD_HEIGHT,
        Kind::DropZone { slim, .. } => {
            if *slim {
                SLIM_ZONE_HEIGHT
            } else {
                ZONE_HEIGHT
            }
        }
        Kind::Choice { .. } | Kind::Select { .. } => BUTTON_HEIGHT,
        Kind::Toggle { label, check, .. } => parts::toggle_height(label, *check, room),
        Kind::TextArea { lines, .. } => parts::area_height(*lines),
        Kind::Document { text } => parts::document_height(&document::parse(text), room),
        // In place of nothing: in a panel that is a talk or a ticket its parts are drawn by it.
        Kind::Actions { .. } | Kind::Chat(_) | Kind::Ticket(_) => 0.0,
        Kind::Unknown => SMALL_LINE,
        Kind::Gallery { tiles, columns, .. } => {
            let rows = tiles.len().div_ceil(usize::from(*columns).max(1)) as f32;
            (rows * (TILE_HEIGHT + GAP) - GAP).max(0.0)
        }
        Kind::Dials { dials, rest, .. } => dials::height(dials, rest),
        Kind::Rings(_) => sizes.rings,
        Kind::Switches { switches, .. } => switches::height(switches),
        Kind::List { rows } => rows.len().clamp(1, sizes.rows) as f32 * ROW_HEIGHT + 2.0 * LIST_BORDER,
        Kind::Progress { .. } => PROGRESS_HEIGHT,
        Kind::Window { height, .. } => *height as f32 - 2.0 * PAD,
        Kind::Slider { .. } => SLIDER_HEIGHT,
        Kind::Picture { caption, large, .. } => picture_height(*large) + if caption.is_empty() { 0.0 } else { SMALL_LINE },
        Kind::Icon { .. } => ICON_BOX.1,
        Kind::Divider => DIVIDER_HEIGHT,
    }
}

fn picture_height(large: bool) -> f32 {
    if large {
        LARGE_PICTURE_HEIGHT
    } else {
        PICTURE_HEIGHT
    }
}

/// The tree's drop zone, when it has just one.
fn only_zone(node: &Node) -> Option<&str> {
    fn zones<'a>(node: &'a Node, out: &mut Vec<&'a str>) {
        match &node.kind {
            Kind::Column { children } | Kind::Row { children } => children.iter().for_each(|c| zones(c, out)),
            Kind::DropZone { .. } => out.push(&node.id),
            _ => {}
        }
    }
    let mut out = Vec::new();
    zones(node, &mut out);
    if let [one] = out[..] { Some(one) } else { None }
}

/// Which of `count` an arrow key goes to from `at` (none chosen: the first), `columns` side by side; none when it goes no
/// further that way.
fn beside(key: &str, at: Option<usize>, count: usize, columns: usize) -> Option<usize> {
    let Some(at) = at else { return (count > 0).then_some(0) };
    let to = match key {
        "left" => at.checked_sub(1)?,
        "right" => at + 1,
        "up" => at.checked_sub(columns)?,
        // From the row before the last, the last row's end when it is shorter.
        "down" if at / columns < (count - 1) / columns => (at + columns).min(count - 1),
        _ => return None,
    };
    (to < count).then_some(to)
}

/// Whether a zone with these accepted extensions takes the file at `path`, by its name alone: every file when
/// `accept` is empty, else one whose extension (after the last dot, compared without regard to letter case) is
/// listed. It looks at nothing on disk: whether the path is a file is the host's to find out, off the window's thread.
pub fn takes(accept: &[String], path: &Path) -> bool {
    if accept.is_empty() {
        return true;
    }
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => accept.iter().any(|a| a.eq_ignore_ascii_case(ext)),
        None => false,
    }
}

/// The id of the tree's first switches.
pub(crate) fn switches_of(tree: &Tree) -> Option<&str> {
    switches::first(&tree.root).map(|(id, ..)| id)
}

/// The ids the Tab key stops at, in the tree's order: enabled buttons, sliders, choices, toggles and selects, text fields and
/// areas, lists with rows, galleries with tiles, rings, switches, and the spots of pictures as `picture/spot`.
pub fn focusable(tree: &Tree) -> Vec<String> {
    let mut out = Vec::new();
    collect_focusable(&tree.root, &mut out);
    out
}

fn collect_focusable(node: &Node, out: &mut Vec<String>) {
    match &node.kind {
        Kind::Column { children } | Kind::Row { children } => children.iter().for_each(|c| collect_focusable(c, out)),
        Kind::Button { enabled: true, .. } | Kind::Slider { enabled: true, .. } | Kind::TextField { .. } | Kind::TextArea { .. } => out.push(node.id.clone()),
        Kind::Choice { enabled: true, .. } | Kind::Toggle { enabled: true, .. } | Kind::Select { enabled: true, .. } => out.push(node.id.clone()),
        Kind::List { rows } if !rows.is_empty() => out.push(node.id.clone()),
        Kind::Gallery { tiles, .. } if !tiles.is_empty() => out.push(node.id.clone()),
        Kind::Dials { dials, rest, .. } => out.extend(dials::buttons(&node.id, dials, rest)),
        Kind::Switches { switches, .. } => out.extend(switches::stops(&node.id, switches)),
        Kind::Rings(r) if rings::has_stops(r) => out.push(node.id.clone()),
        Kind::Picture { spots, .. } => out.extend(spots.iter().map(|s| tile_of(&node.id, &s.id))),
        _ => {}
    }
}

/// The first slider that is enabled, in the tree's order.
pub(crate) fn first_slider(node: &Node) -> Option<&str> {
    match &node.kind {
        Kind::Column { children } | Kind::Row { children } => children.iter().find_map(first_slider),
        Kind::Slider { enabled: true, .. } => Some(&node.id),
        _ => None,
    }
}

/// Between two pictures of what moves on the dials and the rings for as long as they are there, or none.
pub(crate) fn glows(node: &Node, still: bool) -> Option<std::time::Duration> {
    match &node.kind {
        Kind::Column { children } | Kind::Row { children } => children.iter().filter_map(|c| glows(c, still)).min(),
        Kind::Dials { dials, rest, .. } => dials::pace(dials, rest, still),
        Kind::Rings(r) => rings::pace(r, still),
        _ => None,
    }
}

/// The first choice that asks for the arrows of the input box and is enabled, in the tree's order.
fn arrow_choice(node: &Node) -> Option<&str> {
    match &node.kind {
        Kind::Column { children } | Kind::Row { children } => children.iter().find_map(arrow_choice),
        Kind::Choice { enabled: true, arrows: true, .. } => Some(&node.id),
        _ => None,
    }
}

/// A text field of the panel: the field, and the value the tree last gave it (a tree whose value is the same leaves
/// what the person typed alone).
struct Field {
    entity: Entity<TextField>,
    value: String,
    _changes: Subscription,
}

/// What a tree says of a slider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Scale {
    value: i32,
    min: i32,
    max: i32,
    step: i32,
    enabled: bool,
}

impl Scale {
    /// How far along the track `value` is, from 0 to 1.
    fn part(&self, value: i32) -> f64 {
        (f64::from(value) - f64::from(self.min)) / (f64::from(self.max) - f64::from(self.min))
    }

    /// The number nearest to this part of the track: one a whole count of steps from `min`, or `max`.
    fn at(&self, part: f64) -> i32 {
        let far = part.clamp(0.0, 1.0) * (f64::from(self.max) - f64::from(self.min));
        let stepped = (f64::from(self.min) + (far / f64::from(self.step)).round() * f64::from(self.step)).min(f64::from(self.max));
        let far = f64::from(self.min) + far;
        // Exact: every whole number of 32 bits is one of these.
        if f64::from(self.max) - far < (far - stepped).abs() { self.max } else { stepped as i32 }
    }

    fn reaches(&self, value: i32) -> bool {
        (self.min..=self.max).contains(&value)
    }

    /// Where a key takes it from `value`; none for a key that is not a slider's.
    fn key(&self, value: i32, key: &str) -> Option<i32> {
        let steps = match key {
            "left" => -1,
            "right" => 1,
            "pagedown" => -10,
            "pageup" => 10,
            "home" => return Some(self.min),
            "end" => return Some(self.max),
            _ => return None,
        };
        let to = i64::from(value) + steps * i64::from(self.step);
        Some(to.clamp(i64::from(self.min), i64::from(self.max)) as i32)
    }
}

/// A slider of the panel: what the tree last said, and where the thumb is. A tree whose value is the same leaves the thumb
/// where the person put it.
struct Slide {
    scale: Scale,
    value: i32,
    /// The plug-in put it elsewhere while it was only held: it goes there with the next frame that finds it free, so that a
    /// press before that frame meets the thumb where it is seen.
    behind: bool,
}

/// Where along a track, in the window, a slider's thumb has its middle: from the first place on, and for how far. In 64
/// bits, for a scale may be longer than 32 are exact for.
fn run_of(track: Bounds<Pixels>) -> (f64, f64) {
    let thumb = f64::from(THUMB);
    (f64::from(f32::from(track.left())) + thumb / 2.0, f64::from(f32::from(track.size.width)) - thumb)
}

/// The pointer holds a slider's thumb.
struct Drag {
    id: String,
    /// How far right of the thumb's middle the pointer has it.
    grab: f64,
    /// Where the thumb goes ([`run_of`]) and from which number to which, when `grab` was measured.
    on: (f64, f64, i32, i32),
    /// Where in the window the pointer was last. While it stays there so does the number, which may be between two steps,
    /// though a new tree makes the track another length.
    at: Option<Pixels>,
    /// The tree's value when the thumb was taken.
    said: i32,
    /// The plug-in was told a number since.
    told: bool,
}

/// A list's keyboard state: the selected row by its id, and what Enter takes there: the row (`None`) or one of its
/// buttons, by the button's id (a tree that reorders the buttons keeps the same one chosen).
struct ListState {
    row: Option<String>,
    target: Option<String>,
    scroll: UniformListScrollHandle,
    /// The row index last brought into view, so a selection that stayed leaves the list where it was scrolled.
    shown: Option<usize>,
    /// The same of the row that is marked ([`Panel::chosen_row`]).
    marked: Option<usize>,
    /// Which line each row is where there are others between them, and how high a line is: the talks of a chat.
    slots: Option<(Vec<usize>, f32)>,
}

/// What a key did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Took {
    /// The panel handled the key.
    Handled,
    /// The same, and held on it is still that press, whatever the panel shows by then.
    Once,
    /// Not the panel's: the window goes on with it.
    No,
}

/// Which way the focus moves.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Next,
    Prev,
}

/// A key as the window got it: its name, whether Shift was down, whether it is held on, whether the input box has the focus
/// and no use for Left and Right (no text, or one that Enter was pressed on and that is still selected), and whether it has
/// the focus and the caret is at the end of its text.
#[derive(Clone, Copy)]
pub(crate) struct Stroke<'a> {
    pub key: &'a str,
    pub shift: bool,
    pub held: bool,
    pub box_idle: bool,
    pub box_end: bool,
}

/// The panel's state across frames, owned by the input window.
pub(crate) struct Panel {
    fields: HashMap<String, Field>,
    slides: HashMap<String, Slide>,
    drag: Option<Drag>,
    /// The spot of a picture that the left button went down on and still holds.
    pressed: Option<String>,
    /// Focus handles of the buttons, the sliders, the choices, the toggles, the selects, the lists, the galleries, the rings, the
    /// spots and the dials' buttons.
    handles: HashMap<String, FocusHandle>,
    /// The input box's, which the menu gives the focus back to.
    box_focus: FocusHandle,
    menu: Option<menu::Menu>,
    /// The open menu's.
    menu_focus: FocusHandle,
    /// What the documents say, read once for each tree.
    documents: HashMap<String, Rc<Vec<Block>>>,
    lists: HashMap<String, ListState>,
    scroll: ScrollHandle,
    /// The column beside the list at the side, as the last frame had it.
    beside: Option<String>,
    /// Where each component was drawn in the last frame, by id.
    drawn: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// The tree the state was last brought in line with.
    tree: Option<Rc<Tree>>,
    /// The pictures the last frame drew: one the scene no longer has is dropped from GPUI's atlas at once.
    images: Vec<Arc<RenderImage>>,
    started: Instant,
    /// The rings of the dials, on their way to what the tree says.
    turns: HashMap<String, dials::Turn>,
    /// The slices of rings on their way, and what of them is on.
    rings: rings::States,
    /// The list the pointer is over, and where, if there are rings of the same things.
    over_list: Option<(String, Point<Pixels>)>,
    /// The list and the row that the first press of a double one was on, if it was on a row.
    first_row: Option<(String, String)>,
    /// How loud what each slider is for is drawn.
    sounds: sound::Sounds,
    /// What a panel that is a talk has besides, and the window it is in.
    talk: chat::Talk,
    around: chat::Around,
    /// What a panel that is a ticket has besides.
    ticket: ticket::State,
}

impl Panel {
    pub(crate) fn new(box_focus: FocusHandle, cx: &mut App) -> Panel {
        Panel {
            box_focus,
            menu: None,
            menu_focus: cx.focus_handle(),
            documents: HashMap::new(),
            fields: HashMap::new(),
            slides: HashMap::new(),
            drag: None,
            pressed: None,
            handles: HashMap::new(),
            lists: HashMap::new(),
            scroll: ScrollHandle::new(),
            beside: None,
            drawn: Rc::default(),
            tree: None,
            images: Vec::new(),
            started: Instant::now(),
            turns: HashMap::new(),
            rings: HashMap::new(),
            over_list: None,
            first_row: None,
            sounds: sound::Sounds::default(),
            talk: chat::Talk::default(),
            around: chat::Around::default(),
            ticket: ticket::State::default(),
        }
    }

    /// Where component `id` was drawn in the last frame; a list's row as `list/row`, a row's button as
    /// `list/row/button`.
    #[cfg(test)]
    pub(crate) fn drawn(&self, id: &str) -> Option<Bounds<Pixels>> {
        self.drawn.borrow().get(id).copied()
    }

    /// The panel's scroll offset, as GPUI keeps it (negative downwards).
    #[cfg(test)]
    pub(crate) fn scroll_offset(&self) -> gpui::Point<Pixels> {
        self.scroll.offset()
    }

    #[cfg(test)]
    pub(crate) fn set_scroll_offset(&self, offset: gpui::Point<Pixels>) {
        self.scroll.set_offset(offset);
    }

    /// Where the panel's scrolling area was drawn in the last frame.
    #[cfg(test)]
    pub(crate) fn view_bounds(&self) -> Bounds<Pixels> {
        self.scroll.bounds()
    }

    /// List `id` scrolled as the wheel would.
    #[cfg(test)]
    pub(crate) fn set_list_offset(&self, id: &str, offset: gpui::Point<Pixels>) {
        if let Some(state) = self.lists.get(id) {
            state.scroll.0.borrow().base_handle.set_offset(offset);
        }
    }

    /// Whether row `i` of list `id` is wholly in sight.
    #[cfg(test)]
    pub(crate) fn row_seen(&self, id: &str, i: usize) -> bool {
        self.row_in_sight(id, i)
    }

    /// The selected row of list `id`, as its id.
    #[cfg(test)]
    pub(crate) fn selected_row(&self, id: &str) -> Option<String> {
        self.lists.get(id).and_then(|l| l.row.clone())
    }

    /// Where slider `id`'s thumb is.
    #[cfg(test)]
    pub(crate) fn slid(&self, id: &str) -> Option<i32> {
        self.slides.get(id).map(|s| s.value)
    }

    /// The text of field `id`.
    #[cfg(test)]
    pub(crate) fn field_text(&self, id: &str, cx: &App) -> Option<String> {
        self.fields.get(id).map(|f| f.entity.read(cx).text().to_string())
    }

    /// What field `id` draws for its text.
    #[cfg(test)]
    pub(crate) fn field_shown(&self, id: &str, cx: &App) -> Option<String> {
        self.fields.get(id).map(|f| f.entity.read(cx).shown())
    }

    /// The panel closed: everything kept by id goes, its pictures leave GPUI's atlas, and the next panel starts
    /// afresh.
    pub(crate) fn clear(&mut self, window: &mut Window) {
        for image in self.images.drain(..) {
            let _ = window.drop_image(image);
        }
        self.fields.clear();
        self.slides.clear();
        self.drag = None;
        self.pressed = None;
        self.handles.clear();
        self.lists.clear();
        self.menu = None;
        self.documents.clear();
        self.turns.clear();
        self.rings.clear();
        self.over_list = None;
        self.sounds.clear();
        self.scroll = ScrollHandle::new();
        self.beside = None;
        self.talk.clear(window);
        self.ticket = ticket::State::default();
        self.drawn.borrow_mut().clear();
        self.tree = None;
    }

    /// When the panel is to be drawn again for what can be heard.
    pub(crate) fn sound_pace(&self, still: bool) -> Option<std::time::Duration> {
        self.sounds.pace(still)
    }

    /// The id of the panel's control that has the focus, if the focus is in the panel.
    pub(crate) fn focused(&self, window: &Window, cx: &App) -> Option<String> {
        if let Some((id, _)) = self.handles.iter().find(|(_, h)| h.is_focused(window)) {
            return Some(id.clone());
        }
        self.fields.iter().find(|(_, f)| f.entity.read(cx).focus_handle(cx).is_focused(window)).map(|(id, _)| id.clone())
    }

    /// Whether the focused panel text field holds an input method's uncommitted text.
    pub(crate) fn composing(&self, window: &Window, cx: &App) -> bool {
        self.fields.values().any(|f| {
            let field = f.entity.read(cx);
            field.focus_handle(cx).is_focused(window) && field.composing()
        })
    }

    /// Brings the state in line with the scene's tree: fields made or given their new value, lists given their
    /// first row when the selected one went, and the state of ids no longer there dropped. `true` when the control
    /// that had the focus is gone, so the focus must go back to the input box. One that is of another kind now, such as a
    /// button in whose place a text field came, keeps it.
    pub(crate) fn sync(&mut self, scene: &PanelScene, host: &Rc<dyn InputHost>, window: &mut Window, cx: &mut Context<InputWindow>) -> bool {
        let held = self.drag.as_ref().map(|d| d.id.as_str());
        for (_, slide) in self.slides.iter_mut().filter(|(id, s)| s.behind && held != Some(id.as_str())) {
            (slide.value, slide.behind) = (slide.scale.value, false);
        }
        if self.tree.as_ref().is_some_and(|t| Rc::ptr_eq(t, &scene.tree) || **t == *scene.tree) {
            return false;
        }
        let focused = self.focused(window, cx);
        let mut fields = HashMap::new();
        let mut lists = HashMap::new();
        let mut scales = HashMap::new();
        let mut buttons = Vec::new();
        collect(&scene.tree.root, &mut fields, &mut lists, &mut scales, &mut buttons);
        // A ring that went is forgotten, or whatever ids a plug-in thinks of would add up.
        let mut rings = HashSet::new();
        dials::rings_under(&scene.tree.root, &mut rings);
        self.turns.retain(|ring, _| rings.contains(ring));
        // Fields: kept by id with what the person typed, unless the tree's value moved. One of a line that has many now, or the
        // other way round, is another field that goes on with the same text, as far as it can have it.
        let mut turned = HashMap::new();
        for (id, f) in &self.fields {
            let field = f.entity.read(cx);
            if fields.get(id).is_some_and(|s| s.lines != field.has_lines() && s.value == f.value) {
                turned.extend(field.typed().map(|t| (id.clone(), t)));
            }
        }
        self.fields.retain(|id, f| fields.get(id).is_some_and(|spec| spec.lines == f.entity.read(cx).has_lines()));
        for (id, FieldSpec { value, placeholder, masked, lines }) in fields {
            match self.fields.get_mut(&id) {
                Some(f) => {
                    if f.value != value {
                        f.value = value.clone();
                        f.entity.update(cx, |field, cx| field.set_text(&value, cx));
                    }
                    f.entity.update(cx, |field, cx| {
                        field.set_placeholder(&placeholder, cx);
                        field.set_masked(masked, cx);
                    });
                }
                None => {
                    let typed = turned.remove(&id);
                    // The plug-in knows the text with its line breaks, if it does.
                    let news = !lines && typed.as_ref().is_some_and(Snapshot::has_breaks);
                    let entity = cx.new(|cx| {
                        let mut f = TextField::new(SharedString::from(placeholder), px(BODY_FONT), cx).limit(ui::MAX_VALUE);
                        if lines {
                            f = f.lines();
                        }
                        f.set_masked(masked, cx);
                        f.set_text(&value, cx);
                        if let Some(typed) = typed {
                            f.go_on_with(if lines { typed } else { typed.in_one_line() }, cx);
                        }
                        f
                    });
                    let (host, for_id) = (host.clone(), id.clone());
                    let changes = cx.subscribe(&entity, move |_: &mut InputWindow, field, event: &TextFieldEvent, cx| {
                        if *event == TextFieldEvent::Changed {
                            let value = field.read(cx).committed();
                            host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::Changed { id: for_id.clone(), value })));
                        }
                    });
                    if news {
                        entity.update(cx, |_, cx| cx.emit(TextFieldEvent::Changed));
                    }
                    self.fields.insert(id, Field { entity, value, _changes: changes });
                }
            }
        }
        // Sliders: as the fields, and one the pointer holds stays under it, unless it no longer goes there.
        self.slides.retain(|id, _| scales.contains_key(id));
        self.sounds.keep(&scales.keys().collect());
        if self.drag.as_ref().is_some_and(|d| !scales.get(&d.id).is_some_and(|s| s.enabled && self.slides.get(&d.id).is_some_and(|slide| s.reaches(slide.value)))) {
            self.drag = None;
        }
        for (id, scale) in scales {
            let held = self.drag.as_ref().is_some_and(|d| d.id == id);
            let slide = self.slides.entry(id).or_insert(Slide { scale, value: scale.value, behind: false });
            if !held && (slide.scale.value != scale.value || !scale.enabled) || !scale.reaches(slide.value) {
                (slide.value, slide.behind) = (scale.value, false);
            }
            slide.scale = scale;
        }
        // Lists: the selected row stays while it is there; otherwise the first row.
        self.lists.retain(|id, _| lists.contains_key(id));
        for (id, rows) in lists {
            let state = self.lists.entry(id).or_insert_with(|| ListState { row: None, target: None, scroll: UniformListScrollHandle::new(), shown: None, marked: None, slots: None });
            if let Some(row) = state.row.as_ref().and_then(|id| rows.iter().find(|row| &row.id == id)) {
                if state.target.as_ref().is_some_and(|id| !row.buttons.iter().any(|b| &b.id == id)) {
                    state.target = None;
                }
            } else {
                // Button ids are local to a row.
                state.row = rows.first().map(|row| row.id.clone());
                state.target = None;
            }
        }
        // Buttons, sliders, choices, galleries, rings, spots and lists share the handles.
        let handled: Vec<String> = buttons.into_iter().chain(self.lists.keys().cloned()).collect();
        self.handles.retain(|id, _| handled.contains(id));
        self.pressed = self.pressed.take().filter(|key| handled.contains(key));
        for id in handled {
            self.handles.entry(id).or_insert_with(|| cx.focus_handle());
        }
        self.documents.clear();
        read_documents(&scene.tree.root, &mut self.documents);
        self.tree = Some(scene.tree.clone());
        self.follow_menu(&scene.tree, window, cx);
        focused.is_some_and(|id| self.focused(window, cx).is_none() && !self.focus(&id, window, cx))
    }

    /// The left button went down on slider `id`'s track, `at` this place in the window.
    fn press(&mut self, id: &str, at: Point<Pixels>, host: &Rc<dyn InputHost>) {
        let (Some(slide), Some(track)) = (self.slides.get(id), self.drawn.borrow().get(&track_of(id)).copied()) else { return };
        let (first, room) = run_of(track);
        let off = f64::from(f32::from(at.x)) - (first + room * slide.scale.part(slide.value));
        let on_thumb = off.hypot(f64::from(f32::from(at.y - track.center().y))) <= f64::from(THUMB / 2.0);
        self.drag = Some(Drag { id: id.to_string(), grab: if on_thumb { off } else { 0.0 }, on: (first, room, slide.scale.min, slide.scale.max), at: on_thumb.then_some(at.x), said: slide.scale.value, told: false });
        if !on_thumb {
            self.dragged(at.x, host);
        }
    }

    /// The pointer that holds a thumb is at `x` in the window. Whether the thumb moved.
    fn dragged(&mut self, x: Pixels, host: &Rc<dyn InputHost>) -> bool {
        let Some(drag) = &mut self.drag else { return false };
        let (Some(slide), Some(track)) = (self.slides.get_mut(&drag.id), self.drawn.borrow().get(&track_of(&drag.id)).copied()) else { return false };
        let (first, room) = run_of(track);
        if room <= 0.0 {
            return false;
        }
        // A new tree made the track another length or the scale another: the thumb is where that puts its number, and goes on
        // from there.
        let on = (first, room, slide.scale.min, slide.scale.max);
        if let Some(at) = drag.at.filter(|_| drag.on != on) {
            drag.grab = f64::from(f32::from(at)) - (first + room * slide.scale.part(slide.value));
        }
        drag.on = on;
        let from = drag.at.replace(x);
        let to = slide.scale.at((f64::from(f32::from(x)) - drag.grab - first) / room);
        // Never against the pointer: the step nearest to a number between two may be the one behind it.
        let to = match from.map(|from| x.partial_cmp(&from)) {
            Some(Some(Ordering::Greater)) => to.max(slide.value),
            Some(Some(Ordering::Less)) => to.min(slide.value),
            Some(_) => slide.value,
            None => to,
        };
        if to == slide.value {
            return false;
        }
        (slide.value, slide.behind, drag.told) = (to, false, true);
        host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::Slid { id: drag.id.clone(), value: to, done: false })));
        true
    }

    /// The pointer let go of the thumb, if it held one: the plug-in is told where it was left. A thumb that was only held
    /// goes where the plug-in put it meanwhile. Whether it is to be drawn again for that.
    fn let_go(&mut self, host: &Rc<dyn InputHost>) -> bool {
        let Some(drag) = self.drag.take() else { return false };
        let Some(slide) = self.slides.get_mut(&drag.id) else { return false };
        if drag.told {
            host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::Slid { id: drag.id, value: slide.value, done: true })));
            return false;
        }
        slide.behind |= slide.scale.value != drag.said;
        slide.behind
    }

    /// Gives the focus to control `id` of the tree (a button, a slider, a text field or a list), if it is one.
    pub(crate) fn focus(&mut self, id: &str, window: &mut Window, cx: &mut App) -> bool {
        if let Some(h) = self.handles.get(id) {
            window.focus(h, cx);
            return true;
        }
        if let Some(f) = self.fields.get(id) {
            let h = f.entity.read(cx).focus_handle(cx);
            window.focus(&h, cx);
            return true;
        }
        false
    }

    /// Moves the focus one stop from `from` (`None`: the input box). The order is the box, then the controls in
    /// the tree's order, round and round. `None` says the box is next.
    fn step(&mut self, tree: &Tree, from: Option<&str>, step: Step, window: &mut Window, cx: &mut App) -> Option<String> {
        let stops = focusable(tree);
        if stops.is_empty() {
            return None;
        }
        let at = from.and_then(|id| stops.iter().position(|s| s == id));
        let to = match (step, at) {
            (Step::Next, None) => Some(0),
            (Step::Next, Some(i)) if i + 1 < stops.len() => Some(i + 1),
            (Step::Next, Some(_)) => None,
            (Step::Prev, None) => Some(stops.len() - 1),
            (Step::Prev, Some(0)) => None,
            (Step::Prev, Some(i)) => Some(i - 1),
        };
        match to {
            Some(i) => {
                let id = stops[i].clone();
                self.focus(&id, window, cx);
                self.reveal(&id);
                Some(id)
            }
            None => None,
        }
    }

    /// Scrolls the panel the least that brings control `id` wholly into sight (its top, when it is taller than the
    /// panel), by where the last frame drew it: a control the keyboard moved to is always one the person sees.
    pub(crate) fn reveal(&self, id: &str) {
        if self.talk.fixed.contains(id) {
            return;
        }
        let Some(b) = self.drawn.borrow().get(id).copied() else { return };
        self.reveal_bounds(b);
    }

    /// Scrolls the panel down by `by`, or up, as far as it goes.
    fn scroll_by(&self, by: Pixels) {
        let mut offset = self.scroll.offset();
        offset.y = (offset.y - by).min(px(0.0)).max(-self.scroll.max_offset().y);
        self.scroll.set_offset(offset);
    }

    /// Scrolls the panel the least that brings `b` (in the window, as drawn) wholly into sight, or its top when it is
    /// taller than the panel.
    fn reveal_bounds(&self, b: Bounds<Pixels>) {
        let view = self.scroll.bounds();
        if view.size.height <= px(0.0) {
            return;
        }
        let mut offset = self.scroll.offset();
        if b.top() < view.top() || b.size.height > view.size.height {
            offset.y += view.top() - b.top();
        } else if b.bottom() > view.bottom() {
            offset.y -= b.bottom() - view.bottom();
        } else {
            return;
        }
        let max = self.scroll.max_offset();
        offset.y = offset.y.min(px(0.0)).max(-max.y);
        self.scroll.set_offset(offset);
    }

    /// Where row `i` of list `id` is now, in the window, by the list's own scroll (every row is [`ROW_HEIGHT`] tall),
    /// with the list's own visible area; `None` before the list was drawn.
    fn row_place(&self, id: &str, i: usize) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
        if self.ticket.lists.contains(id) {
            // On a ticket a list has no scrolling area of its own, and its rows are side by side.
            let row = rows_of(self.tree.as_ref()?, id).get(i)?.id.clone();
            let place = self.drawn.borrow().get(&tile_of(id, &row)).copied()?;
            return Some((place, place));
        }
        let state = self.lists.get(id)?;
        let handle = state.scroll.0.borrow();
        let list = handle.base_handle.bounds();
        if list.size.height <= px(0.0) {
            return None;
        }
        let (line, high) = state.slots.as_ref().map_or((i, ROW_HEIGHT), |(lines, high)| (lines.get(i).copied().unwrap_or(i), *high));
        let top = list.top() + px(line as f32 * high) + handle.base_handle.offset().y;
        Some((Bounds { origin: gpui::point(list.origin.x, top), size: gpui::size(list.size.width, px(high)) }, list))
    }

    /// Whether row `i` of list `id` is wholly in sight: inside the list's own scrolling area and inside the panel's
    /// (`true` before the list was drawn).
    fn row_in_sight(&self, id: &str, i: usize) -> bool {
        let Some((row, list)) = self.row_place(id, i) else { return true };
        let inside = |b: Bounds<Pixels>, v: Bounds<Pixels>| b.top() >= v.top() - px(0.5) && b.bottom() <= v.bottom() + px(0.5);
        let panel = self.scroll.bounds();
        // Beside a talk the list does not scroll with it.
        let aside = self.lists.get(id).is_some_and(|l| l.slots.is_some());
        inside(row, list) && (aside || panel.size.height <= px(0.0) || inside(row, panel))
    }

    /// Brings row `i` of list `id` wholly into sight: the list scrolls the least that puts the row inside it, then
    /// the panel scrolls the least that shows the row where it then is.
    fn reveal_row(&self, id: &str, i: usize) {
        let Some(state) = self.lists.get(id) else { return };
        let Some((row, list)) = self.row_place(id, i) else { return };
        let shift = if row.top() < list.top() {
            list.top() - row.top()
        } else if row.bottom() > list.bottom() {
            list.bottom() - row.bottom()
        } else {
            px(0.0)
        };
        let moved = {
            let handle = state.scroll.0.borrow();
            let mut offset = handle.base_handle.offset();
            let before = offset.y;
            let max = handle.base_handle.max_offset();
            offset.y = (offset.y + shift).min(px(0.0)).max(-max.y);
            handle.base_handle.set_offset(offset);
            offset.y - before
        };
        if state.slots.is_none() {
            self.reveal_bounds(Bounds { origin: gpui::point(row.origin.x, row.top() + moved), size: row.size });
        }
    }

    /// Whether control `id` is wholly in sight in the last frame drawn, as far as the panel knows (`true` when it
    /// was not recorded).
    fn in_sight(&self, id: &str) -> bool {
        if self.talk.fixed.contains(id) {
            return true;
        }
        let Some(b) = self.drawn.borrow().get(id).copied() else { return true };
        let view = self.scroll.bounds();
        view.size.height <= px(0.0) || (b.top() >= view.top() - px(0.5) && b.bottom() <= view.bottom() + px(0.5))
    }

    /// A key while the panel is open, from the window's capture of it. `in_box` says the input box has the focus;
    /// the window has already taken Esc, so what comes here is the rest. `None` from [`Took::Handled`] with a
    /// focus move to the box is told by the return of `moved_to_box`.
    pub(crate) fn key(&mut self, stroke: Stroke<'_>, tree: &Tree, in_box: bool, host: &Rc<dyn InputHost>, window: &mut Window, cx: &mut App) -> (Took, bool) {
        let Stroke { key, shift, held, box_idle, box_end } = stroke;
        let focused = if in_box { None } else { self.focused(window, cx) };
        if !in_box && focused.is_none() {
            // The focus is somewhere that is neither the box nor a control of ours: not this panel's key.
            return (Took::No, false);
        }
        if key != "tab" && self.in_lines(window, cx) {
            return (Took::No, false);
        }
        if in_box {
            let page = self.scroll.bounds().size.height * 0.9;
            let by = match key {
                "pageup" => Some(-page),
                "pagedown" => Some(page),
                "up" | "down" if focusable(tree).is_empty() => Some(px(if key == "up" { -3.0 } else { 3.0 } * BODY_LINE)),
                _ => None,
            };
            if let Some(by) = by {
                self.scroll_by(by);
                return (Took::Handled, false);
            }
        }
        // At the end of the text the caret has the least use for them: a choice that asks for them has them first.
        if box_end && !shift && matches!(key, "left" | "right") {
            if let Some(id) = arrow_choice(&tree.root) {
                // One held since before the caret came here chooses nothing.
                if !held {
                    self.pick(id, key, tree, host);
                }
                return (Took::Once, false);
            }
        }
        // With nothing in the box for the caret to go through, the arrows go from one switch to the next.
        if box_idle && !shift && matches!(key, "left" | "right" | "up" | "down") {
            if let Some((id, all, at)) = switches::first(&tree.root) {
                if let Some(to) = switches::beside(key, at, all) {
                    self.reveal(&tile_of(id, to));
                    host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::Chosen { id: id.into(), option: to.into() })));
                    return (Took::Handled, false);
                }
                // Under the last of them is what comes after them.
                let last = switches::stops(id, all).last();
                let after = focusable(tree).last() != last.as_ref();
                let to_box = key == "down" && after && self.step(tree, last.as_deref(), Step::Next, window, cx).is_none();
                return (Took::Handled, to_box);
            }
        }
        // With nothing in the box for the caret to go through, Left and Right are the first slider's.
        let lent = if box_idle && !shift && matches!(key, "left" | "right") { first_slider(&tree.root) } else { None };
        if let Some(id) = focused.as_deref().or(lent) {
            if let Some(to) = self.slides.get(id).and_then(|s| s.scale.key(s.value, key)) {
                if !self.in_sight(id) {
                    // As Enter: nothing the person cannot see.
                    self.reveal(id);
                } else if self.drag.as_ref().is_none_or(|d| d.id != id) {
                    if let Some(slide) = self.slides.get_mut(id).filter(|s| s.value != to) {
                        (slide.value, slide.behind) = (to, false);
                        host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::Slid { id: id.to_string(), value: to, done: true })));
                    }
                }
                return (Took::Handled, false);
            }
        }
        if let Some(id) = focused.as_deref() {
            if self.ring_key(id, key, held, tree, host) {
                return (Took::Handled, false);
            }
            if matches!(key, "left" | "right" | "up" | "down" | "enter") && self.pick(id, key, tree, host) {
                return (Took::Handled, false);
            }
        }
        let mut to_box = false;
        let mut go = |this: &mut Panel, step: Step, window: &mut Window, cx: &mut App| {
            if this.step(tree, focused.as_deref(), step, window, cx).is_none() {
                to_box = true;
            }
        };
        match key {
            "tab" => go(self, if shift { Step::Prev } else { Step::Next }, window, cx),
            "down" | "up" => {
                let list = focused.as_deref().filter(|id| self.lists.contains_key(*id)).map(str::to_string);
                match list {
                    Some(id) => {
                        let rows = rows_of(tree, &id);
                        let Some(state) = self.lists.get_mut(&id) else { return (Took::No, false) };
                        let at = state.row.as_ref().and_then(|r| rows.iter().position(|x| &x.id == r)).unwrap_or(0);
                        let to = if key == "down" { (at + 1).min(rows.len().saturating_sub(1)) } else { at.saturating_sub(1) };
                        if let Some(row) = rows.get(to) {
                            if state.row.as_ref() != Some(&row.id) {
                                // Another row: the choice is the row again.
                                state.target = None;
                            }
                            state.row = Some(row.id.clone());
                        }
                        // The row the keys moved to is the one brought into sight, not the list's top.
                        self.reveal_row(&id, to);
                    }
                    None => go(self, if key == "down" { Step::Next } else { Step::Prev }, window, cx),
                }
            }
            "left" | "right" => {
                let Some(id) = focused.as_deref().filter(|id| self.lists.contains_key(*id)).map(str::to_string) else { return (Took::No, false) };
                let rows = rows_of(tree, &id);
                let Some(state) = self.lists.get_mut(&id) else { return (Took::No, false) };
                let buttons: Vec<String> = state.row.as_ref().and_then(|r| rows.iter().find(|x| &x.id == r)).map(|r| r.buttons.iter().map(|b| b.id.clone()).collect()).unwrap_or_default();
                // 0 is the row, 1 on its buttons.
                let at = state.target.as_ref().and_then(|t| buttons.iter().position(|b| b == t)).map_or(0, |i| i + 1);
                let to = if key == "right" { (at + 1).min(buttons.len()) } else { at.saturating_sub(1) };
                state.target = to.checked_sub(1).map(|b| buttons[b].clone());
            }
            "enter" => {
                let Some(id) = focused else { return (Took::No, false) };
                if self.lists.contains_key(&id) {
                    let rows = rows_of(tree, &id);
                    let Some(at) = self.lists.get(&id).and_then(|s| s.row.as_ref()).and_then(|r| rows.iter().position(|x| &x.id == r)) else {
                        return (Took::Handled, false);
                    };
                    if !self.row_in_sight(&id, at) {
                        // The selected row itself, not the list around it, must be seen: a list taller than the panel
                        // or a row scrolled away with the wheel is brought into sight first, and Enter takes nothing
                        // the person cannot see.
                        self.reveal_row(&id, at);
                        return (Took::Handled, false);
                    }
                    self.talk.pressed(true);
                    let row = &rows[at];
                    let target = self.lists.get(&id).and_then(|s| s.target.clone());
                    let event = match target.as_ref().and_then(|t| row.buttons.iter().find(|b| &b.id == t)) {
                        Some(b) => ui::Event::RowButton { list: id, row: row.id.clone(), button: b.id.clone() },
                        None => ui::Event::RowClicked { list: id, row: row.id.clone() },
                    };
                    host.event(InputEvent::Panel(PanelEvent::Component(event)));
                    return (Took::Handled, false);
                }
                if !self.in_sight(&id) {
                    // Scrolled out of sight since it took the focus: Enter brings it back first, and does nothing
                    // the person cannot see.
                    self.reveal(&id);
                    return (Took::Handled, false);
                }
                if let Some(f) = self.fields.get(&id) {
                    let value = f.entity.read(cx).committed();
                    host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::Submitted { id, value })));
                } else if matches!(tree.find(&id).map(|n| &n.kind), Some(Kind::Button { enabled: true, .. })) {
                    host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::Clicked { id })));
                } else if let Some(event) = dials::pressed(&id).filter(|e| matches!(e, ui::Event::RowButton { list, row, button } if tree.card_has(list, row, button))) {
                    host.event(InputEvent::Panel(PanelEvent::Component(event)));
                } else if let Some((list, row)) = id.split_once('/').filter(|(of, card)| tree.is_card(of, card)) {
                    host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::RowClicked { list: list.into(), row: row.into() })));
                } else if let Some((of, spot)) = id.split_once('/').filter(|(of, spot)| tree.has_spot(of, spot) && self.drawn.borrow().contains_key(&id)) {
                    // One that is drawn: without its picture a spot is nowhere.
                    host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::SpotClicked { id: of.into(), spot: spot.into() })));
                }
            }
            _ => return (Took::No, false),
        }
        (Took::Handled, to_box)
    }

    /// A key on a choice or a gallery that has the focus, or on a choice that has the box's arrows. False when it is neither, or for Up and Down where they leave it.
    fn pick(&mut self, id: &str, key: &str, tree: &Tree, host: &Rc<dyn InputHost>) -> bool {
        let tell = |event| host.event(InputEvent::Panel(PanelEvent::Component(event)));
        match tree.find(id).map(|n| &n.kind) {
            Some(Kind::Choice { options, chosen, .. }) => {
                if matches!(key, "up" | "down") {
                    return false;
                }
                // The option the key goes from, not all of them: they may be more lines than the panel has.
                let at = options.iter().position(|o| o.id == *chosen);
                let from = options.get(at.unwrap_or(0)).map_or(id.into(), |o| tile_of(id, &o.id));
                if !self.in_sight(&from) {
                    // As Enter on a button: nothing the person cannot see.
                    self.reveal(&from);
                } else if key != "enter" {
                    if let Some(to) = beside(key, at, options.len(), options.len()) {
                        self.talk.pressed(false);
                        self.reveal(&tile_of(id, &options[to].id));
                        tell(ui::Event::Chosen { id: id.into(), option: options[to].id.clone() });
                    }
                }
                true
            }
            Some(Kind::Gallery { tiles, columns, chosen }) => {
                let at = tiles.iter().position(|t| t.id == *chosen);
                if key == "enter" {
                    // The chosen tile again, which another part of the panel may no longer show. None chosen, nothing told.
                    if let Some(tile) = at.map(|at| &tiles[at]) {
                        let place = tile_of(id, &tile.id);
                        if self.in_sight(&place) {
                            tell(ui::Event::TileClicked { id: id.into(), tile: tile.id.clone() });
                        } else {
                            self.reveal(&place);
                        }
                    }
                    return true;
                }
                match beside(key, at, tiles.len(), usize::from(*columns)).and_then(|to| tiles.get(to)) {
                    Some(tile) => {
                        self.reveal(&tile_of(id, &tile.id));
                        tell(ui::Event::TileClicked { id: id.into(), tile: tile.id.clone() });
                        true
                    }
                    None => !matches!(key, "up" | "down"),
                }
            }
            _ => false,
        }
    }

    /// The panel as an element: the tree inside a scrolling box, then the notice strip.
    pub(crate) fn render(&mut self, scene: &PanelScene, still: bool, host: &Rc<dyn InputHost>, t: &Theme, window: &mut Window, cx: &mut Context<InputWindow>) -> AnyElement {
        // A picture the host let go (its file removed, its tree gone) leaves GPUI's atlas too.
        let now: Vec<Arc<RenderImage>> = scene.pictures.iter().map(|(_, p)| p.0.clone()).collect();
        for image in std::mem::take(&mut self.images) {
            if !now.iter().any(|n| n.id == image.id) {
                let _ = window.drop_image(image);
            }
        }
        self.images = now;
        self.drop_menu(window);
        let zone = only_zone(&scene.tree.root).map(str::to_string);
        let look = Look { one_zone: zone.is_some(), still, ..Look::of(t) };
        let mut animate = self.follow_rings(scene, &look, window, cx);
        let talk = self.talk(scene, host, &look, window, cx, &mut animate);
        let is_talk = talk.is_some();
        let ticket = self.ticket(scene, host, &look, window, cx, &mut animate);
        let (beside, main) = side(scene).map_or((None, &scene.tree.root), |(list, column)| (Some(list), column));
        let beside = beside.filter(|_| !is_talk).map(|list| {
            let Kind::List { rows } = &list.kind else { unreachable!("a list is at the side") };
            let frame = recorder(self.drawn.clone(), list.id.clone());
            let rows = self.list(&list.id, rows, scene, host, &look, window, cx);
            div().flex_none().w(px(MARGIN + SIDE_WIDTH)).h_full().pl(px(MARGIN)).py(px(PAD)).child(div().relative().size_full().child(rows).child(frame))
        });
        // Another column beside the list is another thing, and seen from its top.
        let shown = beside.is_some().then(|| main.id.clone());
        if shown.is_some() && self.beside.as_ref().is_some_and(|id| *id != main.id) {
            self.scroll.set_offset(gpui::Point::default());
        }
        self.beside = shown;
        let body = talk.or(ticket).unwrap_or_else(|| self.columns(main, beside, scene, host, &look, window, cx, &mut animate));
        if animate {
            crate::pace::frame(window);
        }
        let holds = (!self.slides.is_empty()).then(|| self.holds(host, cx));
        let notice = scene.notice.as_ref().map(|n| {
            let colour: Hsla = match n.level {
                Level::Info => t.secondary.into(),
                Level::Warning | Level::Error => t.warning.into(),
            };
            div()
                .w_full()
                .h(px(NOTICE_HEIGHT))
                .flex_none()
                .flex()
                .items_center()
                .relative()
                .px(px(MARGIN))
                .child(glass::hairline(t, MARGIN).top_0())
                .text_size(px(SMALL_FONT))
                .text_color(colour)
                .whitespace_nowrap()
                .overflow_hidden()
                .child(SharedString::from(n.text.clone()))
        });
        div()
            .id("ft-plugin-panel")
            .relative()
            .group(PANEL_GROUP)
            // A zone of its own takes what is dropped on it before this does. The zone may be scrolled out of sight, so the
            // whole panel shows that it takes the files.
            .when_some(zone, |d, id| {
                let (host, hover) = (host.clone(), look.raised_hover);
                d.drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(hover)).on_drop(move |paths: &ExternalPaths, _, _| dropped(&id, paths, &host))
            })
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(body)
            .children((!is_talk).then(|| listing::bar_of_scroll(self.scroll.clone(), t)))
            .children(holds)
            .children(notice)
            .children(self.beside_menu(cx))
            .into_any_element()
    }

    /// The tree in its scrolling box, beside what is at the side.
    #[allow(clippy::too_many_arguments)]
    fn columns(&mut self, main: &Node, beside: Option<gpui::Div>, scene: &PanelScene, host: &Rc<dyn InputHost>, look: &Look, window: &mut Window, cx: &mut Context<InputWindow>, animate: &mut bool) -> AnyElement {
        let body = self.node(main, scene, host, look, window, cx, animate);
        let tree = div().id("ft-plugin-tree").flex_1().min_w_0().h_full().overflow_y_scroll().track_scroll(&self.scroll).px(px(MARGIN)).py(px(PAD)).flex().flex_col().child(body);
        div().flex_1().min_h_0().w_full().flex().flex_row().children(beside).child(tree).into_any_element()
    }

    /// An invisible element that follows the pointer while it holds a slider's thumb, wherever in or out of the window it
    /// is.
    fn holds(&self, host: &Rc<dyn InputHost>, cx: &mut Context<InputWindow>) -> impl IntoElement {
        let (view, host) = (cx.entity(), host.clone());
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let (of, to) = (view.clone(), host.clone());
                window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                    // The release before it went elsewhere. Told before whatever this press does.
                    if phase == DispatchPhase::Capture && e.button == MouseButton::Left && of.read(cx).panel.drag.is_some() {
                        of.update(cx, |this, cx| {
                            if this.panel.let_go(&to) {
                                cx.notify();
                            }
                        });
                    }
                });
                let (of, to) = (view.clone(), host.clone());
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture || of.read(cx).panel.drag.is_none() {
                        return;
                    }
                    of.update(cx, |this, cx| {
                        // Without the button the release went elsewhere.
                        let held = e.pressed_button == Some(MouseButton::Left);
                        if if held { this.panel.dragged(e.position.x, &to) } else { this.panel.let_go(&to) } {
                            cx.notify();
                        }
                    });
                });
                window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && e.button == MouseButton::Left && view.read(cx).panel.drag.is_some() {
                        view.update(cx, |this, cx| {
                            // It may have moved since the last move told.
                            let dragged = this.panel.dragged(e.position.x, &host);
                            if this.panel.let_go(&host) || dragged {
                                cx.notify();
                            }
                        });
                    }
                });
            },
        )
        .absolute()
    }

    /// One component, with a frame recorder over it.
    #[allow(clippy::too_many_arguments)]
    fn node(&mut self, node: &Node, scene: &PanelScene, host: &Rc<dyn InputHost>, look: &Look, window: &mut Window, cx: &mut Context<InputWindow>, animate: &mut bool) -> AnyElement {
        let t = &look.t;
        let frame = recorder(self.drawn.clone(), node.id.clone());
        let inner: AnyElement = match &node.kind {
            Kind::Column { children } => {
                let kids: Vec<AnyElement> = in_place(children).map(|c| self.node(c, scene, host, look, window, cx, animate)).collect();
                div().w_full().flex().flex_col().gap(px(GAP)).children(kids).into_any_element()
            }
            Kind::Row { children } => {
                let kids: Vec<AnyElement> = in_place(children)
                    .map(|c| {
                        let el = self.node(c, scene, host, look, window, cx, animate);
                        if stretches(&c.kind) {
                            div().flex_1().min_w(px(LEAST)).child(el).into_any_element()
                        } else {
                            div().flex_none().max_w_full().child(el).into_any_element()
                        }
                    })
                    .collect();
                // What has no room beside the others goes under them.
                div().w_full().flex().flex_row().flex_wrap().items_center().gap(px(GAP)).children(kids).into_any_element()
            }
            Kind::Text { text, style } => {
                let (size, line, colour, weight) = match style {
                    TextStyle::Body => (BODY_FONT, BODY_LINE, Hsla::from(t.text), FontWeight::NORMAL),
                    TextStyle::Title => (TITLE_FONT, TITLE_LINE, Hsla::from(t.text), FontWeight::SEMIBOLD),
                    TextStyle::Display => (DISPLAY_FONT, DISPLAY_LINE, Hsla::from(t.text), FontWeight::SEMIBOLD),
                    TextStyle::Hint => (SMALL_FONT, SMALL_LINE, Hsla::from(t.secondary), FontWeight::NORMAL),
                };
                div().w_full().text_size(px(size)).line_height(px(line)).text_color(colour).font_weight(weight).child(SharedString::from(text.clone())).into_any_element()
            }
            Kind::Button { label, enabled, strong } if look.ticket => self.ticket_button(&node.id, label, *enabled, *strong, host, look, window, cx),
            Kind::Button { label, enabled, strong } => {
                let handle = self.handles.get(&node.id).cloned();
                let (host, id) = (host.clone(), node.id.clone());
                let focused = handle.as_ref().is_some_and(|h| h.is_focused(window));
                let (enabled, strong) = (*enabled, *strong);
                let on_accent = Hsla::from(t.selected_text);
                let mut b = div()
                    .id(ElementId::Name(SharedString::from(format!("ft-plugin-button-{}", node.id))))
                    .h(px(BUTTON_HEIGHT))
                    .px(px(14.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .border_color(t.line)
                    .when(enabled && !strong, |d| d.raised(t))
                    .when(strong, |d| d.accented(t))
                    .when(focused && !strong, |d| d.border_color(look.accent))
                    // On the accent the keyboard is a line in the text's colour inside a ring.
                    .when(focused && strong, |d| d.border_color(on_accent).shadow(vec![BoxShadow::new(px(0.0), px(0.0), look.accent).spread_radius(px(2.0))]))
                    .text_size(px(BODY_FONT))
                    .whitespace_nowrap()
                    .child(SharedString::from(label.clone()));
                if let Some(h) = &handle {
                    b = b.track_focus(h);
                }
                b = if enabled {
                    b.cursor_pointer().text_color(if strong { on_accent } else { t.text.into() }).hover(|s| if strong { s.border_color(on_accent.opacity(0.6)) } else { glass::lit(s, t, look.raised_hover) }).on_click(cx.listener(move |this, _, window, cx| {
                        this.panel.focus(&id, window, cx);
                        host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::Clicked { id: id.clone() })));
                        cx.notify();
                    }))
                } else {
                    b.text_color(if strong { on_accent } else { t.disabled.into() })
                };
                b.into_any_element()
            }
            Kind::TextField { .. } => match self.fields.get(&node.id) {
                Some(f) => {
                    let focused = f.entity.read(cx).focus_handle(cx).is_focused(window);
                    div()
                        .w_full()
                        .h(px(FIELD_HEIGHT))
                        .flex()
                        .items_center()
                        .px(px(8.0))
                        .rounded(px(glass::ROW_RADIUS))
                        .raised(t)
                        .when(focused, |d| d.border_color(look.accent))
                        .text_size(px(BODY_FONT))
                        .line_height(px(FIELD_HEIGHT - 6.0))
                        .child(TextField::element(&f.entity, t.field(), cx))
                        .into_any_element()
                }
                None => div().into_any_element(),
            },
            Kind::DropZone { label, slim, .. } => {
                let (host, id) = (host.clone(), node.id.clone());
                let alone = look.one_zone;
                let accent = look.accent;
                let hover = look.raised_hover;
                div()
                    .id(ElementId::Name(SharedString::from(format!("ft-plugin-zone-{}", node.id))))
                    .w_full()
                    .h(px(if *slim { SLIM_ZONE_HEIGHT } else { ZONE_HEIGHT }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(PAD))
                    .rounded(px(if *slim { glass::ROW_RADIUS } else { glass::CARD_RADIUS }))
                    .raised(t)
                    .border_dashed()
                    .border_color(if t.high_contrast { t.edge } else { Hsla::from(t.secondary).opacity(0.6) })
                    .text_size(px(if *slim { SMALL_FONT } else { BODY_FONT }))
                    .text_color(t.secondary)
                    .text_center()
                    .map(|d| if alone { d.group_drag_over::<ExternalPaths>(PANEL_GROUP, move |s| s.border_color(accent).bg(hover)) } else { d.drag_over::<ExternalPaths>(move |s, _, _, _| s.border_color(accent).bg(hover)) })
                    .on_drop(move |paths: &ExternalPaths, _, _| dropped(&id, paths, &host))
                    .map(|d| {
                        if *slim {
                            let line = div().relative().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis();
                            d.child(line.child(recorder(self.drawn.clone(), format!("{}/label", node.id))).child(one_line(label)))
                        } else {
                            d.child(SharedString::from(label.clone()))
                        }
                    })
                    .into_any_element()
            }
            Kind::Choice { label, options, chosen, enabled, .. } => self.choice(&node.id, label, options, chosen, *enabled, host, look, window, cx),
            Kind::Gallery { tiles, columns, chosen } => {
                *animate |= tiles.iter().any(|t| t.state == TileState::Busy);
                self.gallery(&node.id, tiles, *columns, chosen, scene, host, look, window, cx)
            }
            Kind::Dials { dials, rest, .. } => {
                let more = if staying(&scene.tree.root) == Some(&node.id) { (scene.least - panel_height(scene, LIST_ROWS)).max(0.0) } else { 0.0 };
                self.dials(&node.id, (dials, rest), more, scene, host, look, window, cx, animate)
            }
            Kind::Switches { switches, at, .. } => self.switches(&node.id, (switches, at), scene, host, look, window, animate),
            Kind::Rings(rings) => self.ring_parts(&node.id, rings, scene, host, look, window, cx),
            Kind::List { rows } => self.list(&node.id, rows, scene, host, look, window, cx),
            Kind::Progress { value: None } if look.talk => {
                *animate |= !look.still;
                self.dots(look)
            }
            Kind::Progress { value } => {
                let track = div().w_full().h(px(PROGRESS_HEIGHT)).relative().rounded_full().overflow_hidden().bg(t.blank);
                match value {
                    Some(v) => track.child(div().absolute().left_0().top_0().h_full().w(relative(v.clamp(0.0, 1.0))).rounded_full().bg(look.accent)).into_any_element(),
                    None => {
                        *animate = true;
                        track.child(self.sweep(look.accent)).into_any_element()
                    }
                }
            }
            Kind::Slider { min, max, shown, unit, enabled, sounds, muted, .. } => {
                let Some(slide) = self.slides.get(&node.id) else { return div().into_any_element() };
                let (part, value) = (slide.scale.part(slide.value) as f32, slide.value);
                let handle = self.handles.get(&node.id).cloned();
                let focused = handle.as_ref().is_some_and(|h| h.is_focused(window));
                let colour: Hsla = if *enabled { look.accent } else { t.disabled.into() };
                let (host, id) = (host.clone(), node.id.clone());
                let volume = sound::Track::of(*sounds, *muted, look.accent, t).filter(|_| *enabled);
                let heard = sounds.filter(|_| *enabled && !*muted);
                let light = match (&volume, heard) {
                    (Some(v), Some(told)) => self.sounds.light(&node.id, told, part, v, look.still),
                    _ => {
                        self.sounds.forget(&node.id);
                        None
                    }
                };
                let filled = div().absolute().left_0().top_0().h_full().w(relative(part)).rounded_full();
                let filled = match &volume {
                    Some(v) if v.outlined => filled.border_1().border_color(v.filled),
                    Some(v) => filled.bg(v.filled),
                    None => filled.bg(colour),
                };
                let mut track = div()
                    .id(ElementId::Name(SharedString::from(format!("ft-plugin-slider-{}", node.id))))
                    .relative()
                    .flex_1()
                    .min_w(px(LEAST))
                    .h(px(SLIDER_HEIGHT))
                    .flex()
                    .items_center()
                    .child(recorder(self.drawn.clone(), track_of(&node.id)))
                    .child(div().relative().w_full().h(px(PROGRESS_HEIGHT)).rounded_full().overflow_hidden().bg(t.blank).child(filled).children(light))
                    // Its middle goes from half a thumb in to half a thumb before the end, so that it is never cut off.
                    .child(
                        glass::knob(THUMB, colour, t)
                            .absolute()
                            .top(px((SLIDER_HEIGHT - THUMB) / 2.0))
                            .left(relative(part))
                            .ml(px(-THUMB * part))
                            .when(focused, |d| d.border_2().border_color(if t.high_contrast { t.text.into() } else { look.accent })),
                    );
                if let Some(h) = &handle {
                    track = track.track_focus(h);
                }
                if *enabled {
                    track = track.cursor_pointer().on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                            this.panel.focus(&id, window, cx);
                            this.panel.press(&id, e.position, &host);
                            cx.notify();
                        }),
                    );
                }
                let number = shown.then(|| {
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .w(px(number_width(*min, *max, unit)))
                        .text_size(px(BODY_FONT))
                        .text_color(if !*enabled {
                            t.disabled
                        } else if *muted {
                            t.secondary
                        } else {
                            t.text
                        })
                        .text_right()
                        .whitespace_nowrap()
                        .child(SharedString::from(format!("{value}{unit}")))
                });
                div().w_full().h(px(SLIDER_HEIGHT)).flex().flex_row().items_center().gap(px(GAP)).child(track).children(number).into_any_element()
            }
            Kind::Picture { picture, caption, large, spots } => {
                let height = picture_height(*large);
                let found = scene.pictures.iter().find(|(k, _)| k == picture).map(|(_, p)| p.clone());
                let pixels = found.as_ref().map(|p| p.0.size(0));
                let image = match found {
                    Some(p) => img(ImageSource::Render(p.0.clone())).w_full().h(px(height)).object_fit(ObjectFit::ScaleDown).debug_selector(|| "ft-plugin-picture".into()).into_any_element(),
                    None => div()
                        .w_full()
                        .h(px(height))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(glass::CARD_RADIUS))
                        .raised(t)
                        .text_size(px(SMALL_FONT))
                        .text_color(t.secondary)
                        .child(SharedString::from(tr!("图片", "Image")))
                        .into_any_element(),
                };
                // In a column, as without spots: in a block a wide picture takes its height from its width.
                let image = if spots.is_empty() { image } else { div().relative().flex().flex_col().items_center().w_full().h(px(height)).child(image).children(self.spots(&node.id, spots, pixels, host, look, window, cx)).into_any_element() };
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(image)
                    .children((!caption.is_empty()).then(|| {
                        div().w_full().text_size(px(SMALL_FONT)).line_height(px(SMALL_LINE)).text_color(t.secondary).text_center().whitespace_nowrap().overflow_hidden().child(SharedString::from(caption.clone()))
                    }))
                    .into_any_element()
            }
            Kind::Icon { picture } => {
                let found = scene.pictures.iter().find(|(k, _)| k == picture).map(|(_, p)| p.clone());
                let (width, height) = (px(ICON_BOX.0), px(ICON_BOX.1));
                // The picture's own proportions would be the element's, past the box, were none given.
                let shape = ICON_BOX.0 / ICON_BOX.1;
                div().w(width).h(height).children(found.map(|p| img(ImageSource::Render(p.0.clone())).w(width).h(height).aspect_ratio(shape).object_fit(ObjectFit::ScaleDown))).into_any_element()
            }
            Kind::Divider => div().w_full().h(px(DIVIDER_HEIGHT)).bg(t.line).into_any_element(),
            Kind::Toggle { label, on, check, enabled } => self.toggle(&node.id, label, *on, *check, *enabled, host, look, window, cx),
            Kind::Select { label, options, chosen, placeholder, enabled } => self.select(&node.id, label, options, chosen, placeholder, *enabled, &scene.tree, host, look, window, cx),
            Kind::TextArea { lines, .. } => self.text_area(&node.id, *lines, look, window, cx),
            Kind::Document { .. } => self.document(&node.id, host, look),
            // The bar under the panel.
            // A plug-in's own window is over the panel, and the ground shows where it lets it.
            Kind::Actions { .. } | Kind::Chat(_) | Kind::Ticket(_) | Kind::Window { .. } => return div().into_any_element(),
            Kind::Unknown => parts::unknown(look),
        };
        div().relative().w_full().flex_none().child(inner).child(frame).into_any_element()
    }

    /// What moves along the track of a bar without a value.
    fn sweep(&self, colour: Hsla) -> impl IntoElement {
        let phase = (self.started.elapsed().as_millis() as f32 % SWEEP_MS) / SWEEP_MS;
        let width = 0.3;
        div().absolute().top_0().h_full().left(relative(phase * (1.0 + width) - width)).w(relative(width)).rounded_full().bg(colour)
    }

    /// The options of a choice in one frame, the chosen one filled with the accent, its label before them. What has no room
    /// goes on under the others.
    #[allow(clippy::too_many_arguments)]
    fn choice(&self, id: &str, label: &str, options: &[RowButton], chosen: &str, enabled: bool, host: &Rc<dyn InputHost>, look: &Look, window: &mut Window, cx: &mut Context<InputWindow>) -> AnyElement {
        let t = look.t;
        let handle = self.handles.get(id).cloned();
        let focused = handle.as_ref().is_some_and(|h| h.is_focused(window));
        let parts: Vec<AnyElement> = options
            .iter()
            .enumerate()
            .map(|(i, option)| {
                let marked = option.id == chosen;
                let (host, choice, option_id) = (host.clone(), id.to_string(), option.id.clone());
                div()
                    .id(ElementId::NamedInteger(SharedString::from(format!("ft-plugin-choice-{id}")), i as u64))
                    .relative()
                    .child(recorder(self.drawn.clone(), tile_of(id, &option.id)))
                    .flex_none()
                    .max_w_full()
                    .h(px(BUTTON_HEIGHT - 6.0))
                    .px(px(10.0))
                    .flex()
                    .items_center()
                    .rounded_full()
                    .text_size(px(SMALL_FONT + 1.0))
                    .whitespace_nowrap()
                    .text_color(match (enabled, marked) {
                        (false, _) => t.disabled,
                        (true, true) => t.selected_text,
                        (true, false) => t.text,
                    })
                    .when(marked && enabled, |d| d.bg(look.accent))
                    .when(marked && !enabled, |d| d.border_1().border_color(t.line))
                    .when(enabled && !marked, |d| d.cursor_pointer().hover(|s| glass::lit(s, &t, look.hover)))
                    .when(enabled, |d| {
                        d.on_click(cx.listener(move |this, _, window, cx| {
                            this.panel.focus(&choice, window, cx);
                            if !marked {
                                host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::Chosen { id: choice.clone(), option: option_id.clone() })));
                            }
                            cx.notify();
                        }))
                    })
                    .child(div().min_w_0().overflow_hidden().text_ellipsis().child(one_line(&option.label)))
                    .into_any_element()
            })
            .collect();
        let mut frame = div()
            .id(ElementId::Name(SharedString::from(format!("ft-plugin-choice-frame-{id}"))))
            .min_h(px(BUTTON_HEIGHT))
            .min_w_0()
            .max_w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(2.0))
            .p(px(2.0))
            .rounded(px(BUTTON_HEIGHT / 2.0))
            .raised(&t)
            .border_1()
            .border_color(if focused { look.accent } else { t.line });
        if let Some(h) = &handle {
            frame = frame.track_focus(h);
        }
        // A label longer than this is cut off: the options are what the person needs.
        let named = (!label.is_empty()).then(|| {
            div().flex_none().max_w(relative(0.4)).overflow_hidden().text_ellipsis().text_size(px(SMALL_FONT)).text_color(t.secondary).whitespace_nowrap().child(one_line(label))
        });
        div().max_w_full().flex().flex_row().items_center().gap(px(GAP)).children(named).child(frame.children(parts)).into_any_element()
    }

    /// A gallery: tiles of one size in `columns`, each picture whole in its place, the chosen one framed with the accent.
    #[allow(clippy::too_many_arguments)]
    fn gallery(&self, id: &str, tiles: &[Tile], columns: u8, chosen: &str, scene: &PanelScene, host: &Rc<dyn InputHost>, look: &Look, window: &mut Window, cx: &mut Context<InputWindow>) -> AnyElement {
        let t = look.t;
        let handle = self.handles.get(id).cloned();
        let focused = handle.as_ref().is_some_and(|h| h.is_focused(window));
        let warning: Hsla = t.warning.into();
        let all: Vec<AnyElement> = tiles
            .iter()
            .enumerate()
            .map(|(i, tile)| {
                let marked = tile.id == chosen;
                let (host, gallery, tile_id) = (host.clone(), id.to_string(), tile.id.clone());
                let found = tile.picture.and_then(|k| scene.pictures.iter().find(|(x, _)| *x == k).map(|(_, p)| p.clone()));
                let place = div().relative().w_full().h(px(TILE_PICTURE)).flex().items_center().justify_center().overflow_hidden().rounded(px(glass::ROW_RADIUS)).bg(t.blank);
                let place = place.children(found.map(|p| img(ImageSource::Render(p.0.clone())).size_full().object_fit(ObjectFit::Contain)));
                // On a ground of its own, since a picture may lie under it.
                let place = place.when(tile.state == TileState::Failed, |d| {
                    let mark = div().size(px(24.0)).flex().items_center().justify_center().rounded_full().bg(t.background).text_size(px(BODY_FONT)).text_color(warning).child(SharedString::from("!"));
                    d.child(div().absolute().size_full().flex().items_center().justify_center().child(mark.relative().child(recorder(self.drawn.clone(), format!("{id}/{}/failed", tile.id)))))
                });
                let place = place.when(tile.state == TileState::Busy, |d| d.child(div().absolute().left_0().bottom_0().w_full().h(px(3.0)).overflow_hidden().child(self.sweep(look.accent))));
                div()
                    .id(ElementId::NamedInteger(SharedString::from(format!("ft-plugin-gallery-{id}")), i as u64))
                    .relative()
                    .child(recorder(self.drawn.clone(), tile_of(id, &tile.id)))
                    .min_w_0()
                    .h(px(TILE_HEIGHT))
                    .p(px(2.0))
                    .flex()
                    .flex_col()
                    .rounded(px(glass::ROW_RADIUS))
                    .border_2()
                    // The frame has its room whether it is seen or not, so nothing moves with the choice; without the focus it
                    // is thinner in colour, and still there.
                    .border_color(match (marked, focused) {
                        (true, true) => look.accent,
                        (true, false) => look.accent.opacity(0.6),
                        (false, _) => gpui::transparent_black(),
                    })
                    .cursor_pointer()
                    .when(!marked, |d| d.hover(|s| glass::lit(s, &t, look.hover)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.panel.focus(&gallery, window, cx);
                        host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::TileClicked { id: gallery.clone(), tile: tile_id.clone() })));
                        cx.notify();
                    }))
                    .child(place.child(recorder(self.drawn.clone(), format!("{id}/{}/picture", tile.id))))
                    .child(
                        div()
                            .w_full()
                            .text_size(px(SMALL_FONT))
                            .line_height(px(SMALL_LINE))
                            .text_center()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_color(if tile.state == TileState::Failed { warning } else { t.secondary.into() })
                            .child(one_line(&tile.label)),
                    )
                    .into_any_element()
            })
            .collect();
        let mut grid = div().id(ElementId::Name(SharedString::from(format!("ft-plugin-gallery-frame-{id}")))).w_full().grid().grid_cols(u16::from(columns.max(1))).gap(px(GAP));
        if let Some(h) = &handle {
            grid = grid.track_focus(h);
        }
        // With no tile to show the focus on, all of them have a frame, in the room of the tiles' own.
        let ring = (focused && chosen.is_empty()).then(|| {
            let ring = div().absolute().top_0().left_0().size_full().rounded(px(glass::ROW_RADIUS)).border_2().border_color(look.accent);
            ring.child(recorder(self.drawn.clone(), format!("{id}/ring")))
        });
        grid.relative().children(ring).children(all).into_any_element()
    }

    /// A list: up to [`list_rows`] rows tall, or as high as the panel at its side ([`side`]), the rest by scrolling; the selected row marked while the list has the
    /// focus, and the chosen row button outlined.
    #[allow(clippy::too_many_arguments)]
    fn list(&mut self, id: &str, rows: &[ListRow], scene: &PanelScene, host: &Rc<dyn InputHost>, look: &Look, window: &mut Window, cx: &mut Context<InputWindow>) -> AnyElement {
        let handle = self.handles.get(id).cloned();
        let focused = handle.as_ref().is_some_and(|h| h.is_focused(window));
        let with_rings = self.row_of_rings(&scene.tree, id);
        let ringed = with_rings.clone().flatten();
        let marked = Self::chosen_row(&scene.tree, id).and_then(|m| rows.iter().position(|x| x.id == m));
        let Some(state) = self.lists.get_mut(id) else { return div().into_any_element() };
        let selected = state.row.as_ref().and_then(|r| rows.iter().position(|x| &x.id == r));
        if state.shown != selected {
            state.shown = selected;
            if let Some(i) = selected {
                state.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
            }
        }
        // The row that the keyboard is on stays in sight: the marked one is brought there once the list is left.
        if state.marked != marked && !(focused && selected.is_some()) {
            state.marked = marked;
            if let Some(i) = marked {
                state.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
            }
        }
        let target = state.target.clone();
        let scroll = state.scroll.clone();
        let with_icons = rows.iter().any(|r| r.icon.is_some());
        let rows: Rc<Vec<ListRow>> = Rc::new(rows.to_vec());
        let pictures: Rc<Vec<(ui::Picture, Picture)>> = Rc::new(scene.pictures.clone());
        let look = *look;
        let t = look.t;
        let view = cx.entity();
        let (list_id, host) = (id.to_string(), host.clone());
        let drawn = self.drawn.clone();
        let name = SharedString::from(format!("ft-plugin-list-{id}"));
        let count = rows.len();
        let aside = side(scene).is_some_and(|(list, _)| list.id == id);
        let high = (!aside).then(|| count.clamp(1, list_rows(scene)) as f32 * ROW_HEIGHT);
        let body = uniform_list(ElementId::Name(name.clone()), count, move |range, _, _| {
            range
                .filter_map(|r| {
                    let row = rows.get(r)?;
                    // While the keyboard is on another row, the marked one has a frame alone.
                    let picked = focused && selected == Some(r);
                    let framed = focused && !picked && marked == Some(r);
                    let chosen = picked || !focused && marked == Some(r);
                    let (fg, sec): (Hsla, Hsla) = if chosen { (t.selected_text.into(), t.selected_text.into()) } else { (t.text.into(), t.secondary.into()) };
                    let icon: Option<AnyElement> = with_icons.then(|| match row.icon.and_then(|k| pictures.iter().find(|(x, _)| *x == k).map(|(_, p)| p.clone())) {
                        Some(p) => img(ImageSource::Render(p.0.clone())).size(px(ICON)).flex_none().into_any_element(),
                        None => div().size(px(ICON)).flex_none().rounded(px(8.0)).bg(t.blank).into_any_element(),
                    });
                    let line = |text: &str, colour: Hsla, size: f32, line: f32| {
                        div().text_size(px(size)).line_height(px(line)).text_color(colour).whitespace_nowrap().overflow_hidden().text_ellipsis().child(SharedString::from(text.to_string()))
                    };
                    let buttons: Vec<AnyElement> = row
                        .buttons
                        .iter()
                        .enumerate()
                        .map(|(b, button)| {
                            let (view, host, list_id, row_id, button_id) = (view.clone(), host.clone(), list_id.clone(), row.id.clone(), button.id.clone());
                            let outlined = picked && target.as_deref() == Some(button.id.as_str());
                            let (drawn, key) = (drawn.clone(), format!("{list_id}/{}/{}", row.id, button.id));
                            div()
                                .id(ElementId::NamedInteger(SharedString::from(format!("ft-plugin-row-button-{list_id}-{}", row.id)), b as u64))
                                .relative()
                                .child(recorder(drawn, key))
                                .flex_none()
                                .h(px(ROW_BUTTON_HEIGHT))
                                .px(px(8.0))
                                .flex()
                                .items_center()
                                .rounded_full()
                                .border_1()
                                .border_color(if outlined { if chosen { t.selected_text.into() } else { look.accent } } else if chosen { Hsla::from(t.selected_text).opacity(0.5) } else { t.edge })
                                .text_size(px(SMALL_FONT))
                                .text_color(fg)
                                .cursor_pointer()
                                // The row is under the pointer too and has its hover: a second one would lie
                                // outside what the text was checked on (`glass`), so the border answers.
                                .when(!chosen, |d| d.hover(|s| s.border_color(look.accent)))
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    let (list, row, button) = (list_id.clone(), row_id.clone(), button_id.clone());
                                    view.update(cx, |this, cx| {
                                        this.panel.choose_row(&list, &row, Some(button.clone()), window, cx);
                                        cx.notify();
                                    });
                                    host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::RowButton { list, row, button })));
                                })
                                .child(SharedString::from(button.label.clone()))
                                .into_any_element()
                        })
                        .collect();
                    let (view, host, list_id, row_id) = (view.clone(), host.clone(), list_id.clone(), row.id.clone());
                    let (drawn, key) = (drawn.clone(), format!("{list_id}/{}", row.id));
                    Some(
                        div()
                            .id(ElementId::NamedInteger(name.clone(), r as u64))
                            .relative()
                            .child(recorder(drawn, key))
                            .w_full()
                            .h(px(ROW_HEIGHT))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(GAP))
                            .px(px(12.0))
                            .cursor_pointer()
                            .rounded(px(glass::ROW_RADIUS))
                            .when(chosen, |d| d.child(glass::row_mark(&t)))
                            .when(framed, |d| d.child(glass::row_box().border_2().border_color(look.accent)))
                            // The slice of the same thing is on.
                            .when(!chosen && ringed.as_ref() == Some(&row.id), |d| glass::lit(d, &t, look.hover))
                            .when(!chosen, |d| d.hover(|s| glass::lit(s, &t, look.hover)))
                            .on_click(move |e, window, cx| {
                                let (list, row) = (list_id.clone(), row_id.clone());
                                let meant = view.update(cx, |this, cx| {
                                    let meant = this.panel.meant(&list, &row, e.click_count() > 1);
                                    if meant {
                                        this.panel.choose_row(&list, &row, None, window, cx);
                                    }
                                    if aside {
                                        // It changed what is beside it, and what is typed next is for that. A press that is not
                                        // meant has given the list the focus too.
                                        window.focus(&this.panel.box_focus, cx);
                                    }
                                    cx.notify();
                                    meant
                                });
                                if !meant {
                                    return;
                                }
                                host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::RowClicked { list, row })));
                            })
                            .children(icon)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .justify_center()
                                    .child(line(&row.title, fg, BODY_FONT, BODY_LINE))
                                    .children((!row.subtitle.is_empty()).then(|| line(&row.subtitle, sec, SMALL_FONT, SMALL_LINE))),
                            )
                            .children((!row.right.is_empty()).then(|| div().flex_none().text_size(px(SMALL_FONT)).text_color(sec).whitespace_nowrap().child(SharedString::from(row.right.clone()))))
                            .children(buttons),
                    )
                })
                .collect()
        })
        .track_scroll(&scroll)
        .w_full()
        .map(|d| match high {
            Some(high) => d.h(px(high)),
            None => d.h_full(),
        });
        let scrolled = scroll.0.borrow().base_handle.clone();
        let mut frame = div()
            .id(ElementId::Name(SharedString::from(format!("ft-plugin-list-frame-{id}"))))
            .w_full()
            .map(|d| match high {
                Some(high) => d.h(px(high + 2.0 * LIST_BORDER)),
                None => d.h_full(),
            })
            .rounded(px(glass::CARD_RADIUS))
            .raised(&t)
            .when(focused, |d| d.border_color(look.accent))
            .overflow_hidden();
        if let Some(h) = &handle {
            frame = frame.track_focus(h);
        }
        if with_rings.is_some() {
            let over = id.to_string();
            frame = frame
                .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                    if this.panel.over_list(&over, Some(e.position)) {
                        cx.notify();
                    }
                }))
                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                    if !over && this.panel.over_list("", None) {
                        cx.notify();
                    }
                }));
        }
        frame.child(body).child(listing::bar_of_scroll(scrolled, &t)).into_any_element()
    }

    /// The button goes down, before anything has the press.
    pub(crate) fn pressed(&mut self, e: &MouseDownEvent) {
        if e.click_count <= 1 {
            self.first_row = None;
        }
    }

    /// Whether a press on this row is for it. The second of a double press (`again`) is on what the first brought there, unless
    /// that is the row it was on.
    fn meant(&mut self, list: &str, row: &str, again: bool) -> bool {
        if !again {
            self.first_row = Some((list.to_string(), row.to_string()));
        }
        self.first_row.as_ref().is_some_and(|(of, first)| of == list && first == row)
    }

    /// A row or a row button was clicked: the list takes the focus, the row the selection, `target` the choice.
    fn choose_row(&mut self, list: &str, row: &str, target: Option<String>, window: &mut Window, cx: &mut App) {
        if let Some(state) = self.lists.get_mut(list) {
            state.row = Some(row.to_string());
            state.target = target;
        }
        // What comes to be under the pointer now is there by chance.
        self.over_list = None;
        self.focus(list, window, cx);
    }
}

/// Only the paths are taken here: a look at each (a network drive, thousands of files) would hold the window up, so the host
/// does that off this thread.
fn dropped(zone: &str, paths: &ExternalPaths, host: &Rc<dyn InputHost>) {
    if !paths.paths().is_empty() {
        host.event(InputEvent::Panel(PanelEvent::Dropped { id: zone.into(), paths: paths.paths().to_vec() }));
    }
}

/// An invisible element over its parent that writes the parent's box under `key` as the frame is laid out.
fn recorder(drawn: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>, key: String) -> impl IntoElement {
    canvas(
        move |bounds, _, _| {
            drawn.borrow_mut().insert(key, bounds);
        },
        |_, _, _, _| (),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// What a slider's track is recorded under: no id has a `/`.
fn track_of(id: &str) -> String {
    format!("{id}/track")
}

/// A label in a place of one line, whatever breaks it has.
fn one_line(label: &str) -> SharedString {
    label.replace('\n', " ").into()
}

/// What a gallery's tile, a choice's option or a picture's spot is recorded under.
fn tile_of(id: &str, tile: &str) -> String {
    format!("{id}/{tile}")
}

/// Room for the longest number a slider shows with its unit, so that the track keeps its length as the number changes.
fn number_width(min: i32, max: i32, unit: &str) -> f32 {
    let digits = min.to_string().len().max(max.to_string().len());
    digits as f32 * 9.0 + unit.chars().map(|c| if c.is_ascii() { 13.0 } else { BODY_FONT }).sum::<f32>() + 1.0
}

/// The rows of list `id` in the tree, or none.
fn rows_of<'a>(tree: &'a Tree, id: &str) -> &'a [ListRow] {
    match tree.find(id).map(|n| &n.kind) {
        Some(Kind::List { rows }) => rows,
        _ => &[],
    }
}

/// What a tree says of a text field or, with `lines`, of a text area.
struct FieldSpec {
    value: String,
    placeholder: String,
    masked: bool,
    lines: bool,
}

type FieldSpecs = HashMap<String, FieldSpec>;

fn read_documents(node: &Node, out: &mut HashMap<String, Rc<Vec<Block>>>) {
    match &node.kind {
        Kind::Column { children } | Kind::Row { children } => children.iter().for_each(|c| read_documents(c, out)),
        Kind::Document { text } => {
            out.insert(node.id.clone(), Rc::new(document::parse(text)));
        }
        _ => {}
    }
}

/// The text fields, the lists (their rows), the sliders, and the other controls that take the
/// focus with the enabled sliders, of a tree, by id.
fn collect(node: &Node, fields: &mut FieldSpecs, lists: &mut HashMap<String, Vec<ListRow>>, scales: &mut HashMap<String, Scale>, buttons: &mut Vec<String>) {
    match &node.kind {
        Kind::Column { children } | Kind::Row { children } => children.iter().for_each(|c| collect(c, fields, lists, scales, buttons)),
        Kind::Slider { value, min, max, step, enabled, .. } => {
            scales.insert(node.id.clone(), Scale { value: *value, min: *min, max: *max, step: *step, enabled: *enabled });
            if *enabled {
                buttons.push(node.id.clone());
            }
        }
        Kind::TextField { value, placeholder, masked } => {
            fields.insert(node.id.clone(), FieldSpec { value: value.clone(), placeholder: placeholder.clone(), masked: *masked, lines: false });
        }
        Kind::TextArea { value, placeholder, .. } => {
            fields.insert(node.id.clone(), FieldSpec { value: value.clone(), placeholder: placeholder.clone(), masked: false, lines: true });
        }
        Kind::List { rows } => {
            lists.insert(node.id.clone(), rows.clone());
        }
        Kind::Button { enabled: true, .. } | Kind::Choice { enabled: true, .. } | Kind::Toggle { enabled: true, .. } | Kind::Select { enabled: true, .. } => buttons.push(node.id.clone()),
        Kind::Gallery { tiles, .. } if !tiles.is_empty() => buttons.push(node.id.clone()),
        Kind::Rings(r) if rings::has_stops(r) => buttons.push(node.id.clone()),
        Kind::Dials { dials, rest, .. } => buttons.extend(dials::buttons(&node.id, dials, rest)),
        Kind::Switches { switches, .. } => buttons.extend(switches::stops(&node.id, switches)),
        Kind::Picture { spots, .. } => buttons.extend(spots.iter().map(|s| tile_of(&node.id, &s.id))),
        _ => {}
    }
}

/// The theme's colours as the panel uses them.
#[derive(Clone, Copy)]
struct Look {
    t: Theme,
    accent: Hsla,
    hover: Hsla,
    raised_hover: Hsla,
    /// The tree has one drop zone, which takes what is dropped anywhere on the panel.
    one_zone: bool,
    /// Nothing moves that need not.
    still: bool,
    /// In a talk, whose words are larger.
    talk: bool,
    /// On a ticket, where only the strong button and what is written in have a shape of their own.
    ticket: bool,
}

impl Look {
    fn of(t: &Theme) -> Look {
        Look { t: *t, accent: t.selected_background.into(), hover: t.hover, raised_hover: t.raised_hover, one_zone: false, still: false, talk: false, ticket: false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: f32 = 860.0;

    fn node(id: &str, kind: Kind) -> Node {
        Node { id: id.into(), kind }
    }

    #[test]
    fn list_lookups_borrow_the_rows_in_the_tree() {
        let row = ListRow { id: "a".into(), icon: None, title: "a".into(), subtitle: String::new(), right: String::new(), buttons: vec![] };
        let tree = Tree { root: node("root", Kind::Column { children: vec![node("list", Kind::List { rows: vec![row] })] }) };
        let Kind::List { rows } = &tree.find("list").unwrap().kind else { panic!() };
        assert!(std::ptr::eq(rows_of(&tree, "list"), rows.as_slice()));
        assert!(rows_of(&tree, "root").is_empty());
        assert!(rows_of(&tree, "missing").is_empty());
    }

    #[test]
    fn a_place_on_the_track_is_the_nearest_step_or_the_end() {
        let scale = |min, max, step| Scale { value: min, min, max, step, enabled: true };
        let percent = scale(0, 100, 1);
        assert_eq!([-1.0, 0.0, 0.404, 0.406, 1.0, 2.0].map(|p| percent.at(p)), [0, 0, 40, 41, 100, 100]);
        // The end is there though no count of steps comes to it.
        let odd = scale(1, 12, 5);
        assert_eq!([0.0, 0.2, 0.3, 0.9, 0.96, 1.0].map(|p| odd.at(p)), [1, 1, 6, 11, 12, 12]);
        assert_eq!(scale(0, 7, 50).at(0.4), 0);
        assert_eq!(scale(0, 7, 50).at(0.6), 7);
        assert_eq!(scale(0, 2_000_000_000, 1).at(90.0 / 100.0), 1_800_000_000);
        let whole = scale(i32::MIN, i32::MAX, 1);
        assert_eq!([0.0, 1.0].map(|p| whole.at(p)), [i32::MIN, i32::MAX]);
        assert_eq!([whole.part(i32::MIN), whole.part(i32::MAX), percent.part(25)], [0.0, 1.0, 0.25]);
        assert_eq!(["left", "right", "pagedown", "pageup", "home", "end"].map(|k| odd.key(6, k)), [Some(1), Some(11), Some(1), Some(12), Some(1), Some(12)]);
        assert_eq!((whole.key(i32::MAX, "pageup"), whole.key(0, "up")), (Some(i32::MAX), None));
    }

    /// A zone takes a file by its name's extension, in any letter case, and every file when it lists none; nothing
    /// on disk is looked at (the paths here do not exist).
    #[test]
    fn a_zone_takes_the_listed_extensions_by_name() {
        let pictures: Vec<String> = vec!["png".into(), "jpg".into()];
        assert!(takes(&[], Path::new("C:\\a\\noext")), "no list takes every file");
        assert!(takes(&pictures, Path::new("C:\\a\\one.PNG")) && takes(&pictures, Path::new("C:\\a\\three.jpg")));
        assert!(!takes(&pictures, Path::new("C:\\a\\two.txt")) && !takes(&pictures, Path::new("C:\\a\\noext")));
        assert!(!takes(&["gif".into()], Path::new("C:\\a\\x.png")));
    }

    #[test]
    fn the_tab_stops_are_the_enabled_buttons_fields_and_lists_with_rows_in_order() {
        let tree = Tree {
            root: node(
                "root",
                Kind::Column {
                    children: vec![
                        node("t", Kind::Text { text: "x".into(), style: TextStyle::Body }),
                        node("off", Kind::Button { label: "x".into(), enabled: false, strong: false }),
                        node("row", Kind::Row { children: vec![node("f", Kind::TextField { value: String::new(), placeholder: String::new(), masked: false }), node("go", Kind::Button { label: "x".into(), enabled: true, strong: false })] }),
                        node("empty", Kind::List { rows: vec![] }),
                        node("l", Kind::List { rows: vec![ListRow { id: "a".into(), icon: None, title: "a".into(), subtitle: String::new(), right: String::new(), buttons: vec![] }] }),
                        node("zone", Kind::DropZone { label: "x".into(), accept: vec![], multiple: false, slim: false }),
                    ],
                },
            ),
        };
        assert_eq!(focusable(&tree), ["f", "go", "l"]);
    }

    /// The box keeps what writes and edits; the plug-in's window has the rest, and Esc while there is a way back in it.
    #[test]
    fn a_window_has_the_keys_the_box_has_no_use_for() {
        let press = |keys: &'static str, is_held| KeyDownEvent { keystroke: gpui::Keystroke::parse(keys).unwrap(), is_held, prefer_character_input: false };
        let tree = |back| Tree { root: node("w", Kind::Window { window: 7, height: 300, back, keys: false, action: None }) };
        let told = |keys: &'static str, held, empty, back| {
            for_window(&press(keys, held), empty, &tree(back)).map(|k| k.event.is_some())
        };
        for keys in ["up", "down", "pagedown", "enter", "tab", "shift-tab", "f5", "ctrl-l", "alt-1", "ctrl-shift-r", "ctrl-enter", "ctrl-alt-f5", "ctrl-alt-l"] {
            assert_eq!(told(keys, false, false, false), Some(true), "{keys}");
        }
        for keys in ["a", "left", "home", "space", "delete", "backspace", "ctrl-left", "ctrl-a", "ctrl-v", "ctrl-z", "escape", "alt-f4", "win-e"] {
            assert_eq!(told(keys, false, false, false), None, "{keys}");
        }
        for keys in ["space", "left", "end", "delete"] {
            assert_eq!(told(keys, false, true, false), Some(true), "{keys} on the empty box");
        }
        assert_eq!((told("backspace", false, true, false), told("a", false, true, true)), (None, None));
        assert_eq!((told("escape", false, false, true), told("backspace", false, true, true), told("backspace", false, false, true)), (Some(true), Some(true), None));
        assert_eq!((told("down", true, false, false), told("enter", true, false, false), told("escape", true, true, true)), (Some(true), Some(false), Some(false)));
        for keys in ["ctrl-l", "alt-1", "ctrl-space", "f5", "tab"] {
            assert_eq!(told(keys, true, false, false), Some(false), "{keys} held");
        }
        assert_eq!((told("delete", true, true, false), told("end", true, true, false)), (Some(false), Some(true)));
        let altgr = |keys| KeyDownEvent { prefer_character_input: true, ..press(keys, false) };
        assert_eq!(for_window(&altgr("ctrl-alt-e"), false, &tree(true)), None, "the euro sign");
        let all = Tree { root: node("w", Kind::Window { window: 7, height: 300, back: false, keys: true, action: None }) };
        let told = |keys: &'static str, held| for_window(&press(keys, held), false, &all).map(|k| k.event.is_some());
        for keys in ["a", "left", "backspace", "escape", "ctrl-c", "ctrl-alt-p", "win-shift-p"] {
            assert_eq!((told(keys, false), told(keys, true)), (Some(true), Some(false)), "{keys} of all");
        }
        assert_eq!(told("alt-f4", false), None);
        let other = Tree { root: node("d", Kind::Divider) };
        assert_eq!(for_window(&press("up", false), true, &other), None);
        let scene = PanelScene { tree: Rc::new(tree(false)), pictures: vec![], notice: None, wide: WIDE, room: None, least: 0.0 };
        assert_eq!(wanted_height(&scene), 300.0);
    }

    #[test]
    fn an_arrow_goes_to_the_one_beside_and_stops_at_the_edges() {
        // Seven in rows of three: the last row has one.
        let to = |key, at| beside(key, Some(at), 7, 3);
        assert_eq!([to("left", 0), to("left", 3), to("right", 2), to("right", 6)], [None, Some(2), Some(3), None]);
        assert_eq!([to("up", 1), to("up", 4), to("down", 1), to("down", 5), to("down", 6)], [None, Some(1), Some(4), Some(6), None]);
        assert_eq!([beside("right", None, 7, 3), beside("right", None, 0, 3)], [Some(0), None]);
    }

    #[test]
    fn a_panel_with_one_zone_takes_drops_for_it() {
        let zone = |id: &str| node(id, Kind::DropZone { label: "x".into(), accept: vec![], multiple: false, slim: true });
        let of = |children| node("root", Kind::Column { children });
        assert_eq!(only_zone(&of(vec![node("r", Kind::Row { children: vec![zone("a")] })])), Some("a"));
        assert_eq!(only_zone(&of(vec![zone("a"), zone("b")])), None);
        assert_eq!(only_zone(&of(vec![])), None);
    }

    #[test]
    fn a_gallery_is_as_high_as_its_rows() {
        let gallery = |n: usize| node_height(&node("g", Kind::Gallery { tiles: (0..n).map(|i| Tile { id: i.to_string(), picture: None, label: String::new(), state: TileState::Ready }).collect(), columns: 4, chosen: String::new() }), LIST_ROWS, parts::room(WIDE));
        assert_eq!([gallery(0), gallery(4), gallery(5)], [0.0, TILE_HEIGHT, 2.0 * TILE_HEIGHT + GAP]);
    }

    #[test]
    fn the_wanted_height_adds_the_column_and_takes_the_tallest_of_a_row() {
        let scene = |root: Node| PanelScene { tree: Rc::new(Tree { root }), pictures: vec![], notice: None, wide: WIDE, room: None, least: 0.0 };
        let one = scene(node("b", Kind::Button { label: "x".into(), enabled: true, strong: false }));
        assert_eq!(wanted_height(&one), 2.0 * PAD + BUTTON_HEIGHT);
        let column = scene(node("c", Kind::Column { children: vec![node("b", Kind::Button { label: "x".into(), enabled: true, strong: false }), node("d", Kind::Divider)] }));
        assert_eq!(wanted_height(&column), 2.0 * PAD + BUTTON_HEIGHT + GAP + DIVIDER_HEIGHT);
        let row = scene(node("r", Kind::Row { children: vec![node("b", Kind::Button { label: "x".into(), enabled: true, strong: false }), node("z", Kind::DropZone { label: "x".into(), accept: vec![], multiple: false, slim: false })] }));
        assert_eq!(wanted_height(&row), 2.0 * PAD + ZONE_HEIGHT);
        let rows: Vec<ListRow> = (0..40).map(|i| ListRow { id: format!("r{i}"), icon: None, title: String::new(), subtitle: String::new(), right: String::new(), buttons: vec![] }).collect();
        let list = scene(node("l", Kind::List { rows }));
        assert_eq!(wanted_height(&list), 2.0 * PAD + LIST_ROWS as f32 * ROW_HEIGHT + 2.0 * LIST_BORDER, "a long list scrolls");
        // In a large panel it has the room there is, and no more than its rows.
        let room = 528.0;
        let large = PanelScene { room: Some(room), ..list.clone() };
        assert_eq!(wanted_height(&large), 2.0 * PAD + 11.0 * ROW_HEIGHT + 2.0 * LIST_BORDER);
        let beside = |root: &Node, more: Vec<Node>| PanelScene { room: Some(room), ..scene(node("all", Kind::Column { children: [vec![root.clone()], more].concat() })) };
        let button = node("b", Kind::Button { label: "x".into(), enabled: true, strong: false });
        let less = beside(&list.tree.root, vec![button]);
        assert!(wanted_height(&less) <= room && list_rows(&less) == 10, "{}", wanted_height(&less));
        let mut other = list.tree.root.clone();
        other.id = "other".into();
        assert_eq!(list_rows(&beside(&list.tree.root, vec![other])), LIST_ROWS, "two share the panel as they did");
        // Near the end of the work area there is less, and never less than any panel has.
        for (room, rows) in [(352.0, 7), (300.0, 6), (100.0, 6)] {
            assert_eq!(list_rows(&PanelScene { room: Some(room), ..list.clone() }), rows, "{room}");
        }
        // What stands beside the list takes nothing from its height.
        let area = node("a", Kind::TextArea { value: String::new(), placeholder: String::new(), lines: 10 });
        let row = scene(node("r", Kind::Row { children: vec![list.tree.root.clone(), area] }));
        assert_eq!(list_rows(&PanelScene { room: Some(room), ..row }), 11);
        let mut with_notice = scene(node("t", Kind::Text { text: "a\nb".into(), style: TextStyle::Hint }));
        with_notice.notice = Some(Notice { text: "x".into(), level: Level::Info });
        assert_eq!(wanted_height(&with_notice), 2.0 * PAD + 2.0 * SMALL_LINE + NOTICE_HEIGHT);
    }

    /// Alone in a large panel they have the room that everything else leaves, beside a list all of it.
    #[test]
    fn rings_are_as_high_as_there_is_room() {
        let rings = |id: &str| node(id, Kind::Rings(Box::default()));
        let scene = |children, room| PanelScene { tree: Rc::new(Tree { root: node("root", Kind::Column { children }) }), pictures: vec![], notice: None, wide: WIDE, room, least: 0.0 };
        assert_eq!(wanted_height(&scene(vec![rings("r")], None)), 2.0 * PAD + rings::SMALL);
        let text = || node("t", Kind::Text { text: "x".into(), style: TextStyle::Hint });
        for (room, others) in [(552.0, 0.0), (552.0, SMALL_LINE + GAP), (400.0, SMALL_LINE + GAP)] {
            let children = if others > 0.0 { vec![text(), rings("r")] } else { vec![rings("r")] };
            let large = scene(children, Some(room));
            assert_eq!((wanted_height(&large), rings::high(&large)), (room, room - 2.0 * PAD - others));
        }
        assert!(wanted_height(&scene(vec![rings("r")], Some(120.0))) > 240.0, "it scrolls");
        assert_eq!(rings::high(&scene(vec![rings("r"), rings("s")], Some(552.0))), rings::SMALL, "two are as anywhere");
        let rows = (0..40).map(|i| ListRow { id: format!("r{i}"), icon: None, title: String::new(), subtitle: String::new(), right: String::new(), buttons: vec![] }).collect();
        let list = node("l", Kind::List { rows });
        let beside = node("root", Kind::Row { children: vec![list, node("c", Kind::Column { children: vec![rings("r")] })] });
        let mut large = PanelScene { tree: Rc::new(Tree { root: beside }), ..scene(vec![], Some(552.0)) };
        assert_eq!(rings::high(&large), 552.0 - 2.0 * PAD);
        large.notice = Some(Notice { text: "x".into(), level: Level::Info });
        assert_eq!((rings::high(&large), wanted_height(&large)), (552.0 - 2.0 * PAD - NOTICE_HEIGHT, 552.0));
        // A text over them has the width that the list leaves: one line of the panel's is two of the column's.
        let over = "字".repeat((parts::room(980.0) / BODY_FONT) as usize);
        let column = || node("c", Kind::Column { children: vec![node("d", Kind::Document { text: over.clone() }), rings("r")] });
        let list = node("l", Kind::List { rows: vec![] });
        for (root, lines) in [(column(), 1.0), (node("root", Kind::Row { children: vec![list, column()] }), 2.0)] {
            let large = PanelScene { tree: Rc::new(Tree { root }), wide: 980.0, ..scene(vec![], Some(552.0)) };
            assert_eq!(rings::high(&large), 552.0 - 2.0 * PAD - lines * BODY_LINE - GAP);
        }
    }

    #[test]
    fn a_panel_with_a_menu_has_room_for_it() {
        let scene = |children| PanelScene { tree: Rc::new(Tree { root: node("root", Kind::Column { children }) }), pictures: vec![], notice: None, wide: WIDE, room: None, least: 0.0 };
        let action = |id: &str| ui::Action { id: id.into(), label: String::new(), shortcut: String::new(), enabled: true, danger: false };
        let bar = |n: usize| node("do", Kind::Actions { actions: (0..n).map(|i| action(&i.to_string())).collect() });
        let button = || node("b", Kind::Button { label: "x".into(), enabled: true, strong: false });
        assert_eq!(wanted_height(&scene(vec![button(), bar(1)])), 2.0 * PAD + BUTTON_HEIGHT, "the actions are in the window's bar and leave no gap");
        assert_eq!(wanted_height(&scene(vec![button(), bar(2)])), MENU_ROOM);
        let select = node("s", Kind::Select { label: String::new(), options: vec![], chosen: String::new(), placeholder: String::new(), enabled: true });
        assert_eq!(wanted_height(&scene(vec![node("r", Kind::Row { children: vec![select] })])), MENU_ROOM);
        let area = node("a", Kind::TextArea { value: String::new(), placeholder: String::new(), lines: 10 });
        assert_eq!(node_height(&area, LIST_ROWS, parts::room(WIDE)), 10.0 * BODY_LINE + 12.0);
    }

    #[test]
    fn the_largest_text_has_room_for_a_word_that_goes_on() {
        let high = |text: &str| node_height(&node("w", Kind::Text { text: text.into(), style: TextStyle::Display }), LIST_ROWS, parts::room(WIDE));
        assert_eq!([high("love"), high("internationalization"), high("一\n二")], [DISPLAY_LINE, DISPLAY_LINE, 2.0 * DISPLAY_LINE]);
        assert_eq!(high(&"pneumonoultramicroscopicsilicovolcanoconiosis".repeat(2)[..60]), 2.0 * DISPLAY_LINE);
        // Two of these characters fit in 80 px, and what is left of each line holds no part of the next one; a word goes on whole.
        let narrow = |text: &str| parts::lines(text, DISPLAY_FONT, 80.0);
        assert_eq!(["", "字", "字字", "字字字字字", "ab ab", "abcd abcd", "abcdefgh", "ab   "].map(narrow), [1.0, 1.0, 1.0, 3.0, 2.0, 2.0, 2.0, 1.0]);
        // Beside others it has less.
        let word = || node("w", Kind::Text { text: "字".repeat(14), style: TextStyle::Display });
        let row = |children| node_height(&node("r", Kind::Row { children }), LIST_ROWS, parts::room(WIDE));
        assert_eq!(row(vec![word()]), DISPLAY_LINE);
        assert_eq!(row(vec![word(), word(), word()]), 2.0 * DISPLAY_LINE);
        let button = |label: String| node("b", Kind::Button { label, enabled: true, strong: false });
        assert_eq!([row(vec![word(), button("好".into())]), row(vec![word(), button("好".repeat(28))])], [DISPLAY_LINE, 2.0 * DISPLAY_LINE]);
        // As much in a column or a row of its own, and a word in one has the room it takes.
        let column = |children| node("c", Kind::Column { children });
        let inner = |children| node("i", Kind::Row { children });
        for held in [column(vec![button("好".repeat(28))]), inner(vec![button("好".repeat(12)), button("好".repeat(12))]), column(vec![inner(vec![button("好".repeat(28))])])] {
            assert_eq!(row(vec![word(), held]), 2.0 * DISPLAY_LINE);
        }
        assert_eq!(row(vec![word(), column(vec![button("好".into())])]), DISPLAY_LINE.max(BUTTON_HEIGHT));
        assert_eq!(row(vec![column(vec![word()]), button("好".into())]), DISPLAY_LINE);
    }

    #[test]
    fn a_document_s_height_grows_with_its_text() {
        let high = |text: &str| node_height(&node("d", Kind::Document { text: text.into() }), LIST_ROWS, parts::room(WIDE));
        assert_eq!([high(""), high("一行"), high("一\n二")], [0.0, BODY_LINE, 2.0 * BODY_LINE]);
        assert!(high(&"字".repeat(100)) >= 2.0 * BODY_LINE && high("# 一") > BODY_LINE);
    }
}
