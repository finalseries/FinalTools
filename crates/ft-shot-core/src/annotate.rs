//! Selection-local annotation state. The caller handles capture, rendering and output.
mod geometry;
mod text;
pub use geometry::{constrain_line, constrain_rect, LocalPoint, LocalRect};
pub use text::{Key, KeyRoute, TextEditState};

use crate::region::Marks;
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    Rect,
    Ellipse,
    Arrow,
    Line,
    Freehand,
    Text,
    Number,
    Mosaic,
    Blur,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub const RED: Self = Self { r: 255, g: 0, b: 0 };
    pub const YELLOW: Self = Self {
        r: 255,
        g: 214,
        b: 0,
    };
    pub const GREEN: Self = Self {
        r: 0,
        g: 200,
        b: 83,
    };
    pub const BLUE: Self = Self {
        r: 41,
        g: 121,
        b: 255,
    };
    pub const BLACK: Self = Self { r: 0, g: 0, b: 0 };
    pub const WHITE: Self = Self {
        r: 255,
        g: 255,
        b: 255,
    };
    pub const PALETTE: [Self; 6] = [
        Self::RED,
        Self::YELLOW,
        Self::GREEN,
        Self::BLUE,
        Self::BLACK,
        Self::WHITE,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Thickness {
    Thin,
    #[default]
    Medium,
    Thick,
}

impl Thickness {
    pub const fn stroke_px(self) -> u32 {
        match self {
            Self::Thin => 3,
            Self::Medium => 6,
            Self::Thick => 12,
        }
    }

    pub const fn font_px(self) -> u32 {
        match self {
            Self::Thin => 18,
            Self::Medium => 28,
            Self::Thick => 40,
        }
    }

    pub const fn badge_diameter_px(self) -> u32 {
        match self {
            Self::Thin => 26,
            Self::Medium => 36,
            Self::Thick => 48,
        }
    }

    pub const fn badge_font_px(self) -> u32 {
        match self {
            Self::Thin => 16,
            Self::Medium => 22,
            Self::Thick => 30,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnnotatePrefs {
    pub color: Color,
    pub thickness: Thickness,
}

impl Default for AnnotatePrefs {
    fn default() -> Self {
        Self {
            color: Color::RED,
            thickness: Thickness::Medium,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Mark {
    Rect {
        bounds: LocalRect,
        color: Color,
        stroke: u32,
    },
    Ellipse {
        bounds: LocalRect,
        color: Color,
        stroke: u32,
    },
    Arrow {
        start: LocalPoint,
        end: LocalPoint,
        color: Color,
        stroke: u32,
    },
    Line {
        start: LocalPoint,
        end: LocalPoint,
        color: Color,
        stroke: u32,
    },
    Freehand {
        points: Vec<LocalPoint>,
        color: Color,
        stroke: u32,
    },
    Text {
        origin: LocalPoint,
        text: String,
        color: Color,
        font_px: u32,
    },
    Number {
        center: LocalPoint,
        value: u32,
        color: Color,
        thickness: Thickness,
    },
    Mosaic {
        bounds: LocalRect,
    },
    Blur {
        bounds: LocalRect,
    },
}

// Keep annotation contents out of diagnostics, including nested drafts.
impl fmt::Debug for Mark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Rect { .. } => "Rect",
            Self::Ellipse { .. } => "Ellipse",
            Self::Arrow { .. } => "Arrow",
            Self::Line { .. } => "Line",
            Self::Freehand { .. } => "Freehand",
            Self::Text { .. } => "Text",
            Self::Number { .. } => "Number",
            Self::Mosaic { .. } => "Mosaic",
            Self::Blur { .. } => "Blur",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Draft {
    PendingClick { tool: Tool, start: LocalPoint },
    Shape(Mark),
}

// Normalizing a rectangle loses the original corner. Keep the anchor across
// direction changes, including a return to zero area just before release.
struct Drag {
    start: LocalPoint,
    tool: Tool,
    prefs: AnnotatePrefs,
    draft: Draft,
}

impl Drag {
    fn update(&mut self, end: LocalPoint, shift: bool) {
        if let Draft::Shape(Mark::Freehand { points, .. }) = &mut self.draft {
            if points.last() != Some(&end) {
                points.push(end);
            }
            return;
        }
        let start = self.start;
        let tool = self.tool;
        let color = self.prefs.color;
        let stroke = self.prefs.thickness.stroke_px();
        let shape = match tool {
            Tool::Rect => constrain_rect(start, end, shift).map(|bounds| Mark::Rect {
                bounds,
                color,
                stroke,
            }),
            Tool::Ellipse => constrain_rect(start, end, shift).map(|bounds| Mark::Ellipse {
                bounds,
                color,
                stroke,
            }),
            Tool::Arrow => constrain_line(start, end, shift).map(|end| Mark::Arrow {
                start,
                end,
                color,
                stroke,
            }),
            Tool::Line => constrain_line(start, end, shift).map(|end| Mark::Line {
                start,
                end,
                color,
                stroke,
            }),
            Tool::Mosaic => constrain_rect(start, end, false).map(|bounds| Mark::Mosaic { bounds }),
            Tool::Blur => constrain_rect(start, end, false).map(|bounds| Mark::Blur { bounds }),
            Tool::Freehand | Tool::Text | Tool::Number => unreachable!("not a two-point drag"),
        };
        self.draft = shape.map_or(Draft::PendingClick { tool, start }, Draft::Shape);
    }
}

#[derive(Default)]
pub struct AnnotateSession {
    prefs: AnnotatePrefs,
    selected_tool: Option<Tool>,
    history: Vec<Mark>,
    cursor: usize,
    revision: u64,
    drag: Option<Drag>,
    text_editor: Option<TextEditState>,
}

impl AnnotateSession {
    pub fn new(prefs: AnnotatePrefs) -> Self {
        Self {
            prefs,
            ..Self::default()
        }
    }

    pub fn prefs(&self) -> AnnotatePrefs {
        self.prefs
    }
    pub fn set_color(&mut self, color: Color) {
        self.prefs.color = color;
    }
    pub fn set_thickness(&mut self, thickness: Thickness) {
        self.prefs.thickness = thickness;
    }
    pub fn selected_tool(&self) -> Option<Tool> {
        self.selected_tool
    }

    pub fn select_tool(&mut self, tool: Tool) {
        self.commit_text_edit();
        self.cancel_drag();
        self.selected_tool = (self.selected_tool != Some(tool)).then_some(tool);
    }

    pub fn marks(&self) -> Marks {
        Marks {
            locked: self.active_count() > 0,
            text_editing: self.text_editor.is_some(),
            composing: self.text_editor.as_ref().is_some_and(|e| e.composing),
            tool_selected: self.selected_tool.is_some(),
            unexported: self.active_count() > 0
                || self
                    .text_editor
                    .as_ref()
                    .is_some_and(TextEditState::has_nonempty_text),
        }
    }

    /// In paint order, including redactions. No draft or undone mark is exposed.
    pub fn active_marks(&self) -> &[Mark] {
        &self.history[..self.cursor]
    }
    pub fn active_count(&self) -> usize {
        self.cursor
    }
    pub fn active_number_count(&self) -> usize {
        self.active_marks()
            .iter()
            .filter(|m| matches!(m, Mark::Number { .. }))
            .count()
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn draft(&self) -> Option<&Draft> {
        self.drag.as_ref().map(|d| &d.draft)
    }

    pub fn pointer_down(&mut self, at: LocalPoint, selection_size: (u32, u32), _shift: bool) {
        // Clicks on the canvas end an edit without opening another box.
        if self.text_editor.is_some() {
            self.commit_text_edit();
            return;
        }
        let Some(tool) = self.selected_tool else {
            return;
        };
        if self.drag.is_some()
            || at.x < 0
            || at.y < 0
            || at.x as u32 >= selection_size.0
            || at.y as u32 >= selection_size.1
        {
            return;
        }
        let AnnotatePrefs { color, thickness } = self.prefs;
        let draft = match tool {
            Tool::Number => {
                let Ok(value) = u32::try_from(self.active_number_count() + 1) else {
                    return;
                };
                self.commit(Mark::Number {
                    center: at,
                    value,
                    color,
                    thickness,
                });
                return;
            }
            Tool::Text => {
                self.text_editor = Some(TextEditState::new(at, color, thickness.font_px()));
                return;
            }
            Tool::Freehand => Draft::Shape(Mark::Freehand {
                points: vec![at],
                color,
                stroke: thickness.stroke_px(),
            }),
            _ => Draft::PendingClick { tool, start: at },
        };
        self.drag = Some(Drag {
            start: at,
            tool,
            prefs: self.prefs,
            draft,
        });
    }

    pub fn pointer_move(&mut self, at: LocalPoint, shift: bool) {
        if let Some(drag) = &mut self.drag {
            drag.update(at, shift);
        }
    }

    pub fn pointer_up(&mut self, at: LocalPoint, shift: bool) {
        self.pointer_move(at, shift);
        if let Some(Drag {
            draft: Draft::Shape(mark),
            ..
        }) = self.drag.take()
        {
            self.commit(mark);
        }
    }

    pub fn cancel_drag(&mut self) {
        self.drag = None;
    }

    fn commit(&mut self, mark: Mark) {
        self.history.truncate(self.cursor);
        self.history.push(mark);
        self.cursor += 1;
        self.revision += 1;
    }

    pub fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_redo(&self) -> bool {
        self.cursor < self.history.len()
    }

    pub fn undo(&mut self) -> bool {
        if self.text_editor.is_some() || self.cursor == 0 {
            return false;
        }
        self.cursor -= 1;
        self.revision += 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        if self.text_editor.is_some() || self.cursor == self.history.len() {
            return false;
        }
        self.cursor += 1;
        self.revision += 1;
        true
    }

    /// Called after a move or resize. A locked selection cannot have changed.
    pub fn on_selection_changed(&mut self) {
        if self.cursor == 0 {
            self.cancel_drag();
            self.history.clear();
        }
    }
}
