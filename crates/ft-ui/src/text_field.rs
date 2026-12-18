//! A one-line text field: typing, the caret, a selection, the clipboard, and an input method's composition. The
//! text an input method has not committed yet is part of the field's text, underlined, and [`TextField::composing`]
//! says so: Enter and the arrow keys are the input method's then, not the window's.

use std::ops::Range;

use gpui::{
    div, fill, point, prelude::*, px, relative, size, App, Bounds, ClipboardItem, Context, CursorStyle, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, Hsla, InspectorElementId, KeyDownEvent, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine, SharedString, Style, TextAlign,
    TextRun, UTF16Selection, UnderlineStyle, Window,
};

/// Nothing to bind: the field reads its keys itself, so the window around it can take a key first.
pub(crate) fn bind_keys(_cx: &mut App) {}

/// What the field tells whoever holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextFieldEvent {
    /// The person changed the text (typing, deleting, pasting, an input method). Not sent for [`TextField::set_text`].
    Changed,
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
    placeholder: SharedString,
    font_size: Pixels,
    line: Option<ShapedLine>,
    bounds: Option<Bounds<Pixels>>,
    /// How far the text is moved left so the caret stays in view.
    scroll: Pixels,
    selecting: bool,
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
            placeholder: placeholder.into(),
            font_size,
            line: None,
            bounds: None,
            scroll: px(0.0),
            selecting: false,
        }
    }

    /// The Tab key stops at this field.
    pub fn tab_stop(mut self) -> TextField {
        self.focus = self.focus.clone().tab_index(0).tab_stop(true);
        self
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

    /// Replaces the text, caret at its end. No [`TextFieldEvent::Changed`] is sent.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.text != text || self.marked.is_some() {
            self.text = text.to_string();
            self.marked = None;
        }
        self.selection = self.text.len()..self.text.len();
        self.reversed = false;
        cx.notify();
    }

    fn caret(&self) -> usize {
        if self.reversed {
            self.selection.start
        } else {
            self.selection.end
        }
    }

    fn move_to(&mut self, at: usize, cx: &mut Context<Self>) {
        self.selection = at..at;
        self.reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, at: usize, cx: &mut Context<Self>) {
        if self.reversed {
            self.selection.start = at;
        } else {
            self.selection.end = at;
        }
        if self.selection.end < self.selection.start {
            self.reversed = !self.reversed;
            self.selection = self.selection.end..self.selection.start;
        }
        cx.notify();
    }

    fn previous(&self, at: usize) -> usize {
        self.text[..at].char_indices().next_back().map_or(0, |(i, _)| i)
    }

    fn next(&self, at: usize) -> usize {
        self.text[at..].chars().next().map_or(self.text.len(), |c| at + c.len_utf8())
    }

    fn previous_word(&self, at: usize) -> usize {
        word_before(&self.text, at)
    }

    fn next_word(&self, at: usize) -> usize {
        word_after(&self.text, at)
    }

    fn replace(&mut self, range: Range<usize>, new: &str, cx: &mut Context<Self>) {
        self.text.replace_range(range.clone(), new);
        let at = range.start + new.len();
        self.selection = at..at;
        self.reversed = false;
        self.marked = None;
        cx.emit(TextFieldEvent::Changed);
        cx.notify();
    }

    /// Deletes the selection, or `fallback` when nothing is selected.
    fn delete(&mut self, fallback: Range<usize>, cx: &mut Context<Self>) {
        let range = if self.selection.is_empty() { fallback } else { self.selection.clone() };
        if !range.is_empty() {
            self.replace(range, "", cx);
        }
    }

    /// Puts clipboard text in at the caret, as one line.
    pub fn paste_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let one_line: String = text.chars().map(|c| if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c }).collect();
        self.replace(self.selection.clone(), &one_line, cx);
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_some() {
            // The input method has the keys.
            return;
        }
        let m = event.keystroke.modifiers;
        if m.alt || m.platform {
            return;
        }
        let (ctrl, shift) = (m.control, m.shift);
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
                self.delete(from..caret, cx);
            }
            "delete" if !shift => {
                let to = if ctrl { self.next_word(caret) } else { self.next(caret) };
                self.delete(caret..to, cx);
            }
            "a" if ctrl && !shift => {
                self.selection = 0..self.text.len();
                self.reversed = false;
                cx.notify();
            }
            "c" | "insert" if ctrl && !shift => self.copy(cx),
            "x" if ctrl && !shift => self.cut(cx),
            "delete" => self.cut(cx),
            "v" if ctrl && !shift => self.paste_clipboard(cx),
            "insert" if shift && !ctrl => self.paste_clipboard(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if !self.selection.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.text[self.selection.clone()].to_string()));
        }
    }

    fn cut(&mut self, cx: &mut Context<Self>) {
        if !self.selection.is_empty() {
            self.copy(cx);
            self.replace(self.selection.clone(), "", cx);
        }
    }

    fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.paste_text(&text, cx);
        }
    }

    fn index_at(&self, position: Point<Pixels>) -> usize {
        let (Some(bounds), Some(line)) = (self.bounds.as_ref(), self.line.as_ref()) else { return 0 };
        if self.text.is_empty() {
            return 0;
        }
        line.closest_index_for_x(position.x - bounds.left() + self.scroll).min(self.text.len())
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if self.marked.is_some() {
            return;
        }
        self.selecting = true;
        let at = self.index_at(event.position);
        if event.click_count >= 2 {
            self.selection = self.previous_word(self.next(at).min(self.text.len()))..self.next_word(at);
            self.reversed = false;
            cx.notify();
        } else if event.modifiers.shift {
            self.select_to(at, cx);
        } else {
            self.move_to(at, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting && event.pressed_button == Some(MouseButton::Left) {
            let at = self.index_at(event.position);
            self.select_to(at, cx);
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

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.marked.take().is_some() {
            cx.notify();
        }
    }

    fn paste(&mut self, item: ClipboardItem, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = item.text() {
            self.paste_text(&text, cx);
        }
    }

    fn replace_text_in_range(&mut self, range16: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let range = range16.map(|r| self.range8(&r)).or(self.marked.clone()).unwrap_or(self.selection.clone());
        self.replace(range, text, cx);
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
        self.text.replace_range(range.clone(), new_text);
        self.marked = (!new_text.is_empty()).then(|| range.start..range.start + new_text.len());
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
        cx.emit(TextFieldEvent::Changed);
        cx.notify();
    }

    fn bounds_for_range(&mut self, range16: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let line = self.line.as_ref()?;
        let range = self.range8(&range16);
        Some(Bounds::from_corners(
            point(bounds.left() + line.x_for_index(range.start) - self.scroll, bounds.top()),
            point(bounds.left() + line.x_for_index(range.end) - self.scroll, bounds.bottom()),
        ))
    }

    fn character_index_for_point(&mut self, at: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let index = self.index_at(at);
        Some(self.utf16_of(index))
    }
}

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
fn utf8_in(text: &str, offset16: usize) -> usize {
    let mut seen = 0;
    for (i, c) in text.char_indices() {
        if seen >= offset16 {
            return i;
        }
        seen += c.len_utf16();
    }
    text.len()
}

/// The field's colours, taken from whoever draws it.
#[derive(Clone, Copy)]
pub struct FieldColours {
    pub text: Hsla,
    pub placeholder: Hsla,
    pub selection: Hsla,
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
            if field.text.is_empty() { (field.placeholder.clone(), self.colours.placeholder) } else { (field.text.clone().into(), self.colours.text) };
        let run = TextRun { len: shown.len(), font: style.font(), color: colour, background_color: None, underline: None, strikethrough: None };
        let runs = match field.marked.as_ref().filter(|_| !field.text.is_empty()) {
            Some(marked) => [
                TextRun { len: marked.start, ..run.clone() },
                TextRun {
                    len: marked.end - marked.start,
                    underline: Some(UnderlineStyle { color: Some(colour), thickness: px(1.0), wavy: false }),
                    ..run.clone()
                },
                TextRun { len: shown.len() - marked.end, ..run }
            ]
            .into_iter()
            .filter(|r| r.len > 0)
            .collect(),
            None => vec![run],
        };
        let line = window.text_system().shape_line(shown, field.font_size, &runs, None);
        let caret_x = if field.text.is_empty() { px(0.0) } else { line.x_for_index(field.caret()) };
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
            let from = bounds.left() + line.x_for_index(field.selection.start) - scroll;
            let to = bounds.left() + line.x_for_index(field.selection.end) - scroll;
            (Some(fill(Bounds::from_corners(point(from, bounds.top()), point(to, bounds.bottom())), self.colours.selection)), None)
        };
        Prepaint { line: Some(line), caret, selection, scroll }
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
        });
    }
}

impl TextField {
    /// The field as an element, in these colours. The font and line height come from the element around it.
    pub fn element(field: &Entity<TextField>, colours: FieldColours, cx: &mut App) -> impl IntoElement {
        let focus = field.read(cx).focus.clone();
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
            .child(Line { field: field.clone(), colours })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ends(text: &str) -> (usize, usize, usize, usize) {
        (word_before(text, text.len()), word_after(text, 0), word_before(text, 0), word_after(text, text.len()))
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
}
