//! A text field, of one line or of many ([`area`]): typing, the caret, a selection, the clipboard, undo and redo, and an input method's
//! composition. The text an input method has not committed yet is part of the field's text, underlined, and
//! [`TextField::composing`] says so: Enter and the arrow keys are the input method's then, not the window's.
//!
//! Undo (Ctrl+Z) and redo (Ctrl+Y, Ctrl+Shift+Z) work as in an ordinary one-line edit: a run of typing is one step,
//! so is a run of Backspace or of Delete; a paste, a cut and the deletion of a selection are a step each; a
//! composition is no step while it lasts and one step once the input method has committed it. The steps go when the
//! holder puts a text in the field ([`TextField::set_text`]): nothing is undone across a summon.

use std::ops::Range;

use gpui::{
    div, fill, point, prelude::*, px, relative, size, App, Bounds, ClipboardItem, Context, CursorStyle, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, KeyDownEvent, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine, SharedString, Style, TextAlign,
    TextRun, UTF16Selection, UnderlineStyle, Window, WindowControlArea,
};

mod area;

/// Nothing to bind: the field reads its keys itself, so the window around it can take a key first.
pub(crate) fn bind_keys(_cx: &mut App) {}

/// What the field tells whoever holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextFieldEvent {
    /// The person changed the text (typing, deleting, pasting, an input method, undo). Not sent for
    /// [`TextField::set_text`].
    Changed,
    /// An insertion was refused whole because it would take the text past the field's length
    /// ([`TextField::limit`]): the text is as it was.
    Refused,
    /// A text was pasted that [`TextField::set_lines`] says is the holder's to keep: it is not in the field.
    Pasted(String),
}

/// A pasted text of so many lines, or of so many characters, is better kept beside the field than read in it.
const LONG_LINES: usize = 10;
const LONG_CHARS: usize = 1_000;

pub(crate) fn is_long(text: &str) -> bool {
    // Count lines only when the whole text is shorter than LONG_CHARS.
    (text.len() >= LONG_CHARS && text.chars().nth(LONG_CHARS - 1).is_some()) || text.split('\n').count() >= LONG_LINES
}

/// Steps of the undo history: at most this many are kept.
const UNDO_STEPS: usize = 200;

/// In a field that moves its window ([`TextField::moves_window`]): how far after the text the pointer still selects, and how far
/// above and below the line it moves the window, in logical units.
const SELECTS: f32 = 32.0;
const AROUND: f32 = 2.0;

/// What the field held at some moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Snapshot {
    text: String,
    selection: Range<usize>,
    reversed: bool,
    broken: Vec<Broken>,
}

/// A text with line breaks that was pasted into a field of one line: where it is there, and as a field of many would have it.
pub(crate) type Broken = (Range<usize>, String);

impl Snapshot {
    pub(crate) fn has_breaks(&self) -> bool {
        self.text.contains('\n')
    }

    /// With a blank for each line break, so every place in it is where it was.
    pub(crate) fn in_one_line(mut self) -> Snapshot {
        self.text = self.text.replace('\n', " ");
        self
    }
}

/// One step of the history: the field before it (undo puts it back) and after it (redo puts that back).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Record {
    before: Snapshot,
    after: Snapshot,
}

/// The kinds of step the history joins: a run of typing, of Backspace or of Delete is one step while each goes on
/// where the last left off. Everything else is a step of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Typing,
    Backspacing,
    Deleting,
    Other,
}

pub struct TextField {
    focus: FocusHandle,
    text: String,
    /// Byte offsets into `text`.
    selection: Range<usize>,
    /// The selection's moving end is its start.
    reversed: bool,
    /// The input method's uncommitted text.
    marked: Option<Range<usize>>,
    /// The field as it was before the input method's composition began; the one step the composition becomes.
    before_composition: Option<Snapshot>,
    /// The steps made, oldest first.
    undo: Vec<Record>,
    /// The steps undone, most recently undone last.
    redo: Vec<Record>,
    /// The last step's kind and the caret it left: a step of the same kind made there, with the caret still
    /// there and nothing selected, joins it.
    last_step: Option<(Step, usize)>,
    /// The most UTF-16 units the text may hold; an insertion past it is refused whole.
    limit: Option<usize>,
    /// A secret: drawn as one dot a character, and never copied or cut out of the field ([`TextField::set_masked`]).
    masked: bool,
    placeholder: SharedString,
    font_size: Pixels,
    line: Option<ShapedLine>,
    bounds: Option<Bounds<Pixels>>,
    /// How far the text is moved left so the caret stays in view.
    scroll: Pixels,
    selecting: bool,
    /// What is free of text moves the window, and where that was drawn.
    moves_window: bool,
    grip: Option<Bounds<Pixels>>,
    /// The rows of a field of many lines; none in one of one line.
    area: Option<area::Area>,
    /// The holder selected the whole text ([`TextField::offer`]), and the person has selected nothing else since.
    offered: bool,
    /// What was pasted with line breaks into a field of one line since the holder last put a text in, while nothing in it is
    /// changed.
    broken: Vec<Broken>,
}

impl EventEmitter<TextFieldEvent> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextField {
    pub fn new(placeholder: impl Into<SharedString>, font_size: Pixels, cx: &mut Context<Self>) -> TextField {
        TextField {
            focus: cx.focus_handle(),
            text: String::new(),
            selection: 0..0,
            reversed: false,
            marked: None,
            before_composition: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_step: None,
            limit: None,
            masked: false,
            placeholder: placeholder.into(),
            font_size,
            line: None,
            bounds: None,
            scroll: px(0.0),
            selecting: false,
            moves_window: false,
            grip: None,
            area: None,
            offered: false,
            broken: Vec::new(),
        }
    }

    /// The Tab key stops at this field.
    pub fn tab_stop(mut self) -> TextField {
        self.focus = self.focus.clone().tab_index(0).tab_stop(true);
        self
    }

    /// What the text leaves free of the field moves the window when dragged: all of it while it is empty, and else what is some way
    /// after the text, which can still be selected from its end. A click there puts the caret as anywhere in the field.
    pub fn moves_window(mut self) -> TextField {
        self.moves_window = true;
        self
    }

    /// The part of a field drawn in `bounds` that moves the window, with the text ending at `end`; none while the text fills it.
    fn grip_in(&self, bounds: Bounds<Pixels>, end: Pixels) -> Option<Bounds<Pixels>> {
        let from = if self.text.is_empty() { bounds.left() } else { bounds.left() + end.max(px(0.0)) + px(SELECTS) };
        (self.moves_window && from < bounds.right()).then(|| Bounds::from_corners(point(from, bounds.top() - px(AROUND)), point(bounds.right(), bounds.bottom() + px(AROUND))))
    }

    /// The field holds at most `units` UTF-16 units, as a Win32 edit control with a text limit does. An insertion
    /// that would take the text past it (a typed character, a paste, a committed composition) is refused whole and
    /// told as [`TextFieldEvent::Refused`]; deletions and replacements that do not grow the text always go through.
    pub fn limit(mut self, units: usize) -> TextField {
        self.limit = Some(units);
        self
    }

    /// A secret such as a service key: each character is drawn as a dot, the text cannot be copied or cut out of
    /// the field (Ctrl+C, Ctrl+X, Ctrl+Insert, Shift+Delete do nothing), and the word keys and a double click go to
    /// the ends instead of stopping at the blanks, which would tell where they are. Typing, pasting in and the
    /// holder's own reading of the text are as before. A field of many lines draws no dots, so it takes no secret.
    pub fn set_masked(&mut self, masked: bool, cx: &mut Context<Self>) {
        assert!(!(masked && self.has_lines()), "a field of many lines shows its text");
        if self.masked != masked {
            self.masked = masked;
            cx.notify();
        }
    }

    pub fn is_masked(&self) -> bool {
        self.masked
    }

    /// What the field draws for its text: the text, or a dot for each character of a masked one.
    pub(crate) fn shown(&self) -> String {
        if self.masked {
            std::iter::repeat_n(MASK, self.text.chars().count()).collect()
        } else {
            // The holder may have put breaks in ahead of the lines for them.
            self.text.replace('\n', " ")
        }
    }

    /// The byte offset in [`TextField::shown`] of the text's byte offset `at`.
    fn shown_at(&self, at: usize) -> usize {
        if self.masked {
            self.text[..at.min(self.text.len())].chars().count() * MASK.len_utf8()
        } else {
            at
        }
    }

    /// The text's byte offset of the byte offset `at` in [`TextField::shown`].
    fn text_at(&self, at: usize) -> usize {
        if self.masked {
            self.text.char_indices().nth(at / MASK.len_utf8()).map_or(self.text.len(), |(i, _)| i)
        } else {
            at.min(self.text.len())
        }
    }

    /// Whether Ctrl+Z has a step to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether Ctrl+Y has a step to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The text without what an input method has not committed yet.
    pub fn committed(&self) -> String {
        match &self.marked {
            Some(m) => format!("{}{}", &self.text[..m.start], &self.text[m.end..]),
            None => self.text.clone(),
        }
    }

    /// An input method holds uncommitted text (01's REQ-54).
    pub fn composing(&self) -> bool {
        self.marked.is_some()
    }

    /// The text shown while the field is empty.
    pub fn set_placeholder(&mut self, placeholder: &str, cx: &mut Context<Self>) {
        if self.placeholder.as_ref() != placeholder {
            self.placeholder = SharedString::from(placeholder.to_string());
            cx.notify();
        }
    }

    pub(crate) fn placeholder(&self) -> &str {
        &self.placeholder
    }

    /// Replaces the text, caret at its end, and forgets the undo history: what the holder puts in the field is a new
    /// beginning. No [`TextFieldEvent::Changed`] is sent.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.text != text || self.marked.is_some() {
            self.text = text.to_string();
            self.marked = None;
        }
        self.selection = self.text.len()..self.text.len();
        self.reversed = false;
        self.offered = false;
        self.before_composition = None;
        self.undo.clear();
        self.redo.clear();
        self.last_step = None;
        self.broken.clear();
        self.show_the_start();
        cx.notify();
    }

    /// The texts pasted into this field of one line that had more: where they are in [`TextField::committed`], and as they
    /// were.
    pub(crate) fn broken(&self) -> Vec<Broken> {
        let held = self.marked.clone().unwrap_or(0..0);
        let back = |at: usize| if at >= held.end { at - held.len() } else { at };
        self.broken.iter().map(|(at, was)| (back(at.start)..back(at.end), was.clone())).collect()
    }

    /// Puts `new` in place of `range`: what was pasted goes along, and is forgotten where it is not whole any more.
    fn put(&mut self, range: Range<usize>, new: &str) {
        self.text.replace_range(range.clone(), new);
        self.broken.retain_mut(|(at, _)| {
            if range.end <= at.start {
                *at = at.start - range.len() + new.len()..at.end - range.len() + new.len();
                return true;
            }
            range.start >= at.end
        });
    }

    /// What the person typed and where the caret is, for the field that comes in place of this one: none for a secret.
    /// Without what an input method still holds, the caret where that began.
    pub(crate) fn typed(&self) -> Option<Snapshot> {
        if self.masked {
            return None;
        }
        Some(match &self.marked {
            Some(m) => Snapshot { text: self.committed(), selection: m.start..m.start, reversed: false, broken: self.broken() },
            None => self.snapshot(),
        })
    }

    /// Goes on with what [`TextField::typed`] said of another field.
    pub(crate) fn go_on_with(&mut self, typed: Snapshot, cx: &mut Context<Self>) {
        self.restore(typed);
        cx.notify();
    }

    /// Selects the whole text for the person, so that what is typed next takes its place.
    pub fn offer(&mut self, cx: &mut Context<Self>) {
        self.select_all(cx);
        self.offered = true;
    }

    /// The text is selected as [`TextField::offer`] left it: not by the person.
    pub fn offered(&self) -> bool {
        self.offered && self.selection == (0..self.text.len())
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selection = 0..self.text.len();
        self.reversed = false;
        self.offered = false;
        cx.notify();
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot { text: self.text.clone(), selection: self.selection.clone(), reversed: self.reversed, broken: self.broken.clone() }
    }

    fn restore(&mut self, s: Snapshot) {
        self.text = s.text;
        self.selection = s.selection;
        self.reversed = s.reversed;
        self.broken = s.broken;
        self.marked = None;
        self.follow();
    }

    /// Puts the field back to before the last step; that step can be redone.
    fn undo(&mut self, cx: &mut Context<Self>) {
        if let Some(step) = self.undo.pop() {
            self.restore(step.before.clone());
            self.redo.push(step);
            self.last_step = None;
            cx.emit(TextFieldEvent::Changed);
            cx.notify();
        }
    }

    /// Does the last undone step again.
    fn redo(&mut self, cx: &mut Context<Self>) {
        if let Some(step) = self.redo.pop() {
            self.restore(step.after.clone());
            self.undo.push(step);
            self.last_step = None;
            cx.emit(TextFieldEvent::Changed);
            cx.notify();
        }
    }

    /// Whether a change of `range` as step `step`, made now, goes on where the last step of its kind ended: the
    /// caret is still where that step left it, nothing is selected, and the change is at the caret (a run of
    /// typing, of Backspace or of Delete). A selection being replaced, or a caret that moved, ends the run.
    fn joins_last(&self, step: Step, range: &Range<usize>) -> bool {
        let Some((last, end)) = self.last_step else { return false };
        if last != step || self.selection != (end..end) {
            return false;
        }
        match step {
            Step::Typing | Step::Deleting => range.start == end,
            Step::Backspacing => range.end == end,
            Step::Other => false,
        }
    }

    /// A change is made: `before` is the field before it. Nothing changed (a cancelled composition, an empty
    /// paste): no step, and what was undone can still be redone. Else one more step of kind `step`, or the last
    /// step grown when `joins`; a step undone before it can no longer be redone.
    fn record_step(&mut self, before: Snapshot, step: Step, joins: bool) {
        if before.text == self.text {
            return;
        }
        let after = self.snapshot();
        match self.undo.last_mut() {
            Some(last) if joins => last.after = after,
            _ => {
                self.undo.push(Record { before, after });
                if self.undo.len() > UNDO_STEPS {
                    self.undo.remove(0);
                }
            }
        }
        self.redo.clear();
        self.last_step = Some((step, self.caret()));
    }

    /// UTF-16 units of `text`: what the field's length counts.
    fn units(text: &str) -> usize {
        text.encode_utf16().count()
    }

    /// Whether putting `new` in place of `range` keeps the text within the field's length. A change that does not
    /// grow the text always does.
    fn fits(&self, range: &Range<usize>, new: &str) -> bool {
        let Some(limit) = self.limit else { return true };
        let (old, added) = (Self::units(&self.text[range.clone()]), Self::units(new));
        if self.marked.is_some() {
            // The input method commits its composition: what it composed never counted, so the committed text is
            // measured against the text without it.
            return added == 0 || Self::units(&self.text) - old + added <= limit;
        }
        added <= old || Self::units(&self.text) - old + added <= limit
    }

    /// Refuses an insertion the field's length has no room for (as `EN_MAXTEXT` told of one): the text stays, or,
    /// when the input method was committing its composition, goes back to before the composition.
    fn refuse(&mut self, cx: &mut Context<Self>) {
        if let Some(marked) = self.marked.take() {
            match self.before_composition.take() {
                Some(before) => self.restore(before),
                None => {
                    self.put(marked.clone(), "");
                    self.selection = marked.start..marked.start;
                    self.reversed = false;
                }
            }
            cx.emit(TextFieldEvent::Changed);
        }
        cx.emit(TextFieldEvent::Refused);
        cx.notify();
    }

    /// Whether the caret is after all of the text, as when it was just typed, and nothing is selected.
    pub(crate) fn at_end(&self) -> bool {
        self.selection == (self.text.len()..self.text.len())
    }

    fn caret(&self) -> usize {
        if self.reversed {
            self.selection.start
        } else {
            self.selection.end
        }
    }

    fn move_to(&mut self, at: usize, cx: &mut Context<Self>) {
        self.offered = false;
        self.selection = at..at;
        self.reversed = false;
        self.follow();
        cx.notify();
    }

    fn select_to(&mut self, at: usize, cx: &mut Context<Self>) {
        self.offered = false;
        if self.reversed {
            self.selection.start = at;
        } else {
            self.selection.end = at;
        }
        if self.selection.end < self.selection.start {
            self.reversed = !self.reversed;
            self.selection = self.selection.end..self.selection.start;
        }
        self.follow();
        cx.notify();
    }

    fn previous(&self, at: usize) -> usize {
        self.text[..at].char_indices().next_back().map_or(0, |(i, _)| i)
    }

    fn next(&self, at: usize) -> usize {
        self.text[at..].chars().next().map_or(self.text.len(), |c| at + c.len_utf8())
    }

    fn previous_word(&self, at: usize) -> usize {
        if self.masked {
            return 0;
        }
        word_before(&self.text, at)
    }

    fn next_word(&self, at: usize) -> usize {
        if self.masked {
            return self.text.len();
        }
        word_after(&self.text, at)
    }

    /// Puts `new` in place of `range` as one step of kind `step`, caret after it. An insertion the field's length
    /// has no room for is refused instead.
    fn replace(&mut self, range: Range<usize>, new: &str, step: Step, cx: &mut Context<Self>) {
        self.replace_with(range, new, None, step, cx);
    }

    /// As [`TextField::replace`], where `new` is one line of what `was` more.
    fn replace_with(&mut self, range: Range<usize>, new: &str, was: Option<String>, step: Step, cx: &mut Context<Self>) {
        if !self.fits(&range, new) {
            self.refuse(cx);
            return;
        }
        // The input method committing its composition is one step of its own, whatever it commits, counted from
        // before the composition began; an empty commit is its cancel (the Windows platform's way), and no step.
        let composing = self.marked.is_some();
        let step = if composing { Step::Other } else { step };
        let before = if composing { self.before_composition.take() } else { None }.unwrap_or_else(|| self.snapshot());
        let joins = !composing && self.joins_last(step, &range);
        self.put(range.clone(), new);
        let at = range.start + new.len();
        if composing && before.text == self.text {
            // It was cancelled.
            self.broken.clone_from(&before.broken);
        }
        if let Some(was) = was {
            self.broken.push((range.start..at, was));
        }
        self.selection = at..at;
        self.reversed = false;
        self.marked = None;
        self.follow();
        self.record_step(before, step, joins);
        cx.emit(TextFieldEvent::Changed);
        cx.notify();
    }

    /// Deletes the selection (a step of its own), or `fallback` when nothing is selected (a step of kind `step`).
    fn delete(&mut self, fallback: Range<usize>, step: Step, cx: &mut Context<Self>) {
        let (range, step) = if self.selection.is_empty() { (fallback, step) } else { (self.selection.clone(), Step::Other) };
        if !range.is_empty() {
            self.replace(range, "", step, cx);
        }
    }

    /// Puts clipboard text in at the caret, as one line in a field of one.
    pub fn paste_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let own = self.pasted(text);
        if self.holds_long() && is_long(&own) {
            cx.emit(TextFieldEvent::Pasted(own));
            return;
        }
        let breaks = !self.has_lines() && !self.masked && text.contains(['\n', '\r']);
        self.replace_with(self.selection.clone(), &own, breaks.then(|| area::many_lines(text)), Step::Other, cx);
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_some() {
            // The input method has the keys.
            return;
        }
        let m = event.keystroke.modifiers;
        if m.alt || m.platform {
            return;
        }
        let (ctrl, shift) = (m.control, m.shift);
        if self.area_key(&event.keystroke.key, ctrl, shift, window, cx) {
            cx.stop_propagation();
            return;
        }
        let caret = self.caret();
        let go = |this: &mut Self, at: usize, cx: &mut Context<Self>| {
            if shift {
                this.select_to(at, cx);
            } else {
                this.move_to(at, cx);
            }
        };
        match event.keystroke.key.as_str() {
            "left" => {
                let at = match (ctrl, shift || self.selection.is_empty()) {
                    (true, _) => self.previous_word(caret),
                    (false, true) => self.previous(caret),
                    (false, false) => self.selection.start,
                };
                go(self, at, cx);
            }
            "right" => {
                let at = match (ctrl, shift || self.selection.is_empty()) {
                    (true, _) => self.next_word(caret),
                    (false, true) => self.next(caret),
                    (false, false) => self.selection.end,
                };
                go(self, at, cx);
            }
            "home" => go(self, 0, cx),
            "end" => go(self, self.text.len(), cx),
            "backspace" => {
                let from = if ctrl { self.previous_word(caret) } else { self.previous(caret) };
                self.delete(from..caret, Step::Backspacing, cx);
            }
            "delete" if !shift => {
                let to = if ctrl { self.next_word(caret) } else { self.next(caret) };
                self.delete(caret..to, Step::Deleting, cx);
            }
            "a" if ctrl && !shift => self.select_all(cx),
            "c" | "insert" if ctrl && !shift => self.copy(cx),
            "x" if ctrl && !shift => self.cut(cx),
            "delete" => self.cut(cx),
            "v" if ctrl && !shift => self.paste_clipboard(cx),
            "insert" if shift && !ctrl => self.paste_clipboard(cx),
            "z" if ctrl && !shift => self.undo(cx),
            "z" if ctrl && shift => self.redo(cx),
            "y" if ctrl && !shift => self.redo(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if !self.selection.is_empty() && !self.masked {
            cx.write_to_clipboard(ClipboardItem::new_string(self.text[self.selection.clone()].to_string()));
        }
    }

    fn cut(&mut self, cx: &mut Context<Self>) {
        if !self.selection.is_empty() && !self.masked {
            self.copy(cx);
            self.replace(self.selection.clone(), "", Step::Other, cx);
        }
    }

    fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.paste_text(&text, cx);
        }
    }

    /// The place in the text under `position`, and whether it is the end of a wrapped row.
    fn place_at(&mut self, position: Point<Pixels>, window: &Window) -> (usize, bool) {
        self.area_place(position, window).unwrap_or_else(|| (self.index_at(position), false))
    }

    fn index_at(&self, position: Point<Pixels>) -> usize {
        let (Some(bounds), Some(line)) = (self.bounds.as_ref(), self.line.as_ref()) else { return 0 };
        if self.text.is_empty() {
            return 0;
        }
        self.text_at(line.closest_index_for_x(position.x - bounds.left() + self.scroll))
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if self.marked.is_some() {
            return;
        }
        // From the grip on the system moves the window, and the release is not told.
        self.selecting = !self.grip.is_some_and(|g| g.contains(&event.position));
        let (at, row_end) = self.place_at(event.position, window);
        if event.click_count >= 2 {
            self.offered = false;
            self.selection = self.previous_word(self.next(at).min(self.text.len()))..self.next_word(at);
            self.reversed = false;
            cx.notify();
        } else if event.modifiers.shift {
            self.select_to(at, cx);
        } else {
            self.move_to(at, cx);
        }
        if row_end && event.click_count < 2 {
            self.stay_at_row_end(at);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.selecting && event.pressed_button == Some(MouseButton::Left) {
            let (at, row_end) = self.place_at(event.position, window);
            self.select_to(at, cx);
            if row_end {
                self.stay_at_row_end(at);
            }
        }
    }

    fn utf16_of(&self, offset: usize) -> usize {
        self.text[..offset.min(self.text.len())].encode_utf16().count()
    }

    fn utf8_of(&self, offset16: usize) -> usize {
        let mut seen = 0;
        for (i, c) in self.text.char_indices() {
            if seen >= offset16 {
                return i;
            }
            seen += c.len_utf16();
        }
        self.text.len()
    }

    fn range16(&self, range: &Range<usize>) -> Range<usize> {
        self.utf16_of(range.start)..self.utf16_of(range.end)
    }

    fn range8(&self, range16: &Range<usize>) -> Range<usize> {
        self.utf8_of(range16.start)..self.utf8_of(range16.end)
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(&mut self, range16: Range<usize>, adjusted: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = self.range8(&range16);
        adjusted.replace(self.range16(&range));
        Some(self.text[range].to_string())
    }

    fn selected_text_range(&mut self, _ignore_disabled: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range16(&self.selection), reversed: self.reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range16(r))
    }

    /// The input method leaves its text as it stands: the composition is over, and one step when it changed
    /// anything. Text past the field's length is refused whole, as a committed composition with no room is: the
    /// field goes back to before the composition.
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_none() {
            return;
        }
        if self.limit.is_some_and(|limit| Self::units(&self.text) > limit) {
            self.refuse(cx);
            return;
        }
        self.marked = None;
        if let Some(before) = self.before_composition.take() {
            self.record_step(before, Step::Other, false);
        }
        cx.notify();
    }

    fn paste(&mut self, item: ClipboardItem, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = item.text() {
            self.paste_text(&text, cx);
        }
    }

    /// Typed text (one character at a time) or the input method committing its composition.
    fn replace_text_in_range(&mut self, range16: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let range = range16.map(|r| self.range8(&r)).or(self.marked.clone()).unwrap_or(self.selection.clone());
        let step = if text.chars().count() == 1 { Step::Typing } else { Step::Other };
        self.replace(range, text, step, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range16: Option<Range<usize>>,
        new_text: &str,
        new_selected16: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range16.map(|r| self.range8(&r)).or(self.marked.clone()).unwrap_or(self.selection.clone());
        if self.marked.is_none() {
            // The composition begins: the step it becomes starts from here.
            self.before_composition = Some(self.snapshot());
        }
        self.put(range.clone(), new_text);
        self.marked = (!new_text.is_empty()).then(|| range.start..range.start + new_text.len());
        // The composition was cancelled: the text is as before it, and no step; when it is not (a selection the
        // composition replaced is gone), the change is a step.
        let cancelled = if self.marked.is_none() { self.before_composition.take() } else { None };
        self.selection = match new_selected16 {
            // The selection the input method names is counted from the start of its own text.
            Some(sel) => {
                let start = range.start + utf8_in(new_text, sel.start);
                let end = range.start + utf8_in(new_text, sel.end);
                start..end
            }
            None => range.start + new_text.len()..range.start + new_text.len(),
        };
        self.reversed = false;
        self.follow();
        if let Some(before) = cancelled {
            if before.text == self.text {
                self.broken.clone_from(&before.broken);
            }
            self.record_step(before, Step::Other, false);
        }
        cx.emit(TextFieldEvent::Changed);
        cx.notify();
    }

    fn bounds_for_range(&mut self, range16: Range<usize>, bounds: Bounds<Pixels>, window: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let range = self.range8(&range16);
        if self.has_lines() {
            return self.area_bounds(&range, bounds, window);
        }
        let line = self.line.as_ref()?;
        Some(Bounds::from_corners(
            point(bounds.left() + line.x_for_index(self.shown_at(range.start)) - self.scroll, bounds.top()),
            point(bounds.left() + line.x_for_index(self.shown_at(range.end)) - self.scroll, bounds.bottom()),
        ))
    }

    fn character_index_for_point(&mut self, at: Point<Pixels>, window: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let (index, _) = self.place_at(at, window);
        Some(self.utf16_of(index))
    }
}

/// What a masked field draws for each character.
const MASK: char = '•';

/// The start of the word before `at`: back over blanks, then over a run of non-blanks.
fn word_before(text: &str, at: usize) -> usize {
    let trimmed = text[..at].trim_end_matches(char::is_whitespace);
    trimmed.char_indices().rev().take_while(|(_, c)| !c.is_whitespace()).last().map_or(trimmed.len(), |(i, _)| i)
}

/// The end of the word after `at`: over a run of non-blanks, then over blanks.
fn word_after(text: &str, at: usize) -> usize {
    let after = &text[at..];
    let word = after.find(char::is_whitespace).unwrap_or(after.len());
    let blanks = after[word..].find(|c: char| !c.is_whitespace()).unwrap_or(after.len() - word);
    at + word + blanks
}

/// The byte offset in `text` of the UTF-16 offset `offset16`.
pub(crate) fn utf8_in(text: &str, offset16: usize) -> usize {
    let mut seen = 0;
    for (i, c) in text.char_indices() {
        if seen >= offset16 {
            return i;
        }
        seen += c.len_utf16();
    }
    text.len()
}

/// The line cut where the composition or the selection begins or ends, each piece with whether it lies in the one and in
/// the other. An empty line is one empty piece.
pub(crate) fn pieces(len: usize, marked: Option<&Range<usize>>, selected: Option<&Range<usize>>) -> Vec<(Range<usize>, bool, bool)> {
    let mut cuts: Vec<usize> = [Some(0..len), marked.cloned(), selected.cloned()].into_iter().flatten().flat_map(|r| [r.start.min(len), r.end.min(len)]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    if len == 0 {
        return vec![(0..0, false, false)];
    }
    let within = |r: Option<&Range<usize>>, at: usize| r.is_some_and(|r| r.contains(&at));
    cuts.windows(2).map(|c| (c[0]..c[1], within(marked, c[0]), within(selected, c[0]))).collect()
}

/// The field's colours, taken from whoever draws it.
#[derive(Clone, Copy)]
pub struct FieldColours {
    pub text: Hsla,
    pub placeholder: Hsla,
    pub selection: Hsla,
    /// The text over `selection`.
    pub selected_text: Hsla,
    pub caret: Hsla,
}

/// The element that shapes and paints the field's line.
struct Line {
    field: Entity<TextField>,
    colours: FieldColours,
}

struct Prepaint {
    line: Option<ShapedLine>,
    caret: Option<PaintQuad>,
    selection: Option<PaintQuad>,
    scroll: Pixels,
    grip: Option<Hitbox>,
}

/// The system moves the window from `grip`. The pointer is an arrow there, since no text can be selected from it.
fn hold(grip: Option<&Hitbox>, window: &mut Window) {
    if let Some(grip) = grip {
        window.set_cursor_style(CursorStyle::Arrow, grip);
        window.insert_window_control_hitbox(WindowControlArea::Drag, grip.clone());
    }
}

impl Element for Line {
    type RequestLayoutState = ();
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = window.line_height().into();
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
    ) -> Prepaint {
        let field = self.field.read(cx);
        let style = window.text_style();
        let (shown, colour): (SharedString, Hsla) =
            if field.text.is_empty() { (field.placeholder.clone(), self.colours.placeholder) } else { (field.shown().into(), self.colours.text) };
        let run = TextRun { len: shown.len(), font: style.font(), color: colour, background_color: None, underline: None, strikethrough: None };
        let marked = field.marked.as_ref().filter(|_| !field.text.is_empty()).map(|m| field.shown_at(m.start)..field.shown_at(m.end));
        let selected = (!field.text.is_empty() && !field.selection.is_empty()).then(|| field.shown_at(field.selection.start)..field.shown_at(field.selection.end));
        let runs: Vec<TextRun> = pieces(shown.len(), marked.as_ref(), selected.as_ref())
            .into_iter()
            .map(|(piece, marked, selected)| {
                let color = if selected { self.colours.selected_text } else { colour };
                let underline = marked.then_some(UnderlineStyle { color: Some(color), thickness: px(1.0), wavy: false });
                TextRun { len: piece.len(), color, underline, ..run.clone() }
            })
            .collect();
        let line = window.text_system().shape_line(shown, field.font_size, &runs, None);
        let caret_x = if field.text.is_empty() { px(0.0) } else { line.x_for_index(field.shown_at(field.caret())) };
        // Keep the caret inside the box: the text moves left as far as it has to, and back when there is room.
        let mut scroll = field.scroll;
        let width = bounds.size.width;
        if caret_x - scroll > width - px(2.0) {
            scroll = caret_x - width + px(2.0);
        }
        if caret_x - scroll < px(0.0) {
            scroll = caret_x;
        }
        let text_width = if field.text.is_empty() { px(0.0) } else { line.width };
        scroll = scroll.min((text_width - width + px(2.0)).max(px(0.0))).max(px(0.0));
        let (selection, caret) = if field.selection.is_empty() || field.text.is_empty() {
            let caret = fill(Bounds::new(point(bounds.left() + caret_x - scroll, bounds.top()), size(px(1.5), bounds.size.height)), self.colours.caret);
            (None, Some(caret))
        } else {
            let from = bounds.left() + line.x_for_index(field.shown_at(field.selection.start)) - scroll;
            let to = bounds.left() + line.x_for_index(field.shown_at(field.selection.end)) - scroll;
            (Some(fill(Bounds::from_corners(point(from, bounds.top()), point(to, bounds.bottom())), self.colours.selection)), None)
        };
        let grip = field.grip_in(bounds, text_width - scroll).map(|g| window.insert_hitbox(g, HitboxBehavior::Normal));
        Prepaint { line: Some(line), caret, selection, scroll, grip }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut Prepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.field.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.field.clone()), cx);
        hold(prepaint.grip.as_ref(), window);
        let Some(line) = prepaint.line.take() else { return };
        let scroll = prepaint.scroll;
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            if let Some(selection) = prepaint.selection.take() {
                window.paint_quad(selection);
            }
            let _ = line.paint(point(bounds.left() - scroll, bounds.top()), window.line_height(), TextAlign::Left, None, window, cx);
            if focus.is_focused(window) {
                if let Some(caret) = prepaint.caret.take() {
                    window.paint_quad(caret);
                }
            }
        });
        self.field.update(cx, |field, _| {
            field.line = Some(line);
            field.bounds = Some(bounds);
            field.scroll = scroll;
            field.grip = prepaint.grip.as_ref().map(|g| g.bounds);
        });
    }
}

impl TextField {
    /// The field as an element, in these colours. The font and line height come from the element around it.
    pub fn element(field: &Entity<TextField>, colours: FieldColours, cx: &mut App) -> impl IntoElement {
        let (focus, lines) = (field.read(cx).focus.clone(), field.read(cx).has_lines());
        let wheel = field.clone();
        let (down, up, moved, key) = (field.clone(), field.clone(), field.clone(), field.clone());
        div()
            .id("ft-text-field")
            .key_context("FtTextField")
            .track_focus(&focus)
            .cursor(CursorStyle::IBeam)
            .w_full()
            .on_key_down(move |event, window, cx| key.update(cx, |f, cx| f.on_key_down(event, window, cx)))
            .on_mouse_down(MouseButton::Left, move |event, window, cx| down.update(cx, |f, cx| f.on_mouse_down(event, window, cx)))
            .on_mouse_up(MouseButton::Left, {
                let up = up.clone();
                move |event, window, cx| up.update(cx, |f, cx| f.on_mouse_up(event, window, cx))
            })
            .on_mouse_up_out(MouseButton::Left, move |event, window, cx| up.update(cx, |f, cx| f.on_mouse_up(event, window, cx)))
            .on_mouse_move(move |event, window, cx| moved.update(cx, |f, cx| f.on_mouse_move(event, window, cx)))
            .map(|d| {
                if lines {
                    d.h_full().on_scroll(move |event, _, cx| wheel.update(cx, |f, cx| f.on_wheel(event, cx))).child(area::Rows { field: field.clone(), colours })
                } else {
                    d.child(Line { field: field.clone(), colours })
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ends(text: &str) -> (usize, usize, usize, usize) {
        (word_before(text, text.len()), word_after(text, 0), word_before(text, 0), word_after(text, text.len()))
    }

    /// Every byte is drawn once, with the selection and the composition told apart where they overlap.
    #[test]
    fn a_line_is_cut_where_the_selection_and_the_composition_are() {
        assert_eq!(pieces(6, None, None), [(0..6, false, false)]);
        assert_eq!(pieces(6, None, Some(&(0..6))), [(0..6, false, true)]);
        assert_eq!(pieces(6, None, Some(&(2..4))), [(0..2, false, false), (2..4, false, true), (4..6, false, false)]);
        assert_eq!(pieces(6, Some(&(1..4)), Some(&(3..5))), [(0..1, false, false), (1..3, true, false), (3..4, true, true), (4..5, false, true), (5..6, false, false)]);
        assert_eq!(pieces(0, None, None), [(0..0, false, false)]);
    }

    #[test]
    fn words_end_at_blanks() {
        assert_eq!(ends("ab cd"), (3, 3, 0, 5));
        assert_eq!(ends("微信  x"), (8, 8, 0, 9));
        assert_eq!(ends(""), (0, 0, 0, 0));
    }

    #[test]
    fn utf16_offsets_map_to_bytes() {
        assert_eq!(utf8_in("a微😀b", 0), 0);
        assert_eq!(utf8_in("a微😀b", 1), 1);
        assert_eq!(utf8_in("a微😀b", 2), 4);
        assert_eq!(utf8_in("a微😀b", 4), 8);
        assert_eq!(utf8_in("a微😀b", 9), 9);
    }

    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::{AnyWindowHandle, Modifiers, Render, TestAppContext, VisualTestContext};

    /// A window with nothing but one field in it, the keyboard in the field.
    struct Harness {
        field: Entity<TextField>,
        _changes: gpui::Subscription,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let colours = FieldColours { text: gpui::black(), placeholder: gpui::black(), selection: gpui::black(), selected_text: gpui::white(), caret: gpui::black() };
            div().size_full().text_size(px(16.0)).line_height(px(24.0)).child(TextField::element(&self.field, colours, cx))
        }
    }

    /// The field in a test window, with `limit` units of length when given; and the events it sends.
    fn field(cx: &mut TestAppContext, limit: Option<usize>) -> (Entity<TextField>, AnyWindowHandle, Rc<RefCell<Vec<TextFieldEvent>>>) {
        cx.update(bind_keys);
        let events: Rc<RefCell<Vec<TextFieldEvent>>> = Rc::default();
        let for_changes = events.clone();
        let window = cx.add_window(move |window, cx| {
            let field = cx.new(|cx| {
                let f = TextField::new("", px(16.0), cx);
                match limit {
                    Some(units) => f.limit(units),
                    None => f,
                }
            });
            window.focus(&field.focus_handle(cx), cx);
            let changes = cx.subscribe(&field, move |_: &mut Harness, _, e: &TextFieldEvent, _| for_changes.borrow_mut().push(e.clone()));
            Harness { field, _changes: changes }
        });
        cx.run_until_parked();
        let field = window.root(cx).expect("the window's view").read_with(cx, |h, _| h.field.clone());
        (field, window.into(), events)
    }

    fn text(cx: &TestAppContext, field: &Entity<TextField>) -> String {
        field.read_with(cx, |f, _| f.text().to_string())
    }

    fn caret(cx: &TestAppContext, field: &Entity<TextField>) -> usize {
        field.read_with(cx, |f, _| f.caret())
    }

    /// The input method composes `text` (its text so far) over what it composed before, or commits it.
    fn compose(cx: &mut TestAppContext, window: AnyWindowHandle, field: &Entity<TextField>, text: &str, commit: bool) {
        cx.update_window(window, |_, window, cx| {
            field.update(cx, |f, cx| {
                if commit {
                    f.replace_text_in_range(None, text, window, cx);
                } else {
                    f.replace_and_mark_text_in_range(None, text, None, window, cx);
                }
            })
        })
        .expect("the window is there");
        cx.run_until_parked();
    }

    /// The whole empty field moves the window, then what is some way after its text, and nothing once the text fills it. A press there
    /// puts the caret and begins no selection, whose end the system would not tell; one nearer to the text selects from its end.
    #[gpui::test]
    fn what_is_free_of_text_moves_the_window(cx: &mut TestAppContext) {
        let (field, window, _) = field(cx, None);
        let grip = |cx: &mut TestAppContext| {
            cx.run_until_parked();
            field.read_with(cx, |f, _| (f.grip, f.bounds.expect("it was drawn"), f.line.as_ref().map_or(px(0.0), |l| l.width)))
        };
        assert_eq!(grip(cx).0, None, "only in a field that says so");
        field.update(cx, |f, cx| {
            f.moves_window = true;
            cx.notify();
        });
        let (all, bounds, _) = grip(cx);
        let all = all.expect("an empty field");
        assert_eq!((all.left(), all.right()), (bounds.left(), bounds.right()));

        cx.simulate_input(window, "abc");
        let (part, _, width) = grip(cx);
        let part = part.expect("there is room after the text");
        assert_eq!((part.left(), part.right()), (bounds.left() + width + px(SELECTS), bounds.right()));

        cx.simulate_keystrokes(window, "home");
        let mut cx = VisualTestContext::from_window(window, cx);
        let start = point(bounds.left(), bounds.center().y);
        let drag = |cx: &mut VisualTestContext, from: Pixels| {
            cx.simulate_mouse_down(point(from, start.y), MouseButton::Left, Modifiers::default());
            let pressed = field.read_with(cx, |f, _| f.selection.clone());
            cx.simulate_mouse_move(start, Some(MouseButton::Left), Modifiers::default());
            let moved = field.read_with(cx, |f, _| f.selection.clone());
            cx.simulate_mouse_up(start, MouseButton::Left, Modifiers::default());
            (pressed, moved)
        };
        assert_eq!(drag(&mut cx, part.left() + px(5.0)), (3..3, 3..3));
        assert_eq!(drag(&mut cx, part.left() - px(5.0)), (3..3, 0..3));

        cx.simulate_input(&"long ".repeat(200));
        assert_eq!(grip(&mut cx).0, None);
    }

    /// The same in a field of many lines while its text is one row; more rows leave no place that is always free.
    #[gpui::test]
    fn a_field_of_lines_moves_the_window_beside_one_row(cx: &mut TestAppContext) {
        let (field, window, _) = field(cx, None);
        field.update(cx, |f, cx| {
            f.moves_window = true;
            f.set_lines(true, cx);
        });
        let left = |cx: &mut TestAppContext| {
            cx.run_until_parked();
            field.read_with(cx, |f, _| f.grip.map(|g| g.left()))
        };
        let empty = left(cx).expect("an empty field");
        cx.simulate_input(window, "abc");
        assert!(left(cx).expect("there is room after the row") > empty + px(SELECTS));
        cx.simulate_keystrokes(window, "enter");
        assert_eq!(left(cx), None);
    }

    /// A run of typing is one step: Ctrl+Z takes it all back, Ctrl+Y and Ctrl+Shift+Z each put it back again, and a
    /// new edit after an undo leaves nothing to redo. Typing after a caret move is a step of its own.
    #[gpui::test]
    fn a_run_of_typing_is_one_step_and_redo_has_two_keys(cx: &mut TestAppContext) {
        let (field, window, _) = field(cx, None);
        cx.simulate_input(window, "abc");
        cx.simulate_keystrokes(window, "home");
        cx.simulate_input(window, "xy");
        assert_eq!(text(cx, &field), "xyabc");

        cx.simulate_keystrokes(window, "ctrl-z");
        assert_eq!(text(cx, &field), "abc", "the second run goes as one");
        assert_eq!(caret(cx, &field), 0, "the caret is where it was before the run");
        cx.simulate_keystrokes(window, "ctrl-y");
        assert_eq!(text(cx, &field), "xyabc");
        cx.simulate_keystrokes(window, "ctrl-z ctrl-z");
        assert_eq!(text(cx, &field), "", "both runs undone");
        cx.simulate_keystrokes(window, "ctrl-z");
        assert_eq!(text(cx, &field), "", "nothing more to undo");
        cx.simulate_keystrokes(window, "ctrl-shift-z");
        assert_eq!(text(cx, &field), "abc", "Ctrl+Shift+Z redoes as Ctrl+Y does");
        assert_eq!(caret(cx, &field), 3, "the caret is where the run ended");

        cx.simulate_input(window, "d");
        assert_eq!(text(cx, &field), "abcd");
        cx.simulate_keystrokes(window, "ctrl-y");
        assert_eq!(text(cx, &field), "abcd", "a new edit clears the redo");
        assert!(!field.read_with(cx, |f, _| f.can_redo()));
    }

    /// Review round, item 1: typing over a selection does not join the typing run before it, even when the
    /// selection starts where that run ended: Ctrl+Z puts the selection back as it was, not the whole run.
    #[gpui::test]
    fn typing_over_a_selection_is_a_step_of_its_own(cx: &mut TestAppContext) {
        let (field, window, _) = field(cx, None);
        cx.simulate_input(window, "abc");
        cx.simulate_keystrokes(window, "home");
        cx.simulate_input(window, "x");
        cx.simulate_keystrokes(window, "shift-right");
        cx.simulate_input(window, "y");
        assert_eq!(text(cx, &field), "xybc");
        cx.simulate_keystrokes(window, "ctrl-z");
        assert_eq!(text(cx, &field), "xabc", "only the replacement of the selection is undone");
        assert_eq!(field.read_with(cx, |f, _| f.selection.clone()), 1..2, "and the selection is back");
        cx.simulate_keystrokes(window, "ctrl-z");
        assert_eq!(text(cx, &field), "abc");
        cx.simulate_keystrokes(window, "ctrl-y ctrl-y");
        assert_eq!(text(cx, &field), "xybc");
        // The caret moved away and back between two typed characters: still one run, the field is as it was.
        cx.simulate_keystrokes(window, "end");
        cx.simulate_input(window, "d");
        cx.simulate_keystrokes(window, "left right");
        cx.simulate_input(window, "e");
        cx.simulate_keystrokes(window, "ctrl-z");
        assert_eq!(text(cx, &field), "xybc");
    }

    /// Review round, item 2: a composition cancelled the Windows platform's way, an empty text committed over the
    /// marked text, changes nothing: no step is recorded and what was undone can still be redone. So for an empty
    /// paste.
    #[gpui::test]
    fn an_edit_that_changes_nothing_is_no_step_and_keeps_the_redo(cx: &mut TestAppContext) {
        let (field, window, _) = field(cx, None);
        cx.simulate_input(window, "abc");
        cx.simulate_keystrokes(window, "ctrl-z");
        assert_eq!(text(cx, &field), "");
        assert!(field.read_with(cx, |f, _| f.can_redo()));
        compose(cx, window, &field, "n", false);
        compose(cx, window, &field, "", true);
        assert_eq!(text(cx, &field), "");
        assert!(!field.read_with(cx, |f, _| f.composing()));
        assert!(!field.read_with(cx, |f, _| f.can_undo()), "the cancelled composition was no step");
        cx.simulate_keystrokes(window, "ctrl-y");
        assert_eq!(text(cx, &field), "abc", "the redo survived the cancelled composition");
        // The other cancel: the input method marks an empty text.
        cx.simulate_keystrokes(window, "ctrl-z");
        compose(cx, window, &field, "n", false);
        compose(cx, window, &field, "", false);
        assert!(!field.read_with(cx, |f, _| f.can_undo()));
        cx.simulate_keystrokes(window, "ctrl-y");
        assert_eq!(text(cx, &field), "abc");
        // An empty paste.
        cx.simulate_keystrokes(window, "ctrl-z");
        field.update(cx, |f, cx| f.paste_text("", cx));
        cx.simulate_keystrokes(window, "ctrl-y");
        assert_eq!(text(cx, &field), "abc");
        // A composition that commits over a selection it replaced is a step, from before the composition.
        cx.simulate_keystrokes(window, "shift-left");
        compose(cx, window, &field, "n", false);
        compose(cx, window, &field, "你", true);
        assert_eq!(text(cx, &field), "ab你");
        cx.simulate_keystrokes(window, "ctrl-z");
        assert_eq!(text(cx, &field), "abc");
        assert_eq!(field.read_with(cx, |f, _| f.selection.clone()), 2..3);
    }

    /// Review round, the suggestion: a full field, one character selected, a two-character composition over it
    /// that the input method then leaves as it stands (`unmark_text`): refused whole, the selected character is
    /// back, no step is recorded.
    #[gpui::test]
    fn a_composition_left_past_the_length_is_refused_whole(cx: &mut TestAppContext) {
        let (field, window, events) = field(cx, Some(7));
        cx.simulate_input(window, "#123456");
        cx.simulate_keystrokes(window, "shift-left");
        compose(cx, window, &field, "你好", false);
        assert_eq!(text(cx, &field), "#12345你好");
        events.borrow_mut().clear();
        cx.update_window(window, |_, window, cx| field.update(cx, |f, cx| f.unmark_text(window, cx))).expect("the window is there");
        assert_eq!(text(cx, &field), "#123456", "the selected character is back");
        assert_eq!(field.read_with(cx, |f, _| f.selection.clone()), 6..7);
        assert!(events.borrow().contains(&TextFieldEvent::Refused));
        assert!(!field.read_with(cx, |f, _| f.composing()));
        cx.simulate_keystrokes(window, "ctrl-z");
        assert_eq!(text(cx, &field), "", "the refused composition was no step: the typing run is what is undone");
        // Within the length, the text the input method leaves is one step, from before the composition.
        cx.simulate_keystrokes(window, "ctrl-y shift-left");
        compose(cx, window, &field, "n", false);
        cx.update_window(window, |_, window, cx| field.update(cx, |f, cx| f.unmark_text(window, cx))).expect("the window is there");
        assert_eq!(text(cx, &field), "#12345n");
        cx.simulate_keystrokes(window, "ctrl-z");
        assert_eq!(text(cx, &field), "#123456");
        assert_eq!(field.read_with(cx, |f, _| f.selection.clone()), 6..7);
    }

    /// A paste, a cut, the deletion of a selection and a run of Backspace are a step each.
    #[gpui::test]
    fn a_paste_a_cut_and_a_deleted_selection_are_steps_of_their_own(cx: &mut TestAppContext) {
        let (field, window, _) = field(cx, None);
        cx.simulate_input(window, "one ");
        cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("two\tthree".into())));
        cx.simulate_keystrokes(window, "ctrl-v");
        assert_eq!(text(cx, &field), "one two three");
        // Select "three" and cut it; then delete "two " as a selection; then two Backspaces.
        cx.simulate_keystrokes(window, "ctrl-shift-left ctrl-x");
        assert_eq!(text(cx, &field), "one two ");
        assert_eq!(cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text())).as_deref(), Some("three"));
        cx.simulate_keystrokes(window, "ctrl-shift-left delete");
        assert_eq!(text(cx, &field), "one ");
        cx.simulate_keystrokes(window, "backspace backspace");
        assert_eq!(text(cx, &field), "on");

        cx.simulate_keystrokes(window, "ctrl-z");
        assert_eq!(text(cx, &field), "one ", "the two Backspaces were one step");
        cx.simulate_keystrokes(window, "ctrl-z");
        assert_eq!(text(cx, &field), "one two ", "the deleted selection");
        cx.simulate_keystrokes(window, "ctrl-z");
        assert_eq!(text(cx, &field), "one two three", "the cut");
        cx.simulate_keystrokes(window, "ctrl-z");
        assert_eq!(text(cx, &field), "one ", "the paste");
        cx.simulate_keystrokes(window, "ctrl-z");
        assert_eq!(text(cx, &field), "", "the typing");
        cx.simulate_keystrokes(window, "ctrl-y ctrl-y ctrl-y ctrl-y ctrl-y");
        assert_eq!(text(cx, &field), "on", "every step redone in order");
    }

    /// The input method's composition is no step while it lasts (Ctrl+Z is the input method's then) and one step once
    /// it is committed; a cancelled composition leaves no step.
    #[gpui::test]
    fn a_composition_is_one_step_once_committed(cx: &mut TestAppContext) {
        let (field, window, _) = field(cx, None);
        cx.simulate_input(window, "ab");
        compose(cx, window, &field, "n", false);
        compose(cx, window, &field, "ni", false);
        assert!(field.read_with(cx, |f, _| f.composing()));
        cx.simulate_keystrokes(window, "ctrl-z");
        assert_eq!(text(cx, &field), "abni", "the composition is the input method's; Ctrl+Z changes nothing");
        compose(cx, window, &field, "你", true);
        assert_eq!(text(cx, &field), "ab你");
        assert!(!field.read_with(cx, |f, _| f.composing()));
        cx.simulate_input(window, "c");
        assert_eq!(text(cx, &field), "ab你c");

        cx.simulate_keystrokes(window, "ctrl-z");
        assert_eq!(text(cx, &field), "ab你", "the typing after the composition");
        cx.simulate_keystrokes(window, "ctrl-z");
        assert_eq!(text(cx, &field), "ab", "the whole composition, not its keystrokes");
        cx.simulate_keystrokes(window, "ctrl-y");
        assert_eq!(text(cx, &field), "ab你");

        // A composition cancelled: nothing to undo for it.
        compose(cx, window, &field, "h", false);
        compose(cx, window, &field, "", false);
        assert_eq!(text(cx, &field), "ab你");
        cx.simulate_keystrokes(window, "ctrl-z");
        assert_eq!(text(cx, &field), "ab", "the cancelled composition was no step");
    }

    /// The text the holder puts in the field is a new beginning: nothing is undone across it.
    #[gpui::test]
    fn a_text_put_in_by_the_holder_forgets_the_steps(cx: &mut TestAppContext) {
        let (field, window, events) = field(cx, None);
        cx.simulate_input(window, "abc");
        field.update(cx, |f, cx| f.set_text("", cx));
        cx.run_until_parked();
        events.borrow_mut().clear();
        cx.simulate_keystrokes(window, "ctrl-z ctrl-y");
        assert_eq!(text(cx, &field), "");
        assert!(events.borrow().is_empty(), "no step was there to undo: {:?}", events.borrow());
        assert!(!field.read_with(cx, |f, _| f.can_undo() || f.can_redo()));
    }

    /// Where a text with breaks was pasted stays known while the text around it changes, and while it is whole; each paste is
    /// told once, and one that is refused is not remembered.
    #[gpui::test]
    fn a_text_pasted_with_breaks_is_known_where_it_is(cx: &mut TestAppContext) {
        let (field, window, events) = field(cx, Some(12));
        let broken = |cx: &TestAppContext| field.read_with(cx, |f, _| f.broken());
        cx.simulate_input(window, "a b ");
        cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("a\nb".into())));
        events.borrow_mut().clear();
        cx.simulate_keystrokes(window, "ctrl-v");
        assert_eq!((text(cx, &field).as_str(), broken(cx)), ("a b a b", vec![(4..7, "a\nb".to_string())]));
        assert_eq!(*events.borrow(), [TextFieldEvent::Changed]);
        cx.simulate_keystrokes(window, "home");
        cx.simulate_input(window, "é");
        assert_eq!(broken(cx)[0].0, 6..9, "in bytes");
        cx.simulate_keystrokes(window, "end");
        cx.simulate_input(window, "c");
        assert_eq!(broken(cx)[0].0, 6..9);
        // Changed inside, it is no more what was pasted; undone, it is again.
        cx.simulate_keystrokes(window, "left left");
        cx.simulate_input(window, "x");
        assert_eq!(broken(cx), []);
        cx.simulate_keystrokes(window, "ctrl-z");
        assert_eq!(broken(cx)[0].0, 6..9);

        cx.simulate_keystrokes(window, "end");
        cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("1\n2345".into())));
        events.borrow_mut().clear();
        cx.simulate_keystrokes(window, "ctrl-v");
        assert_eq!((*events.borrow()).as_slice(), [TextFieldEvent::Refused]);
        assert_eq!(broken(cx).len(), 1);
    }

    /// A field with a length: a paste that would take the text past it is refused whole, not cut to fit; so is a
    /// typed character at the limit and a committed composition. Deletions and replacements within the length go
    /// through, and a refusal is told.
    #[gpui::test]
    fn an_insertion_past_the_field_s_length_is_refused_whole(cx: &mut TestAppContext) {
        let (field, window, events) = field(cx, Some(7));
        cx.simulate_input(window, "#12345");
        cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("67".into())));
        cx.simulate_keystrokes(window, "ctrl-v");
        assert_eq!(text(cx, &field), "#12345", "the paste of two units is refused whole, not cut to one");
        assert_eq!(events.borrow().last(), Some(&TextFieldEvent::Refused));
        cx.simulate_input(window, "6");
        assert_eq!(text(cx, &field), "#123456", "a unit that fits goes in");
        events.borrow_mut().clear();
        cx.simulate_input(window, "7");
        assert_eq!(text(cx, &field), "#123456", "a typed character at the limit is refused");
        assert_eq!(*events.borrow(), [TextFieldEvent::Refused]);

        // A selection replaced by as much or less always fits; by more, only within the length.
        cx.simulate_keystrokes(window, "ctrl-a");
        cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("#abcdef".into())));
        cx.simulate_keystrokes(window, "ctrl-v");
        assert_eq!(text(cx, &field), "#abcdef");
        cx.simulate_keystrokes(window, "ctrl-a");
        cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("#abcdef0".into())));
        cx.simulate_keystrokes(window, "ctrl-v");
        assert_eq!(text(cx, &field), "#abcdef", "eight units never fit");
        cx.simulate_keystrokes(window, "end backspace backspace");
        assert_eq!(text(cx, &field), "#abcd", "deletions always go through");

        // The length counts UTF-16 units, as the edit control's limit did: 微 is one, 😀 is two.
        cx.simulate_input(window, "微");
        assert_eq!(text(cx, &field), "#abcd微");
        cx.simulate_input(window, "😀");
        assert_eq!(text(cx, &field), "#abcd微", "two units where one is left");

        // A composition may run past the length while it lasts; committing it past the length is refused and the
        // field goes back to before the composition.
        compose(cx, window, &field, "nihao", false);
        assert_eq!(text(cx, &field), "#abcd微nihao");
        events.borrow_mut().clear();
        compose(cx, window, &field, "你好", true);
        assert_eq!(text(cx, &field), "#abcd微", "the committed text had no room");
        assert!(events.borrow().contains(&TextFieldEvent::Refused));
        assert!(!field.read_with(cx, |f, _| f.composing()));
        compose(cx, window, &field, "n", false);
        compose(cx, window, &field, "你", true);
        assert_eq!(text(cx, &field), "#abcd微你", "one unit fits");
    }

    /// A masked field draws a dot a character, and its text cannot be copied or cut out of it; typing, pasting in
    /// and the holder's reading go on as before, and the word keys go to the ends.
    #[gpui::test]
    fn a_masked_field_shows_dots_and_lets_nothing_out(cx: &mut TestAppContext) {
        let (field, window, _) = field(cx, None);
        cx.update(|cx| field.update(cx, |f, cx| f.set_masked(true, cx)));
        cx.simulate_input(window, "ab 密钥");
        assert_eq!(text(cx, &field), "ab 密钥", "the holder reads the text itself");
        assert_eq!(field.read_with(cx, |f, _| f.shown()), "•••••", "a dot a character, the blank too");
        cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("before".into())));
        cx.simulate_keystrokes(window, "ctrl-a ctrl-c");
        cx.simulate_keystrokes(window, "ctrl-insert");
        cx.simulate_keystrokes(window, "ctrl-x");
        cx.simulate_keystrokes(window, "shift-delete");
        assert_eq!(cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text())).as_deref(), Some("before"), "nothing copied");
        assert_eq!(text(cx, &field), "ab 密钥", "nothing cut");
        // The word keys do not stop at the blank.
        cx.simulate_keystrokes(window, "end ctrl-left");
        assert_eq!(field.read_with(cx, |f, _| f.selection.clone()), 0..0);
        cx.simulate_keystrokes(window, "ctrl-right");
        assert_eq!(field.read_with(cx, |f, _| f.selection.clone()), 9..9);
        // Pasting in still works.
        cx.simulate_keystrokes(window, "ctrl-v");
        assert_eq!(text(cx, &field), "ab 密钥before");
        // Unmasked again: the text as it is, and copying works.
        cx.update(|cx| field.update(cx, |f, cx| f.set_masked(false, cx)));
        assert_eq!(field.read_with(cx, |f, _| f.shown()), "ab 密钥before");
        cx.simulate_keystrokes(window, "ctrl-a ctrl-c");
        assert_eq!(cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text())).as_deref(), Some("ab 密钥before"));
    }

    /// A field of many lines, 200 wide and three rows high, with the keyboard in it when `focused`.
    struct Page {
        field: Entity<TextField>,
        size: (f32, f32),
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let colours = FieldColours { text: gpui::black(), placeholder: gpui::black(), selection: gpui::black(), selected_text: gpui::white(), caret: gpui::black() };
            div().size_full().child(div().w(px(self.size.0)).h(px(self.size.1)).text_size(px(16.0)).line_height(px(24.0)).child(TextField::element(&self.field, colours, cx)))
        }
    }

    fn page(cx: &mut TestAppContext, text: &str, focused: bool) -> (Entity<TextField>, AnyWindowHandle) {
        let window = cx.add_window(|window, cx| {
            let field = cx.new(|cx| {
                let mut f = TextField::new("写点什么\n再写点", px(16.0), cx).lines();
                f.set_text(text, cx);
                f
            });
            if focused {
                window.focus(&field.focus_handle(cx), cx);
            }
            Page { field, size: (200.0, 72.0) }
        });
        cx.run_until_parked();
        let field = window.root(cx).expect("the window's view").read_with(cx, |p, _| p.field.clone());
        (field, window.into())
    }

    fn scrolled(cx: &TestAppContext, field: &Entity<TextField>) -> (f32, usize) {
        field.read_with(cx, |f, _| (f32::from(f.scrolled().0), f.scrolled().1))
    }

    #[test]
    fn a_paste_keeps_only_line_breaks_of_the_control_characters() {
        assert_eq!(area::many_lines(" ~\n\n"), " ~\n\n");
        assert_eq!(area::many_lines("\r\r\n\r\0\n\t微\u{7f}\u{80}\u{9f}\u{a0}😀\r"), "\n\n\n\n    微\u{a0}😀\n");
    }

    #[test]
    fn a_long_paste_counts_empty_lines_and_unicode_characters() {
        assert!(!is_long(&"\n".repeat(8)));
        assert!(is_long(&"\n".repeat(9)));
        assert!(!is_long(&"😀".repeat(999)));
        assert!(is_long(&"😀".repeat(1_000)));
        assert!(!is_long(&area::many_lines(&"\r\n".repeat(8))));
        assert!(is_long(&area::many_lines(&"\t".repeat(250))));
    }

    /// Enter is a break in the text, as `\n` alone, and so are the breaks of what is pasted; each is undone as a step.
    #[gpui::test]
    fn a_field_of_many_lines_keeps_its_breaks(cx: &mut TestAppContext) {
        let (field, window) = page(cx, "", true);
        cx.simulate_input(window, "ab");
        cx.simulate_keystrokes(window, "enter shift-enter");
        cx.simulate_input(window, "c");
        assert_eq!((text(cx, &field), scrolled(cx, &field).1), ("ab\n\nc".into(), 3));
        cx.update_window(window, |_, _, cx| field.update(cx, |f, cx| f.paste_text("1\r\n2\r3\t4\u{1b}\u{0}", cx))).unwrap();
        assert_eq!(text(cx, &field), "ab\n\nc1\n2\n3    4", "nothing in it that a tree may not have");
        for before in ["ab\n\nc", "ab\n\n", "ab\n", "ab", ""] {
            cx.simulate_keystrokes(window, "ctrl-z");
            assert_eq!(text(cx, &field), before);
        }
    }

    /// An input method asks where its text is as soon as it has changed it, before a frame has scrolled to it.
    #[gpui::test]
    fn an_input_method_hears_where_the_text_will_be(cx: &mut TestAppContext) {
        let (field, window) = page(cx, "1\n2\n3", true);
        let long = "word ".repeat(12);
        let told = cx
            .update_window(window, |_, window, cx| {
                field.update(cx, |f, cx| {
                    f.replace_and_mark_text_in_range(None, &long, None, window, cx);
                    let bounds = f.bounds.unwrap();
                    let at = 5 + long.len();
                    f.bounds_for_range(at..at, bounds, window, cx).unwrap()
                })
            })
            .unwrap();
        cx.run_until_parked();
        let (now, bounds) = cx
            .update_window(window, |_, window, cx| {
                field.update(cx, |f, cx| {
                    let (bounds, at) = (f.bounds.unwrap(), 5 + long.len());
                    (f.bounds_for_range(at..at, bounds, window, cx).unwrap(), bounds)
                })
            })
            .unwrap();
        assert!(scrolled(cx, &field).0 > 0.0, "it went on below");
        assert_eq!(told, now);
        assert!(told.top() >= bounds.top() && told.bottom() <= bounds.bottom(), "{told:?} in {bounds:?}");
    }

    /// Up and Down keep the place across the rows, also past a short one; past the first and the last row they go to the ends
    /// of the text. Home and End are the row's, with Ctrl the text's.
    #[gpui::test]
    fn the_keys_move_by_rows(cx: &mut TestAppContext) {
        let (field, window) = page(cx, "abcdef\nx\nabcdefgh", true);
        let mut goes = |keys: &str| {
            cx.simulate_keystrokes(window, keys);
            caret(cx, &field)
        };
        assert_eq!([goes("ctrl-home"), goes("right right right right"), goes("down"), goes("down"), goes("down")], [0, 4, 8, 13, 17]);
        assert_eq!([goes("home"), goes("end"), goes("up"), goes("up"), goes("up")], [9, 17, 8, 6, 0]);
        assert_eq!([goes("end"), goes("ctrl-end"), goes("pageup"), goes("pagedown")], [6, 17, 6, 17]);
        cx.simulate_keystrokes(window, "ctrl-home right right right right down left right down");
        assert_eq!(caret(cx, &field), 10, "Left and Right begin a new way down");
        cx.simulate_keystrokes(window, "home shift-up");
        assert_eq!(field.read_with(cx, |f, _| f.selection.clone()), 7..9);
    }

    /// A long line goes on in rows that hold all of it, each caret place on one of them; End stays on the row it was pressed
    /// on, though the same place starts the next.
    #[gpui::test]
    fn a_long_line_wraps_and_end_stays_on_its_row(cx: &mut TestAppContext) {
        let words = "word ".repeat(40);
        let (field, window) = page(cx, &words, true);
        let rows = scrolled(cx, &field).1;
        assert!(rows > 3, "{rows}");
        cx.simulate_keystrokes(window, "ctrl-home end");
        let end = caret(cx, &field);
        assert!(end > 0 && end < words.len());
        cx.simulate_keystrokes(window, "end");
        assert_eq!(caret(cx, &field), end, "still the same row");
        cx.simulate_keystrokes(window, "home");
        assert_eq!(caret(cx, &field), 0);
        cx.simulate_keystrokes(window, "end right left home");
        assert_eq!(caret(cx, &field), end, "come to with Left it is the start of the next");
        for _ in 0..rows {
            cx.simulate_keystrokes(window, "down");
        }
        assert_eq!(caret(cx, &field), words.len());
    }

    /// The caret is brought into sight by what the person does; the wheel moves the text and not the caret; a text put in from
    /// outside is seen from its start.
    #[gpui::test]
    fn a_field_of_many_lines_scrolls(cx: &mut TestAppContext) {
        let lines = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<_>>().join("\n");
        let (field, window) = page(cx, &lines(10), false);
        assert_eq!(scrolled(cx, &field), (0.0, 10), "seen from its start");
        cx.update_window(window, |_, window, cx| window.focus(&field.focus_handle(cx), cx)).unwrap();
        cx.run_until_parked();
        assert_eq!(scrolled(cx, &field).0, 7.0 * 24.0, "with the caret, at its end");
        let wheel = |lines: f32| {
            let event = gpui::ScrollEvent { position: point(px(20.0), px(20.0)), delta: gpui::ScrollDelta::Lines(point(0.0, lines)), ..Default::default() };
            gpui::VisualTestContext::from_window(window, cx).simulate_event(event);
            (scrolled(cx, &field).0, caret(cx, &field))
        };
        let end = lines(10).len();
        assert_eq!([wheel(2.0), wheel(100.0), wheel(-1.0)], [(5.0 * 24.0, end), (0.0, end), (24.0, end)]);
        cx.simulate_input(window, "x");
        assert_eq!(scrolled(cx, &field).0, 7.0 * 24.0);
        cx.simulate_keystrokes(window, "ctrl-home");
        assert_eq!(scrolled(cx, &field).0, 0.0);
    }

    /// Another field goes on with the text, the selection and the way it was made; of a composition it has nothing, and the
    /// caret is where that began. A secret goes nowhere.
    #[gpui::test]
    fn what_was_typed_goes_on_in_another_field(cx: &mut TestAppContext) {
        let (field, window) = page(cx, "abcd", true);
        let goes_on = |cx: &mut TestAppContext| {
            let typed = field.read_with(cx, |f, _| f.typed()).unwrap();
            let other = cx.new(|cx| TextField::new("", px(16.0), cx));
            other.update(cx, |f, cx| {
                f.go_on_with(typed, cx);
                (f.text().to_string(), f.selection.clone(), f.caret(), f.composing())
            })
        };
        cx.simulate_keystrokes(window, "left shift-left shift-left");
        assert_eq!(goes_on(cx), ("abcd".into(), 1..3, 1, false));
        cx.simulate_keystrokes(window, "right left left");
        cx.update_window(window, |_, window, cx| field.update(cx, |f, cx| f.replace_and_mark_text_in_range(None, "wei", None, window, cx))).unwrap();
        assert_eq!(goes_on(cx), ("abcd".into(), 1..1, 1, false));
        let secret = cx.new(|cx| TextField::new("", px(16.0), cx));
        secret.update(cx, |f, cx| {
            f.set_text("abcd", cx);
            f.set_masked(true, cx);
        });
        assert_eq!(secret.read_with(cx, |f, _| f.typed()), None);
    }

    /// A field of many lines draws its text as it is, so it is never a masked one, whichever comes first.
    #[gpui::test]
    #[should_panic(expected = "a field of many lines shows its text")]
    fn a_field_of_many_lines_is_not_masked(cx: &mut TestAppContext) {
        cx.new(|cx| {
            let mut f = TextField::new("", px(16.0), cx).lines();
            f.set_masked(true, cx);
            f
        });
    }

    #[gpui::test]
    #[should_panic(expected = "a field of many lines shows its text")]
    fn a_masked_field_does_not_get_many_lines(cx: &mut TestAppContext) {
        cx.new(|cx| {
            let mut f = TextField::new("", px(16.0), cx);
            f.set_masked(true, cx);
            f.lines()
        });
    }

    /// A field that is made lower or narrower shows the caret still, if it did.
    #[gpui::test]
    fn the_caret_stays_in_sight_in_a_field_of_another_size(cx: &mut TestAppContext) {
        let words = "word ".repeat(12);
        let (field, window) = page(cx, &format!("{words}\nend"), true);
        let sized = |cx: &mut TestAppContext, wide: f32, high: f32| {
            window.downcast::<Page>().unwrap().update(cx, |p, _, cx| {
                p.size = (wide, high);
                cx.notify();
            }).unwrap();
            cx.run_until_parked();
        };
        // The caret is on the last row, so the field is seen to its end, whatever its size.
        for (wide, high) in [(200.0, 24.0), (200.0, 120.0), (100.0, 120.0), (100.0, 48.0)] {
            sized(cx, wide, high);
            let (down, rows) = scrolled(cx, &field);
            assert_eq!(down, (rows as f32 * 24.0 - high).max(0.0), "{wide} {high}");
        }
        // One the wheel left behind is not brought back by that.
        let event = gpui::ScrollEvent { position: point(px(20.0), px(20.0)), delta: gpui::ScrollDelta::Lines(point(0.0, 100.0)), ..Default::default() };
        gpui::VisualTestContext::from_window(window, cx).simulate_event(event);
        sized(cx, 100.0, 24.0);
        assert_eq!(scrolled(cx, &field).0, 0.0);
    }

    /// A press is on the row and the character under it, and below the last row on that one.
    #[gpui::test]
    fn a_press_puts_the_caret_on_its_row(cx: &mut TestAppContext) {
        let (field, window) = page(cx, "abc\ndef", true);
        let press = |x: f32, y: f32| {
            gpui::VisualTestContext::from_window(window, cx).simulate_click(point(px(x), px(y)), gpui::Modifiers::none());
            caret(cx, &field)
        };
        assert_eq!([press(0.0, 5.0), press(190.0, 5.0), press(0.0, 30.0), press(190.0, 70.0)], [0, 3, 4, 7]);
    }

    /// Keys that come before the frame that draws what the last one did find the rows of the text as it is.
    #[gpui::test]
    fn a_key_before_the_next_frame_finds_the_rows(cx: &mut TestAppContext) {
        let (field, window) = page(cx, "微信微信\n微信", true);
        cx.update_window(window, |_, window, cx| {
            field.update(cx, |f, cx| {
                f.set_text("a", cx);
                assert!(f.area_key("up", false, false, window, cx) && f.caret() == 0);
                f.set_text("微\n信\n微", cx);
                assert!(f.area_key("up", false, false, window, cx));
                assert_eq!(f.caret(), "微\n信".len());
            })
        })
        .unwrap();
    }
}
