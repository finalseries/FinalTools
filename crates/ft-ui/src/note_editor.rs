//! The editor of one note (`specs/11-notes.md`, 2.2): the caret, selecting, the keys, the pointer, the clipboard and an input
//! method's composition. What an edit does to the note is [`Editor`]'s to say; where the lines are is [`layout`]'s and how they
//! look [`draw`]'s. `docs/11-notes/design.md` has the keys and the choices.
//!
//! The text an input method has not committed yet is not in the note. It is drawn over it at the caret, and Enter and the
//! arrow keys are the input method's then (REQ-1114).

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use ft_notes_core::edit::{Editor, Pos, Selection, TooLong};
use ft_notes_core::fragment::Fragment;
use ft_notes_core::note::Style;
use gpui::{
    point, prelude::*, px, App, Bounds, ClipboardEntry, ClipboardItem, Context, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, Global, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, ScrollEvent, SharedString, UTF16Selection,
    Window,
};

use crate::listing::{self, Place};
use crate::theme::Theme;

mod draw;
mod layout;
mod words;

#[cfg(test)]
mod tests;

use layout::{At, Composed, Layout, Row, Spec};

/// Whoever has the notes. There may be no note to show; both functions do nothing then.
pub trait NoteHost {
    fn read(&self, look: &mut dyn FnMut(&Editor));

    /// Changes the note or only what is selected in it. [`Editor::revision`] tells which.
    fn edit(&self, change: &mut dyn FnMut(&mut Editor));

    /// Whether the note can be changed. One in 最近删除 cannot (REQ-1133): it can be selected and copied.
    fn editable(&self) -> bool {
        true
    }
}

fn read<R>(host: &dyn NoteHost, look: impl FnOnce(&Editor) -> R) -> Option<R> {
    let (mut look, mut out) = (Some(look), None);
    host.read(&mut |editor| out = look.take().map(|look| look(editor)).or(out.take()));
    out
}

fn edit<R>(host: &dyn NoteHost, change: impl FnOnce(&mut Editor) -> R) -> Option<R> {
    let (mut change, mut out) = (Some(change), None);
    host.edit(&mut |editor| out = change.take().map(|change| change(editor)).or(out.take()));
    out
}

/// What the editor tells whoever holds it. Moving the caret is told by GPUI's own notice only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteEditorEvent {
    /// The person changed the note.
    Changed,
    /// REQ-1115: an edit was refused whole because the note would get too long.
    TooLong,
}

/// What the program copied last, with its styles (REQ-1113). The clipboard holds the plain text and `key`, so that text
/// another program copied since, equal or not, is never taken for it.
#[derive(Default)]
struct Copied {
    key: u64,
    fragment: Fragment,
}

impl Global for Copied {}

fn clipboard_key(key: u64) -> String {
    format!("ft-note:{}:{key}", std::process::id())
}

/// What an input method has not committed yet.
struct Composition {
    text: String,
    /// What goes into the note with it, before and after it: what is left of a longer part of the line, all of which is
    /// selected in the note, when the input method composes a part of that again.
    around: [String; 2],
    /// What it has selected in its own text. The caret is drawn at the end of it.
    selected: Range<usize>,
    /// What was selected before the input method named the part of the line that its text is to replace. It is again when
    /// the text does not come.
    before: Option<Selection>,
}

impl Composition {
    fn pieces(&self) -> [&str; 3] {
        [&self.around[0], &self.text, &self.around[1]]
    }
}

/// What the pointer selects while its button is down.
#[derive(Clone, Copy)]
struct Drag {
    /// What was pressed on: a place, a word or a line. It stays selected whichever way the pointer goes.
    from: (Pos, Pos),
    grain: Grain,
    /// Where the pointer was last.
    pointer: Point<Pixels>,
    /// The next frame scrolls, because the pointer is above or below the note.
    pulls: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Grain {
    Character,
    Word,
    Line,
}

pub struct NoteEditor {
    host: Rc<dyn NoteHost>,
    focus: FocusHandle,
    placeholder: SharedString,
    text_size: Pixels,
    composition: Option<Composition>,
    layout: Layout,
    /// How the composition is drawn, as the note was laid out last.
    composed: Option<Composed>,
    bounds: Option<Bounds<Pixels>>,
    /// How far the note is moved up.
    down: f64,
    /// The next frame brings the caret into sight. Not after the wheel.
    follow: bool,
    focused: bool,
    /// The caret is there, at the end of a wrapped row and not at the beginning of the next one.
    row_end: Option<Pos>,
    /// Where across the rows Up and Down go on from, while the caret is where they left it.
    goal: Option<(Pos, Pixels)>,
    drag: Option<Drag>,
    /// For the bar: where the note was drawn, how far it is scrolled, and how far it can be.
    place: Rc<Cell<Place>>,
}

impl EventEmitter<NoteEditorEvent> for NoteEditor {}

impl Focusable for NoteEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl NoteEditor {
    /// `text_size` is that of body text. `placeholder` is shown in a note without content.
    pub fn new(
        host: Rc<dyn NoteHost>,
        placeholder: impl Into<SharedString>,
        text_size: Pixels,
        cx: &mut Context<Self>,
    ) -> NoteEditor {
        NoteEditor {
            host,
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
            placeholder: placeholder.into(),
            text_size,
            composition: None,
            layout: Layout::default(),
            composed: None,
            bounds: None,
            down: 0.0,
            follow: true,
            focused: false,
            row_end: None,
            goal: None,
            drag: None,
            place: Rc::default(),
        }
    }

    /// The host shows another note now, or the same one as it was read again. It is seen where its caret is. What an input
    /// method is composing goes on at that caret, if the note can be edited. What is selected there was not to be replaced.
    pub fn show_another(&mut self, cx: &mut Context<Self>) {
        self.end_composition();
        if let Some(composition) = &mut self.composition {
            composition.before = None;
            // It is of the other note.
            composition.around = Default::default();
            edit(&*self.host, |editor| {
                editor.select(Selection::at(editor.selection().caret))
            });
        }
        self.layout.clear();
        self.down = 0.0;
        self.drag = None;
        self.follow();
        cx.notify();
    }

    /// A note that takes no text takes no composition. The window takes the input method away by itself then, with what
    /// it still holds, as [`draw`] gives it nothing to type into.
    fn end_composition(&mut self) {
        if !self.takes_text() && self.composition.take().is_some() {
            self.composed = None;
        }
    }

    /// There is a note, and it can be edited.
    fn takes_text(&self) -> bool {
        self.host.editable() && read(&*self.host, |_| ()).is_some()
    }

    /// An input method holds text that is not committed.
    pub fn composing(&self) -> bool {
        self.composition.is_some()
    }

    /// Changes the note for the person, as a button or a menu does. The caret comes into sight. What an input method is
    /// composing is put in first, as it stands: the change is one of the note as it is seen. When that is refused, the change
    /// is not made either.
    pub fn change(
        &mut self,
        change: impl FnOnce(&mut Editor) -> Result<(), TooLong>,
        cx: &mut Context<Self>,
    ) {
        // What is refused leaves the caret and what is in sight as they are.
        if !self.host.editable() || !self.finish(cx) {
            return;
        }
        if self.change_there(change, cx) {
            self.follow();
        }
    }

    /// The same without scrolling to the caret. False when it is refused.
    fn change_there(
        &mut self,
        change: impl FnOnce(&mut Editor) -> Result<(), TooLong>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.host.editable() {
            return false;
        }
        let done = edit(&*self.host, |editor| {
            let before = editor.revision();
            let done = change(editor);
            (done, editor.revision() != before)
        });
        let fits = matches!(done, Some((Ok(()), _)));
        if let Some((done, changed)) = done {
            if changed {
                cx.emit(NoteEditorEvent::Changed);
            }
            if done.is_err() {
                cx.emit(NoteEditorEvent::TooLong);
            }
        }
        cx.notify();
        fits
    }

    fn follow(&mut self) {
        (self.follow, self.row_end, self.goal) = (true, None, None);
    }

    fn select(&mut self, selection: Selection, cx: &mut Context<Self>) {
        edit(&*self.host, |editor| editor.select(selection));
        self.follow();
        cx.notify();
    }

    /// Moves the caret, or the end of the selection that is the caret.
    fn go(&mut self, to: Pos, extend: bool, cx: &mut Context<Self>) {
        let anchor = if extend { self.selection().anchor } else { to };
        self.select(Selection::new(anchor, to), cx);
    }

    fn selection(&self) -> Selection {
        read(&*self.host, Editor::selection).unwrap_or_default()
    }

    // ---- Where things are ----

    /// Lays the note out as it is now: a key may come before the frame that draws what the last one did.
    fn lay_out(&mut self, window: &Window) {
        let Some(spec) = self.layout.spec().cloned() else {
            return;
        };
        self.lay_out_for(&spec, window);
    }

    fn lay_out_for(&mut self, spec: &Spec, window: &Window) {
        let (layout, composition) = (&mut self.layout, &self.composition);
        let composed = read(&*self.host, |editor| {
            let composed = composition
                .as_ref()
                .map(|c| Composed::new(editor.lines(), editor.selection(), c.pieces()));
            layout.sync(
                spec,
                editor.lines(),
                composed.as_ref(),
                window.text_system(),
            );
            composed
        });
        if composed.is_none() {
            layout.clear();
        }
        self.composed = composed.flatten();
    }

    /// Where the caret is drawn: the row, and the place in its line as it is drawn.
    fn caret(&self) -> (At, usize) {
        let caret = self.selection().caret;
        let (at, row_end) = match (&self.composed, &self.composition) {
            (Some(composed), Some(composition)) => (
                Pos::new(composed.line, composed.at + composition.selected.end),
                false,
            ),
            _ => (caret, self.row_end == Some(caret)),
        };
        (self.row_of(at, row_end), at.at)
    }

    fn row_of(&self, at: Pos, row_end: bool) -> At {
        let row = self
            .layout
            .line(at.line)
            .map_or(0, |line| line.row_of(at.at, row_end));
        At { line: at.line, row }
    }

    fn most(&self, high: f64) -> f64 {
        (self.layout.height() - high).max(0.0)
    }

    /// How far the note is moved up in a window `high`, with the caret in sight if it is to be followed.
    fn moved_up(&self, high: f64) -> f64 {
        let mut down = self.down;
        if self.follow {
            let (top, row) = self.layout.extent(self.caret().0);
            if row <= high {
                down = down.min(top).max(top + row - high);
            } else if top + row <= down || top >= down + high {
                // A picture that is higher than the window: any part of it will do.
                down = top;
            }
        }
        down.min(self.most(high)).max(0.0)
    }

    /// The place under `position`, and whether it is the end of a wrapped row. For a word it is the one before the character
    /// under the pointer, not the nearest one.
    fn place_at(
        &mut self,
        position: Point<Pixels>,
        grain: Grain,
        window: &Window,
    ) -> Option<(Pos, bool)> {
        self.lay_out(window);
        let (_, place, row_end) = self.place_in(position, grain, self.down, window)?;
        Some((place, row_end))
    }

    /// The same as the note was laid out last, with the row. While an input method composes, the place may be in its text, and
    /// it is never one of the note's own that is not drawn. `down` is how far the note is moved up.
    fn place_in(
        &self,
        position: Point<Pixels>,
        grain: Grain,
        down: f64,
        window: &Window,
    ) -> Option<(At, Pos, bool)> {
        let bounds = self.bounds.filter(|_| !self.layout.is_empty())?;
        let y = f64::from(f32::from(position.y - bounds.top())) + down;
        if y >= self.layout.height() {
            // Below the note is its end.
            let (at, place) = self.layout.end();
            return Some((at, place, false));
        }
        let (at, x) = (self.layout.at(y), position.x - bounds.left());
        let (place, row_end) = match grain {
            Grain::Word => (self.layout.under(at, x, window), false),
            Grain::Character | Grain::Line => self.layout.nearest(at, x, window),
        };
        Some((at, place, row_end))
    }

    /// The to-do whose box is under `position` (REQ-1111). The whole space before the words takes the press.
    fn box_at(&mut self, position: Point<Pixels>, window: &Window) -> Option<usize> {
        self.lay_out(window);
        let bounds = self.bounds.filter(|b| b.contains(&position))?;
        let y = f64::from(f32::from(position.y - bounds.top())) + self.down;
        let at = self.layout.at(y);
        let line = self.layout.line(at.line)?;
        let (top, height) = self.layout.extent(at);
        let within = at.row == 0
            && (top..top + height).contains(&y)
            && position.x - bounds.left() < line.indent();
        // The box may be that of the last selected line, which an input method's text is drawn in.
        let owner = match &self.composed {
            Some(composed) if composed.line == at.line => composed.owner,
            _ => at.line,
        };
        (within && line.mark()?.style == Style::Todo).then_some(owner)
    }

    /// The bar beside the note, to be added after it.
    pub fn bar(editor: &Entity<NoteEditor>, cx: &App) -> impl IntoElement {
        let place = editor.read(cx).place.clone();
        listing::bar_of(move || place.get(), &Theme::of(cx))
    }

    // ---- Keys ----

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.composing() {
            // The input method has the keys.
            return;
        }
        let m = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if m.platform {
            return;
        }
        let taken = match (m.control, m.alt, m.shift) {
            (false, true, false) => self.move_lines(key, cx),
            (_, true, _) => false,
            (control, false, shift) => {
                self.caret_key(key, control, shift, window, cx)
                    || self.edit_key(key, control, shift, cx)
            }
        };
        if taken {
            cx.stop_propagation();
        }
    }

    /// REQ-1112.
    fn move_lines(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let up = match key {
            "up" => true,
            "down" => false,
            _ => return false,
        };
        let change = move |editor: &mut Editor| {
            if up {
                editor.move_up();
            } else {
                editor.move_down();
            }
            Ok(())
        };
        self.change(change, cx);
        true
    }

    fn caret_key(
        &mut self,
        key: &str,
        control: bool,
        shift: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let to = match (key, control) {
            ("left" | "right", _) => read(&*self.host, |editor| {
                let (from, to) = editor.selection().ends();
                match (key, control || shift || from == to) {
                    ("left", false) => from,
                    ("left", true) => back(editor, control),
                    (_, false) => to,
                    (_, true) => forth(editor, control),
                }
            }),
            ("home", true) => Some(Pos::default()),
            ("end", true) => read(&*self.host, end),
            ("home" | "end" | "up" | "down" | "pageup" | "pagedown", false) => {
                return self.row_key(key, shift, window, cx);
            }
            _ => return false,
        };
        if let Some(to) = to {
            self.go(to, shift, cx);
        }
        true
    }

    /// The keys that go by the rows as they are drawn.
    fn row_key(&mut self, key: &str, shift: bool, window: &Window, cx: &mut Context<Self>) -> bool {
        self.lay_out(window);
        if self.layout.is_empty() {
            return true;
        }
        let caret = self.selection().caret;
        let (at, place) = self.caret();
        let side = |end: bool| match self.layout.line(at.line).map(|line| line.what(at.row)) {
            Some(Row::Words { range, wrapped, .. }) if end => {
                (Pos::new(at.line, range.end), wrapped)
            }
            Some(Row::Words { range, .. }) => (Pos::new(at.line, range.start), false),
            _ => (Pos::new(at.line, usize::from(end)), false),
        };
        if matches!(key, "home" | "end") {
            let (to, row_end) = side(key == "end");
            self.go(to, shift, cx);
            self.row_end = row_end.then_some(to);
            return true;
        }
        let x = match self.goal {
            Some((left, x)) if left == caret => x,
            _ => self.layout.x_of(at, place, window),
        };
        let page = |down: bool| {
            let (top, row) = self.layout.extent(at);
            let high = self
                .bounds
                .map_or(0.0, |b| f64::from(f32::from(b.size.height)));
            let by = (high - row).max(row);
            let to = self.layout.at(if down { top + by } else { top - by });
            // A page is at least a row, also beside a picture higher than the window.
            Some(match down {
                true => to.max(self.layout.down(at)?),
                false => to.min(self.layout.up(at)?),
            })
        };
        let row = match key {
            "up" => self.layout.up(at),
            "down" => self.layout.down(at),
            "pageup" => page(false),
            _ => page(true),
        };
        let (to, row_end) = match row {
            Some(row) => self.layout.nearest(row, x, window),
            None if matches!(key, "up" | "pageup") => (Pos::default(), false),
            None => (read(&*self.host, end).unwrap_or(caret), false),
        };
        self.go(to, shift, cx);
        self.row_end = row_end.then_some(to);
        self.goal = Some((to, x));
        true
    }

    fn edit_key(&mut self, key: &str, control: bool, shift: bool, cx: &mut Context<Self>) -> bool {
        match (key, control, shift) {
            ("enter", false, _) => self.change(Editor::enter, cx),
            ("backspace", _, _) => self.change(
                |editor| {
                    let start = back(editor, control);
                    // At the beginning of a line it is the line before that is meant, and `Editor` finds it.
                    editor.backspace(start.at);
                    Ok(())
                },
                cx,
            ),
            ("delete", false, true) | ("x", true, false) => self.cut(cx),
            ("delete", _, false) => self.change(
                |editor| {
                    let end = forth(editor, control);
                    editor.delete_forward(end.at);
                    Ok(())
                },
                cx,
            ),
            ("a", true, false) => {
                edit(&*self.host, Editor::select_all);
                (self.row_end, self.goal) = (None, None);
                cx.notify();
            }
            ("c" | "insert", true, false) => self.copy(cx),
            ("v", true, false) | ("insert", false, true) => {
                if let Some(item) = cx.read_from_clipboard() {
                    self.paste_item(&item, cx);
                }
            }
            ("z", true, false) => self.change(
                |editor| {
                    editor.undo();
                    Ok(())
                },
                cx,
            ),
            ("z", true, true) | ("y", true, false) => {
                self.change(
                    |editor| {
                        editor.redo();
                        Ok(())
                    },
                    cx,
                );
            }
            ("0" | "1" | "2" | "3", true, false) => {
                let style = match key {
                    "1" => Style::Heading,
                    "2" => Style::Item,
                    "3" => Style::Todo,
                    _ => Style::Body,
                };
                self.change(
                    |editor| {
                        editor.switch_style(style);
                        Ok(())
                    },
                    cx,
                );
            }
            ("enter", true, false) => self.change(
                |editor| {
                    editor.tick_selected();
                    Ok(())
                },
                cx,
            ),
            _ => return false,
        }
        true
    }

    // ---- The clipboard ----

    /// REQ-1113: plain text for other programs; the lines themselves for this one. Of what an input method is composing, what
    /// is selected in it.
    pub fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some(Composition { text, selected, .. }) = &self.composition {
            if !selected.is_empty() {
                cx.write_to_clipboard(ClipboardItem::new_string(text[selected.clone()].into()));
            }
            return;
        }
        let Some(fragment) = read(&*self.host, Editor::copy).filter(|f| !f.is_empty()) else {
            return;
        };
        let key = cx.try_global::<Copied>().map_or(0, |c| c.key) + 1;
        let item = ClipboardItem::new_string_with_metadata(fragment.text(), clipboard_key(key));
        cx.set_global(Copied { key, fragment });
        cx.write_to_clipboard(item);
    }

    pub fn cut(&mut self, cx: &mut Context<Self>) {
        if !self.host.editable() {
            return;
        }
        self.copy(cx);
        if let Some(Composition { selected, .. }) = &self.composition {
            let Range { start, end } = *selected;
            let left = self.composed_with(&(start..end), "");
            if left.is_empty() {
                self.type_in("", cx);
            } else if let Some(composition) = &mut self.composition {
                (composition.text, composition.selected) = (left, start..start);
                self.follow();
                cx.notify();
            }
            return;
        }
        self.change(
            |editor| {
                editor.delete_selection();
                Ok(())
            },
            cx,
        );
    }

    fn paste_item(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) {
        let own = cx
            .try_global::<Copied>()
            .filter(|copied| item.metadata() == Some(&clipboard_key(copied.key)))
            .map(|copied| copied.fragment.clone());
        let fragment = own.or_else(|| {
            // Only words, for now: a picture or a file has no text.
            let words = item
                .entries()
                .iter()
                .any(|e| matches!(e, ClipboardEntry::String(_)));
            let text = item.text().filter(|_| words)?;
            Some(Fragment::from_text(&words::clean(&text)))
        });
        if let Some(fragment) = fragment {
            self.change(|editor| editor.paste(fragment), cx);
        }
    }

    // ---- The pointer ----

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        // Coming here by a press does not bring the caret into sight, as coming by the keyboard does.
        self.focused = true;
        if let Some(line) = self.box_at(event.position, window) {
            // REQ-1111: at once, and neither the caret nor what is in sight moves.
            self.change_there(
                |editor| {
                    editor.tick(line);
                    Ok(())
                },
                cx,
            );
            return;
        }
        if self.composing() {
            return;
        }
        let grain = match event.click_count {
            0 | 1 => Grain::Character,
            2 => Grain::Word,
            _ => Grain::Line,
        };
        // The note has just been laid out, for the boxes.
        let Some((_, at, row_end)) = self.place_in(event.position, grain, self.down, window) else {
            return;
        };
        let from = match grain {
            Grain::Character if event.modifiers.shift => {
                let anchor = self.selection().anchor;
                (anchor, anchor)
            }
            _ => self.around(at, grain),
        };
        self.drag = Some(Drag {
            from,
            grain,
            pointer: event.position,
            pulls: false,
        });
        self.drag_to(at, row_end, cx);
    }

    /// What of the note one press at `at` takes.
    fn around(&self, at: Pos, grain: Grain) -> (Pos, Pos) {
        let found = read(&*self.host, |editor| {
            let line = &editor.lines()[at.line];
            let range = match (grain, line.words()) {
                (Grain::Character, _) => at.at..at.at,
                (Grain::Word, Some(words)) => words::word_at(&words.text, at.at),
                (Grain::Word, None) | (Grain::Line, _) => 0..line.end(),
            };
            (Pos::new(at.line, range.start), Pos::new(at.line, range.end))
        });
        found.unwrap_or((at, at))
    }

    /// Selects from what was pressed on to what the pointer is over.
    fn drag_to(&mut self, at: Pos, row_end: bool, cx: &mut Context<Self>) {
        let Some(Drag { from, grain, .. }) = self.drag else {
            return;
        };
        let over = self.around(at, grain);
        let selection = if over.0 < from.0 {
            Selection::new(from.1, over.0)
        } else {
            Selection::new(from.0, over.1.max(from.1))
        };
        self.select(selection, cx);
        self.row_end = (row_end && selection.caret == at).then_some(at);
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(drag), Some(bounds)) = (&mut self.drag, self.bounds) else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) || self.composition.is_some() {
            self.drag = None;
            return;
        }
        drag.pointer = event.position;
        let grain = drag.grain;
        if event.position.y < bounds.top() || event.position.y > bounds.bottom() {
            self.pull(window, cx);
        } else if let Some((at, row_end)) = self.place_at(event.position, grain, window) {
            self.drag_to(at, row_end, cx);
        }
    }

    /// The pointer is above or below the note with its button down: every frame scrolls further.
    fn pull(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.as_mut().filter(|drag| !drag.pulls) else {
            return;
        };
        drag.pulls = true;
        cx.on_next_frame(window, |this, window, cx| {
            if let Some(drag) = &mut this.drag {
                drag.pulls = false;
            }
            if this.pull_once(window, cx) {
                this.pull(window, cx);
            }
        });
    }

    /// Scrolls towards the pointer, faster the further away it is, and selects as far as is in sight then. False when the
    /// pointer is not above or below the note any more, or there is nothing more to scroll to.
    fn pull_once(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let (Some(Drag { pointer, grain, .. }), Some(bounds)) = (self.drag, self.bounds) else {
            return false;
        };
        let past =
            (pointer.y - bounds.bottom()).max(px(0.0)) + (pointer.y - bounds.top()).min(px(0.0));
        if past == px(0.0) {
            return false;
        }
        let past = f64::from(f32::from(past));
        let high = f64::from(f32::from(bounds.size.height));
        self.lay_out(window);
        let was = self.down;
        self.down = (self.down + past.signum() * (past.abs() / 4.0).clamp(1.0, 40.0))
            .min(self.most(high))
            .max(0.0);
        // One unit inside, or it would be the row that is only about to come into sight.
        let edge = pointer
            .y
            .clamp(bounds.top(), (bounds.bottom() - px(1.0)).max(bounds.top()));
        let place = self.place_in(point(pointer.x, edge), grain, self.down, window);
        if let Some((_, at, row_end)) = place {
            self.drag_to(at, row_end, cx);
            self.follow = false;
        }
        self.down != was
    }

    fn on_mouse_up(&mut self) {
        self.drag = None;
    }

    /// The wheel over the note scrolls it, and past its end what is around it.
    fn on_wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let (Some(spec), Some(bounds)) = (self.layout.spec(), self.bounds) else {
            return;
        };
        let by = event.delta.pixel_delta(spec.look(Style::Body).row).y;
        let high = f64::from(f32::from(bounds.size.height));
        let to = (self.down - f64::from(f32::from(by)))
            .min(self.most(high))
            .max(0.0);
        if to != self.down {
            (self.down, self.follow) = (to, false);
            cx.notify();
            cx.stop_propagation();
        }
    }

    // ---- Input methods ----

    /// The text an input method is told about: that of the caret's line with what it composes in it, what is selected there and
    /// what it composes. A whole note would be copied at every key press.
    fn document(&self) -> (usize, String, Range<usize>, Option<Range<usize>>) {
        let own = read(&*self.host, |editor| {
            let (lines, selection) = (editor.lines(), editor.selection());
            if let Some(composition) = &self.composition {
                let composed = Composed::new(lines, selection, composition.pieces());
                let Range { start, end } = composition.selected;
                let selected = composed.at + start..composed.at + end;
                let marked = composed.at..composed.at + composition.text.len();
                return (composed.line, composed.text, selected, Some(marked));
            }
            let Pos { line, at } = selection.caret;
            let Some(words) = lines[line].words() else {
                return (line, String::new(), 0..0, None);
            };
            let (from, to) = selection.ends();
            let start = if from.line == line { from.at } else { 0 };
            let end = if to.line == line {
                to.at
            } else {
                words.text.len()
            };
            debug_assert!((start..=end).contains(&at));
            (line, words.text.clone(), start..end, None)
        });
        own.unwrap_or_default()
    }

    /// What the part of the caret's line that an input method or another service names is, as it is drawn. The Windows platform
    /// names none.
    fn named(&self, range: &Range<usize>) -> Named {
        let (line, drawn, selected, marked) = self.document();
        let end = words::from_utf16(&drawn, range.end);
        let part = words::from_utf16(&drawn, range.start).min(end)..end;
        let Some(marked) = marked else {
            // Beside a picture there is no text to tell its two sides apart.
            return Named::Selection(if part == selected {
                self.selection()
            } else {
                Selection::new(Pos::new(line, part.start), Pos::new(line, part.end))
            });
        };
        let own = (marked.start <= part.start && part.end <= marked.end)
            .then(|| part.start - marked.start..part.end - marked.start);
        // What is put in together.
        let pieces = self.composition.as_ref().map_or([""; 3], |c| c.pieces());
        let whole = marked.start - pieces[0].len()..marked.end + pieces[2].len();
        let all = part.start.min(whole.start)..part.end.max(whole.end);
        // On both sides of it the line is the note's own, up to the selection and from it on.
        let (from, to) = self.selection().ends();
        let from = Pos::new(from.line, from.at - (whole.start - all.start));
        let to = Pos::new(to.line, to.at + (all.end - whole.end));
        // As it is to be in the note: where a line of it ends, only a blank is drawn.
        let text = [&drawn[..whole.start], &pieces.concat(), &drawn[whole.end..]].concat();
        Named::WithComposed {
            own,
            all: Selection::new(from, to),
            around: [&text[all.start..part.start], &text[part.end..all.end]].map(str::to_owned),
        }
    }

    /// The composition with `text` in the place of a part of it.
    fn composed_with(&self, part: &Range<usize>, text: &str) -> String {
        let own = self.composition.as_ref().map_or("", |c| &c.text);
        [&own[..part.start], text, &own[part.end..]].concat()
    }

    /// Puts in what was typed or committed, as [`words::clean`] gives it. A composition is an undo step of its own.
    /// False when it is refused.
    fn type_in(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let composition = self.composition.take();
        if text.is_empty() && composition.is_none() {
            return true;
        }
        let before = composition.as_ref().and_then(|c| c.before);
        if text.is_empty() {
            // The input method gave its text up. The note never had it.
            if let Some(before) = before {
                self.select(before, cx);
            }
            self.follow();
            cx.notify();
            return true;
        }
        let composed = composition.is_some();
        let [first, last] = composition.map(|c| c.around).unwrap_or_default();
        let text = [&first, text, &last].concat();
        let mut fits = true;
        self.change(
            |editor| {
                if composed {
                    editor.select(editor.selection());
                }
                let done = editor.type_text(&text);
                fits = done.is_ok();
                if done.is_err() {
                    editor.select(before.unwrap_or(editor.selection()));
                } else if composed {
                    editor.select(Selection::at(before_last(editor, &last)));
                }
                done
            },
            cx,
        );
        fits
    }

    /// Puts in what is composed, as it stands. False when it is refused.
    fn finish(&mut self, cx: &mut Context<Self>) -> bool {
        let text = self.composition.as_ref().map(|c| c.text.clone());
        text.is_none_or(|text| self.type_in(&text, cx))
    }

    /// Puts `text`, or nothing, in the place of a part of the note, with what stays before and after it there, in one edit. When it is refused, nothing has changed.
    fn replace(
        &mut self,
        part: Selection,
        text: &str,
        [first, last]: [&str; 2],
        cx: &mut Context<Self>,
    ) {
        let text = &[first, text, last].concat();
        let named = self.composition.take().and_then(|c| c.before);
        self.change(
            |editor| {
                let before = named.unwrap_or(editor.selection());
                editor.select(part);
                if text.is_empty() {
                    editor.delete_selection();
                    return Ok(());
                }
                let done = editor.type_text(text);
                editor.select(match done {
                    Ok(()) => Selection::at(before_last(editor, last)),
                    Err(_) => before,
                });
                done
            },
            cx,
        );
    }
}

/// See [`NoteEditor::named`].
enum Named {
    /// While something is composed.
    WithComposed {
        /// Where in what is composed the part is, if it is all in it,
        own: Option<Range<usize>>,
        /// what of the note the part and the composition take together,
        all: Selection,
        /// and the text there before and after the part.
        around: [String; 2],
    },
    Selection(Selection),
}

/// The place before `text`, which has just been put in and ends at the caret.
fn before_last(editor: &Editor, text: &str) -> Pos {
    let caret = editor.selection().caret;
    let mut parts = text.rsplit('\n');
    let (mut line, mut end) = (caret.line, caret.at);
    let mut part = parts.next().unwrap_or_default();
    for above in parts {
        line = line.saturating_sub(1);
        (end, part) = (editor.lines()[line].end(), above);
    }
    // A mark at the beginning of a line may have made a list of it.
    Pos::new(line, end.saturating_sub(part.len()))
}

/// The place one character, or one word, before the caret.
fn back(editor: &Editor, word: bool) -> Pos {
    let Pos { line, at } = editor.selection().caret;
    match (at, editor.lines()[line].words()) {
        (0, _) => match line.checked_sub(1) {
            Some(above) => Pos::new(above, editor.lines()[above].end()),
            None => Pos::default(),
        },
        (_, None) => Pos::new(line, 0),
        (_, Some(words)) if word => Pos::new(line, words::word_before(&words.text, at)),
        (_, Some(words)) => Pos::new(line, words::before(&words.text, at)),
    }
}

/// The place one character, or one word, after the caret.
fn forth(editor: &Editor, word: bool) -> Pos {
    let Pos { line, at } = editor.selection().caret;
    let here = &editor.lines()[line];
    match here.words() {
        _ if at >= here.end() && line + 1 < editor.lines().len() => Pos::new(line + 1, 0),
        _ if at >= here.end() => Pos::new(line, here.end()),
        None => Pos::new(line, 1),
        Some(words) if word => Pos::new(line, words::word_after(&words.text, at)),
        Some(words) => Pos::new(line, words::after(&words.text, at)),
    }
}

fn end(editor: &Editor) -> Pos {
    let last = editor.lines().len() - 1;
    Pos::new(last, editor.lines()[last].end())
}

impl EntityInputHandler for NoteEditor {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let (_, text, ..) = self.document();
        let start = words::from_utf16(&text, range.start);
        let end = words::from_utf16(&text, range.end).max(start);
        adjusted.replace(words::to_utf16(&text, start)..words::to_utf16(&text, end));
        Some(text[start..end].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let (_, text, selected, _) = self.document();
        let Selection { anchor, caret } = self.selection();
        Some(UTF16Selection {
            range: words::to_utf16(&text, selected.start)..words::to_utf16(&text, selected.end),
            reversed: !self.composing() && caret < anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let (_, text, _, marked) = self.document();
        marked.map(|m| words::to_utf16(&text, m.start)..words::to_utf16(&text, m.end))
    }

    /// The input method leaves its text as it stands.
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.finish(cx);
    }

    fn paste(&mut self, item: ClipboardItem, _: &mut Window, cx: &mut Context<Self>) {
        self.paste_item(&item, cx);
    }

    /// Typed text, one character at a time, or what an input method commits.
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Only this: what is around it is the user's, as it is.
        let text = &words::clean(text);
        match range.map(|range| self.named(&range)) {
            // No text is no deletion, also when nothing is composed: with it the Windows platform says that there is no
            // composition (WM_IME_COMPOSITION without flags), and what is selected is the person's. To delete is to name a part.
            None => {
                self.type_in(text, cx);
            }
            // Nothing is left of what is composed: the input method gave it up.
            Some(Named::WithComposed { own: Some(own), .. })
                if text.is_empty() && self.composed_with(&own, "").is_empty() =>
            {
                self.type_in("", cx);
            }
            Some(Named::WithComposed { all, around, .. }) => {
                let [first, last] = &around;
                self.replace(all, text, [first, last], cx);
            }
            Some(Named::Selection(part)) => self.replace(part, text, ["", ""], cx),
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = selected.map_or(text.len()..text.len(), |s| {
            let end = words::from_utf16(text, s.end);
            words::from_utf16(text, s.start).min(end)..end
        });
        let selected =
            words::clean(&text[..selected.start]).len()..words::clean(&text[..selected.end]).len();
        let text = &words::clean(text);
        let own = self.composition.as_ref();
        let (mut before, mut around) =
            own.map_or_else(Default::default, |c| (c.before, c.around.clone()));
        let (text, at) = match range.map(|range| self.named(&range)) {
            None => (text.to_owned(), 0),
            // Nothing is composed there, so nothing is to be selected for it.
            Some(Named::Selection(_)) if text.is_empty() => return,
            Some(Named::WithComposed { own, .. }) if text.is_empty() => match own {
                Some(own) => (self.composed_with(&own, ""), own.start),
                // The input method gives up what it had, and puts nothing elsewhere.
                None => (String::new(), 0),
            },
            Some(Named::Selection(part)) => {
                before = Some(self.selection());
                self.select(part, cx);
                (text.to_owned(), 0)
            }
            Some(Named::WithComposed {
                all,
                around: beside,
                ..
            }) => {
                // The note has none of it before it is committed: it goes in at once, or all is as it was.
                before = before.or(Some(self.selection()));
                around = beside;
                self.select(all, cx);
                (text.to_owned(), 0)
            }
        };
        if text.is_empty() {
            self.type_in("", cx);
            return;
        }
        self.composition = Some(Composition {
            text,
            around,
            selected: at + selected.start..at + selected.end,
            before,
        });
        self.drag = None;
        self.follow();
        cx.notify();
    }

    /// Where a part of the caret's line is drawn, as far as the row it begins on. The input method puts its window there. It may
    /// ask before the frame that follows the caret, and gets what that will have.
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.lay_out(window);
        if self.layout.is_empty() {
            return None;
        }
        let (line, text, selected, _) = self.document();
        let (start, end) = (
            words::from_utf16(&text, range.start),
            words::from_utf16(&text, range.end),
        );
        let (caret, place) = self.caret();
        // The caret's own place also knows a picture's two sides and the end of a wrapped row.
        let (at, start, end) = if selected == (start..start) && start == end {
            (caret, place, place)
        } else {
            (self.row_of(Pos::new(line, start), false), start, end)
        };
        let (top, height) = self.layout.extent(at);
        let top = top - self.moved_up(f64::from(f32::from(bounds.size.height)));
        let x = |place| bounds.left() + self.layout.x_of(at, place, window);
        let top = bounds.top() + px(top as f32);
        Some(Bounds::from_corners(
            point(x(start), top),
            point(x(end), top + px(height as f32)),
        ))
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        // Both are of the line as it is drawn, so the place is one in this text. A picture beside it has places of its own.
        self.lay_out(window);
        // As in `bounds_for_range`, where the note will be in the next frame.
        let down = self.moved_up(f64::from(f32::from(self.bounds?.size.height)));
        let (row, place, _) = self.place_in(at, Grain::Character, down, window)?;
        let (line, text, ..) = self.document();
        let words = matches!(self.layout.what(row), Some(Row::Words { .. }));
        let before = text
            .get(..place.at)
            .filter(|_| words && place.line == line)?;
        Some(before.encode_utf16().count())
    }
}
