//! What one thing is made of and those parts again ([`ui::Rings`]): a middle that says what it is, and rings of slices around it.
//! Where the slices are and how they move is in [`shape`].
//!
//! One thing is on at a time: what the keyboard is on while it is the keyboard that is used, or else what is under the pointer,
//! here or in the list of the same things. The middle says what is on, and the slices that it is not in are faint. A press is taken
//! where it is let go, on what it began on, as on a button.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use ft_plugin_core::ui::{self, Kind, Node, Tree, HUES};
use gpui::{canvas, div, point, prelude::*, px, quad, relative, size, AnyElement, Background, BorderStyle, Bounds, Context, CursorStyle, DispatchPhase, Div, FontWeight, HitboxBehavior, Hsla, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, Path, PathBuilder, Pixels, Point, Rgba, SharedString, TextRun, Window};

use super::{height_with, one_line, recorder, side, Look, Panel, PanelEvent, PanelScene, LIST_ROWS, NOTICE_HEIGHT, PAD, SIDE_WIDTH, SMALL_FONT, SMALL_LINE};
use crate::bar::MARGIN;
use crate::input_window::{InputEvent, InputHost, InputWindow};
use crate::theme::{Theme, GLYPH_FONT, UI_FONT};

mod shape;

pub(crate) use shape::At;
use shape::{Arc, Moving, Plan};

/// How high they are in a panel that is not large, and in one that is at least, and how large the circle may be there.
pub(super) const SMALL: f32 = 260.0;
const LEAST: f32 = 240.0;
const MOST: f32 = 460.0;
/// Around the circle, for the line around a slice.
const AROUND: f32 = 3.0;
/// Between the middle and the first ring, which the light goes around in while it is still counted.
const MOAT: f32 = 6.0;
const LIGHT: f32 = 2.0;
/// Once around, and how long the light is.
const ROUND: f32 = 1.8;
const TAIL: f32 = 0.3;
/// Between two pictures of it.
const LIGHT_PACE: Duration = Duration::from_millis(33);
/// How much of its colour a slice keeps while another is on, on a light ground and on a dark one.
const FAINT: [f32; 2] = [0.4, 0.46];
/// The largest the number in the middle is, the smallest, and its unit beside it.
const NUMBER: (f32, f32) = (30.0, 13.0);
const UNIT: f32 = 0.55;

/// The colours of the first ring on a light ground and on a dark one. Two that follow each other are told apart by how light they are
/// too, for those who see fewer colours. The first is the blue of the default accent.
const INKS: [[u32; HUES as usize]; 2] = [
    [0x337ee3, 0x2fb38c, 0x6eccec, 0xe59a34, 0xf3adcc, 0xd65b55, 0xa98be3, 0xa9d36b],
    [0x4388e8, 0x34b086, 0x6ccdea, 0xdd9c39, 0xeda0c1, 0xd15c55, 0xb297e8, 0xa9d173],
];
const REST: [u32; 2] = [0xc2c6cd, 0x565b65];
/// How much of the ground there is in the colours of each ring.
const PALER: [f32; ui::MAX_RINGS_DEEP] = [0.0, 0.2, 0.37, 0.5, 0.6, 0.68];

fn ink(slice: &ui::Slice, ring: usize, t: &Theme) -> Rgba {
    if t.high_contrast {
        return t.background;
    }
    let dark = usize::from(t.dark);
    let own = gpui::rgb(if slice.rest { REST[dark] } else { INKS[dark][usize::from(slice.hue) % INKS[dark].len()] });
    let part = PALER[(ring - 1).min(PALER.len() - 1)];
    let mix = |a: f32, b: f32| a + (b - a) * part;
    Rgba { r: mix(own.r, t.background.r), g: mix(own.g, t.background.g), b: mix(own.b, t.background.b), a: 1.0 }
}

/// The rings of the tree, wherever they are in it.
pub(super) fn all<'a>(node: &'a Node, out: &mut Vec<(&'a str, &'a ui::Rings)>) {
    match &node.kind {
        Kind::Column { children } | Kind::Row { children } => children.iter().for_each(|c| all(c, out)),
        Kind::Rings(rings) => out.push((&node.id, rings)),
        _ => {}
    }
}

fn all_of(tree: &Tree) -> Vec<(&str, &ui::Rings)> {
    let mut out = Vec::new();
    all(&tree.root, &mut out);
    out
}

/// Whether the keyboard has something to be on.
pub(super) fn has_stops(rings: &ui::Rings) -> bool {
    rings.back || !rings.slices.is_empty()
}

/// How high what is above and below the rings in here is, with the gaps between, in a place `room` wide. What is beside them takes
/// nothing of their height, nor of the width: a column in a row is as wide as what is in it, up to the whole row, and goes under the
/// others where that is more than they leave (`a_text_over_rings_in_a_row_has_the_width_of_the_row` draws it).
fn around(node: &Node, room: f32) -> Option<f32> {
    match &node.kind {
        Kind::Rings(_) => Some(0.0),
        Kind::Row { children } => children.iter().find_map(|c| around(c, room)),
        Kind::Column { children } => {
            let within = children.iter().find_map(|c| around(c, room))?;
            let sizes = super::Sizes { rows: LIST_ROWS, rings: 0.0 };
            let others = super::in_place(children).filter(|c| around(c, room).is_none()).map(|c| height_with(c, sizes, room) + super::GAP);
            Some(within + others.sum::<f32>())
        }
        _ => None,
    }
}

/// How high the rings of a tree are: in a large panel one alone has the room that everything else leaves.
pub(super) fn high(scene: &PanelScene) -> f32 {
    let Some(room) = scene.room.filter(|_| all_of(&scene.tree).len() == 1) else { return SMALL };
    let notice = if scene.notice.is_some() { NOTICE_HEIGHT } else { 0.0 };
    // Beside a list at the side is only what that leaves.
    let root = side(scene).map_or(&scene.tree.root, |(_, column)| column);
    (room - 2.0 * PAD - notice - around(root, super::parts::room(scene.wide) - aside(scene)).unwrap_or(0.0)).floor().max(LEAST)
}

/// How wide the circle is where the panel is so wide.
fn across(scene: &PanelScene, wide: f32) -> f32 {
    high(scene).min(MOST).min(wide - 2.0 * MARGIN - aside(scene)).max(0.0)
}

/// How much of the width a list at the side has.
fn aside(scene: &PanelScene) -> f32 {
    if side(scene).is_some() { MARGIN + SIDE_WIDTH } else { 0.0 }
}

/// Between two pictures of what moves while it is still counted.
pub(super) fn pace(rings: &ui::Rings, still: bool) -> Option<Duration> {
    (rings.busy && !still).then_some(LIGHT_PACE)
}

/// What the rings with this name keep from one picture to the next.
#[derive(Default)]
pub(super) struct State {
    /// What `moving` was last sent to.
    said: Option<(ui::Rings, Theme, f32)>,
    moving: Moving,
    /// Where the pointer is, while it is over them. Not after a press until it moves: what is then under it is there by chance.
    pointer: Option<Point<Pixels>>,
    pressed: Option<At>,
    /// What the first press of a double one was on.
    first: Option<At>,
    /// What the keyboard is on, while they have the focus.
    at: Option<At>,
    /// What the pointer or the keyboard is on, in this picture.
    on: Option<At>,
    /// When the slices became fainter or brighter last, while they still do.
    lit: Option<Instant>,
    drawn: Rc<RefCell<Drawn>>,
}

/// The last picture: where the circle is in the window, with the panel scrolled so far, and the slices' edges, which are kept while `of`,
/// what they are the edges of, is the same.
#[derive(Default)]
struct Drawn {
    middle: Point<Pixels>,
    scrolled: Point<Pixels>,
    radius: f32,
    of: Vec<Arc>,
    edges: Vec<Option<Path>>,
}

impl State {
    /// What is under this place of the window now, the panel being scrolled so far.
    fn under(&self, at: Point<Pixels>, scrolled: Point<Pixels>, now: Instant) -> Option<At> {
        let drawn = self.drawn.borrow();
        if drawn.radius <= 0.0 {
            return None;
        }
        let off = at - drawn.middle - (scrolled - drawn.scrolled);
        self.moving.at(point(f32::from(off.x), f32::from(off.y)), drawn.radius, now)
    }

    /// Whether it is there and has something to be on.
    fn has(&self, at: &At, back: bool) -> bool {
        match at {
            At::Middle => back,
            At::Slice(id) => self.moving.plan.find(id).is_some(),
        }
    }

    /// Where the keyboard is or, on coming here, begins.
    fn stop(&self, rings: &ui::Rings) -> Option<At> {
        let there = |at: &At| self.has(at, rings.back);
        let chosen = Some(At::Slice(rings.chosen.clone())).filter(there);
        self.at.clone().filter(there).or(chosen).or_else(|| self.moving.plan.step(None, "up", rings.back)).or(rings.back.then_some(At::Middle))
    }
}

/// What a press on it tells, if anything.
fn event(id: &str, at: &At, rings: &ui::Rings) -> Option<ui::Event> {
    match at {
        At::Middle => rings.back.then(|| ui::Event::Clicked { id: id.into() }),
        At::Slice(slice) => rings.slices.iter().any(|s| s.id == *slice && !s.rest).then(|| ui::Event::SliceClicked { id: id.into(), slice: slice.clone() }),
    }
}

/// The row of the same thing as this slice, or as the nearest that it is in and that has one.
fn row_with(slice: &str, rings: &ui::Rings, rows: &[ui::ListRow]) -> Option<String> {
    let mut at = rings.slices.iter().find(|s| s.id == slice);
    while let Some(s) = at.filter(|s| !rows.iter().any(|r| r.id == s.id)) {
        at = s.within.and_then(|w| rings.slices.get(w as usize));
    }
    at.map(|s| s.id.clone())
}

fn pressed_in(tree: &Tree, id: &str, at: &At) -> Option<ui::Event> {
    match tree.find(id).map(|n| &n.kind) {
        Some(Kind::Rings(rings)) => event(id, at, rings),
        _ => None,
    }
}

/// A number and the letters after it, which are smaller.
fn parts_of(value: &str) -> (&str, &str) {
    match value.trim().rsplit_once(' ') {
        Some((number, unit)) if number.ends_with(|c: char| c.is_ascii_digit()) && unit.chars().count() <= 4 && unit.chars().all(char::is_alphabetic) => (number, unit),
        _ => (value, ""),
    }
}

fn wide(text: &str, font: f32, weight: FontWeight, window: &Window) -> f32 {
    let run = TextRun { len: text.len(), font: gpui::Font { weight, ..gpui::font(UI_FONT) }, color: gpui::black(), background_color: None, underline: None, strikethrough: None };
    f32::from(window.text_system().shape_line(SharedString::from(text.to_string()), px(font), &[run], None).width())
}

impl Panel {
    /// Brings the rings in line with the tree and finds what is on, before anything of the panel is drawn: the list beside them
    /// shows it too. Whether something of them moves.
    pub(super) fn follow_rings(&mut self, scene: &PanelScene, look: &Look, window: &Window, cx: &Context<InputWindow>) -> bool {
        let of = all_of(&scene.tree);
        self.rings.retain(|id, _| of.iter().any(|(known, _)| known == id));
        let now = cx.background_executor().now();
        let radius = across(scene, window.viewport_size().width.into()) / 2.0 - AROUND;
        let mut moves = false;
        for (id, rings) in of {
            let state = self.rings.entry(id.to_string()).or_default();
            if !state.said.as_ref().is_some_and(|(r, t, was)| r == rings && *t == look.t && *was == radius) {
                let plan = Plan::of(rings, radius);
                let inks: Vec<Rgba> = plan.slices.iter().zip(&rings.slices).map(|(s, slice)| ink(slice, s.ring, &look.t)).collect();
                state.moving.go_to(plan, &inks, now, look.still);
                state.said = Some((rings.clone(), look.t, radius));
            }
            // Where the keyboard was the last time is nothing the next time.
            let focused = self.handles.get(id).is_some_and(|h| h.is_focused(window));
            state.at = if focused { state.stop(rings) } else { None };
            let on = self.ring_on(id, rings, window, now);
            let Some(state) = self.rings.get_mut(id) else { continue };
            let line = match &on {
                Some(At::Slice(id)) => state.moving.plan.find(id).map(|i| state.moving.plan.line(i).collect::<Vec<_>>()),
                _ => None,
            };
            state.on = on;
            let gone = state.lit.map_or(Duration::from_millis(16), |then| now.saturating_duration_since(then));
            let faint = if look.t.high_contrast { 1.0 } else { FAINT[usize::from(look.t.dark)] };
            state.lit = state.moving.light(line.as_deref(), faint, gone, look.still).then_some(now);
            moves |= state.lit.is_some() || state.moving.moves(now);
        }
        moves
    }

    /// What of the rings is on.
    fn ring_on(&self, id: &str, rings: &ui::Rings, window: &Window, now: Instant) -> Option<At> {
        let state = self.rings.get(id)?;
        let slice = |id: String| state.moving.plan.find(&id).map(|_| At::Slice(id));
        if window.last_input_was_keyboard() {
            let focused = |id: &str| self.handles.get(id).is_some_and(|h| h.is_focused(window));
            if focused(id) {
                return state.stop(rings);
            }
            if !rings.list.is_empty() && focused(&rings.list) {
                return self.lists.get(&rings.list).and_then(|l| l.row.clone()).and_then(slice);
            }
        }
        state.pointer.and_then(|at| state.under(at, self.scrolled(), now)).or_else(|| self.row_under(&rings.list).and_then(slice))
    }

    /// How far the panel is scrolled, as the next picture has it: a turn of the wheel may have gone past the end.
    fn scrolled(&self) -> Point<Pixels> {
        let (at, most) = (self.scroll.offset(), self.scroll.max_offset());
        point(at.x, at.y.min(px(0.0)).max(-most.y))
    }

    /// The row of this list under the pointer, for the rings beside it.
    fn row_under(&self, list: &str) -> Option<String> {
        let (_, at) = self.over_list.as_ref().filter(|(of, _)| of == list)?;
        let (first, view) = self.row_place(list, 0)?;
        if !view.contains(at) {
            return None;
        }
        let row = (f32::from(at.y - first.top()) / f32::from(first.size.height)).floor();
        super::rows_of(self.tree.as_ref()?, list).get(row as usize).map(|r| r.id.clone())
    }

    /// Whether there are rings of the same things as this list's rows, and which row they have on: that of
    /// the slice, or of the nearest that it is in and that has one.
    pub(crate) fn row_of_rings(&self, tree: &Tree, list: &str) -> Option<Option<String>> {
        let mut of = all_of(tree).into_iter().filter(|(_, r)| r.list == list).peekable();
        of.peek()?;
        let rows = super::rows_of(tree, list);
        Some(of.find_map(|(id, rings)| match self.rings.get(id)?.on.as_ref()? {
            At::Slice(slice) => row_with(slice, rings, &rows),
            At::Middle => None,
        }))
    }

    /// The row of this list that is marked, for its slice is the one the rings beside it have `chosen`.
    pub(crate) fn chosen_row(tree: &Tree, list: &str) -> Option<String> {
        all_of(tree).into_iter().filter(|(_, r)| r.list == list && !r.chosen.is_empty()).find_map(|(_, rings)| row_with(&rings.chosen, rings, &super::rows_of(tree, list)))
    }

    /// The pointer is there on a list that has rings, or has left it. Whether it is on another row.
    pub(super) fn over_list(&mut self, list: &str, at: Option<Point<Pixels>>) -> bool {
        let row = |this: &Panel| this.over_list.as_ref().and_then(|(list, _)| this.row_under(list));
        let before = row(self);
        self.over_list = at.map(|at| (list.to_string(), at));
        before != row(self)
    }

    /// Where what the keyboard is on was drawn.
    fn ring_place(&self, id: &str, at: &At) -> Option<Bounds<Pixels>> {
        let state = self.rings.get(id)?;
        let drawn = state.drawn.borrow();
        let (off, half) = match at {
            At::Middle => (point(0.0, 0.0), state.moving.plan.edges.first()? * drawn.radius),
            At::Slice(slice) => {
                let arc = state.moving.plan.slices[state.moving.plan.find(slice)?].arc;
                (arc.centre(drawn.radius), (arc.outer - arc.inner) * drawn.radius / 2.0)
            }
        };
        let middle = drawn.middle + point(px(off.x), px(off.y));
        (drawn.radius > 0.0).then(|| Bounds { origin: middle - point(px(half), px(half)), size: size(px(2.0 * half), px(2.0 * half)) })
    }

    /// The place of a slice, or of the middle where none is named.
    #[cfg(test)]
    pub(crate) fn ring_point(&self, id: &str, slice: Option<&str>) -> Point<Pixels> {
        self.ring_place(id, &slice.map_or(At::Middle, |s| At::Slice(s.into()))).expect("it is drawn").center()
    }

    /// What is on, and whether something still moves.
    #[cfg(test)]
    pub(crate) fn ring_state(&self, id: &str, now: Instant) -> (Option<At>, bool) {
        let state = &self.rings[id];
        (state.on.clone(), state.lit.is_some() || state.moving.moves(now))
    }

    /// Whether the edges that were drawn last are those of the slices where they are to be.
    #[cfg(test)]
    pub(crate) fn ring_rests(&self, id: &str) -> bool {
        let state = &self.rings[id];
        let drawn = state.drawn.borrow();
        drawn.edges.len() == drawn.of.len() && drawn.of.iter().eq(state.moving.plan.slices.iter().map(|s| &s.arc))
    }

    /// A key on rings that have the focus. False when they are none, or have no use for it.
    pub(super) fn ring_key(&mut self, id: &str, key: &str, held: bool, tree: &Tree, host: &Rc<dyn InputHost>) -> bool {
        let Some(Kind::Rings(rings)) = tree.find(id).map(|n| &n.kind) else { return false };
        let Some(state) = self.rings.get_mut(id) else { return false };
        let from = state.stop(rings);
        let tell = |event| host.event(InputEvent::Panel(PanelEvent::Component(event)));
        match key {
            "left" | "right" | "up" | "down" => {
                if let Some(to) = state.moving.plan.step(from.as_ref(), key, rings.back).or(from) {
                    state.at = Some(to.clone());
                    if let Some(place) = self.ring_place(id, &to) {
                        self.reveal_bounds(place);
                    }
                }
                true
            }
            "enter" | "space" => {
                let Some(at) = from.filter(|_| !held) else { return true };
                let (place, view) = (self.ring_place(id, &at), self.scroll.bounds());
                match place.filter(|p| view.size.height > px(0.0) && (p.top() < view.top() - px(0.5) || p.bottom() > view.bottom() + px(0.5))) {
                    // Nothing the person cannot see.
                    Some(place) => self.reveal_bounds(place),
                    None => {
                        event(id, &at, rings).into_iter().for_each(tell);
                    }
                }
                true
            }
            "backspace" if rings.back => {
                if !held {
                    tell(ui::Event::Clicked { id: id.into() });
                }
                true
            }
            _ => false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn ring_parts(&mut self, id: &str, rings: &ui::Rings, scene: &PanelScene, host: &Rc<dyn InputHost>, look: &Look, window: &mut Window, cx: &mut Context<InputWindow>) -> AnyElement {
        let t = look.t;
        let now = cx.background_executor().now();
        let across = across(scene, window.viewport_size().width.into());
        let radius = across / 2.0 - AROUND;
        let phase = self.started.elapsed().as_secs_f32() / ROUND;
        let handle = self.handles.get(id).cloned();
        let framed = window.last_input_was_keyboard() && handle.as_ref().is_some_and(|h| h.is_focused(window));
        let Some(state) = self.rings.get(id) else { return div().into_any_element() };
        let on = state.on.clone();
        let moving = &state.moving;
        let middle = moving.middle(now) * radius - MOAT;
        // Those on their way out lie under the others.
        let mut slices: Vec<(Arc, Hsla)> = Vec::with_capacity(moving.pieces.len() + moving.gone.len());
        slices.extend(moving.gone.iter().filter(|p| p.moves(now)).chain(&moving.pieces).map(|p| {
            let shape = p.at(now);
            (shape.arc, Hsla::from(shape.ink).opacity(p.lit))
        }));
        let before = slices.len() - moving.pieces.len();
        let index = |at: Option<&At>| if let Some(At::Slice(id)) = at { moving.plan.find(id).map(|i| before + i) } else { None };
        let over = index(on.as_ref());
        let chosen = moving.plan.find(&rings.chosen).map(|i| before + i);
        let pressable = on.as_ref().is_some_and(|at| event(id, at, rings).is_some());
        let on_middle = on == Some(At::Middle) && rings.back;
        let (drawn, busy, still) = (state.drawn.clone(), rings.busy, look.still);
        let (view, host, name, of) = (cx.entity(), host.clone(), id.to_string(), scene.tree.clone());
        let accent = look.accent;
        let scroll = self.scroll.clone();
        let whole = canvas(
            move |bounds, window, _| {
                let mut drawn = drawn.borrow_mut();
                let centre = bounds.center();
                drawn.scrolled = scroll.offset();
                if drawn.middle != centre || drawn.radius != radius || !drawn.of.iter().eq(slices.iter().map(|(arc, _)| arc)) {
                    (drawn.middle, drawn.radius) = (centre, radius);
                    drawn.of = slices.iter().map(|(arc, _)| *arc).collect();
                    drawn.edges = slices.iter().map(|(arc, _)| arc.path(centre, radius, 0.0, PathBuilder::fill())).collect();
                }
                let edges = drawn.edges.clone();
                (centre, edges, slices, window.insert_hitbox(bounds, HitboxBehavior::Normal))
            },
            move |_, (centre, edges, slices, hitbox), window, _| {
                let line = |arc: Arc, more: f32, wide: f32, colour: Hsla, window: &mut Window| {
                    if let Some(path) = arc.path(centre, radius, more, PathBuilder::stroke(px(wide))) {
                        window.paint_path(path, colour);
                    }
                };
                for (k, (path, (arc, colour))) in edges.into_iter().zip(&slices).enumerate() {
                    let Some(path) = path else { continue };
                    let colour = if t.high_contrast && over == Some(k) { Hsla::from(t.selected_background).opacity(colour.a) } else { *colour };
                    window.paint_path(path, Background::from(colour));
                    if t.high_contrast {
                        line(*arc, -0.5, 1.0, Hsla::from(t.text).opacity(colour.a), window);
                    }
                }
                if let Some((arc, _)) = chosen.map(|k| slices[k]) {
                    // In the text's colour, which none of the slices has.
                    line(arc, 0.0, 2.0, t.text.into(), window);
                }
                if let Some((arc, _)) = over.filter(|_| framed).map(|k| slices[k]) {
                    line(arc, 1.0, 2.5, accent, window);
                    line(arc, -0.75, 1.0, t.background.into(), window);
                }
                let disc = |r: f32, fill: Hsla, border: f32, edge: Hsla| {
                    let bounds = Bounds { origin: centre - point(px(r), px(r)), size: size(px(2.0 * r), px(2.0 * r)) };
                    quad(bounds, px(r), fill, px(border), edge, BorderStyle::Solid)
                };
                let (clear, lit) = (gpui::transparent_black(), on_middle);
                if middle > 0.0 {
                    let frame = lit && (framed || t.high_contrast);
                    let edge = if frame { accent } else if t.high_contrast { t.edge } else { clear };
                    let fill = if t.high_contrast { clear } else if on_middle { t.raised_hover } else { t.raised };
                    window.paint_quad(disc(middle, fill, if frame { 2.0 } else { 1.0 }, edge));
                }
                if busy {
                    let ring = middle + (MOAT + LIGHT) / 2.0;
                    light(centre, ring, (!still).then_some(phase), accent, window);
                }
                if pressable {
                    window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
                }
                let (over, to) = (hitbox.clone(), view.clone());
                let named = name.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble {
                        let at = over.is_hovered(window).then_some(e.position);
                        let now = cx.background_executor().now();
                        to.update(cx, |this, cx| {
                            if this.panel.over_ring(&named, at, now) {
                                cx.notify();
                            }
                        });
                    }
                });
                let (to, named) = (view.clone(), name.clone());
                window.on_mouse_event(move |_: &MouseExitEvent, _, _, cx| {
                    let now = cx.background_executor().now();
                    to.update(cx, |this, cx| {
                        if this.panel.over_ring(&named, None, now) {
                            cx.notify();
                        }
                    });
                });
                let (over, to, named) = (hitbox.clone(), view.clone(), name.clone());
                let pressed = of.clone();
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || e.button != MouseButton::Left {
                        return;
                    }
                    let inside = over.is_hovered(window);
                    let now = cx.background_executor().now();
                    to.update(cx, |this, cx| {
                        let scrolled = this.panel.scrolled();
                        let Some(state) = this.panel.rings.get_mut(&named) else { return };
                        // Where there is nothing it is the release of the press before it that went elsewhere.
                        let at = inside.then(|| state.under(e.position, scrolled, now)).flatten().filter(|at| pressed_in(&pressed, &named, at).is_some());
                        // The second of a double press is on what the first brought there, unless that is what it was on. The middle always is another
                        // whole's by then.
                        let again = e.click_count > 1;
                        state.pressed = at.clone().filter(|at| !again || *at != At::Middle && state.first.as_ref() == Some(at));
                        if !again {
                            state.first = at;
                        }
                        if state.pressed.is_some() {
                            // The focus is the box's again once it is let go.
                            window.prevent_default();
                            cx.notify();
                        }
                    });
                });
                window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || e.button != MouseButton::Left {
                        return;
                    }
                    let inside = hitbox.is_hovered(window);
                    let now = cx.background_executor().now();
                    let told = view.update(cx, |this, cx| {
                        let scrolled = this.panel.scrolled();
                        let state = this.panel.rings.get_mut(&name)?;
                        let held = state.pressed.take()?;
                        let told = pressed_in(&of, &name, &held).filter(|_| inside && state.under(e.position, scrolled, now) == Some(held))?;
                        state.pointer = None;
                        // It changed what is here, and what is typed next is for that, as after a press on a row of the list at the side.
                        window.focus(&this.panel.box_focus, cx);
                        cx.notify();
                        Some(told)
                    });
                    if let Some(told) = told {
                        host.event(InputEvent::Panel(PanelEvent::Component(told)));
                    }
                });
            },
        );
        let named = match &on {
            Some(At::Slice(id)) => rings.slices.iter().find(|s| s.id == *id),
            _ => None,
        };
        let words = match named {
            Some(slice) => words((&slice.label, &slice.value, ""), middle, false, &t, window),
            None => words((&rings.title, &rings.value, &rings.note), middle, rings.back, &t, window),
        };
        let circle = div().relative().flex_none().size(px(across)).children(handle.map(|h| div().absolute().size_0().track_focus(&h))).child(whole.absolute().top_0().left_0().size_full()).child(words);
        div().w_full().min_w(px(across)).h(px(high(scene))).flex().items_center().justify_center().child(circle.child(recorder(self.drawn.clone(), format!("{id}/circle")))).into_any_element()
    }

    /// The pointer is there on the rings, or on nothing of them. Whether something else is under it now.
    fn over_ring(&mut self, id: &str, at: Option<Point<Pixels>>, now: Instant) -> bool {
        let scrolled = self.scrolled();
        let Some(state) = self.rings.get_mut(id) else { return false };
        if state.pointer.is_none() && at.is_none() {
            return false;
        }
        state.pointer = at;
        let under = at.and_then(|at| state.under(at, scrolled, now));
        // While the keyboard was what is used, the first move takes over.
        under != state.on
    }
}

/// The light that goes around the middle, brighter to its head, or a faint ring where nothing is to move.
fn light(centre: Point<Pixels>, radius: f32, phase: Option<f32>, colour: Hsla, window: &mut Window) {
    const PARTS: usize = 14;
    let ring = |from: f32, to: f32| Arc { from, to, inner: 1.0 - LIGHT / radius / 2.0, outer: 1.0 + LIGHT / radius / 2.0 };
    // As wide as it says, for the gap is taken off again.
    let mut part = |from: f32, to: f32, strong: f32| {
        if let Some(path) = ring(from, to).path(centre, radius, shape::GAP / 2.0, PathBuilder::fill()) {
            window.paint_path(path, colour.opacity(strong));
        }
    };
    let Some(phase) = phase else { return part(0.0, 1.0, 0.35) };
    let step = TAIL / PARTS as f32;
    for k in 0..PARTS {
        let from = phase.fract() + step * k as f32;
        part(from, from + step, ((k + 1) as f32 / PARTS as f32).powi(2));
    }
}

/// What the middle says, in a circle of this radius: the name, the number with its unit smaller, and a note, each in its place whether the others
/// are there or not.
fn words((title, value, note): (&str, &str, &str), radius: f32, back: bool, t: &Theme, window: &Window) -> Div {
    let whole = div().absolute().top_0().left_0().size_full().flex().items_center().justify_center();
    if radius < 20.0 {
        return whole;
    }
    let value = one_line(value);
    let (number, unit) = parts_of(&value);
    // How wide the circle is so far from its middle, less a margin.
    let room = |off: f32| 2.0 * (radius * radius - off * off).max(0.0).sqrt() - 10.0;
    let weight = FontWeight::SEMIBOLD;
    let largest = NUMBER.0.min(radius * 0.44);
    let takes = wide(number, largest, weight, window) + if unit.is_empty() { 0.0 } else { wide(unit, largest * UNIT, weight, window) + 3.0 };
    let font = (largest * (room(largest * 0.4) / takes.max(1.0)).min(1.0)).max(NUMBER.1);
    let line = (largest * 1.25).round();
    let apart = line / 2.0 + SMALL_LINE / 2.0;
    let small = |text: &str, colour: Hsla, off: f32| {
        // Its far side is where the circle is narrower.
        let wide = room(off.abs() + SMALL_LINE * 0.3).max(0.0);
        div()
            .absolute()
            .top(relative(0.5))
            .left(relative(0.5))
            .mt(px(off - SMALL_LINE / 2.0))
            .ml(px(-wide / 2.0))
            .w(px(wide))
            .h(px(SMALL_LINE))
            .text_size(px(SMALL_FONT))
            .line_height(px(SMALL_LINE))
            .text_center()
            .text_color(colour)
            .whitespace_nowrap()
            .overflow_hidden()
            .text_ellipsis_middle()
            .child(one_line(text))
    };
    let amount = div()
        .flex()
        .items_baseline()
        .gap(px(3.0))
        .max_w(px(room(0.0)))
        .h(px(line))
        .line_height(px(line))
        .font_weight(weight)
        .whitespace_nowrap()
        .overflow_hidden()
        .text_color(t.text)
        .child(div().text_size(px(font)).child(one_line(number)))
        .children((!unit.is_empty()).then(|| div().text_size(px((font * UNIT).max(10.0))).text_color(t.secondary).child(one_line(unit))));
    let sign = back.then(|| {
        let off = -apart - SMALL_LINE / 2.0 - 7.0;
        div().absolute().top(relative(0.5)).left_0().w_full().mt(px(off - 6.0)).h(px(12.0)).line_height(px(12.0)).text_center().font_family(GLYPH_FONT).text_size(px(10.0)).text_color(t.secondary).child("\u{E70E}")
    });
    whole.child(amount).child(small(title, t.text.into(), -apart)).child(small(note, t.secondary.into(), apart)).children(sign)
}

/// What the panel keeps of all rings, by their ids.
pub(super) type States = HashMap<String, State>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_s_unit_is_told_from_it() {
        assert_eq!([parts_of("934.2 GB"), parts_of("1,024 项"), parts_of("934.2GB"), parts_of(""), parts_of("Not yet")], [("934.2", "GB"), ("1,024", "项"), ("934.2GB", ""), ("", ""), ("Not yet", "")]);
    }

    #[test]
    fn those_further_out_are_paler_and_the_rest_has_no_colour() {
        let slice = |hue, rest| ui::Slice { hue, rest, ..ui::Slice::default() };
        let t = crate::theme::tests_theme();
        let light = |c: Rgba| Hsla::from(c).l;
        for hue in 0..HUES {
            let rings: Vec<f32> = (1..=ui::MAX_RINGS_DEEP).map(|ring| light(ink(&slice(hue, false), ring, &t))).collect();
            assert!(rings.windows(2).all(|r| r[1] > r[0]), "{hue}: {rings:?}");
        }
        assert!(Hsla::from(ink(&slice(3, true), 1, &t)).s < 0.12);
        let high = Theme { high_contrast: true, ..t };
        assert_eq!(ink(&slice(3, false), 2, &high), t.background);
    }

    #[test]
    fn what_is_beside_them_takes_nothing_of_their_height() {
        let node = |id: &str, kind| Node { id: id.into(), kind };
        let rings = || node("r", Kind::Rings(Box::default()));
        let button = |id: &str| node(id, Kind::Button { label: "x".into(), enabled: true, strong: false });
        let rows = (0..30).map(|i| ui::ListRow { id: i.to_string(), icon: None, title: "x".into(), subtitle: String::new(), right: String::new(), buttons: vec![] }).collect();
        let row = node("w", Kind::Row { children: vec![node("l", Kind::List { rows }), rings()] });
        let scene = |root: Node| PanelScene { tree: Rc::new(Tree { root }), pictures: vec![], notice: None, wide: 860.0, room: Some(552.0), least: 0.0 };
        let whole = 552.0 - 2.0 * PAD;
        assert_eq!((high(&scene(rings())), high(&scene(row.clone()))), (whole, whole));
        let under = scene(node("c", Kind::Column { children: vec![row, button("b")] }));
        assert_eq!(high(&under), whole - super::super::BUTTON_HEIGHT - super::super::GAP);
        assert!(super::super::wanted_height(&under) <= 552.0);
    }

    #[test]
    fn the_keyboard_begins_on_the_chosen_one_when_it_was_on_none_that_is_there() {
        let slice = |id: &str, share| ui::Slice { id: id.into(), share, ..ui::Slice::default() };
        let rings = |chosen: &str| ui::Rings { slices: vec![slice("a", 9), slice("b", 5)], chosen: chosen.into(), ..ui::Rings::default() };
        let mut state = State::default();
        state.moving.plan = Plan::of(&rings(""), 200.0);
        let stop = |at: Option<&str>, chosen: &str, state: &mut State| {
            state.at = at.map(|at| At::Slice(at.into()));
            state.stop(&rings(chosen))
        };
        let is = |id: &str| Some(At::Slice(id.into()));
        assert_eq!([stop(None, "b", &mut state), stop(Some("gone"), "b", &mut state), stop(Some("a"), "b", &mut state), stop(Some("gone"), "", &mut state)], [is("b"), is("b"), is("a"), is("a")]);
    }

    #[test]
    fn what_can_be_pressed_is_told() {
        let slice = |id: &str, rest| ui::Slice { id: id.into(), share: 1, rest, ..ui::Slice::default() };
        let rings = |back| ui::Rings { slices: vec![slice("a", false), slice("b", true)], back, ..ui::Rings::default() };
        let told = |at: At, back| event("r", &at, &rings(back));
        assert_eq!(told(At::Middle, true), Some(ui::Event::Clicked { id: "r".into() }));
        assert_eq!(told(At::Slice("a".into()), false), Some(ui::Event::SliceClicked { id: "r".into(), slice: "a".into() }));
        assert_eq!((told(At::Middle, false), told(At::Slice("b".into()), true), told(At::Slice("c".into()), true)), (None, None, None));
        assert!(has_stops(&rings(false)) && !has_stops(&ui::Rings::default()));
    }
}
