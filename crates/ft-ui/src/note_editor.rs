//! The editor of one note (`specs/11-notes.md`, 2.2 and 2.3): the caret, selecting, the keys, the pointer, the clipboard,
//! pictures and an input method's composition. What an edit does to the note is [`Editor`]'s to say; where the lines are is [`layout`]'s and how they
//! look [`draw`]'s. `docs/11-notes/design.md` has the keys and the choices.
//!
//! The text an input method has not committed yet is not in the note. It is drawn over it at the caret, and Enter and the
//! arrow keys are the input method's then (REQ-1114).

use std::cell::Cell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use ft_notes_core::edit::{Editor, Pos, Selection, Spot, TooLong};
use ft_notes_core::fragment::Fragment;
use ft_notes_core::note::{Picture, Source, Style};
use ft_notes_core::search::Found;
use gpui::{
    point, prelude::*, px, App, Bounds, ClipboardEntry, ClipboardItem, Context, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, Global, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, ScrollEvent, SharedString, UTF16Selection,
    Window,
};

use crate::album::{Album, PictureLoader};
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

    /// Changes the note, or only what is selected in it or asked for. [`Editor::revision`] tells which.
    fn edit(&self, change: &mut dyn FnMut(&mut Editor));

    /// Whether the note can be changed. One in 最近删除 cannot (REQ-1133): it can be selected and copied.
    fn editable(&self) -> bool {
        true
    }

    // Pictures. None of these may call the editor: it is at work when it asks.

    /// Where the pixels of the pictures come from.
    fn pictures(&self) -> PictureLoader;

    /// REQ-1116: these are to go into the note at `place`. The copies are made first, elsewhere, and
    /// [`NoteEditor::insert_pictures`] puts in the good ones. When another note is shown by then, it is the host that puts them
    /// into this one, at [`PicturePlace::spot`]. Every request is answered, also when none was good, and those of one note in
    /// the order they were made. It tells the person which were refused, and why.
    fn take_in(&self, place: PicturePlace, sources: Vec<Source>);

    /// These pictures, or none, are in what was copied last, and their copies are to stay for it.
    fn copied(&self, pictures: &[Picture]);

    /// Whether the copy of a picture that was copied last is still to be had.
    fn can_paste(&self, picture: &Picture) -> bool;

    /// REQ-1120: a picture was copied alone and is to go on the clipboard as a picture, for other programs too.
    fn copy_picture(&self, picture: &Picture);

    /// Whether the clipboard still holds what [`NoteHost::copy_picture`] put there last, or that is on its way there.
    fn picture_is_copied(&self) -> bool;
}

/// Where pictures are to go that were asked for, and what was seen of the note then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PicturePlace {
    pub spot: Spot,
    /// [`NoteEditor`]'s count of the same name.
    scrolled: u64,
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
    /// Something was pasted without its pictures, or without some of them: the notes they were in were deleted for good.
    PicturesGone,
    /// REQ-1120: the large view is wanted, [`crate::picture_view::PictureView`].
    OpenPicture(Picture),
}

/// What the editor says itself, in the user's language.
#[derive(Clone, Default)]
pub struct NoteTexts {
    /// In a note without content.
    pub placeholder: SharedString,
    /// REQ-1122: in the place of a picture whose copy is missing or damaged. One short line.
    pub missing: SharedString,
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
    /// What goes into the note with it, before and after it: what is left of a longer part of the line, when the input method
    /// composes a part of that again.
    around: [String; 2],
    /// What it has selected in its own text. The caret is drawn at the end of it.
    selected: Range<usize>,
    /// What of the note all this is to replace, when the input method has named a part of the line. Otherwise it is what is
    /// selected. The note's own selection stays as it is until the text is committed.
    over: Option<Selection>,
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
    texts: NoteTexts,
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
    /// How often the person has scrolled, or gone to another note.
    scrolled: u64,
    focused: bool,
    /// The caret is there, at the end of a wrapped row and not at the beginning of the next one.
    row_end: Option<Pos>,
    /// Where across the rows Up and Down go on from, while the caret is where they left it.
    goal: Option<(Pos, Pixels)>,
    drag: Option<Drag>,
    /// Files are held over the note, and would go after this line.
    dropping: Option<usize>,
    /// What was searched for, where it stands in the note as it is now (REQ-1130).
    found: draw::SearchMarks,
    album: Album,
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
    /// `text_size` is that of body text.
    pub fn new(
        host: Rc<dyn NoteHost>,
        texts: NoteTexts,
        text_size: Pixels,
        cx: &mut Context<Self>,
    ) -> NoteEditor {
        NoteEditor {
            host,
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
            texts,
            text_size,
            composition: None,
            layout: Layout::default(),
            composed: None,
            bounds: None,
            down: 0.0,
            follow: true,
            scrolled: 0,
            focused: false,
            row_end: None,
            goal: None,
            drag: None,
            dropping: None,
            found: draw::SearchMarks::default(),
            album: Album::default(),
            place: Rc::default(),
        }
    }

    pub fn set_texts(&mut self, texts: NoteTexts, cx: &mut Context<Self>) {
        self.texts = texts;
        // The line in the place of a picture is laid out with the note.
        self.layout.clear();
        cx.notify();
    }

    /// The host shows another note now, or the same one as it was read again. It is seen where its caret is. What an input
    /// method is composing goes on at that caret, if the note can be edited. What is selected there was not to be replaced.
    pub fn show_another(&mut self, cx: &mut Context<Self>) {
        self.end_composition();
        let caret = self.selection().caret;
        if let Some(composition) = &mut self.composition {
            composition.over = Some(Selection::at(caret));
            // It is of the other note.
            composition.around = Default::default();
        }
        self.layout.clear();
        self.album.look_at_all_again();
        self.down = 0.0;
        self.scrolled += 1;
        self.drag = None;
        self.dropping = None;
        self.found.clear();
        self.follow();
        cx.notify();
    }

    /// Nobody looks at the note any more. The next frame lays it out and reads its pictures again.
    pub fn put_away(&mut self) {
        self.layout.clear();
        self.composed = None;
        self.album = Album::default();
        self.found.clear();
    }

    /// REQ-1130: marks what was searched for, until the note is changed or another one is shown. The caret goes after the
    /// first place, which comes into sight, unless an input method is composing.
    pub fn mark(&mut self, found: Vec<Found>, cx: &mut Context<Self>) {
        if let Some(first) = found.first().filter(|_| !self.composing()) {
            self.go(Pos::new(first.line, first.range.end), false, cx);
        }
        self.found = draw::SearchMarks::new(found);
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

    /// Changes the note for the person, as a button or a menu does. The caret comes into sight, if anything has changed.
    ///
    /// While an input method is composing ([`NoteEditor::composing`]) it does nothing, as the keys do then: only the input
    /// method can end that, and what was put in for it would come a second time.
    pub fn change(
        &mut self,
        change: impl FnOnce(&mut Editor) -> Result<(), TooLong>,
        cx: &mut Context<Self>,
    ) {
        if !self.composing() && self.change_there(change, cx) {
            self.follow();
        }
    }

    /// The same without scrolling to the caret, and also while an input method is composing. False when neither the note nor
    /// what is selected has changed.
    fn change_there(
        &mut self,
        change: impl FnOnce(&mut Editor) -> Result<(), TooLong>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.host.editable() {
            return false;
        }
        let done = edit(&*self.host, |editor| {
            let before = (editor.revision(), editor.selection());
            let done = change(editor);
            let changed = editor.revision() != before.0;
            (done, changed, changed || editor.selection() != before.1)
        });
        let Some((done, changed, moved)) = done else {
            return false;
        };
        if changed {
            self.found.clear();
            cx.emit(NoteEditorEvent::Changed);
        }
        if done.is_err() {
            cx.emit(NoteEditorEvent::TooLong);
        }
        cx.notify();
        moved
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
        let (layout, composition, album) = (&mut self.layout, &self.composition, &self.album);
        let composed = read(&*self.host, |editor| {
            let composed = composition.as_ref().map(|c| {
                let over = c.over.unwrap_or(editor.selection());
                Composed::new(editor.lines(), over, c.pieces())
            });
            layout.sync(
                spec,
                editor.lines(),
                composed.as_ref(),
                &|picture| album.is_missing(picture),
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
            let (top, _) = self.layout.extent(at);
            let high = self.bounds.map_or(px(0.0), |b| b.size.height);
            // One row of text stays in sight, whatever is in the caret's own: it may be a picture.
            let row = self.layout.spec()?.look(Style::Body).row;
            let by = f64::from(f32::from((high - row).max(px(0.0))));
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
                let item = cx.read_from_clipboard();
                self.paste_item(item, cx);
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
        self.host
            .copied(&fragment.pictures().copied().collect::<Vec<_>>());
        if let Some(picture) = fragment.only_picture() {
            cx.set_global(Copied { key, fragment });
            self.host.copy_picture(&picture);
            return;
        }
        let item = ClipboardItem::new_string_with_metadata(fragment.text(), clipboard_key(key));
        cx.set_global(Copied { key, fragment });
        cx.write_to_clipboard(item);
    }

    pub fn cut(&mut self, cx: &mut Context<Self>) {
        if !self.host.editable() || self.composing() {
            return;
        }
        self.copy(cx);
        self.change(
            |editor| {
                editor.delete_selection();
                Ok(())
            },
            cx,
        );
    }

    /// What this program copied comes back as it was. Of other things files go first, then text, then a picture, as in the
    /// clipboard history: a program that copies text often adds a picture of it.
    fn paste_item(&mut self, item: Option<ClipboardItem>, cx: &mut Context<Self>) {
        if !self.takes_text() || self.composing() {
            return;
        }
        let alone = self.host.picture_is_copied();
        let key = item.as_ref().and_then(|item| item.metadata());
        let own = cx
            .try_global::<Copied>()
            .filter(|copied| alone || key == Some(&clipboard_key(copied.key)))
            .map(|copied| copied.fragment.clone());
        if let Some(mut fragment) = own {
            if !fragment.keep_pictures(|picture| self.host.can_paste(picture)) {
                cx.emit(NoteEditorEvent::PicturesGone);
            }
            if let Some(picture) = fragment.only_picture() {
                // REQ-1116: as one that comes from elsewhere. It does not take the place of what is selected.
                // Others that are on their way were asked for before.
                if read(&*self.host, Editor::waits) == Some(true) {
                    return self.add_pictures(vec![Source::Kept(picture)], cx);
                }
                let put = |editor: &mut Editor| {
                    let spot = editor.spot();
                    editor.insert_pictures(spot, vec![picture]).map(drop)
                };
                return self.change(put, cx);
            }
            return self.change(|editor| editor.paste(fragment), cx);
        }
        let (mut files, mut text, mut pictures) = (Vec::new(), String::new(), Vec::new());
        for entry in item.into_iter().flat_map(ClipboardItem::into_entries) {
            match entry {
                ClipboardEntry::ExternalPaths(paths) => files.extend_from_slice(paths.paths()),
                ClipboardEntry::String(string) => text.push_str(string.text()),
                ClipboardEntry::Image(image) => pictures.push(Source::Pasted(image.bytes)),
            }
        }
        if !files.is_empty() {
            self.add_pictures(files.into_iter().map(Source::File).collect(), cx);
        } else if !pictures.is_empty() && text.trim().is_empty() {
            self.add_pictures(pictures, cx);
        } else {
            let fragment = Fragment::from_text(&words::clean(&text));
            self.change(|editor| editor.paste(fragment), cx);
        }
    }

    // ---- Pictures ----

    /// REQ-1116: these are to go after the caret's line, as soon as their copies are there. For the button; pasting and
    /// dropping do the same.
    pub fn add_pictures(&mut self, sources: Vec<Source>, cx: &mut Context<Self>) {
        if sources.is_empty() || !self.host.editable() {
            return;
        }
        if let Some(spot) = edit(&*self.host, Editor::spot) {
            let scrolled = self.scrolled;
            self.host.take_in(PicturePlace { spot, scrolled }, sources);
            cx.notify();
        }
    }

    /// Puts pictures into the note whose copies are there: the answer to [`NoteHost::take_in`], for the note it was asked for.
    ///
    /// The caret goes to after them if the person has done nothing since. Otherwise nothing that the person sees moves, unless
    /// the pictures come in sight, and what an input method composes goes on as it is.
    pub fn insert_pictures(
        &mut self,
        place: PicturePlace,
        pictures: Vec<Picture>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        // Going to the caret would take away what the person has scrolled to.
        let stays = self.composing() || place.scrolled != self.scrolled;
        let spot = if stays {
            place.spot.without_caret()
        } else {
            place.spot
        };
        self.lay_out(window);
        // The row at the top, how much of it is above the window, and how high it is.
        let top = (!self.layout.is_empty()).then(|| {
            let at = self.layout.at(self.down);
            let (top, height) = self.layout.extent(at);
            (at, self.down - top, height)
        });
        self.album.look_again(|picture| pictures.contains(picture));
        let caret = self.selection();
        let mut added = 0..0;
        self.change_there(
            |editor| {
                added = editor.insert_pictures(spot, pictures)?;
                Ok(())
            },
            cx,
        );
        if added.is_empty() {
            return;
        }
        let moved = |s: Selection| s.with_lines_added(added.start, added.len());
        let moved_place = |p: Pos| moved(Selection::at(p)).caret;
        if let Some(over) = self.composition.as_mut().and_then(|c| c.over.as_mut()) {
            *over = moved(*over);
        }
        if self.selection() != moved(caret) {
            return self.follow();
        }
        self.row_end = self.row_end.map(moved_place);
        self.goal = self.goal.map(|(place, x)| (moved_place(place), x));
        if let Some(Drag { from, .. }) = &mut self.drag {
            *from = (moved_place(from.0), moved_place(from.1));
        }
        self.lay_out(window);
        if let Some((mut at, past, height)) = top {
            at.line = moved_place(Pos::new(at.line, 0)).line;
            self.put_at_top(at, past, height);
        }
    }

    /// Scrolls so that this row is at the top again, of which `past` was above the window when it was `old` high.
    fn put_at_top(&mut self, at: At, past: f64, old: f64) {
        let (top, height) = self.layout.extent(at);
        // A picture may be higher or lower now, and the same part of it is to be seen. Above it is a gap.
        self.down = top
            + if past > 0.0 {
                past * height / old
            } else {
                past
            };
    }

    /// The picture that is selected and nothing else, for what can be done with it: saving it as a file, for one (REQ-1120).
    pub fn selected_picture(&self) -> Option<Picture> {
        read(&*self.host, Editor::selected_picture).flatten()
    }

    /// Files are held over the note at `at`, or are not any more.
    fn files_over(&mut self, at: Option<Point<Pixels>>, window: &Window, cx: &mut Context<Self>) {
        let line = at.and_then(|at| self.line_for_files(at, window));
        if line != self.dropping {
            self.dropping = line;
            cx.notify();
        }
    }

    /// Files that are let go there go after this line, as it is drawn.
    fn line_for_files(&mut self, at: Point<Pixels>, window: &Window) -> Option<usize> {
        let (place, _) = self.place_for_files(at, window)?;
        Some(match self.composing() {
            true => self.caret().0.line,
            false => place.line,
        })
    }

    fn place_for_files(&mut self, at: Point<Pixels>, window: &Window) -> Option<(Pos, bool)> {
        let takes = self.takes_text();
        takes.then(|| self.place_at(at, Grain::Character, window))?
    }

    /// REQ-1116: files were let go over the note. The caret goes there, as with text that is dropped, and they go after its
    /// line. While an input method composes, the caret stays where it is.
    fn files_dropped(&mut self, files: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        self.files_over(None, window, cx);
        let Some((place, row_end)) = self.place_for_files(window.mouse_position(), window) else {
            return;
        };
        window.focus(&self.focus, cx);
        self.focused = true;
        if !self.composing() {
            self.go(place, false, cx);
            self.row_end = row_end.then_some(place);
        }
        self.add_pictures(files.iter().cloned().map(Source::File).collect(), cx);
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
        let picture = self.picture_at(event.position);
        let from = match grain {
            Grain::Character if event.modifiers.shift => {
                let anchor = self.selection().anchor;
                (anchor, anchor)
            }
            // REQ-1120: a press on a picture selects it.
            Grain::Character if picture.is_some() => self.around(at, Grain::Line),
            _ => self.around(at, grain),
        };
        self.drag = Some(Drag {
            from,
            grain,
            pointer: event.position,
            pulls: false,
        });
        self.drag_to(at, row_end, cx);
        if let Some(picture) = picture {
            // It is under the pointer, and stays there for the second press.
            self.follow = false;
            if event.click_count == 2 && !self.album.is_missing(&picture) {
                cx.emit(NoteEditorEvent::OpenPicture(picture));
            }
        }
    }

    /// The picture under `position`, as the note was laid out last.
    fn picture_at(&self, position: Point<Pixels>) -> Option<Picture> {
        let bounds = self.bounds.filter(|b| b.contains(&position))?;
        let y = f64::from(f32::from(position.y - bounds.top())) + self.down;
        let at = self.layout.at(y);
        let (top, height) = self.layout.extent(at);
        match self.layout.what(at)? {
            Row::Picture(picture, size) => ((top..top + height).contains(&y)
                && position.x - bounds.left() < size.width)
                .then_some(picture),
            Row::Words { .. } => None,
        }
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
            self.scrolled += 1;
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
                let over = composition.over.unwrap_or(selection);
                let composed = Composed::new(lines, over, composition.pieces());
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
        let over = self.composition.as_ref().and_then(|c| c.over);
        let (from, to) = over.unwrap_or(self.selection()).ends();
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
    fn type_in(&mut self, text: &str, cx: &mut Context<Self>) {
        let composition = self.composition.take();
        if composition.is_some() {
            // The view followed it, so it goes back when there is nothing to put in.
            self.follow = true;
            cx.notify();
        }
        if text.is_empty() {
            // The input method gave its text up. The note never had it.
            return;
        }
        match composition {
            None => self.change(|editor| editor.type_text(text), cx),
            Some(Composition { over, around, .. }) => {
                let over = over.unwrap_or(self.selection());
                self.replace(over, text, &around, cx);
            }
        }
    }

    /// Puts `text`, or nothing, in the place of a part of the note, with what stays before and after it there, in one edit.
    /// When it is refused, nothing has changed.
    fn replace(
        &mut self,
        part: Selection,
        text: &str,
        [first, last]: &[String; 2],
        cx: &mut Context<Self>,
    ) {
        self.follow |= self.composition.take().is_some();
        let text = &[first, text, last].concat();
        self.change(
            |editor| {
                let before = editor.selection();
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
        if let Some(text) = self.composition.as_ref().map(|c| c.text.clone()) {
            self.type_in(&text, cx);
        }
    }

    fn paste(&mut self, item: ClipboardItem, _: &mut Window, cx: &mut Context<Self>) {
        self.paste_item(Some(item), cx);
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
            None => self.type_in(text, cx),
            // Nothing is left of what is composed: the input method gave it up.
            Some(Named::WithComposed { own: Some(own), .. })
                if text.is_empty() && self.composed_with(&own, "").is_empty() =>
            {
                self.type_in("", cx);
            }
            Some(Named::WithComposed { all, around, .. }) => {
                self.replace(all, text, &around, cx);
            }
            Some(Named::Selection(part)) => self.replace(part, text, &Default::default(), cx),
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
        let (mut over, mut around) =
            own.map_or_else(Default::default, |c| (c.over, c.around.clone()));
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
                over = Some(part);
                (text.to_owned(), 0)
            }
            Some(Named::WithComposed {
                all,
                around: beside,
                ..
            }) => {
                // The note has none of it before it is committed: it goes in at once, or all is as it was.
                (over, around) = (Some(all), beside);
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
            over,
        });
        self.drag = None;
        self.follow = true;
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
