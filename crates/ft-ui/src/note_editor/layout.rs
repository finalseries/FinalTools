//! Where every line of the note is: how it wraps and how high it stands.
//!
//! A line that did not change keeps its rows, so a key press costs what its own line costs, however long the note is. Only
//! where the rows begin and end is kept. What is on them is shaped when it is drawn or asked for, and GPUI remembers it
//! from one frame to the next.

use std::ops::Range;
use std::sync::Arc;

use ft_notes_core::edit::{Pos, Selection};
use ft_notes_core::note::{Line, LineId, Mark, Picture, Style};
use gpui::{
    px, Font, FontWeight, IndentAdjustment, LineFragment, Pixels, ShapedLine, Size, TextRun,
    TextSystem, Window,
};

use crate::album::{fitted, in_units};

use super::words::{after, before, drawable, whole};

/// What the lines are laid out for. Another one lays all of them out again.
#[derive(Clone, PartialEq)]
pub(super) struct Spec {
    pub font: Font,
    /// The size of body text.
    pub size: Pixels,
    pub width: Pixels,
    /// Pixels of the screen for one unit: a picture is shown at its own size (REQ-1119).
    pub scale: f32,
}

/// How a line of one style is set.
pub(super) struct Look {
    pub font: Font,
    pub size: Pixels,
    /// The height of a row.
    pub row: Pixels,
    /// Free space above the line, but not above the first one.
    above: Pixels,
    /// How far in the words begin, with the bullet or the box before them.
    pub indent: Pixels,
}

impl Spec {
    pub fn look(&self, style: Style) -> Look {
        let (size, bold, row, above) = match style {
            // REQ-1108: clearly larger than body text.
            Style::Heading => (self.size * 1.45, true, 1.5, 0.5),
            Style::Body | Style::Item | Style::Todo => (self.size, false, 1.7, 0.0),
        };
        let mut font = self.font.clone();
        if bold {
            font.weight = FontWeight::BOLD;
        }
        let indent = match style {
            Style::Item | Style::Todo => size * 1.8,
            Style::Body | Style::Heading => px(0.0),
        };
        Look {
            font,
            size,
            row: (size * row).round(),
            above: (size * above).round(),
            // In a window that is narrower than that, the words matter more.
            indent: indent.min(self.width / 2.0),
        }
    }

    /// The space of a picture. In that of a missing one there is room for saying so (REQ-1122).
    fn fit(&self, picture: &Picture, missing: bool) -> Size<Pixels> {
        let scale = self.scale.max(0.1);
        let shown = in_units(fitted(picture, self.width, scale), scale);
        match missing {
            true => shown.max(&gpui::size(
                (self.size * 14.0).min(self.width),
                self.look(Style::Body).row * 2.0,
            )),
            false => shown,
        }
    }
}

/// The unfinished text of an input method as it is drawn: in the place of what is selected, which stays in the note until
/// the text is committed (REQ-1114). The rows are the ones the note will have then.
pub(super) struct Composed {
    /// The lines whose selected part is not drawn.
    over: Range<usize>,
    /// The line it is drawn in.
    pub line: usize,
    /// That line's text with it, and where in it it begins.
    pub text: String,
    pub at: usize,
    mark: Mark,
    /// The line in the note that `mark` is of. Another one's words may be drawn under its number.
    pub owner: usize,
    /// The pictures at the two ends of the selection that are not selected themselves.
    kept: [Option<usize>; 2],
    /// It stands on a row of its own before the picture of its line, not after it.
    before: bool,
    /// What is left of the last line, when that stays a line of its own.
    rest: Option<(usize, Mark, String)>,
}

impl Composed {
    /// `typed` goes in the place of the selection, with what is before and after it there. A line end in them ends no line
    /// before it is committed. A blank stands for it, which is as long.
    pub fn new(
        lines: &[Line],
        selection: Selection,
        [before, typed, after]: [&str; 3],
    ) -> Composed {
        let typed = [before, typed, after].concat().replace('\n', " ");
        let (from, to) = selection.ends();
        let (first, last) = (&lines[from.line], &lines[to.line]);
        let head = first.words().map_or("", |w| &w.text[..from.at]);
        let mut tail = last.words().map_or("", |w| &w.text[to.at..]);
        let mut rest = None;
        // Which line is left when the selection goes, as `Editor` has it.
        let (line, mark, owner) = match (first.words(), last.words()) {
            (Some(first), Some(last)) => {
                let last_stays = from.at == 0 && (to.at == 0 || !tail.is_empty());
                if from.line < to.line && last_stays {
                    (from.line, last.mark, to.line)
                } else {
                    (from.line, first.mark, from.line)
                }
            }
            (Some(words), None) if from.at > 0 => (from.line, words.mark, from.line),
            (None, Some(words)) if !tail.is_empty() => {
                if from.at == 0 {
                    (to.line, words.mark, to.line)
                } else {
                    // Beside a picture is a line of its own.
                    rest = Some((to.line, words.mark, std::mem::take(&mut tail).to_owned()));
                    (from.line, Mark::BODY, from.line)
                }
            }
            _ => (from.line, Mark::BODY, from.line),
        };
        let picture =
            |line: usize, stays: bool| (stays && lines[line].picture().is_some()).then_some(line);
        let alone = from == to;
        Composed {
            over: from.line..to.line + 1,
            line,
            text: [head, &typed, tail].concat(),
            at: head.len() + before.len(),
            mark,
            owner,
            kept: [
                picture(from.line, alone || from.at == 1),
                picture(to.line, alone || to.at == 0),
            ],
            before: alone && from.at == 0,
            rest,
        }
    }

    /// The words of line `i`, one of those it goes over.
    fn words(&self, i: usize) -> Option<(Mark, &str)> {
        let rest = self.rest.as_ref().filter(|(line, ..)| *line == i);
        match rest {
            _ if self.line == i => Some((self.mark, &self.text)),
            rest => rest.map(|(_, mark, text)| (*mark, &**text)),
        }
    }
}

/// A line as it is drawn.
#[derive(Clone, Copy, PartialEq)]
struct Drawn<'a> {
    id: LineId,
    words: Option<(Mark, &'a str)>,
    picture: Option<Picture>,
    /// The copy of the picture is.
    missing: bool,
    before: bool,
}

impl<'a> Drawn<'a> {
    fn of(
        lines: &'a [Line],
        composed: Option<&'a Composed>,
        missing: &dyn Fn(&Picture) -> bool,
        i: usize,
    ) -> Drawn<'a> {
        let line = &lines[i];
        let own = Drawn {
            id: line.id,
            words: line.words().map(|w| (w.mark, &*w.text)),
            picture: line.picture().copied(),
            missing: line.picture().is_some_and(missing),
            before: false,
        };
        match composed.filter(|c| c.over.contains(&i)) {
            Some(c) => Drawn {
                words: c.words(i),
                picture: own.picture.filter(|_| c.kept.contains(&Some(i))),
                before: c.before,
                ..own
            },
            None => own,
        }
    }
}

/// One line, laid out. Its rows are those of its words and one for its picture; it has both only while an input method
/// composes beside a picture, and neither where an input method composes over it.
pub(super) struct Set {
    id: LineId,
    words: Option<(Mark, String)>,
    picture: Option<(Picture, Size<Pixels>)>,
    missing: bool,
    before: bool,
    rows: Vec<Range<usize>>,
    row: Pixels,
    above: Pixels,
    /// Free space between the words and the picture below them.
    between: Pixels,
    indent: Pixels,
}

impl Set {
    fn new(drawn: Drawn<'_>, spec: &Spec, text_system: &Arc<TextSystem>) -> Set {
        let look = spec.look(drawn.words.map_or(Style::Body, |(mark, _)| mark.style));
        let rows = drawn.words.map_or_else(Vec::new, |(_, text)| {
            rows(text, &look, spec.width - look.indent, text_system)
        });
        // Two pictures do not touch. The space goes with the picture, also when words are composed above it.
        let gap = (spec.size * 0.5).round();
        let below_words = drawn.picture.is_some() && drawn.before && drawn.words.is_some();
        Set {
            id: drawn.id,
            words: drawn.words.map(|(mark, text)| (mark, text.to_owned())),
            picture: drawn.picture.map(|p| (p, spec.fit(&p, drawn.missing))),
            missing: drawn.missing,
            before: drawn.before,
            rows,
            row: look.row,
            above: if drawn.picture.is_some() && !below_words {
                gap
            } else {
                look.above
            },
            between: if below_words { gap } else { px(0.0) },
            indent: look.indent,
        }
    }

    fn drawn(&self) -> Drawn<'_> {
        Drawn {
            id: self.id,
            words: self.words.as_ref().map(|(mark, text)| (*mark, &**text)),
            picture: self.picture.map(|(p, _)| p),
            missing: self.missing,
            before: self.before,
        }
    }

    pub fn mark(&self) -> Option<Mark> {
        self.words.as_ref().map(|(mark, _)| *mark)
    }

    pub fn indent(&self) -> Pixels {
        self.indent
    }

    pub fn row_count(&self) -> usize {
        self.rows.len() + usize::from(self.picture.is_some())
    }

    /// The row the picture is, when there is one.
    fn picture_row(&self) -> Option<usize> {
        self.picture?;
        Some(if self.before { self.rows.len() } else { 0 })
    }

    pub fn what(&self, row: usize) -> Row<'_> {
        match (self.picture_row(), &self.picture) {
            (Some(at), Some((picture, size))) if at == row => Row::Picture(*picture, *size),
            (at, _) => {
                let index = row - usize::from(at.is_some_and(|at| at < row));
                let range = self.rows[index].clone();
                Row::Words {
                    text: &self.words.as_ref().map_or("", |(_, text)| text)[range.clone()],
                    range,
                    wrapped: index + 1 < self.rows.len(),
                }
            }
        }
    }

    /// How far down in the line a row begins, the free space above the line not counted, and how high it is.
    fn extent(&self, row: usize) -> (Pixels, Pixels) {
        match (self.picture_row(), &self.picture) {
            (Some(at), Some((_, size))) if at == row => {
                (self.row * at as f32 + self.between, size.height)
            }
            (Some(at), Some((_, size))) if at < row => {
                (size.height + self.row * (row - 1) as f32, self.row)
            }
            _ => (self.row * row as f32, self.row),
        }
    }

    fn height(&self) -> Pixels {
        let picture = self.picture.map_or(px(0.0), |(_, size)| size.height);
        self.row * self.rows.len() as f32 + self.between + picture
    }

    /// The row at `y`, which counts from where the first row begins.
    fn row_at(&self, y: f64) -> usize {
        let last = self.row_count().saturating_sub(1);
        let guess = match self.picture_row() {
            // There are at most a few rows beside a picture.
            Some(_) => (0..=last)
                .take_while(|r| f64::from(f32::from(self.extent(*r).0)) <= y)
                .count()
                .saturating_sub(1),
            None => (y.max(0.0) / f64::from(f32::from(self.row))) as usize,
        };
        guess.min(last)
    }

    /// The row of a place in the words, or the picture's. `row_end`: the place is the end of a wrapped row, not the beginning of
    /// the next one.
    pub fn row_of(&self, at: usize, row_end: bool) -> usize {
        if self.rows.is_empty() {
            return 0;
        }
        let mut row = self
            .rows
            .partition_point(|r| r.start <= at)
            .saturating_sub(1);
        if row_end && row > 0 && self.rows[row].start == at {
            row -= 1;
        }
        row + usize::from(self.picture.is_some() && !self.before)
    }
}

/// What a row holds.
pub(super) enum Row<'a> {
    Words {
        /// Where in the line it is.
        range: Range<usize>,
        text: &'a str,
        /// The line goes on in the next row.
        wrapped: bool,
    },
    Picture(Picture, Size<Pixels>),
}

/// Where the rows of a text begin and end; an empty text has an empty row.
fn rows(
    text: &str,
    look: &Look,
    width: Pixels,
    text_system: &Arc<TextSystem>,
) -> Vec<Range<usize>> {
    let drawn = drawable(text);
    let mut wrapper = text_system.line_wrapper(look.font.clone(), look.size);
    let fragments = [LineFragment::text(&drawn)];
    let mut start = 0;
    let mut rows = Vec::new();
    for cut in wrapper.wrap_line(&fragments, width.max(look.size), IndentAdjustment::NoIndent) {
        rows.push(start..cut.ix);
        start = cut.ix;
    }
    rows.push(start..text.len());
    rows
}

/// A row of a line, by their numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct At {
    pub line: usize,
    pub row: usize,
}

#[derive(Default)]
pub(super) struct Layout {
    spec: Option<Spec>,
    sets: Vec<Set>,
    /// Where each line begins, and after them where the note ends. A note may be too high for `f32` to tell its rows apart.
    tops: Vec<f64>,
    /// The first line that is drawn: an input method may compose over the ones before it.
    first: usize,
}

impl Layout {
    /// Forgets the lines, but not what they are laid out for: a key may come before the next frame.
    pub fn clear(&mut self) {
        self.sets.clear();
        self.tops.clear();
        self.first = 0;
    }

    pub fn is_empty(&self) -> bool {
        self.sets.is_empty()
    }

    pub fn spec(&self) -> Option<&Spec> {
        self.spec.as_ref()
    }

    /// Lays out what is not laid out yet.
    pub fn sync(
        &mut self,
        spec: &Spec,
        lines: &[Line],
        composed: Option<&Composed>,
        missing: &dyn Fn(&Picture) -> bool,
        text_system: &Arc<TextSystem>,
    ) {
        if self.spec.as_ref() != Some(spec) {
            self.clear();
            self.spec = Some(spec.clone());
        }
        let drawn = |i: usize| Drawn::of(lines, composed, missing, i);
        let (had, has) = (self.sets.len(), lines.len());
        let most = had.min(has);
        let head = (0..most)
            .take_while(|&i| self.sets[i].drawn() == drawn(i))
            .count();
        if head == had && had == has {
            return;
        }
        let tail = (0..most - head)
            .take_while(|k| self.sets[had - 1 - k].drawn() == drawn(has - 1 - k))
            .count();
        let new: Vec<Set> = (head..has - tail)
            .map(|i| Set::new(drawn(i), spec, text_system))
            .collect();
        self.sets.splice(head..had - tail, new);
        let drawn = |set: &Set| set.row_count() > 0;
        self.first = self.sets.iter().position(drawn).unwrap_or(0);
        self.tops.clear();
        let mut top = 0.0;
        for i in 0..has {
            self.tops.push(top);
            top += self.space(i);
        }
        self.tops.push(top);
    }

    fn above(&self, line: usize) -> f64 {
        if line <= self.first || self.sets[line].row_count() == 0 {
            return 0.0;
        }
        f64::from(f32::from(self.sets[line].above))
    }

    /// The height of a line with the free space above it.
    fn space(&self, line: usize) -> f64 {
        self.above(line) + f64::from(f32::from(self.sets[line].height()))
    }

    pub fn height(&self) -> f64 {
        self.tops.last().copied().unwrap_or(0.0)
    }

    pub fn line(&self, line: usize) -> Option<&Set> {
        self.sets.get(line)
    }

    pub fn end_of(&self, line: usize) -> At {
        let rows = self.sets.get(line).map_or(0, Set::row_count);
        At {
            line,
            row: rows.saturating_sub(1),
        }
    }

    pub fn up(&self, at: At) -> Option<At> {
        match at.row.checked_sub(1) {
            Some(row) => Some(At { row, ..at }),
            None => Some(self.end_of(at.line.checked_sub(1)?)),
        }
    }

    pub fn down(&self, at: At) -> Option<At> {
        if at < self.end_of(at.line) {
            return Some(At {
                row: at.row + 1,
                ..at
            });
        }
        (at.line + 1 < self.sets.len()).then_some(At {
            line: at.line + 1,
            row: 0,
        })
    }

    /// Where a row begins and how high it is.
    pub fn extent(&self, at: At) -> (f64, f64) {
        let Some(set) = self.sets.get(at.line) else {
            return (0.0, 0.0);
        };
        let (top, height) = set.extent(at.row);
        (
            self.tops[at.line] + self.above(at.line) + f64::from(f32::from(top)),
            f64::from(f32::from(height)),
        )
    }

    /// The row at the height `y`: the first or the last one when it is outside the note.
    pub fn at(&self, y: f64) -> At {
        let lines = &self.tops[..self.sets.len()];
        let line = lines.partition_point(|top| *top <= y).saturating_sub(1);
        let within = y - lines.get(line).map_or(0.0, |top| *top);
        let row = self
            .sets
            .get(line)
            .map_or(0, |set| set.row_at(within - self.above(line)));
        At { line, row }
    }

    /// A row's words with these pieces, or in one when only their places are asked for.
    pub fn shape(&self, at: At, runs: Option<Vec<TextRun>>, window: &Window) -> Option<ShapedLine> {
        let (spec, set) = (self.spec.as_ref()?, self.sets.get(at.line)?);
        let Row::Words { text, .. } = set.what(at.row) else {
            return None;
        };
        let look = spec.look(set.mark()?.style);
        let runs = runs.unwrap_or_else(|| {
            vec![TextRun {
                len: text.len(),
                font: look.font,
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            }]
        });
        let text = drawable(text).into_owned().into();
        Some(
            window
                .text_system()
                .shape_line(text, look.size, &runs, None),
        )
    }

    /// How far across a place in a row is.
    pub fn x_of(&self, at: At, place: usize, window: &Window) -> Pixels {
        let Some(set) = self.sets.get(at.line).filter(|s| at.row < s.row_count()) else {
            return px(0.0);
        };
        match set.what(at.row) {
            Row::Picture(_, size) => size.width * place.min(1) as f32,
            Row::Words { range, .. } => {
                let within = place.clamp(range.start, range.end) - range.start;
                let x = self
                    .shape(at, None, window)
                    .map_or(px(0.0), |s| s.x_for_index(within));
                set.indent + x
            }
        }
    }

    /// The last place there is, as the note is drawn, and its row.
    pub fn end(&self) -> (At, Pos) {
        let drawn = |line: &usize| self.sets[*line].row_count() > 0;
        let line = (0..self.sets.len()).rev().find(drawn).unwrap_or(0);
        let at = self.end_of(line);
        let place = match self.what(at) {
            Some(Row::Words { range, .. }) => range.end,
            Some(Row::Picture(..)) => 1,
            None => 0,
        };
        (at, Pos::new(line, place))
    }

    /// What a row holds, if it is drawn.
    pub fn what(&self, at: At) -> Option<Row<'_>> {
        let set = self.sets.get(at.line).filter(|s| at.row < s.row_count())?;
        Some(set.what(at.row))
    }

    /// The place before the character that is drawn at `x`. Beside the words it is the last one that is no blank.
    pub fn under(&self, at: At, x: Pixels, window: &Window) -> Pos {
        let words = self
            .sets
            .get(at.line)
            .filter(|s| at.row < s.row_count())
            .map(|s| (s.indent, s.what(at.row)));
        let Some((indent, Row::Words { range, text, .. })) = words else {
            return self.nearest(at, x, window).0;
        };
        let within = self
            .shape(at, None, window)
            .and_then(|s| s.index_for_x(x - indent))
            .filter(|within| *within < text.len())
            .unwrap_or_else(|| before(text, text.trim_end().len()));
        Pos::new(at.line, range.start + whole(text, within))
    }

    /// The place in a row nearest to `x`, and whether it is the end of a wrapped one.
    pub fn nearest(&self, at: At, x: Pixels, window: &Window) -> (Pos, bool) {
        let Some(set) = self.sets.get(at.line).filter(|s| at.row < s.row_count()) else {
            return (Pos::new(at.line, 0), false);
        };
        match set.what(at.row) {
            Row::Picture(_, size) => (Pos::new(at.line, usize::from(x > size.width / 2.0)), false),
            Row::Words {
                range,
                text,
                wrapped,
            } => {
                // Not `closest_index_for_x`: it takes the whole last character for the place after it.
                let x = x - set.indent;
                let within = self.shape(at, None, window).map_or(0, |shaped| {
                    let Some(start) = shaped.index_for_x(x) else {
                        return text.len();
                    };
                    let start = whole(text, start.min(text.len()));
                    let end = after(text, start);
                    let middle = (shaped.x_for_index(start) + shaped.x_for_index(end)) / 2.0;
                    if x < middle {
                        start
                    } else {
                        end
                    }
                });
                let place = range.start + within;
                (Pos::new(at.line, place), wrapped && place == range.end)
            }
        }
    }
}
