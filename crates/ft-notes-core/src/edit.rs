//! Editing one note: typing, lists, styles, moving lines, pictures, undo and redo (specs 2.2 and 2.3).
//!
//! The text an input method has not committed yet never comes here: the window draws it over the note and calls
//! [`Editor::type_text`] with what was committed. So a half-written word is not saved, is no undo step and turns
//! nothing into a list (REQ-1114).
//!
//! An undo step keeps only what it changed, not the note, so every step can be kept while the window is open
//! (REQ-1113).

use std::cmp::Reverse;
use std::collections::HashMap;
use std::ops::Range;

use crate::fragment::{Fragment, Piece};
use crate::note::{Body, Line, LineId, Mark, Picture, Style, Words, TEXT_LIMIT};

/// A place for the caret: a line, and a byte offset into its text. For a picture, see [`Line::end`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub line: usize,
    pub at: usize,
}

impl Pos {
    pub const fn new(line: usize, at: usize) -> Pos {
        Pos { line, at }
    }
}

/// What is selected: from where the selection began to the caret, in either order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Pos,
    pub caret: Pos,
}

impl Selection {
    pub const fn new(anchor: Pos, caret: Pos) -> Selection {
        Selection { anchor, caret }
    }

    pub const fn at(caret: Pos) -> Selection {
        Selection {
            anchor: caret,
            caret,
        }
    }

    pub fn is_empty(self) -> bool {
        self.anchor == self.caret
    }

    /// The same places after `count` lines were put in at `at`.
    pub fn with_lines_added(self, at: usize, count: usize) -> Selection {
        let moved = |p: Pos| Pos::new(p.line + if p.line >= at { count } else { 0 }, p.at);
        Selection::new(moved(self.anchor), moved(self.caret))
    }

    /// The two ends, the earlier one first.
    pub fn ends(self) -> (Pos, Pos) {
        (self.anchor.min(self.caret), self.anchor.max(self.caret))
    }
}

/// Where pictures are to go: after a line. Reading them takes a moment, and the note may change meanwhile, so the line is
/// named by its id, and when it was named is kept with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    line: LineId,
    /// The line is the last of a row of pictures: this goes on with the row.
    row: Option<u64>,
    /// [`Editor::revision`] then.
    revision: u64,
    /// `Editor::acts` then. The caret goes to after the pictures if the user has done nothing since.
    acts: Option<u64>,
}

/// What is known of a line that [`Editor::insert_pictures`] made. Pictures that go behind one another are a row, and
/// they stay together in the order they were asked for.
#[derive(Clone)]
struct Arrived {
    /// The line of their spot, and the revision it was taken in.
    asked: LineId,
    then: u64,
    /// The same, or what they were put after when that was gone.
    line: LineId,
    /// What was above it then: it is what is left when this one is gone.
    above: LineId,
    /// The revisions with which it came, went, came back and so on.
    turns: Vec<u64>,
    /// The revision that began their row.
    row: u64,
}

impl Arrived {
    /// It was not in the note in that revision, and has come since.
    fn since(&self, revision: u64) -> bool {
        let turns = self.turns.partition_point(|turn| *turn <= revision);
        turns % 2 == 0 && turns < self.turns.len()
    }
}

impl Spot {
    /// The same line, and the caret stays where it is.
    pub fn without_caret(self) -> Spot {
        Spot { acts: None, ..self }
    }
}

/// REQ-1115: the edit would take the note past [`TEXT_LIMIT`]. Nothing was changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooLong;

/// One change to the lines, with what it takes to turn it back.
enum Change {
    Text {
        line: usize,
        at: usize,
        removed: String,
        inserted: String,
    },
    Mark {
        line: usize,
        from: Mark,
        to: Mark,
    },
    Lines {
        at: usize,
        removed: Vec<Line>,
        inserted: Vec<Line>,
    },
    /// The line at `from` now stands at `to`.
    Move {
        from: usize,
        to: usize,
    },
}

/// Edits that grow the step before them instead of making their own, as long as the caret was not moved between.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Run {
    Typing,
    Back,
    Forward,
}

struct Step {
    changes: Vec<Change>,
    before: Selection,
    after: Selection,
    run: Option<Run>,
}

/// Where new line ids come from: 16 random bytes for each call.
pub type NewId = Box<dyn FnMut() -> [u8; 16]>;

/// A note being edited. It always has at least one line.
pub struct Editor {
    lines: Vec<Line>,
    selection: Selection,
    /// Bytes of text, as [`TEXT_LIMIT`] counts them.
    size: usize,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The last step may still grow: the caret has not been moved since.
    open: bool,
    written: bool,
    revision: u64,
    /// How often the user has changed the note or what is selected. Pictures that come in are not counted.
    acts: u64,
    arrived: HashMap<LineId, Arrived>,
    new_id: NewId,
}

impl Editor {
    /// A new, blank note.
    pub fn blank(mut new_id: NewId) -> Editor {
        let line = Line::new(LineId(new_id()), Mark::BODY, "");
        Editor {
            written: false,
            ..Editor::open(vec![line], new_id)
        }
    }

    /// A note that was kept.
    pub fn open(mut lines: Vec<Line>, mut new_id: NewId) -> Editor {
        if lines.is_empty() {
            lines.push(Line::new(LineId(new_id()), Mark::BODY, ""));
        }
        Editor {
            size: lines.iter().map(Line::text_len).sum::<usize>() + lines.len() - 1,
            lines,
            selection: Selection::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            open: false,
            written: true,
            revision: 0,
            acts: 0,
            arrived: HashMap::new(),
            new_id,
        }
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    pub fn into_lines(self) -> Vec<Line> {
        self.lines
    }

    /// Another number after every change of the lines, undo and redo included.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn size(&self) -> usize {
        self.size
    }

    /// REQ-1106: false for a new note that never held a character or a picture. Such a note is not kept.
    pub fn written(&self) -> bool {
        self.written
    }

    pub fn selection(&self) -> Selection {
        self.selection
    }

    /// Moves the caret, or selects. A place that does not exist becomes the nearest one before it.
    pub fn select(&mut self, selection: Selection) {
        let selection = Selection::new(self.clamp(selection.anchor), self.clamp(selection.caret));
        self.acts += u64::from(selection != self.selection);
        self.selection = selection;
        self.open = false;
    }

    pub fn select_all(&mut self) {
        self.select(Selection::new(Pos::default(), self.last()));
    }

    /// Every picture the note, its undo steps and its redo steps use (REQ-1123). The same one may come twice.
    pub fn pictures(&self) -> impl Iterator<Item = &Picture> {
        let steps = self.undo.iter().chain(&self.redo).flat_map(|s| &s.changes);
        let in_steps = steps.flat_map(|change| match change {
            Change::Lines {
                removed, inserted, ..
            } => removed.iter().chain(inserted),
            _ => [].iter().chain(&[]),
        });
        self.lines.iter().chain(in_steps).filter_map(Line::picture)
    }

    // ---- Text ----

    /// Puts typed text at the caret, in place of the selection. `# `, `- ` and `[] ` typed at the beginning of a line
    /// make it a heading, an item or a to-do, as a step of its own (REQ-1109).
    pub fn type_text(&mut self, text: &str) -> Result<(), TooLong> {
        if text.contains(['\r', '\n']) {
            return self.paste(Fragment::from_text(text));
        }
        if text.is_empty() {
            return Ok(());
        }
        if text.len() > TEXT_LIMIT {
            return Err(TooLong);
        }
        self.step(Some(Run::Typing), |e, out| {
            e.cut_selection(out);
            e.put(
                out,
                vec![Piece::Words {
                    mark: None,
                    text: text.to_owned(),
                }],
            );
        })?;
        self.written = true;
        if text.ends_with(' ') {
            self.format_typed();
        }
        Ok(())
    }

    fn format_typed(&mut self) {
        let Pos { line, at } = self.selection.caret;
        let Some(words) = self.lines[line].words() else {
            return;
        };
        let style = match &words.text[..at] {
            "# " => Style::Heading,
            "- " => Style::Item,
            "[] " => Style::Todo,
            _ => return,
        };
        // In a line that is one already, the characters are what the user wants to write.
        if style == words.mark.style {
            return;
        }
        self.shrink(None, |e, out| {
            e.change_text(out, line, 0, at, "");
            e.change_mark(out, line, Mark::new(style));
            e.selection = Selection::at(Pos::new(line, 0));
        });
    }

    /// Enter (REQ-1110).
    pub fn enter(&mut self) -> Result<(), TooLong> {
        let selected = !self.selection.is_empty();
        self.step(None, |e, out| {
            e.cut_selection(out);
            let Pos { line, at } = e.selection.caret;
            let Some(words) = e.lines[line].words() else {
                // Beside a picture: an empty line there.
                let new = e.new_line(Mark::BODY, "");
                e.change_lines(out, line + at, line + at, vec![new]);
                e.selection = Selection::at(Pos::new(line + at, 0));
                return;
            };
            let style = words.mark.style;
            let next = Mark::new(style.continued());
            let end = words.text.len();
            if end == 0 && !selected && matches!(style, Style::Item | Style::Todo) {
                e.change_mark(out, line, Mark::BODY);
                return;
            }
            if at == 0 && end > 0 {
                // The new line goes above, so the words keep their line and its id.
                let new = e.new_line(next, "");
                e.change_lines(out, line, line, vec![new]);
            } else {
                let tail = words.text[at..].to_owned();
                let mark = if tail.is_empty() {
                    next
                } else {
                    Mark::new(style)
                };
                e.change_text(out, line, at, end, "");
                let new = e.new_line(mark, tail);
                e.change_lines(out, line + 1, line + 1, vec![new]);
            }
            e.selection = Selection::at(Pos::new(line + 1, 0));
        })
    }

    /// Backspace. `start` is where the character before the caret begins: what counts as one character is the window's
    /// to say. It is not used when something is selected, or when the caret is at the beginning of a line.
    pub fn backspace(&mut self, start: usize) {
        let caret = self.selection.caret;
        let Pos { line, at } = caret;
        if !self.selection.is_empty() {
            return self.delete_selection();
        }
        if at > 0 {
            let start = if self.lines[line].picture().is_some() {
                0
            } else {
                start.min(at)
            };
            return self.delete(Some(Run::Back), self.clamp(Pos::new(line, start)), caret);
        }
        if self.lines[line]
            .words()
            .is_some_and(|w| w.mark.style != Style::Body)
        {
            return self.shrink(None, |e, out| e.change_mark(out, line, Mark::BODY));
        }
        if line > 0 {
            self.join(
                line - 1,
                caret,
                Pos::new(line - 1, self.lines[line - 1].end()),
            );
        }
    }

    /// Delete. `end` is where the character after the caret ends; see [`Editor::backspace`].
    pub fn delete_forward(&mut self, end: usize) {
        let caret = self.selection.caret;
        let Pos { line, at } = caret;
        if !self.selection.is_empty() {
            return self.delete_selection();
        }
        if at < self.lines[line].end() {
            let end = if self.lines[line].picture().is_some() {
                1
            } else {
                end.max(at)
            };
            return self.delete(Some(Run::Forward), caret, self.clamp(Pos::new(line, end)));
        }
        if line + 1 < self.lines.len() {
            self.join(line, caret, Pos::new(line + 1, 0));
        }
    }

    /// Takes out the break after line `upper`, with the caret on one side of it and `other` on the other side. A
    /// picture cannot be joined to words: an empty line beside it goes, and otherwise the caret goes across, to the
    /// words or onto the picture, which the next press deletes.
    fn join(&mut self, upper: usize, caret: Pos, other: Pos) {
        let empty = |i: usize| self.lines[i].words().is_some_and(|w| w.text.is_empty());
        let words = self.lines[upper].words().is_some() && self.lines[upper + 1].words().is_some();
        if words || empty(upper) || empty(upper + 1) {
            self.delete(None, caret.min(other), caret.max(other));
        } else if self.lines[other.line].picture().is_some() {
            self.select(Selection::new(
                Pos::new(other.line, 0),
                Pos::new(other.line, 1),
            ));
        } else {
            self.select(Selection::at(other));
        }
    }

    pub fn delete_selection(&mut self) {
        let (from, to) = self.selection.ends();
        self.delete(None, from, to);
    }

    /// What is selected (REQ-1113). A cut is this and then [`Editor::delete_selection`].
    pub fn copy(&self) -> Fragment {
        let (from, to) = self.selection.ends();
        if from == to {
            return Fragment::default();
        }
        let many = from.line < to.line;
        let pieces = (from.line..=to.line).filter_map(|i| {
            let line = &self.lines[i];
            let start = if i == from.line { from.at } else { 0 };
            let end = if i == to.line { to.at } else { line.end() };
            match &line.body {
                Body::Picture(picture) => (start < end).then_some(Piece::Picture(*picture)),
                Body::Words(w) => {
                    let rest = many && i == to.line && end == 0;
                    let whole = start == 0 && (many || end == line.end()) && !rest;
                    Some(Piece::Words {
                        mark: whole.then_some(w.mark),
                        text: w.text[start..end].to_owned(),
                    })
                }
            }
        });
        Fragment {
            pieces: pieces.collect(),
        }
    }

    /// The picture that is selected, when nothing else is.
    pub fn selected_picture(&self) -> Option<Picture> {
        let (from, to) = self.selection.ends();
        let picture = self.lines[from.line].picture().copied();
        picture.filter(|_| from.line == to.line && from.at < to.at)
    }

    /// Puts a fragment in place of the selection. Every line it adds is a new one, with a new id.
    pub fn paste(&mut self, fragment: Fragment) -> Result<(), TooLong> {
        if fragment.is_empty() {
            return Ok(());
        }
        if fragment.size() > TEXT_LIMIT {
            return Err(TooLong);
        }
        let content =
            fragment.pictures().next().is_some() || fragment.size() > fragment.pieces.len() - 1;
        self.step(None, |e, out| {
            e.cut_selection(out);
            e.put(out, fragment.pieces);
        })?;
        self.written |= content;
        Ok(())
    }

    /// After the caret's line (REQ-1116).
    pub fn spot(&self) -> Spot {
        self.spot_after(self.selection.caret.line)
    }

    /// After a line, or after the last one when there are not so many.
    pub fn spot_after(&self, line: usize) -> Spot {
        let line = line.min(self.lines.len() - 1);
        let id = self.lines[line].id;
        let below = &self.lines[line + 1..];
        let row = self.arrived.get(&id).map(|a| a.row);
        let row = row.filter(|row| {
            let arrived = |line: &Line| self.arrived.get(&line.id).map(|a| a.row);
            !below.iter().any(|line| arrived(line) == Some(*row))
        });
        Spot {
            line: id,
            row,
            revision: self.revision,
            acts: Some(self.acts),
        }
    }

    /// REQ-1116: each picture on a line of its own, together after the line of `spot`. When that line is gone, after
    /// what is left of its row, the line that the row was put after, or the caret's. What is selected stays. The answer is
    /// where the new lines are.
    ///
    /// When the user has done something since the spot was taken, the caret and what is selected stay with their
    /// lines, and the pictures do not get between the selected ones. Pictures that were asked for earlier come in earlier:
    /// these go behind the ones that have come to the same place since, wherever those are now.
    pub fn insert_pictures(
        &mut self,
        spot: Spot,
        pictures: Vec<Picture>,
    ) -> Result<Range<usize>, TooLong> {
        let line_of = |id| self.lines.iter().position(|l| l.id == id);
        let arrived = |line: &Line| self.arrived.get(&line.id);
        let since = |a: &Arrived| a.since(spot.revision);
        let home = line_of(spot.line);
        // Or asked for after a picture that was there, and is gone.
        let asked_there = |a: &Arrived| {
            let gone = |id: &LineId| line_of(*id).is_none().then(|| self.arrived.get(id));
            let next = |id: &LineId| gone(id).flatten().map(|a| a.asked);
            let mut asked = std::iter::successors(Some(a.asked), next);
            a.line == spot.line || asked.any(|id| id == spot.line)
        };
        // Up to the first of the row that the user saw below the line: what went behind that is not at the line.
        let edge = |row: u64| {
            let from = home.map_or(0, |line| line + 1);
            let seen = |l| arrived(l).is_some_and(|a| a.row == row && !since(a));
            let there = self.lines[from..].iter().position(seen);
            there.map_or(self.lines.len(), |there| from + there)
        };
        let at_line = |id: LineId, a: &Arrived| {
            let line = line_of(id).unwrap_or(self.lines.len());
            asked_there(a) && line <= edge(a.row)
        };
        // Also when they are gone: the row that they began goes on.
        let row = spot.row.or_else(|| {
            let new = self.arrived.iter().filter(|(_, a)| since(a));
            let there = new.filter(|(id, a)| at_line(**id, a));
            // The last ones asked for before these are the ones to go behind, if there are several rows.
            let nearest = there.max_by_key(|(_, a)| (a.then, Reverse(a.turns[0])));
            nearest.map(|(_, a)| a.row)
        });
        let last = |which: &dyn Fn(&Arrived) -> bool| {
            let is = |l: &Line| arrived(l).is_some_and(|a| Some(a.row) == row && which(a));
            let edge = match (spot.row, row) {
                (None, Some(row)) => edge(row),
                _ => self.lines.len(),
            };
            self.lines[..edge].iter().rposition(is)
        };
        let left = |next: fn(&Arrived) -> LineId| {
            let next = |id: &LineId| self.arrived.get(id).map(next);
            std::iter::successors(Some(spot.line), next).find_map(line_of)
        };
        // What these are put after, apart from others that came before them.
        let place = home.or_else(|| spot.row.and(last(&|_| true)));
        let place = place.or_else(|| left(|a| a.above));
        let place = place.or_else(|| last(&|_| true));
        let place = place.or_else(|| left(|a| a.line));
        let place = place.unwrap_or(self.selection.caret.line);
        let line = self.lines[place].id;
        // Some of the row may have come back above that.
        let mut at = last(&since).map_or(place, |line| line.max(place)) + 1;
        let count = pictures.len();
        if count == 0 {
            return Ok(at..at);
        }
        let acts = self.acts;
        let follows = spot.acts == Some(acts);
        let after_those = |at: usize| {
            let there = self.lines[at..].iter();
            let new = |l: &&Line| arrived(l).is_some_and(since);
            at + there.take_while(new).count()
        };
        at = after_those(at);
        let (from, to) = self.selection.ends();
        if !follows && from.line < at && at <= to.line {
            at = after_those(to.line + 1);
        }
        self.step(None, |e, out| {
            let new = pictures.into_iter().map(|p| e.new_picture(p)).collect();
            e.change_lines(out, at, at, new);
            e.selection = if follows {
                Selection::at(Pos::new(at + count - 1, 1))
            } else {
                e.selection.with_lines_added(at, count)
            };
        })?;
        self.written = true;
        for new in at..at + count {
            let arrived = Arrived {
                asked: spot.line,
                then: spot.revision,
                line,
                above: self.lines[new - 1].id,
                turns: vec![self.revision],
                row: row.unwrap_or(self.revision),
            };
            self.arrived.insert(self.lines[new].id, arrived);
        }
        self.acts = acts;
        Ok(at..at + count)
    }

    // ---- Lines ----

    /// The selected lines, or the caret's. A selection that ends at the very beginning of a line leaves that line out.
    pub fn selected_lines(&self) -> Range<usize> {
        let (from, to) = self.selection.ends();
        let end = if to.at == 0 && from.line < to.line {
            to.line
        } else {
            to.line + 1
        };
        from.line..end
    }

    /// REQ-1109: gives the selected lines a style, or makes them body text again when they all have it. Pictures stay
    /// as they are.
    pub fn switch_style(&mut self, style: Style) {
        let marks: Vec<(usize, Mark)> = self.selected_marks().collect();
        let all = marks.iter().all(|(_, m)| m.style == style);
        let to = if all { Style::Body } else { style };
        self.shrink(None, |e, out| {
            for (line, mark) in marks {
                if mark.style != to {
                    e.change_mark(out, line, Mark::new(to));
                }
            }
        });
    }

    /// REQ-1111: ticks a to-do, or unticks it. The caret stays.
    pub fn tick(&mut self, line: usize) {
        let mark = self.lines.get(line).and_then(Line::words).map(|w| w.mark);
        if let Some(Mark {
            style: Style::Todo,
            done,
        }) = mark
        {
            self.shrink(None, |e, out| {
                e.change_mark(
                    out,
                    line,
                    Mark {
                        style: Style::Todo,
                        done: !done,
                    },
                )
            });
        }
    }

    /// REQ-1111 by keyboard: ticks the selected to-dos, or unticks them when all are ticked.
    pub fn tick_selected(&mut self) {
        let todos: Vec<(usize, Mark)> = self
            .selected_marks()
            .filter(|(_, m)| m.style == Style::Todo)
            .collect();
        let done = todos.iter().any(|(_, m)| !m.done);
        self.shrink(None, |e, out| {
            for (line, mark) in todos {
                if mark.done != done {
                    e.change_mark(
                        out,
                        line,
                        Mark {
                            style: Style::Todo,
                            done,
                        },
                    );
                }
            }
        });
    }

    fn selected_marks(&self) -> impl Iterator<Item = (usize, Mark)> + '_ {
        self.selected_lines()
            .filter_map(|i| Some((i, self.lines[i].words()?.mark)))
    }

    /// REQ-1112: the selected lines change places with the line above them.
    pub fn move_up(&mut self) {
        let lines = self.selected_lines();
        if lines.start > 0 {
            self.move_line(lines.start - 1, lines.end - 1, |line| line - 1);
        }
    }

    /// REQ-1112: the selected lines change places with the line below them.
    pub fn move_down(&mut self) {
        let lines = self.selected_lines();
        if lines.end < self.lines.len() {
            self.move_line(lines.end, lines.start, |line| line + 1);
        }
    }

    fn move_line(&mut self, from: usize, to: usize, follow: impl Fn(usize) -> usize) {
        self.shrink(None, |e, out| {
            e.change(out, Change::Move { from, to });
            let shift = |p: Pos| Pos::new(follow(p.line), p.at);
            let moved = Selection::new(shift(e.selection.anchor), shift(e.selection.caret));
            // The end of a selection that stood at the beginning of the line after the last one may be gone.
            e.selection = Selection::new(e.clamp(moved.anchor), e.clamp(moved.caret));
        });
    }

    // ---- Undo ----

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Turns the last step back. False when there is none.
    pub fn undo(&mut self) -> bool {
        let Some(step) = self.undo.pop() else {
            return false;
        };
        self.revert(&step.changes);
        self.selection = step.before;
        self.redo.push(step);
        self.revision += 1;
        self.acts += 1;
        self.open = false;
        true
    }

    /// Does the last undone step again. False when there is none.
    pub fn redo(&mut self) -> bool {
        let Some(step) = self.redo.pop() else {
            return false;
        };
        for change in &step.changes {
            self.apply(change);
        }
        self.selection = step.after;
        self.undo.push(step);
        self.revision += 1;
        self.acts += 1;
        self.open = false;
        true
    }

    // ---- Steps ----

    /// Runs one edit as one undo step, or as a part of the step before it. An edit that makes the note longer than the
    /// limit is turned back whole; one that makes a note shorter always goes through.
    fn step(
        &mut self,
        run: Option<Run>,
        edit: impl FnOnce(&mut Self, &mut Vec<Change>),
    ) -> Result<(), TooLong> {
        let (before, size) = (self.selection, self.size);
        let mut changes = Vec::new();
        edit(self, &mut changes);
        if self.size > TEXT_LIMIT && self.size > size {
            self.revert(&changes);
            self.selection = before;
            return Err(TooLong);
        }
        self.acts += u64::from(!changes.is_empty() || self.selection != before);
        if changes.is_empty() {
            self.open &= self.selection == before;
            return Ok(());
        }
        self.redo.clear();
        self.revision += 1;
        let after = self.selection;
        let grown = match self.undo.last_mut() {
            Some(last) if self.open && run.is_some() && last.run == run => {
                grow(last, &changes, after)
            }
            _ => false,
        };
        if !grown {
            self.undo.push(Step {
                changes,
                before,
                after,
                run,
            });
        }
        self.open = true;
        Ok(())
    }

    /// [`Editor::step`] for an edit that adds no text, so that it cannot be too long.
    fn shrink(&mut self, run: Option<Run>, edit: impl FnOnce(&mut Self, &mut Vec<Change>)) {
        let done = self.step(run, edit);
        debug_assert!(done.is_ok());
    }

    fn revert(&mut self, changes: &[Change]) {
        for change in changes.iter().rev() {
            match change {
                Change::Text {
                    line,
                    at,
                    removed,
                    inserted,
                } => self.replace_text(*line, *at, inserted.len(), removed),
                Change::Mark { line, from, .. } => self.words_mut(*line).mark = *from,
                Change::Lines {
                    at,
                    removed,
                    inserted,
                } => self.replace_lines(*at, inserted.len(), removed),
                Change::Move { from, to } => {
                    let line = self.lines.remove(*to);
                    self.lines.insert(*from, line);
                }
            }
        }
    }

    fn apply(&mut self, change: &Change) {
        match change {
            Change::Text {
                line,
                at,
                removed,
                inserted,
            } => self.replace_text(*line, *at, removed.len(), inserted),
            Change::Mark { line, to, .. } => self.words_mut(*line).mark = *to,
            Change::Lines {
                at,
                removed,
                inserted,
            } => self.replace_lines(*at, removed.len(), inserted),
            Change::Move { from, to } => {
                let line = self.lines.remove(*from);
                self.lines.insert(*to, line);
            }
        }
    }

    fn replace_text(&mut self, line: usize, at: usize, removed: usize, inserted: &str) {
        self.words_mut(line)
            .text
            .replace_range(at..at + removed, inserted);
        self.size = self.size + inserted.len() - removed;
    }

    fn replace_lines(&mut self, at: usize, removed: usize, inserted: &[Line]) {
        let bytes = |lines: &[Line]| lines.iter().map(|l| l.text_len() + 1).sum::<usize>();
        self.size = self.size + bytes(inserted) - bytes(&self.lines[at..at + removed]);
        let removed = at..at + removed;
        for line in self.lines[removed.clone()].iter().chain(inserted) {
            if let Some(arrived) = self.arrived.get_mut(&line.id) {
                // The edit that this is a part of makes the next revision. It can also put the line back.
                arrived.turns.push(self.revision + 1);
            }
        }
        self.lines.splice(removed, inserted.iter().cloned());
    }

    fn words_mut(&mut self, line: usize) -> &mut Words {
        match &mut self.lines[line].body {
            Body::Words(words) => words,
            Body::Picture(_) => unreachable!("a picture has no words to change"),
        }
    }

    fn change(&mut self, out: &mut Vec<Change>, change: Change) {
        self.apply(&change);
        out.push(change);
    }

    /// Replaces the bytes from `at` to `end` of a line.
    fn change_text(
        &mut self,
        out: &mut Vec<Change>,
        line: usize,
        at: usize,
        end: usize,
        inserted: &str,
    ) {
        let removed = self.words_mut(line).text[at..end].to_owned();
        if !removed.is_empty() || !inserted.is_empty() {
            self.change(
                out,
                Change::Text {
                    line,
                    at,
                    removed,
                    inserted: inserted.to_owned(),
                },
            );
        }
    }

    fn change_mark(&mut self, out: &mut Vec<Change>, line: usize, to: Mark) {
        let from = self.words_mut(line).mark;
        if from != to {
            self.change(out, Change::Mark { line, from, to });
        }
    }

    /// Replaces the lines from `at` to `end`.
    fn change_lines(&mut self, out: &mut Vec<Change>, at: usize, end: usize, inserted: Vec<Line>) {
        let removed = self.lines[at..end].to_vec();
        if !removed.is_empty() || !inserted.is_empty() {
            self.change(
                out,
                Change::Lines {
                    at,
                    removed,
                    inserted,
                },
            );
        }
    }

    // ---- Parts of edits ----

    fn new_line(&mut self, mark: Mark, text: impl Into<String>) -> Line {
        Line::new(LineId((self.new_id)()), mark, text)
    }

    fn new_picture(&mut self, picture: Picture) -> Line {
        Line {
            id: LineId((self.new_id)()),
            body: Body::Picture(picture),
        }
    }

    fn last(&self) -> Pos {
        let line = self.lines.len() - 1;
        Pos::new(line, self.lines[line].end())
    }

    fn clamp(&self, pos: Pos) -> Pos {
        let Some(line) = self.lines.get(pos.line) else {
            return self.last();
        };
        let mut at = pos.at.min(line.end());
        if let Some(words) = line.words() {
            while !words.text.is_char_boundary(at) {
                at -= 1;
            }
        }
        Pos::new(pos.line, at)
    }

    fn delete(&mut self, run: Option<Run>, from: Pos, to: Pos) {
        self.shrink(run, |e, out| e.cut_out(out, from, to, false));
    }

    /// Takes out what is selected, for something that takes its place.
    fn cut_selection(&mut self, out: &mut Vec<Change>) {
        let (from, to) = self.selection.ends();
        self.cut_out(out, from, to, true);
    }

    /// Takes out what is between two places and puts the caret there.
    ///
    /// Two lines of words become one: the first one, or the last one when nothing is left of the first and the last is
    /// not all gone too. So a line that lost nothing keeps its id, its style and its tick. A picture is not joined to anything.
    /// When nothing is left of any line, `replace` leaves an empty one there, so that what is put in its place does not
    /// run into the next line.
    fn cut_out(&mut self, out: &mut Vec<Change>, from: Pos, to: Pos, replace: bool) {
        if from == to {
            self.selection = Selection::at(from);
            return;
        }
        let (first, last) = (&self.lines[from.line], &self.lines[to.line]);
        if from.line == to.line {
            if first.words().is_some() {
                self.change_text(out, from.line, from.at, to.at, "");
                self.selection = Selection::at(from);
            } else {
                self.cut_lines(out, from.line, from.line + 1, replace);
            }
            return;
        }
        if let (Some(head), Some(tail)) = (first.words(), last.words()) {
            let (head_end, tail) = (head.text.len(), tail.text[to.at..].to_owned());
            if from.at == 0 && (to.at == 0 || !tail.is_empty()) {
                self.change_text(out, to.line, 0, to.at, "");
                self.change_lines(out, from.line, to.line, Vec::new());
            } else {
                self.change_text(out, from.line, from.at, head_end, &tail);
                self.change_lines(out, from.line + 1, to.line + 1, Vec::new());
            }
            self.selection = Selection::at(from);
            return;
        }
        // Something is left of the first line when the cut does not begin at its beginning, and of the last one when it
        // does not reach its end. Words to the right of the cut go first: that moves no line.
        let keep_first = from.at > 0;
        let keep_last = to.at < last.end();
        let first_words = first.words().map(|w| w.text.len());
        if keep_last && last.words().is_some() {
            self.change_text(out, to.line, 0, to.at, "");
        }
        if let (true, Some(end)) = (keep_first, first_words) {
            self.change_text(out, from.line, from.at, end, "");
        }
        self.cut_lines(
            out,
            from.line + usize::from(keep_first),
            to.line + usize::from(!keep_last),
            replace && !keep_first && !keep_last,
        );
        if keep_first {
            self.selection = Selection::at(from);
        }
    }

    /// Takes out whole lines, leaving an empty one when `blank` says so or there is no other, and puts the caret
    /// where they were.
    fn cut_lines(&mut self, out: &mut Vec<Change>, at: usize, end: usize, blank: bool) {
        let rest = if blank || (at == 0 && end == self.lines.len()) {
            vec![self.new_line(Mark::BODY, "")]
        } else {
            Vec::new()
        };
        self.change_lines(out, at, end, rest);
        let caret = if at < self.lines.len() {
            Pos::new(at, 0)
        } else {
            self.last()
        };
        self.selection = Selection::at(caret);
    }

    /// Puts pieces at the caret, with nothing selected, and the caret after them.
    fn put(&mut self, out: &mut Vec<Change>, mut pieces: Vec<Piece>) {
        let Pos { line, at } = self.selection.caret;
        let Some(words) = self.lines[line].words() else {
            // Beside a picture: lines of their own.
            let new = self.new_lines(pieces, Mark::BODY);
            self.put_lines(out, line + at, new);
            return;
        };
        let (mark, end) = (words.mark, words.text.len());
        let next = Mark::new(mark.style.continued());
        if at == 0 && end > 0 && (pieces.len() > 1 || matches!(pieces[..], [Piece::Picture(_)])) {
            // Above the words, so that they keep their line and its id. The last piece goes in front of them.
            let front = pieces.pop_if(|p| matches!(p, Piece::Words { .. }));
            let new = self.new_lines(pieces, next);
            let line = line + new.len();
            self.put_lines(out, line - new.len(), new);
            if let Some(Piece::Words { text, .. }) = front {
                self.change_text(out, line, 0, 0, &text);
                self.selection = Selection::at(Pos::new(line, text.len()));
            }
            return;
        }
        let one = pieces.len() == 1;
        let mut pieces = pieces.into_iter().peekable();
        let tail = words.text[at..].to_owned();
        let mut first = line + 1;
        match pieces.next_if(|p| matches!(p, Piece::Words { .. })) {
            Some(Piece::Words { mark: own, text }) => {
                if let (0, Some(own)) = (end, own) {
                    self.change_mark(out, line, own);
                }
                self.change_text(out, line, at, if one { at } else { end }, &text);
                self.selection = Selection::at(Pos::new(line, at + text.len()));
                if one {
                    return;
                }
            }
            // A picture first: it takes the place of an empty line, and otherwise parts the words.
            _ if end == 0 => first = line,
            _ => self.change_text(out, line, at, end, ""),
        }
        let mut new = self.new_lines(pieces, next);
        let caret = Pos::new(first + new.len() - 1, new[new.len() - 1].end());
        if !tail.is_empty() {
            match &mut new.last_mut().expect("there is a piece left").body {
                Body::Words(words) => words.text.push_str(&tail),
                Body::Picture(_) => new.push(self.new_line(Mark::new(mark.style), tail)),
            }
        }
        self.change_lines(out, first, line + 1, new);
        self.selection = Selection::at(caret);
    }

    fn put_lines(&mut self, out: &mut Vec<Change>, at: usize, new: Vec<Line>) {
        let last = at + new.len() - 1;
        self.change_lines(out, at, at, new);
        self.selection = Selection::at(Pos::new(last, self.lines[last].end()));
    }

    fn new_lines(&mut self, pieces: impl IntoIterator<Item = Piece>, mark: Mark) -> Vec<Line> {
        let line = |piece| match piece {
            Piece::Words { mark: own, text } => self.new_line(own.unwrap_or(mark), text),
            Piece::Picture(picture) => self.new_picture(picture),
        };
        pieces.into_iter().map(line).collect()
    }
}

/// Makes a run's last step take in one more edit, when that edit is one change right beside it.
fn grow(step: &mut Step, changes: &[Change], after: Selection) -> bool {
    let [Change::Text {
        line,
        at,
        removed,
        inserted,
    }] = changes
    else {
        return false;
    };
    let Some(Change::Text {
        line: old_line,
        at: old_at,
        removed: old_removed,
        inserted: old_inserted,
    }) = step.changes.last_mut()
    else {
        return false;
    };
    if line != old_line {
        return false;
    }
    match step.run {
        Some(Run::Typing) if removed.is_empty() && *at == *old_at + old_inserted.len() => {
            old_inserted.push_str(inserted)
        }
        Some(Run::Back) if *at + removed.len() == *old_at => {
            old_removed.insert_str(0, removed);
            *old_at = *at;
        }
        Some(Run::Forward) if at == old_at => old_removed.push_str(removed),
        _ => return false,
    }
    step.after = after;
    true
}
