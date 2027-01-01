//! Editing one note: typing, lists, styles, moving lines, pictures, undo and redo (specs 2.2 and 2.3).
//!
//! The text an input method has not committed yet never comes here: the window draws it over the note and calls
//! [`Editor::type_text`] with what was committed. So a half-written word is not saved, is no undo step and turns
//! nothing into a list (REQ-1114).
//!
//! An undo step keeps only what it changed, not the note, so every step can be kept while the window is open
//! (REQ-1113).

use std::collections::{HashMap, HashSet};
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

/// Where pictures are to go: after a line. Reading them takes a moment, and the note may change meanwhile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    /// Of the request that [`Editor::spot_after`] keeps.
    id: [u8; 16],
    line: LineId,
    /// `Editor::acts` then. The caret goes to after the pictures if the user has done nothing since.
    acts: Option<u64>,
}

impl Spot {
    /// The same line, and the caret stays where it is.
    pub fn without_caret(self) -> Spot {
        Spot { acts: None, ..self }
    }
}

/// Pictures that were asked for.
struct Request {
    id: [u8; 16],
    /// They go after this line, and after those of the requests `behind`, which were to go to the same place when this one
    /// was made. So the order is settled then, and holds whatever happens to the lines until they are there.
    line: LineId,
    behind: Vec<usize>,
    /// The lines they were given. `None`: they are still to come.
    made: Option<Vec<LineId>>,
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
    /// Those that are still waited for, and the ones before them that say where they go.
    requests: Vec<Request>,
    /// What was above a line when it was taken out, if anything was. Only kept while pictures are to come.
    gone: HashMap<LineId, Option<LineId>>,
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
            requests: Vec::new(),
            gone: HashMap::new(),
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
    pub fn spot(&mut self) -> Spot {
        self.spot_after(self.selection.caret.line)
    }

    /// After a line, or after the last one when there are not so many.
    pub fn spot_after(&mut self, line: usize) -> Spot {
        let line = line.min(self.lines.len() - 1);
        // Without others nothing is looked up.
        let places = match self.requests.is_empty() {
            true => HashMap::new(),
            false => self.places(),
        };
        // Those that are there are lines like all lines: the user sees whether this goes above or below them. Those that were
        // undone may come back.
        let there =
            |ids: &Vec<LineId>| ids.is_empty() || ids.iter().any(|id| places.contains_key(id));
        let others = self.requests.iter().enumerate();
        let others = others.filter(|(_, r)| !r.made.as_ref().is_some_and(there));
        let none = self.requests.iter().all(|r| r.made.is_none());
        let place = |r: &Request| match none {
            // Then what they are behind says nothing, and there may be many.
            true => self.place_of(r.line, &places),
            false => self.place(r, &places),
        };
        let behind = others.filter(|(_, r)| place(r) == Some(line));
        let behind = behind.map(|(i, _)| i).collect();
        let id = (self.new_id)();
        let line = self.lines[line].id;
        self.requests.push(Request {
            id,
            line,
            behind,
            made: None,
        });
        Spot {
            id,
            line,
            acts: Some(self.acts),
        }
    }

    fn places(&self) -> HashMap<LineId, usize> {
        let lines = self.lines.iter().enumerate();
        lines.map(|(i, line)| (line.id, i)).collect()
    }

    /// The line that the pictures of a request go after now. `None`: they go to the top.
    fn place(&self, request: &Request, places: &HashMap<LineId, usize>) -> Option<usize> {
        let behind = request.behind.iter().map(|i| &self.requests[*i]);
        let made = behind
            .chain([request])
            .flat_map(|r| r.made.iter().flatten());
        let last = made.filter_map(|id| places.get(id)).max().copied();
        last.max(self.place_of(request.line, places))
    }

    /// Where a line is, or the one that was above it when it was taken out.
    fn place_of(&self, mut line: LineId, places: &HashMap<LineId, usize>) -> Option<usize> {
        loop {
            match (places.get(&line), self.gone.get(&line)) {
                (Some(place), _) => return Some(*place),
                (None, Some(above)) => line = (*above)?,
                // It never was in this note.
                (None, None) => return Some(self.selection.caret.line),
            }
        }
    }

    /// Some pictures that were asked for are still to come.
    pub fn waits(&self) -> bool {
        self.requests.iter().any(|r| r.made.is_none())
    }

    /// REQ-1116: each picture on a line of its own, together after the line of `spot`, or where that line was when it is
    /// gone. What is selected stays. The answer is where the new lines are.
    ///
    /// When the user has done something since the spot was taken, the caret and what is selected stay with their
    /// lines, and the pictures do not get between the selected ones. Pictures that were asked for earlier come in earlier:
    /// these go behind the ones that were asked for at the same place, wherever those are now.
    ///
    /// Requests are to be answered in the order they were made, each once: only then is it known what is to go before these.
    /// So it is also to be called when there are none after all.
    pub fn insert_pictures(
        &mut self,
        spot: Spot,
        pictures: Vec<Picture>,
    ) -> Result<Range<usize>, TooLong> {
        let done = self.put_in(spot, pictures);
        if !self.waits() {
            // Everything has its place.
            self.requests.clear();
            self.gone.clear();
        }
        done
    }

    fn put_in(&mut self, spot: Spot, pictures: Vec<Picture>) -> Result<Range<usize>, TooLong> {
        let known = self.requests.iter().position(|r| r.id == spot.id);
        let follows = known.is_some() && spot.acts == Some(self.acts);
        let request = known.unwrap_or(self.requests.len());
        debug_assert!(
            known.is_none() || self.requests[..request].iter().all(|r| r.made.is_some()),
            "requests are answered in the order they were made"
        );
        if known.is_none() {
            // It is of another `Editor`.
            self.requests.push(Request {
                id: spot.id,
                line: spot.line,
                behind: Vec::new(),
                made: None,
            });
        }
        // Also when they turn out to be too long.
        self.requests[request].made.get_or_insert_default();
        let place = self.place(&self.requests[request], &self.places());
        let mut at = place.map_or(0, |line| line + 1);
        let count = pictures.len();
        if count == 0 {
            return Ok(at..at);
        }
        let acts = self.acts;
        let (from, to) = self.selection.ends();
        if !follows && from.line < at && at <= to.line {
            at = to.line + 1;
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
        let new = self.lines[at..at + count].iter().map(|line| line.id);
        let made = &mut self.requests[request].made;
        made.get_or_insert_default().extend(new);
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

    /// REQ-1113: the window was closed. Nothing can be undone any more, and nothing is selected.
    pub fn forget_steps(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.open = false;
        self.selection = Selection::default();
        self.acts += 1;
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
                Change::Move { from, to } => self.relocate_line(*to, *from),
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
            Change::Move { from, to } => self.relocate_line(*from, *to),
        }
    }

    fn relocate_line(&mut self, from: usize, to: usize) {
        if from < to {
            self.lines[from..=to].rotate_left(1);
        } else {
            self.lines[to..=from].rotate_right(1);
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
        let above = inserted.last().or(self.lines[..at].last());
        let above = above.map(|line| line.id);
        if self.waits() {
            let stays: HashSet<LineId> = inserted.iter().map(|line| line.id).collect();
            for line in &self.lines[removed.clone()] {
                if !stays.contains(&line.id) {
                    self.gone.insert(line.id, above);
                }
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
            rival: None,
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
