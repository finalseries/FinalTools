//! Selection-local annotation state. The caller handles capture, rendering and output.
mod geometry;
mod layer;
mod text;
pub use geometry::{constrain_line, constrain_rect, LocalPoint, LocalRect};
pub use layer::{Grip, Measure};
pub use text::{Key, KeyRoute, TextEditState};

use crate::region::Marks;
use layer::Edit;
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

/// The one size of a tool: the stroke in physical pixels. Text, badges and
/// redactions derive theirs from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Thickness(u8);

impl Default for Thickness {
    fn default() -> Self {
        Self::MEDIUM
    }
}

impl From<Thickness> for u8 {
    fn from(t: Thickness) -> Self {
        t.0
    }
}

impl TryFrom<u8> for Thickness {
    type Error = &'static str;

    fn try_from(n: u8) -> Result<Self, Self::Error> {
        if (Self::MIN.0..=Self::MAX.0).contains(&n) {
            Ok(Self(n))
        } else {
            Err("size out of range")
        }
    }
}

impl Thickness {
    pub const MIN: Self = Self(1);
    pub const THIN: Self = Self(3);
    pub const MEDIUM: Self = Self(6);
    pub const THICK: Self = Self(12);
    pub const MAX: Self = Self(24);

    /// The nearest size there is.
    pub fn clamped(n: i32) -> Self {
        Self(n.clamp(Self::MIN.0.into(), Self::MAX.0.into()) as u8)
    }

    pub const fn stroke_px(self) -> u32 {
        self.0 as u32
    }

    pub const fn font_px(self) -> u32 {
        let n = self.0 as u32;
        match n {
            0..=3 => 12 + 2 * n,
            4..=6 => 18 + (n - 3) * 10 / 3,
            _ => 16 + 2 * n,
        }
    }

    /// Always even, so that a badge has its centre on a grid line.
    pub const fn badge_diameter_px(self) -> u32 {
        let n = self.0 as u32;
        match n {
            0..=3 => 20 + 2 * n,
            4..=6 => (26 + (n - 3) * 10 / 3) / 2 * 2,
            _ => 24 + 2 * n,
        }
    }

    pub const fn badge_font_px(self) -> u32 {
        self.badge_diameter_px() * 5 / 8
    }

    /// Redactions get coarser from here on, never finer than MEDIUM: below
    /// that a text could be read again.
    pub const fn mosaic_px(self) -> u32 {
        let n = self.0 as u32;
        if n > Self::MEDIUM.0 as u32 {
            2 * n
        } else {
            12
        }
    }

    pub const fn blur_px(self) -> u32 {
        self.mosaic_px() * 3 / 2
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnnotatePrefs {
    pub color: Color,
    pub thickness: Thickness,
    /// Of mosaic and blur, apart from the strokes.
    pub mask: Thickness,
}

impl Default for AnnotatePrefs {
    fn default() -> Self {
        Self {
            color: Color::RED,
            thickness: Thickness::MEDIUM,
            mask: Thickness::MEDIUM,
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
        size: Thickness,
    },
    Blur {
        bounds: LocalRect,
        size: Thickness,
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
        let size = self.prefs.mask;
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
            Tool::Mosaic => {
                constrain_rect(start, end, false).map(|bounds| Mark::Mosaic { bounds, size })
            }
            Tool::Blur => {
                constrain_rect(start, end, false).map(|bounds| Mark::Blur { bounds, size })
            }
            Tool::Freehand | Tool::Text | Tool::Number => unreachable!("not a two-point drag"),
        };
        self.draft = shape.map_or(Draft::PendingClick { tool, start }, Draft::Shape);
    }
}

/// What the size and colour controls show and change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    /// None where a colour has no effect.
    pub color: Option<Color>,
    pub size: Thickness,
    pub mask: bool,
}

/// A layer that follows the pointer. The history gets it on release.
struct Adjust {
    at: usize,
    grip: Grip,
    start: LocalPoint,
    mark: Mark,
}

pub struct AnnotateSession {
    prefs: AnnotatePrefs,
    selected_tool: Option<Tool>,
    /// In paint order, the last one on top.
    layers: Vec<Mark>,
    history: Vec<Edit>,
    cursor: usize,
    revision: u64,
    drag: Option<Drag>,
    adjust: Option<Adjust>,
    selected: Option<usize>,
    /// The last step came from a control that is still being dragged.
    live: bool,
    text_editor: Option<TextEditState>,
    /// How close to a line or a handle a press has to be, in pixels.
    pub reach: i32,
    pub measure: Measure,
}

impl Default for AnnotateSession {
    fn default() -> Self {
        Self {
            prefs: AnnotatePrefs::default(),
            selected_tool: None,
            layers: Vec::new(),
            history: Vec::new(),
            cursor: 0,
            revision: 0,
            drag: None,
            adjust: None,
            selected: None,
            live: false,
            text_editor: None,
            reach: 5,
            measure: |text, px| {
                let lines = text.split('\n');
                let widest = lines.clone().map(|l| l.chars().count()).max();
                (widest.unwrap_or(0) as u32 * px, lines.count() as u32 * px)
            },
        }
    }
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

    pub fn selected_tool(&self) -> Option<Tool> {
        self.selected_tool
    }

    pub fn select_tool(&mut self, tool: Tool) {
        self.set_tool((self.selected_tool != Some(tool)).then_some(tool));
    }

    /// None is the pointer, which takes hold of the layers there are.
    pub fn set_tool(&mut self, tool: Option<Tool>) {
        self.commit_text_edit();
        self.cancel_drag();
        self.deselect();
        self.selected_tool = tool;
    }

    /// The style of the selected layer, or else of the next mark.
    pub fn style(&self) -> Option<Style> {
        let plain = |color, size| Style {
            color: Some(color),
            size,
            mask: false,
        };
        let mask = |size| Style {
            color: None,
            size,
            mask: true,
        };
        if let Some(mark) = self.selected_layer() {
            return Some(match *mark {
                Mark::Rect { color, stroke, .. }
                | Mark::Ellipse { color, stroke, .. }
                | Mark::Arrow { color, stroke, .. }
                | Mark::Line { color, stroke, .. }
                | Mark::Freehand { color, stroke, .. } => {
                    plain(color, Thickness::clamped(stroke as i32))
                }
                Mark::Text { color, font_px, .. } => plain(
                    color,
                    (Thickness::MIN.0..=Thickness::MAX.0)
                        .map(Thickness)
                        .find(|t| t.font_px() >= font_px)
                        .unwrap_or(Thickness::MAX),
                ),
                Mark::Number {
                    color, thickness, ..
                } => plain(color, thickness),
                Mark::Mosaic { size, .. } | Mark::Blur { size, .. } => mask(size),
            });
        }
        Some(match self.selected_tool? {
            Tool::Mosaic | Tool::Blur => mask(self.prefs.mask),
            _ => plain(self.prefs.color, self.prefs.thickness),
        })
    }

    /// For the next marks, and for the selected layer.
    pub fn set_color(&mut self, new: Color) {
        self.prefs.color = new;
        self.restyle(|mark| match mark {
            Mark::Rect { color, .. }
            | Mark::Ellipse { color, .. }
            | Mark::Arrow { color, .. }
            | Mark::Line { color, .. }
            | Mark::Freehand { color, .. }
            | Mark::Text { color, .. }
            | Mark::Number { color, .. } => *color = new,
            Mark::Mosaic { .. } | Mark::Blur { .. } => (),
        });
    }

    /// Of whatever `style` is about: strokes and redactions each keep theirs.
    pub fn set_size(&mut self, new: Thickness) {
        if self.style().is_some_and(|s| s.mask) {
            self.prefs.mask = new;
        } else {
            self.prefs.thickness = new;
        }
        self.restyle(|mark| match mark {
            Mark::Rect { stroke, .. }
            | Mark::Ellipse { stroke, .. }
            | Mark::Arrow { stroke, .. }
            | Mark::Line { stroke, .. }
            | Mark::Freehand { stroke, .. } => *stroke = new.stroke_px(),
            Mark::Text { font_px, .. } => *font_px = new.font_px(),
            Mark::Number { thickness, .. } => *thickness = new,
            Mark::Mosaic { size, .. } | Mark::Blur { size, .. } => *size = new,
        });
    }

    fn restyle(&mut self, change: impl FnOnce(&mut Mark)) {
        // An open editor is what the person looks at, not the layer below.
        if self.text_editor.is_some() {
            return;
        }
        if let Some((at, mut mark)) = self.selected.map(|at| (at, self.layers[at].clone())) {
            change(&mut mark);
            self.replace(at, mark);
        }
    }

    /// Everything a control did since the last call is one step to undo.
    pub fn end_change(&mut self) {
        self.live = false;
    }

    fn replace(&mut self, at: usize, mark: Mark) {
        if self.layers[at] == mark {
            return;
        }
        if self.live && self.cursor == self.history.len() {
            if let Some(Edit::Replace(last, _, new)) = self.history.last_mut() {
                if *last == at {
                    *new = mark.clone();
                    self.layers[at] = mark;
                    self.revision += 1;
                    return;
                }
            }
        }
        self.apply(Edit::Replace(at, self.layers[at].clone(), mark));
        self.live = true;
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
        &self.layers
    }
    pub fn active_count(&self) -> usize {
        self.layers.len()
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
    /// A layer on its way, to be painted in the place of the one it replaces.
    pub fn adjusting(&self) -> Option<(usize, &Mark)> {
        self.adjust.as_ref().map(|a| (a.at, &a.mark))
    }
    /// A press is being followed, by a new mark or by a layer.
    pub fn dragging(&self) -> bool {
        self.drag.is_some() || self.adjust.is_some()
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }
    /// As it is on screen, also while it follows the pointer.
    pub fn selected_layer(&self) -> Option<&Mark> {
        match self.adjusting() {
            Some((_, mark)) => Some(mark),
            None => self.selected.map(|at| &self.layers[at]),
        }
    }
    pub fn select_last(&mut self) {
        self.end_change();
        self.selected = self.layers.len().checked_sub(1);
    }
    pub fn deselect(&mut self) {
        self.end_change();
        self.selected = None;
    }

    /// What a press here takes hold of. With a tool, only the selected layer
    /// is in reach, and not its inside: everywhere else a new mark begins.
    pub fn grip_at(&self, p: LocalPoint) -> Option<(usize, Grip)> {
        let (reach, measure) = (self.reach, self.measure);
        if let Some(at) = self.selected {
            let mark = &self.layers[at];
            if let Some(grip) = mark.handle_at(p, reach) {
                return Some((at, grip));
            }
            if mark.on_line(p, reach, measure) {
                return Some((at, Grip::Move));
            }
        }
        if self.selected_tool.is_some() {
            return None;
        }
        let find = |hit: &dyn Fn(&Mark) -> bool| self.layers.iter().rposition(hit);
        find(&|m| m.on_line(p, reach, measure) || (m.is_mask() && m.inside(p)))
            .or_else(|| find(&|m| m.inside(p)))
            .map(|at| (at, Grip::Move))
    }

    /// Whether the press was used. With the pointer, one beside every layer
    /// is not.
    pub fn pointer_down(
        &mut self,
        at: LocalPoint,
        selection_size: (u32, u32),
        _shift: bool,
    ) -> bool {
        // Clicks on the canvas end an edit without opening another box.
        if self.text_editor.is_some() {
            self.commit_text_edit();
            return true;
        }
        if self.dragging()
            || at.x < 0
            || at.y < 0
            || at.x as u32 >= selection_size.0
            || at.y as u32 >= selection_size.1
        {
            return self.selected_tool.is_some();
        }
        self.end_change();
        if let Some((index, grip)) = self.grip_at(at) {
            self.selected = Some(index);
            self.adjust = Some(Adjust {
                at: index,
                grip,
                start: at,
                mark: self.layers[index].clone(),
            });
            return true;
        }
        self.deselect();
        let Some(tool) = self.selected_tool else {
            return false;
        };
        let AnnotatePrefs {
            color, thickness, ..
        } = self.prefs;
        let draft = match tool {
            Tool::Number => {
                // After the highest, since any of them can be gone.
                let numbers = self.layers.iter().filter_map(|m| match m {
                    Mark::Number { value, .. } => Some(*value),
                    _ => None,
                });
                let Some(value) = numbers.max().unwrap_or(0).checked_add(1) else {
                    return true;
                };
                self.commit(Mark::Number {
                    center: at,
                    value,
                    color,
                    thickness,
                });
                return true;
            }
            Tool::Text => {
                self.text_editor = Some(TextEditState::new(at, color, thickness.font_px()));
                return true;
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
        true
    }

    pub fn pointer_move(&mut self, at: LocalPoint, shift: bool) {
        if let Some(drag) = &mut self.drag {
            drag.update(at, shift);
        }
        if let Some(a) = &mut self.adjust {
            let (dx, dy) = (
                at.x.saturating_sub(a.start.x),
                at.y.saturating_sub(a.start.y),
            );
            // From the original every time, so that nothing adds up.
            if let Some(mark) = self.layers[a.at].dragged(a.grip, dx, dy, shift) {
                a.mark = mark;
            }
        }
    }

    pub fn pointer_up(&mut self, at: LocalPoint, shift: bool) {
        self.pointer_move(at, shift);
        if let Some(Adjust { at, mark, .. }) = self.adjust.take() {
            self.end_change();
            self.replace(at, mark);
            self.end_change();
        }
        if let Some(Drag {
            draft: Draft::Shape(mark),
            ..
        }) = self.drag.take()
        {
            // A stroke of the pen is followed by more of them.
            let select = !matches!(mark, Mark::Freehand { .. });
            self.commit(mark);
            self.selected = select.then(|| self.layers.len() - 1);
        }
    }

    pub fn cancel_drag(&mut self) {
        self.drag = None;
        self.adjust = None;
    }

    /// Moves the selected layer. False if there is none.
    pub fn nudge(&mut self, dx: i32, dy: i32) -> bool {
        let Some(at) = self.selected.filter(|_| !self.dragging()) else {
            return false;
        };
        self.replace(at, self.layers[at].moved(dx, dy));
        true
    }

    pub fn delete_selected(&mut self) -> bool {
        let Some(at) = self.selected.filter(|_| !self.dragging()) else {
            return false;
        };
        self.apply(Edit::Remove(at, self.layers[at].clone()));
        self.deselect();
        true
    }

    /// All layers go in one step, which can be undone. False without any.
    pub fn clear(&mut self) -> bool {
        self.commit_text_edit();
        self.cancel_drag();
        self.deselect();
        if self.layers.is_empty() {
            return false;
        }
        self.apply(Edit::Clear(self.layers.clone()));
        true
    }

    /// What can be seen at the moment, in paint order: also the mark or the
    /// layer that follows the pointer, and the text that is being typed.
    pub fn seen(&self) -> Vec<Mark> {
        let mut marks = self.layers.clone();
        if let Some((at, mark)) = self.adjusting() {
            marks[at] = mark.clone();
        }
        if let Some(Draft::Shape(mark)) = self.draft() {
            marks.push(mark.clone());
        }
        if let Some(edit) = self.text_editor().filter(|e| e.has_nonempty_text()) {
            marks.push(Mark::Text {
                origin: edit.origin,
                text: edit.text().to_owned(),
                color: edit.color,
                font_px: edit.font_px,
            });
        }
        marks
    }

    /// The wheel over the picture: that many sizes up, or down. False where
    /// there is nothing with a size.
    pub fn turn_size(&mut self, steps: i32) -> bool {
        let still = !self.dragging() && self.text_editor.is_none();
        let Some(style) = self.style().filter(|_| still) else {
            return false;
        };
        let least = if style.mask {
            Thickness::MEDIUM
        } else {
            Thickness::MIN
        };
        let size = Thickness::clamped(i32::from(u8::from(style.size)) + steps);
        self.set_size(size.max(least));
        true
    }

    pub fn can_reorder(&self, up: bool) -> bool {
        self.selected.is_some_and(|at| {
            if up {
                at + 1 < self.layers.len()
            } else {
                at > 0
            }
        })
    }

    /// One layer up or down in the paint order.
    pub fn reorder(&mut self, up: bool) -> bool {
        let Some(at) = self
            .selected
            .filter(|_| self.can_reorder(up) && !self.dragging())
        else {
            return false;
        };
        self.apply(Edit::Swap(if up { at } else { at - 1 }));
        self.selected = Some(if up { at + 1 } else { at - 1 });
        self.end_change();
        true
    }

    fn apply(&mut self, edit: Edit) {
        self.history.truncate(self.cursor);
        edit.redo(&mut self.layers);
        self.history.push(edit);
        self.cursor += 1;
        self.revision += 1;
    }

    fn commit(&mut self, mark: Mark) {
        self.deselect();
        self.apply(Edit::Insert(self.layers.len(), mark));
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
        self.cancel_drag();
        self.deselect();
        self.cursor -= 1;
        self.selected = self.history[self.cursor].undo(&mut self.layers);
        self.revision += 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        if self.text_editor.is_some() || self.cursor == self.history.len() {
            return false;
        }
        self.cancel_drag();
        self.deselect();
        self.selected = self.history[self.cursor].redo(&mut self.layers);
        self.cursor += 1;
        self.revision += 1;
        true
    }

    /// Called after a move or resize. A locked selection cannot have changed.
    pub fn on_selection_changed(&mut self) {
        if self.layers.is_empty() {
            self.cancel_drag();
            self.deselect();
            self.history.clear();
            self.cursor = 0;
        }
    }
}
