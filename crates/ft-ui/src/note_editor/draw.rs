//! How the note looks: its rows, what is selected, the bullets and boxes, the caret. Only what is in sight is shaped and
//! painted.

use std::ops::Range;
use std::sync::Arc;

use ft_notes_core::edit::{Pos, Selection};
use ft_notes_core::note::{Mark, Picture, Style};
use ft_notes_core::search::Found;
use gpui::{
    div, fill, point, prelude::*, px, relative, size, App, BorderStyle, Bounds, ContentMask,
    Context, CursorStyle, DragMoveEvent, Element, ElementId, ElementInputHandler, Entity,
    ExternalPaths, Focusable, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId,
    LayoutId, MouseButton, PaintQuad, Pixels, Point, ShapedLine, SharedString, StrikethroughStyle,
    TextAlign, TextRun, UnderlineStyle, Window, WrappedLine,
};

use super::layout::{Row, Spec};
use super::{read, NoteEditor};
use crate::album::{fitted, make_next, Sheet, Shown};
use crate::text_field::pieces;
use crate::theme::{Theme, GLYPH_FONT};

/// Room at the right for the bar and for the caret at the end of a full row.
const RIGHT: f32 = 12.0;
/// How far a selected line break reaches past its row.
const BREAK: f32 = 5.0;
const CARET: f32 = 1.5;
/// CheckMark.
const TICK: &str = "\u{E73E}";

impl NoteEditor {
    /// The note as an element that fills what is around it. The font comes from there too.
    pub fn element(editor: &Entity<NoteEditor>, cx: &mut App) -> impl IntoElement {
        let focus = editor.focus_handle(cx);
        let on = || editor.clone();
        let (key, down, up, out, moved, wheel) = (on(), on(), on(), on(), on(), on());
        let (over, dropped) = (on(), on());
        div()
            .id("ft-note")
            .key_context("FtNote")
            .track_focus(&focus)
            .cursor(CursorStyle::IBeam)
            .size_full()
            .on_key_down(move |event, window, cx| {
                key.update(cx, |e, cx| e.on_key_down(event, window, cx))
            })
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                down.update(cx, |e, cx| e.on_mouse_down(event, window, cx));
            })
            .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                up.update(cx, |e, _| e.on_mouse_up())
            })
            .on_mouse_up_out(MouseButton::Left, move |_, _, cx| {
                out.update(cx, |e, _| e.on_mouse_up())
            })
            .on_scroll(move |event, _, cx| wheel.update(cx, |e, cx| e.on_wheel(event, cx)))
            .on_drag_move(move |event: &DragMoveEvent<ExternalPaths>, window, cx| {
                let at = event.event.position;
                let at = Some(at).filter(|at| event.bounds.contains(at));
                over.update(cx, |e, cx| e.files_over(at, window, cx));
            })
            .on_drop(move |files: &ExternalPaths, window, cx| {
                dropped.update(cx, |e, cx| e.files_dropped(files.paths(), window, cx));
            })
            .child(Rows { editor: moved })
    }
}

/// The element that lays out and paints the note.
pub(super) struct Rows {
    pub(super) editor: Entity<NoteEditor>,
}

/// What a frame paints, in this order.
#[derive(Default)]
pub(super) struct Frame {
    pub(super) quads: Vec<PaintQuad>,
    sheets: Vec<(Bounds<Pixels>, Arc<Sheet>)>,
    pub(super) lines: Vec<(Point<Pixels>, Pixels, ShapedLine)>,
    placeholder: Vec<(Point<Pixels>, Pixels, WrappedLine)>,
    /// What lies on the pictures: which are selected, and where dropped files are to go.
    pub(super) over: Vec<PaintQuad>,
    caret: Option<PaintQuad>,
    /// The boxes of the to-dos, for the pointer's shape.
    pub(super) boxes: Vec<Hitbox>,
    /// The pictures in sight, and where they are.
    pub(super) pictures: Vec<(Picture, Bounds<Pixels>)>,
}

/// Search returns marks in order, but callers of `NoteEditor::mark` can supply any order.
/// Check both endpoints once so a long wrapped line can skip marks on either side of each row.
#[derive(Default)]
pub(super) struct SearchMarks {
    marks: Vec<Found>,
    ordered: bool,
}

impl SearchMarks {
    pub(super) fn new(marks: Vec<Found>) -> Self {
        let ordered = marks.is_sorted_by(|a, b| {
            a.line < b.line
                || (a.line == b.line
                    && a.range.start <= b.range.start
                    && a.range.end <= b.range.end)
        });
        Self { marks, ordered }
    }

    pub(super) fn clear(&mut self) {
        self.marks.clear();
    }

    fn in_row(&self, line: usize, row: &Range<usize>) -> Vec<Range<usize>> {
        let mut marks = self.marks.as_slice();
        if self.ordered {
            let first = marks.partition_point(|m| (m.line, m.range.end) <= (line, row.start));
            marks = &marks[first..];
            let count = marks.partition_point(|m| (m.line, m.range.start) < (line, row.end));
            marks = &marks[..count];
        }
        marks
            .iter()
            .filter(|m| m.line == line)
            .map(|m| {
                let within = |p: usize| p.clamp(row.start, row.end) - row.start;
                within(m.range.start)..within(m.range.end)
            })
            .filter(|m| !m.is_empty())
            .collect()
    }
}

/// The part of the row's words or picture that is selected.
fn selected(selection: Selection, line: usize, range: &Range<usize>) -> Range<usize> {
    let (from, to) = selection.ends();
    let within = |p: Pos| match p.line.cmp(&line) {
        std::cmp::Ordering::Less => range.start,
        std::cmp::Ordering::Equal => p.at.clamp(range.start, range.end),
        std::cmp::Ordering::Greater => range.end,
    };
    within(from)..within(to)
}

impl NoteEditor {
    fn frame(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Frame {
        let spec = Spec {
            font: window.text_style().font(),
            size: self.text_size,
            width: (bounds.size.width - px(RIGHT)).max(px(1.0)),
            scale: window.scale_factor(),
        };
        self.end_composition();
        let focused = self.focus.is_focused(window);
        let high = f64::from(f32::from(bounds.size.height));
        self.follow |= focused && !self.focused;
        self.focused = focused;
        if let Some(old) = self.bounds.filter(|old| old.size != bounds.size) {
            // Another size wraps it in other rows and shows fewer of them: a caret that was seen stays so.
            let old = f64::from(f32::from(old.size.height));
            let (top, row) = self.layout.extent(self.caret().0);
            self.follow |= focused && top - self.down >= -0.5 && top + row - self.down <= old + 0.5;
        }
        // What was at the top stays there when the rows are other ones.
        let top = self
            .layout
            .spec()
            .filter(|laid| **laid != spec && !self.layout.is_empty())
            .and_then(|_| {
                let at = self.layout.at(self.down);
                // It is none that an input method composes over.
                let line = self
                    .layout
                    .line(at.line)
                    .filter(|l| at.row < l.row_count())?;
                let place = match line.what(at.row) {
                    Row::Words { range, .. } => range.start,
                    Row::Picture(..) => 0,
                };
                let (top, height) = self.layout.extent(at);
                Some((Pos::new(at.line, place), self.down - top, height))
            });
        self.lay_out_for(&spec, window);
        if let Some((place, past, old)) = top.filter(|top| self.layout.line(top.0.line).is_some()) {
            self.put_at_top(self.row_of(place, false), past, old);
        }
        self.down = self.moved_up(high);
        self.follow = false;
        self.bounds = Some(bounds);
        self.place
            .set((bounds, px(self.down as f32), px(self.most(high) as f32)));
        // Under a pointer that is still there can be another line now.
        let dropping = self.dropping.filter(|_| cx.has_active_drag());
        self.dropping = dropping.and_then(|_| self.line_for_files(window.mouse_position(), window));
        let t = Theme::of(cx);
        let mut frame = self.paint_list(&spec, bounds, window, &t);
        self.put_pictures(&mut frame, &spec, bounds, window, &t);
        let host = self.host.clone();
        make_next(self, |e| &mut e.album, || host.pictures(), cx);
        frame
    }

    /// Puts in the pictures that are there, and has the others made.
    pub(super) fn put_pictures(
        &mut self,
        frame: &mut Frame,
        spec: &Spec,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        t: &Theme,
    ) {
        self.album.begin();
        for (picture, space) in &frame.pictures {
            let shown = self
                .album
                .show(picture, fitted(picture, spec.width, spec.scale));
            if let Shown::Ready(sheet) = shown {
                frame.sheets.push((*space, sheet));
                continue;
            }
            frame.quads.push(gpui::quad(
                *space,
                px(4.0),
                t.blank,
                px(1.0),
                t.edge,
                BorderStyle::Solid,
            ));
            if let Shown::Missing = shown {
                // REQ-1122. In a narrow note as much of it as there is room for. The frame can be much higher than the
                // note's window, so it stands in the middle of what is in sight.
                let look = spec.look(Style::Body);
                let run = plain(look.font, self.texts.missing.len(), t.secondary.into());
                let text = self.texts.missing.clone();
                let line = window
                    .text_system()
                    .shape_line(text, look.size, &[run], None);
                let left = (space.size.width - line.width()) / 2.0;
                let middle = space.intersect(&bounds).center().y - space.top();
                let most = (space.size.height - look.row).max(px(0.0));
                let top = (middle - look.row / 2.0).clamp(px(0.0), most);
                let at = space.origin + point(left.max(px(4.0)), top);
                frame.lines.push((at, look.row, line));
            }
        }
    }

    pub(super) fn paint_list(
        &self,
        spec: &Spec,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        t: &Theme,
    ) -> Frame {
        let mut frame = Frame::default();
        if self.layout.is_empty() {
            return frame;
        }
        let high = f64::from(f32::from(bounds.size.height));
        let selection = self.selection();
        let editable = self.host.editable();
        // What an input method composes stands in the place of what is selected.
        let selection = match (&self.composed, &self.composition) {
            (Some(composed), Some(composition)) => {
                let place = |at| Pos::new(composed.line, composed.at + at);
                let Range { start, end } = composition.selected;
                Selection::new(place(start), place(end))
            }
            _ => selection,
        };
        let y = |top: f64| bounds.top() + px((top - self.down) as f32);
        let mut next = Some(self.layout.at(self.down));
        while let Some(at) = next {
            next = self.layout.down(at);
            let (Some(line), (top, height)) = (self.layout.line(at.line), self.layout.extent(at))
            else {
                break;
            };
            if top > self.down + high {
                break;
            }
            if at.row >= line.row_count() {
                continue;
            }
            let (top, height) = (y(top), px(height as f32));
            let (from, to) = selection.ends();
            let ends_selected = from.line <= at.line && at.line < to.line;
            let (range, text, wrapped) = match line.what(at.row) {
                Row::Picture(shown, own) => {
                    // What is composed has its row beside a picture, so none is selected then.
                    let picked = self.composed.is_none()
                        && !selection.is_empty()
                        && selected(selection, at.line, &(0..1)) == (0..1);
                    let space = Bounds::new(point(bounds.left(), top), own);
                    frame.pictures.push((shown, space));
                    if picked {
                        // REQ-1120.
                        let edge = Hsla::from(t.selected_background);
                        let line = gpui::outline(space, edge, BorderStyle::Solid);
                        frame.over.push(line.border_widths(px(2.0)));
                    }
                    if ends_selected {
                        let corner = point(space.right(), top);
                        let line_break = Bounds::new(corner, size(px(BREAK), height));
                        frame.quads.push(fill(line_break, t.field().selection));
                    }
                    continue;
                }
                Row::Words {
                    range,
                    text,
                    wrapped,
                } => (range, text, wrapped),
            };
            let mark = line.mark().unwrap_or(Mark::BODY);
            let marked = self
                .composed
                .as_ref()
                .filter(|c| c.line == at.line)
                .and_then(|c| {
                    let end = c.at + self.composition.as_ref()?.text.len();
                    let within = |p: usize| p.clamp(range.start, range.end) - range.start;
                    Some(within(c.at)..within(end)).filter(|m| !m.is_empty())
                });
            let picked = selected(selection, at.line, &range);
            let picked = picked.start - range.start..picked.end - range.start;
            let found = if self.composed.is_none() {
                self.found.in_row(at.line, &range)
            } else {
                Vec::new()
            };
            let runs = runs(spec, mark, text, marked, &picked, &found, t);
            let Some(shaped) = self.layout.shape(at, Some(runs), window) else {
                continue;
            };
            let left = bounds.left() + line.indent();
            let breaks = !wrapped && ends_selected;
            for f in &found {
                let start = point(left + shaped.x_for_index(f.start), top);
                let end = point(left + shaped.x_for_index(f.end), top + height);
                let place = Bounds::from_corners(start, end);
                frame.quads.push(fill(place, t.hover).corner_radii(px(3.0)));
            }
            if !picked.is_empty() || breaks {
                let end = shaped.x_for_index(picked.end) + px(if breaks { BREAK } else { 0.0 });
                let corners = (
                    point(left + shaped.x_for_index(picked.start), top),
                    point(left + end, top + height),
                );
                frame.quads.push(fill(
                    Bounds::from_corners(corners.0, corners.1),
                    t.field().selection,
                ));
            }
            if at.row == 0 {
                let space = Bounds::new(point(bounds.left(), top), size(line.indent(), height));
                sign(&mut frame, spec, mark, space, editable, window, t);
            }
            frame.lines.push((point(left, top), height, shaped));
        }
        if let Some(line) = self.dropping {
            // The files go after this line.
            let (top, height) = self.layout.extent(self.layout.end_of(line));
            let thick = px(2.0).min(bounds.size.height);
            let end = y(top + height).clamp(bounds.top() + thick, bounds.bottom());
            let across = Bounds::new(point(bounds.left(), end - thick), size(spec.width, thick));
            frame.over.push(fill(across, t.selected_background));
        }
        if editable && self.composition.is_none() && self.blank() {
            frame.placeholder = self.placeholder_lines(spec, bounds, window, t);
        }
        if editable && self.focused && selection.is_empty() {
            let (at, place) = self.caret();
            let (top, height) = self.layout.extent(at);
            let left = bounds.left() + self.layout.x_of(at, place, window);
            let caret = Bounds::new(point(left, y(top)), size(px(CARET), px(height as f32)));
            frame.caret = Some(fill(caret, t.field().caret));
        }
        frame
    }

    /// Nothing is in the note, not even a bullet.
    fn blank(&self) -> bool {
        let blank = read(&*self.host, |editor| match editor.lines() {
            [only] => only
                .words()
                .is_some_and(|w| w.text.is_empty() && w.mark == Mark::BODY),
            _ => false,
        });
        blank.unwrap_or(false)
    }

    fn placeholder_lines(
        &self,
        spec: &Spec,
        bounds: Bounds<Pixels>,
        window: &Window,
        t: &Theme,
    ) -> Vec<(Point<Pixels>, Pixels, WrappedLine)> {
        if self.texts.placeholder.is_empty() {
            return Vec::new();
        }
        let look = spec.look(Style::Body);
        let run = plain(
            look.font,
            self.texts.placeholder.len(),
            t.field().placeholder,
        );
        let shaped = window.text_system().shape_text(
            self.texts.placeholder.clone(),
            look.size,
            &[run],
            Some(spec.width),
            None,
        );
        let mut top = bounds.top();
        let place = |line: WrappedLine| {
            let at = point(bounds.left(), top);
            top += line.size(look.row).height;
            (at, look.row, line)
        };
        shaped.into_iter().flatten().map(place).collect()
    }
}

fn plain(font: gpui::Font, len: usize, color: Hsla) -> TextRun {
    TextRun {
        len,
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// `piece` cut where one of `found` begins or ends, each part with whether it lies in one. They are in order and apart.
fn cut_by(piece: Range<usize>, found: &[Range<usize>]) -> Vec<(Range<usize>, bool)> {
    let mut out = Vec::new();
    let mut at = piece.start;
    for f in found {
        let (start, end) = (f.start.clamp(at, piece.end), f.end.clamp(at, piece.end));
        out.extend([(at..start, false), (start..end, true)]);
        at = end;
    }
    out.push((at..piece.end, false));
    out.retain(|(part, _)| !part.is_empty());
    out
}

/// The colours of a row, of which some is composed, some selected and some searched for.
fn runs(
    spec: &Spec,
    mark: Mark,
    text: &str,
    composed: Option<Range<usize>>,
    picked: &Range<usize>,
    found: &[Range<usize>],
    t: &Theme,
) -> Vec<TextRun> {
    let look = spec.look(mark.style);
    let done = mark.style == Style::Todo && mark.done;
    // The line through a ticked to-do ends with its last word, not with the blank a row was cut after.
    let words = text.trim_end().len();
    let cut = |(piece, composed, picked): (Range<usize>, bool, bool)| {
        let middle = if done {
            words.clamp(piece.start, piece.end)
        } else {
            piece.end
        };
        [piece.start..middle, middle..piece.end]
            .into_iter()
            .flat_map(|p| cut_by(p, found))
            .map(move |(p, found)| (p, composed, picked, found))
    };
    pieces(
        text.len(),
        composed.as_ref(),
        Some(picked).filter(|p| !p.is_empty()),
    )
    .into_iter()
    .flat_map(cut)
    .map(|(piece, composed, picked, found)| {
        let color = match (picked, found, done) {
            (true, ..) => t.field().selected_text,
            (false, true, _) => t.mark.into(),
            (false, false, true) => t.secondary.into(),
            (false, false, false) => t.text.into(),
        };
        TextRun {
            underline: composed.then_some(UnderlineStyle {
                color: Some(color),
                thickness: px(1.0),
                wavy: false,
            }),
            // REQ-1111.
            strikethrough: (done && piece.start < words).then_some(StrikethroughStyle {
                color: Some(color),
                thickness: px(1.0),
            }),
            ..plain(look.font.clone(), piece.len(), color)
        }
    })
    .collect()
}

/// What stands before the words of an item or a to-do, in the middle of `space`, which is as high as the first row.
fn sign(
    frame: &mut Frame,
    spec: &Spec,
    mark: Mark,
    space: Bounds<Pixels>,
    editable: bool,
    window: &mut Window,
    t: &Theme,
) {
    let middle = |side: Pixels, across: f32| {
        let corner = point(
            space.left() + (space.size.width - side) * across,
            space.top() + (space.size.height - side) / 2.0,
        );
        window.pixel_snap_bounds(Bounds::new(corner, size(side, side)))
    };
    match mark.style {
        Style::Body | Style::Heading => {}
        Style::Item => {
            let side = (spec.size * 0.36).max(px(4.0));
            let dot = fill(middle(side, 0.45), Hsla::from(t.text));
            frame.quads.push(dot.corner_radii(side / 2.0));
        }
        Style::Todo => {
            let side = (spec.size * 1.1).round().min(space.size.width);
            let place = middle(side, 0.3);
            let (ground, edge) = if mark.done {
                (t.selected_background.into(), t.selected_background.into())
            } else {
                (gpui::transparent_black(), Hsla::from(t.secondary))
            };
            let radius = side * 0.28;
            frame.quads.push(gpui::quad(
                place,
                radius,
                ground,
                px(1.5),
                edge,
                BorderStyle::Solid,
            ));
            if mark.done {
                let run = plain(gpui::font(GLYPH_FONT), TICK.len(), t.selected_text.into());
                let tick = window.text_system().shape_line(
                    SharedString::from(TICK),
                    side * 0.72,
                    &[run],
                    None,
                );
                let left = place.left() + (side - tick.width()) / 2.0;
                frame.lines.push((point(left, place.top()), side, tick));
            }
            if editable {
                frame
                    .boxes
                    .push(window.insert_hitbox(space, HitboxBehavior::Normal));
            }
        }
    }
}

impl Element for Rows {
    type RequestLayoutState = ();
    type PrepaintState = Frame;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = gpui::Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Frame {
        // A box that is only partly in sight takes the pointer only there.
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.editor
                .update(cx, |editor, cx| editor.frame(bounds, window, cx))
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        frame: &mut Frame,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (focus, takes_text) = {
            let editor = self.editor.read(cx);
            (editor.focus.clone(), editor.takes_text())
        };
        // Without it the window takes no text, and no input method opens.
        if takes_text {
            window.handle_input(
                &focus,
                ElementInputHandler::new(bounds, self.editor.clone()),
                cx,
            );
        }
        // The pointer is followed outside the note too, while its button is down.
        let editor = self.editor.clone();
        window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, window, cx| {
            if phase.bubble() {
                editor.update(cx, |e, cx| e.on_mouse_move(event, window, cx));
            }
        });
        for hitbox in &frame.boxes {
            window.set_cursor_style(CursorStyle::PointingHand, hitbox);
        }
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for quad in frame.quads.drain(..) {
                window.paint_quad(quad);
            }
            for (space, sheet) in frame.sheets.drain(..) {
                sheet.paint(space, window);
            }
            for quad in frame.over.drain(..) {
                window.paint_quad(quad);
            }
            for (at, height, line) in frame.lines.drain(..) {
                let _ = line.paint(at, height, TextAlign::Left, None, window, cx);
            }
            for (at, height, line) in frame.placeholder.drain(..) {
                let _ = line.paint(at, height, TextAlign::Left, None, window, cx);
            }
            if let Some(caret) = frame.caret.take() {
                window.paint_quad(caret);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-1130. Compare with scanning every mark, including across wrap boundaries and
    /// when a caller supplies overlapping, nested, repeated or out-of-order ranges.
    #[test]
    fn row_marks_match_the_full_scan_in_input_order() {
        let mark = |line, range| Found { line, range };
        let cases = [
            vec![],
            vec![
                mark(0, 1..8),
                mark(1, 0..3),
                mark(1, 3..3),
                mark(1, 3..5),
                mark(1, 3..5),
                mark(1, 4..usize::MAX),
                mark(2, 0..1),
            ],
            vec![mark(1, 0..8), mark(1, 2..4), mark(1, 5..6)],
            vec![mark(1, 3..5), mark(1, 0..6)],
            vec![mark(2, 0..2), mark(1, 3..6), mark(2, 1..4)],
        ];
        for all in cases {
            let marks = SearchMarks::new(all.clone());
            for line in 0..4 {
                for start in 0..=8 {
                    for end in start..=8 {
                        let expected: Vec<_> = all
                            .iter()
                            .filter(|m| m.line == line)
                            .filter_map(|m| {
                                let a = start.max(m.range.start);
                                let b = end.min(m.range.end);
                                (a < b).then(|| a - start..b - start)
                            })
                            .collect();
                        assert_eq!(marks.in_row(line, &(start..end)), expected);
                    }
                }
            }
        }
    }

    /// REQ-1111. Every byte is drawn once, whatever is ticked, composed and selected.
    #[test]
    fn a_ticked_line_is_struck_through_to_its_last_word() {
        let palette = ft_prefs_core::palette::Palette::resolve(
            ft_prefs_core::prefs::ThemeMode::Light,
            ft_prefs_core::prefs::Prefs::default().accent,
            ft_prefs_core::palette::System {
                dark: false,
                high_contrast: None,
                transparency: false,
            },
        );
        let t = Theme::from(palette);
        let spec = Spec {
            font: gpui::font("any"),
            size: px(14.0),
            width: px(100.0),
            scale: 1.0,
        };
        let drawn = |done, text: &str, composed, picked: Range<usize>| {
            let mark = Mark {
                style: Style::Todo,
                done,
            };
            let runs = runs(&spec, mark, text, composed, &picked, &[], &t);
            assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), text.len());
            runs.iter()
                .map(|r| (r.len, r.strikethrough.is_some(), r.underline.is_some()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            drawn(true, "one two  ", None, 0..0),
            [(7, true, false), (2, false, false)]
        );
        assert_eq!(drawn(false, "one ", None, 0..0), [(4, false, false)]);
        assert_eq!(
            drawn(true, "one two ", Some(4..7), 2..8),
            [
                (2, true, false),
                (2, true, false),
                (3, true, true),
                (1, false, false)
            ]
        );
        assert_eq!(
            drawn(true, "  ", None, 0..1),
            [(1, false, false), (1, false, false)]
        );
        assert_eq!(drawn(true, "", None, 0..0), []);
    }
}
