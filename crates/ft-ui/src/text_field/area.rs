//! A text field of many lines ([`TextField::lines`]): the text wraps at the field's width and scrolls inside it. Everything
//! but the rows is the one-line field's: the selection, the undo steps, the input method.
//!
//! Enter puts in a line break, `\n` alone; what is pasted has its breaks made so. Up, Down, Page Up and Page Down keep the
//! place across the rows they pass; Home and End go to the ends of the row, with Ctrl to those of the text. Where the text
//! wraps, one place in it is the end of a row and the start of the next: End and a press past the row's end stay on the row.

use std::cell::Cell;
use std::rc::Rc;

use gpui::ScrollEvent;

use super::*;
use crate::listing::{self, Place};
use crate::theme::Theme;

/// Room at the right for the bar and for the caret at the end of a full row.
const RIGHT: f32 = 12.0;
/// How far a selected line break reaches past its row.
const BREAK: f32 = 5.0;

/// A row as it is drawn: a part of one line of the text, or all of it.
struct Row {
    range: Range<usize>,
    /// The line goes on in the next row.
    wrapped: bool,
    line: ShapedLine,
}

/// What the rows were laid out for.
#[derive(Clone, PartialEq)]
struct Laid {
    text: String,
    font: gpui::Font,
    width: Pixels,
}

#[derive(Default)]
pub(super) struct Area {
    rows: Vec<Row>,
    laid: Option<Laid>,
    row_height: Pixels,
    /// How far the text is moved up.
    down: Pixels,
    /// The next frame brings the caret into sight. Not after the wheel, nor for a text the holder put in.
    follow: bool,
    focused: bool,
    /// The caret is there, at the end of a wrapped row and not at the start of the next.
    row_end: Option<usize>,
    /// Where across the rows Up and Down go on from, while the caret is where they left it.
    goal: Option<(usize, Pixels)>,
    /// For the bar: where the text was drawn, how far it is scrolled, and how far it can be.
    place: Rc<Cell<Place>>,
    /// A long text that is pasted is told to the holder and not put in ([`TextFieldEvent::Pasted`]).
    holds_long: bool,
}

impl Area {
    fn most(&self, view: Pixels) -> Pixels {
        (self.row_height * self.rows.len() as f32 - view).max(px(0.0))
    }

    /// How far the text is moved up in a field `high`, with the caret in sight if it is to be followed.
    fn moved_up(&self, caret: usize, high: Pixels) -> Pixels {
        let mut down = self.down;
        if self.follow {
            let top = self.row_height * self.row_of(caret) as f32;
            down = down.min(top).max(top + self.row_height - high);
        }
        down.min(self.most(high)).max(px(0.0))
    }

    /// The row the place `at` is drawn on.
    fn row_of(&self, at: usize) -> usize {
        let row = self.rows.partition_point(|r| r.range.start <= at).saturating_sub(1);
        let ends_before = self.row_end == Some(at) && self.rows.get(row).is_some_and(|r| r.range.start == at);
        match row.checked_sub(1) {
            Some(before) if ends_before && self.rows[before].wrapped => before,
            _ => row,
        }
    }

    /// The place in row `row` nearest to `x`, and whether it is the end of a wrapped one.
    fn nearest(&self, row: usize, x: Pixels) -> (usize, bool) {
        let Some(r) = self.rows.get(row) else { return (0, false) };
        let at = r.range.start + r.line.closest_index_for_x(x);
        (at, r.wrapped && at == r.range.end)
    }

    fn x_of(&self, row: usize, at: usize) -> Pixels {
        self.rows.get(row).map_or(px(0.0), |r| r.line.x_for_index(at.clamp(r.range.start, r.range.end) - r.range.start))
    }
}

/// A pasted text as a field of many lines takes it: breaks as `\n`, a tab as blanks, no other control character.
pub(super) fn many_lines(text: &str) -> String {
    // Check printable ASCII and line feeds in bulk. A fold lets the compiler check several bytes at once.
    let plain = text.bytes().fold(true, |plain, b| plain & (b == b'\n' || (b' '..=b'~').contains(&b)));
    if plain {
        return text.to_owned();
    }

    // Only tabs grow. Copy the stretches between controls straight from the original text.
    let tabs = text.bytes().filter(|&b| b == b'\t').count();
    let mut out = String::with_capacity(text.len() + 3 * tabs);
    let mut start = 0;
    for (i, c) in text.char_indices() {
        if c == '\n' || !c.is_control() {
            continue;
        }
        out.push_str(&text[start..i]);
        start = i + c.len_utf8();
        match c {
            '\r' if !text[start..].starts_with('\n') => out.push('\n'),
            '\t' => out.push_str("    "),
            _ => {}
        }
    }
    out.push_str(&text[start..]);
    out
}

impl TextField {
    /// The field has many lines and scrolls, as high as the element around it. Its rows are drawn as they are written, so a
    /// masked field cannot become one, nor one be masked ([`TextField::set_masked`]).
    pub fn lines(mut self) -> TextField {
        assert!(!self.masked, "a field of many lines shows its text");
        self.area = Some(Area::default());
        self
    }

    pub fn has_lines(&self) -> bool {
        self.area.is_some()
    }

    /// From now on the field has many lines, or one: as [`TextField::lines`], with what is in it kept, and a long text that is
    /// pasted for the holder to keep.
    pub(crate) fn set_lines(&mut self, lines: bool, cx: &mut Context<Self>) {
        if lines == self.has_lines() || lines && self.masked {
            return;
        }
        self.area = lines.then(|| Area { follow: true, holds_long: true, ..Area::default() });
        if !lines && self.text.contains('\n') {
            self.restore(self.snapshot().in_one_line());
        }
        // The steps before it are of a field of the other kind.
        (self.line, self.bounds, self.scroll) = (None, None, px(0.0));
        self.undo.clear();
        self.redo.clear();
        self.last_step = None;
        self.broken.clear();
        cx.notify();
    }

    pub(super) fn holds_long(&self) -> bool {
        self.area.as_ref().is_some_and(|a| a.holds_long)
    }

    /// How many rows the text takes in the width it was last drawn in: one before it was.
    pub(crate) fn rows(&mut self, window: &Window) -> usize {
        self.lay_out(window);
        self.area.as_ref().map_or(1, |a| a.rows.len().max(1))
    }

    /// Whether Up or Down goes to another row from where the caret is, and not out of the text.
    pub(crate) fn has_row(&mut self, up: bool, window: &Window) -> bool {
        self.lay_out(window);
        let caret = self.caret();
        self.area.as_ref().is_some_and(|a| {
            let row = a.row_of(caret);
            if up { row > 0 } else { row + 1 < a.rows.len() }
        })
    }

    /// Puts `text` in at the caret as the person would, with its line breaks.
    pub(crate) fn put_in(&mut self, text: &str, cx: &mut Context<Self>) {
        let own = self.pasted(text);
        self.replace(self.selection.clone(), &own, Step::Other, cx);
    }

    /// What is pasted, as this field takes it.
    pub(super) fn pasted(&self, text: &str) -> String {
        if self.has_lines() {
            many_lines(text)
        } else {
            text.chars().map(|c| if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c }).collect()
        }
    }

    /// The person moved the caret or changed the text.
    pub(super) fn follow(&mut self) {
        if let Some(area) = &mut self.area {
            (area.follow, area.row_end, area.goal) = (true, None, None);
        }
    }

    /// The holder put a text in: it is seen from its start, unless the person is in it.
    pub(super) fn show_the_start(&mut self) {
        if let Some(area) = &mut self.area {
            (area.follow, area.row_end, area.goal) = (area.focused, None, None);
            if !area.focused {
                area.down = px(0.0);
            }
        }
    }

    /// Lays the rows out for the text as it is now: a key may come before the frame that draws what the last one did.
    pub(super) fn lay_out(&mut self, window: &Window) {
        let size = self.font_size;
        let Some(Area { rows, laid: Some(laid), .. }) = &mut self.area else { return };
        if laid.text == self.text && !rows.is_empty() {
            return;
        }
        laid.text.clone_from(&self.text);
        rows.clear();
        let run = |len| TextRun { len, font: laid.font.clone(), color: gpui::black(), background_color: None, underline: None, strikethrough: None };
        let mut start = 0;
        for line in self.text.split('\n') {
            let mut cuts = vec![0];
            if !line.is_empty() {
                let shaped = window.text_system().shape_text(line.to_string().into(), size, &[run(line.len())], Some(laid.width), None);
                for wrapped in shaped.iter().flatten() {
                    cuts.extend(wrapped.wrap_boundaries().iter().filter_map(|b| Some(wrapped.runs().get(b.run_ix)?.glyphs.get(b.glyph_ix)?.index)));
                }
            }
            cuts.push(line.len());
            for (i, cut) in cuts.windows(2).enumerate() {
                if cut[0] >= cut[1] && !line.is_empty() {
                    continue;
                }
                let text = SharedString::from(line[cut[0]..cut[1]].to_string());
                let runs = if text.is_empty() { vec![] } else { vec![run(text.len())] };
                let shaped = window.text_system().shape_line(text, size, &runs, None);
                rows.push(Row { range: start + cut[0]..start + cut[1], wrapped: i + 2 < cuts.len(), line: shaped });
            }
            start += line.len() + 1;
        }
    }

    /// A key that is another one in a field of many lines.
    pub(super) fn area_key(&mut self, key: &str, ctrl: bool, shift: bool, window: &Window, cx: &mut Context<Self>) -> bool {
        if !self.has_lines() || ctrl {
            return false;
        }
        if key == "enter" {
            self.replace(self.selection.clone(), "\n", Step::Other, cx);
            return true;
        }
        if !matches!(key, "home" | "end" | "up" | "down" | "pageup" | "pagedown") {
            return false;
        }
        self.lay_out(window);
        let (caret, view) = (self.caret(), self.bounds.map_or(px(0.0), |b| b.size.height));
        let Some(area) = self.area.as_ref().filter(|a| !a.rows.is_empty()) else { return false };
        let row = area.row_of(caret);
        let page = ((view / area.row_height.max(px(1.0))) as usize).saturating_sub(1).max(1);
        let last = area.rows.len() - 1;
        let x = area.goal.filter(|(at, _)| *at == caret).map_or_else(|| area.x_of(row, caret), |(_, x)| x);
        let across = |to: Option<usize>, beyond: usize| to.map_or((beyond, false), |to| area.nearest(to, x));
        let (to, row_end) = match key {
            "home" => (area.rows[row].range.start, false),
            "end" => (area.rows[row].range.end, area.rows[row].wrapped),
            "up" => across(row.checked_sub(1), 0),
            "down" => across((row < last).then_some(row + 1), self.text.len()),
            "pageup" => across((row > 0).then_some(row.saturating_sub(page)), 0),
            "pagedown" => across((row < last).then_some((row + page).min(last)), self.text.len()),
            _ => return false,
        };
        let goal = (!matches!(key, "home" | "end")).then_some((to, x));
        if shift {
            self.select_to(to, cx);
        } else {
            self.move_to(to, cx);
        }
        if let Some(area) = &mut self.area {
            (area.row_end, area.goal) = (row_end.then_some(to), goal);
        }
        true
    }

    /// The place in the text under `position`, and whether it is the end of a wrapped row; none in a field of one line.
    pub(super) fn area_place(&mut self, position: Point<Pixels>, window: &Window) -> Option<(usize, bool)> {
        self.lay_out(window);
        let (area, bounds) = (self.area.as_ref()?, self.bounds?);
        let row = f32::from(position.y - bounds.top() + area.down) / f32::from(area.row_height).max(1.0);
        let row = (row.max(0.0) as usize).min(area.rows.len().saturating_sub(1));
        Some(area.nearest(row, position.x - bounds.left()))
    }

    /// The caret went to the end of a wrapped row.
    pub(super) fn stay_at_row_end(&mut self, at: usize) {
        if let Some(area) = &mut self.area {
            area.row_end = Some(at);
        }
    }

    /// Where the text `range` is drawn, as far as the row it starts on: an input method puts its window there. It may ask
    /// before the frame that follows the caret, and gets what that will have.
    pub(super) fn area_bounds(&mut self, range: &Range<usize>, bounds: Bounds<Pixels>, window: &Window) -> Option<Bounds<Pixels>> {
        self.lay_out(window);
        let area = self.area.as_ref()?;
        let row = area.row_of(range.start);
        let top = bounds.top() + area.row_height * row as f32 - area.moved_up(self.caret(), bounds.size.height);
        Some(Bounds::from_corners(point(bounds.left() + area.x_of(row, range.start), top), point(bounds.left() + area.x_of(row, range.end), top + area.row_height)))
    }

    /// The wheel over the field scrolls it, and past its end what is around it.
    pub(super) fn on_wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let (Some(area), Some(bounds)) = (&mut self.area, self.bounds) else { return };
        let to = (area.down - event.delta.pixel_delta(area.row_height).y).min(area.most(bounds.size.height)).max(px(0.0));
        if to != area.down {
            (area.down, area.follow) = (to, false);
            cx.notify();
            cx.stop_propagation();
        }
    }

    /// The bar beside a field of many lines, to be added after it.
    pub(crate) fn bar(field: &Entity<TextField>, t: &Theme, cx: &App) -> Option<impl IntoElement> {
        let place = field.read(cx).area.as_ref()?.place.clone();
        Some(listing::bar_of(move || place.get(), t))
    }

    /// How far the text is moved up, and how many rows it has.
    #[cfg(test)]
    pub(crate) fn scrolled(&self) -> (Pixels, usize) {
        self.area.as_ref().map_or((px(0.0), 0), |a| (a.down, a.rows.len()))
    }
}

/// The element that lays out and paints a field of many lines.
pub(super) struct Rows {
    pub field: Entity<TextField>,
    pub colours: FieldColours,
}

impl Element for Rows {
    type RequestLayoutState = ();
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Option<Hitbox> {
        let (font, row_height) = (window.text_style().font(), window.line_height());
        self.field.update(cx, |field, _| {
            let focused = field.focus.is_focused(window);
            let caret = field.caret();
            let Some(area) = &mut field.area else { return };
            // Another size wraps it in other rows and shows fewer of them: a caret that was seen stays so.
            if let Some(old) = field.bounds.filter(|old| focused && old.size != bounds.size) {
                let top = area.row_height * area.row_of(caret) as f32 - area.down;
                area.follow |= top >= px(-0.5) && top + area.row_height <= old.size.height + px(0.5);
            }
            let width = (bounds.size.width - px(RIGHT)).max(px(1.0));
            let laid = area.laid.take().filter(|l| l.width == width && l.font == font);
            if laid.is_none() {
                area.rows.clear();
            }
            area.laid = Some(laid.unwrap_or(Laid { text: String::new(), font, width }));
            area.row_height = row_height;
            area.follow |= focused && !area.focused;
            area.focused = focused;
            field.lay_out(window);
            let Some(area) = &mut field.area else { return };
            area.down = area.moved_up(caret, bounds.size.height);
            area.follow = false;
            let most = area.most(bounds.size.height);
            area.place.set((bounds, area.down, most));
            field.bounds = Some(bounds);
            let end = match area.rows.as_slice() {
                [] => Some(px(0.0)),
                [row] => Some(row.line.width),
                _ => None,
            };
            field.grip = end.and_then(|end| field.grip_in(bounds, end));
        });
        self.field.read(cx).grip.map(|g| window.insert_hitbox(g, HitboxBehavior::Normal))
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), grip: &mut Option<Hitbox>, window: &mut Window, cx: &mut App) {
        hold(grip.as_ref(), window);
        let focus = self.field.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.field.clone()), cx);
        let focused = focus.is_focused(window);
        let field = self.field.read(cx);
        let Some(area) = &field.area else { return };
        let (row_height, size, font) = (area.row_height, field.font_size, window.text_style().font());
        let run = |len, color, underline| TextRun { len, font: font.clone(), color, background_color: None, underline, strikethrough: None };
        let mut quads = Vec::new();
        let mut lines = Vec::new();
        if field.text.is_empty() {
            let words = field.placeholder.clone();
            if !words.is_empty() {
                let runs = [run(words.len(), self.colours.placeholder, None)];
                let shaped = window.text_system().shape_text(words, size, &runs, Some((bounds.size.width - px(RIGHT)).max(px(1.0))), None);
                let mut y = bounds.top();
                for line in shaped.into_iter().flatten() {
                    let high = line.size(row_height).height;
                    lines.push((point(bounds.left(), y), Shaped::Wrapped(line)));
                    y += high;
                }
            }
        }
        let first = (area.down / row_height.max(px(1.0))) as usize;
        for (i, row) in area.rows.iter().enumerate().skip(first) {
            let top = bounds.top() + row_height * i as f32 - area.down;
            if top >= bounds.bottom() {
                break;
            }
            let of = |r: &Range<usize>| (r.start < row.range.end && r.end > row.range.start).then(|| r.start.max(row.range.start) - row.range.start..r.end.min(row.range.end) - row.range.start);
            let selected = of(&field.selection);
            // A break inside the selection is seen too, also on a row with nothing else on it.
            let with_break = !row.wrapped && field.selection.start <= row.range.end && field.selection.end > row.range.end;
            if selected.is_some() || with_break {
                let from = selected.as_ref().map_or(row.line.width, |s| row.line.x_for_index(s.start));
                let to = selected.as_ref().map_or(row.line.width, |s| row.line.x_for_index(s.end)) + if with_break { px(BREAK) } else { px(0.0) };
                quads.push(fill(Bounds::from_corners(point(bounds.left() + from, top), point(bounds.left() + to, top + row_height)), self.colours.selection));
            }
            if row.range.is_empty() {
                continue;
            }
            let marked = field.marked.as_ref().and_then(of);
            let runs: Vec<TextRun> = pieces(row.range.len(), marked.as_ref(), selected.as_ref())
                .into_iter()
                .map(|(piece, marked, selected)| {
                    let color = if selected { self.colours.selected_text } else { self.colours.text };
                    run(piece.len(), color, marked.then_some(UnderlineStyle { color: Some(color), thickness: px(1.0), wavy: false }))
                })
                .collect();
            let text = SharedString::from(field.text[row.range.clone()].to_string());
            lines.push((point(bounds.left(), top), Shaped::Line(Box::new(window.text_system().shape_line(text, size, &runs, None)))));
        }
        if focused && field.selection.is_empty() {
            let row = area.row_of(field.caret());
            let at = point(bounds.left() + area.x_of(row, field.caret()), bounds.top() + row_height * row as f32 - area.down);
            quads.push(fill(Bounds::new(at, gpui::size(px(1.5), row_height)), self.colours.caret));
        }
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            quads.into_iter().for_each(|q| window.paint_quad(q));
            for (at, line) in lines {
                let _ = match line {
                    Shaped::Line(line) => line.paint(at, row_height, TextAlign::Left, None, window, cx),
                    Shaped::Wrapped(line) => line.paint(at, row_height, TextAlign::Left, None, window, cx),
                };
            }
        });
    }
}

/// A line to be painted: a row of the text, or one of the placeholder's.
enum Shaped {
    Line(Box<ShapedLine>),
    Wrapped(gpui::WrappedLine),
}
