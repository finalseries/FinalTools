use super::{AnnotateSession, Color, LocalPoint, Mark};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Enter,
    CtrlEnter,
    Escape,
    Space,
    Digit(u8),
    CtrlShiftC,
    CtrlA,
    CtrlZ,
    CtrlY,
    CtrlShiftZ,
    /// Key already claimed by the input method, even before composition starts.
    ProcessKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyRoute {
    Region,
    Ime,
    /// Ordinary input. The editor reports the resulting text through set_text.
    Editor,
    Handled,
}

/// Only finalized input belongs in these snapshots. Preedit stays with the IME.
pub struct TextEditState {
    pub origin: LocalPoint,
    pub color: Color,
    pub font_px: u32,
    pub(super) composing: bool,
    snapshots: Vec<String>,
    cursor: usize,
    all_selected: bool,
}

impl TextEditState {
    pub(super) fn new(origin: LocalPoint, color: Color, font_px: u32) -> Self {
        Self {
            origin,
            color,
            font_px,
            composing: false,
            snapshots: vec![String::new()],
            cursor: 0,
            all_selected: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.snapshots[self.cursor]
    }

    pub fn has_nonempty_text(&self) -> bool {
        !self.text().trim().is_empty()
    }

    pub fn all_selected(&self) -> bool {
        self.all_selected
    }

    fn record(&mut self, text: String) {
        self.all_selected = false;
        if self.text() != text {
            self.snapshots.truncate(self.cursor + 1);
            self.snapshots.push(text);
            self.cursor += 1;
        }
    }

    fn insert(&mut self, input: &str) {
        let mut text = if self.all_selected {
            String::new()
        } else {
            self.text().to_owned()
        };
        text.push_str(input);
        self.record(text);
    }

    fn undo(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.all_selected = false;
        }
    }

    fn redo(&mut self) {
        if self.cursor + 1 < self.snapshots.len() {
            self.cursor += 1;
            self.all_selected = false;
        }
    }
}

impl AnnotateSession {
    pub fn text_editor(&self) -> Option<&TextEditState> {
        self.text_editor.as_ref()
    }

    /// Synchronize the whole editor after a change, including the final IME result.
    pub fn set_text(&mut self, text: String) {
        if let Some(editor) = &mut self.text_editor {
            if !editor.composing {
                editor.record(text);
            }
        }
    }

    /// Append finalized input or replace a Ctrl+A selection.
    pub fn insert_text(&mut self, input: &str) {
        if let Some(editor) = &mut self.text_editor {
            if !editor.composing {
                editor.insert(input);
            }
        }
    }

    pub fn ime_start_composition(&mut self) {
        if let Some(editor) = &mut self.text_editor {
            editor.composing = true;
        }
    }

    pub fn ime_end_composition(&mut self) {
        if let Some(editor) = &mut self.text_editor {
            editor.composing = false;
        }
    }

    /// After focus transfer, synchronize the IME's final result before calling
    /// this for an outside click, toolbar output or cancellation.
    pub fn commit_text_edit(&mut self) -> bool {
        let Some(mut editor) = self.text_editor.take() else {
            return false;
        };
        if !editor.has_nonempty_text() {
            return false;
        }
        self.commit(Mark::Text {
            origin: editor.origin,
            color: editor.color,
            font_px: editor.font_px,
            text: editor.snapshots.swap_remove(editor.cursor),
        });
        true
    }

    pub fn key(&mut self, key: Key) -> KeyRoute {
        let Some(editor) = &mut self.text_editor else {
            match key {
                Key::CtrlZ => {
                    self.undo();
                }
                Key::CtrlY | Key::CtrlShiftZ => {
                    self.redo();
                }
                _ => return KeyRoute::Region,
            }
            return KeyRoute::Handled;
        };
        if editor.composing {
            return KeyRoute::Ime;
        }
        match key {
            Key::Enter => editor.insert("\n"),
            Key::Escape | Key::CtrlEnter => {
                self.commit_text_edit();
            }
            Key::CtrlA => editor.all_selected = !editor.text().is_empty(),
            Key::CtrlZ => editor.undo(),
            Key::CtrlY | Key::CtrlShiftZ => editor.redo(),
            Key::CtrlShiftC => (),
            Key::Space | Key::Digit(_) => return KeyRoute::Editor,
            Key::ProcessKey => return KeyRoute::Ime,
        }
        KeyRoute::Handled
    }
}
