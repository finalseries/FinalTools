//! The text of one result window: undo steps and what still needs copying.
//! Positions are UTF-16 units, as the edit control counts them.
use super::OutOfMemory;
use std::{
    collections::{TryReserveError, VecDeque},
    ops::Range,
};

const CR: u16 = b'\r' as u16;
const LF: u16 = b'\n' as u16;

/// Upper bound of the undo history in UTF-16 units. The newest step always stays.
const HISTORY: usize = 4 << 20;
/// Charged per step, so that many tiny steps are bounded too.
const STEP: usize = 64;

struct Step {
    at: usize,
    removed: Vec<u16>,
    inserted: Vec<u16>,
    /// One typed character, or several merged ones.
    typed: bool,
}

impl Step {
    /// None if both texts are the same.
    fn between(old: &[u16], new: &[u16]) -> Result<Option<Self>, TryReserveError> {
        if old == new {
            return Ok(None);
        }
        let same = |(a, b): &(&u16, &u16)| a == b;
        let mut head = old.iter().zip(new).take_while(same).count();
        while splits(old, head) || splits(new, head) {
            head -= 1;
        }
        let (old_rest, new_rest) = (&old[head..], &new[head..]);
        let mut tail = old_rest
            .iter()
            .rev()
            .zip(new_rest.iter().rev())
            .take_while(same)
            .count();
        while splits(old, old.len() - tail) || splits(new, new.len() - tail) {
            tail -= 1;
        }
        let removed = copy(&old_rest[..old_rest.len() - tail])?;
        let inserted = copy(&new_rest[..new_rest.len() - tail])?;
        let one = matches!(inserted[..], [c] if c != LF && c != CR)
            || matches!(inserted[..], [a, b] if pair(a, b));
        Ok(Some(Self {
            at: head,
            typed: removed.is_empty() && one && !space(inserted[0]),
            removed,
            inserted,
        }))
    }

    fn cost(&self) -> usize {
        STEP + self.removed.len() + self.inserted.len()
    }
}

fn copy(text: &[u16]) -> Result<Vec<u16>, TryReserveError> {
    let mut out = Vec::new();
    out.try_reserve_exact(text.len())?;
    out.extend_from_slice(text);
    Ok(out)
}

fn space(unit: u16) -> bool {
    char::from_u32(unit.into()).is_some_and(char::is_whitespace)
}

fn pair(a: u16, b: u16) -> bool {
    (0xD800..0xDC00).contains(&a) && (0xDC00..0xE000).contains(&b)
}

/// The edit control cannot place a selection inside either kind of pair.
fn splits(text: &[u16], at: usize) -> bool {
    at > 0 && at < text.len() && (pair(text[at - 1], text[at]) || text[at - 1..=at] == [CR, LF])
}

/// SC-REQ-813. Pasted text may contain a lone CR or LF.
fn crlf(text: &[u16]) -> impl Iterator<Item = u16> + '_ {
    text.iter().enumerate().flat_map(move |(i, &unit)| {
        let before = unit == LF && (i == 0 || text[i - 1] != CR);
        let after = unit == CR && text.get(i + 1) != Some(&LF);
        [before.then_some(CR), Some(unit), after.then_some(LF)]
            .into_iter()
            .flatten()
    })
}

/// Taken when the user asks. Later edits do not change what gets written.
pub struct Copy {
    text: Vec<u16>,
    whole: bool,
    range: Range<usize>,
    revision: u64,
}

impl Copy {
    /// Not the document as it stands, only something taken from it. Closing
    /// asks as before.
    pub fn apart(text: Vec<u16>) -> Self {
        Self {
            text,
            whole: false,
            range: 0..0,
            revision: u64::MAX,
        }
    }

    /// Line breaks are CR LF. There is no terminating zero.
    pub fn text(&self) -> &[u16] {
        &self.text
    }
}

/// Replace this range of the control's text to follow an undo or a redo.
pub struct Change<'a> {
    pub range: Range<usize>,
    pub text: &'a [u16],
}

pub struct Document {
    text: Vec<u16>,
    /// The text at opening, or as last copied in full. CR LF only.
    kept: Vec<u16>,
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    cost: usize,
    revision: u64,
    /// Out of memory: the control holds newer text than `text`.
    behind: bool,
}

impl Document {
    pub fn new(text: Vec<u16>) -> Result<Self, OutOfMemory> {
        let kept = normalized(&text)?;
        Ok(Self {
            text,
            kept,
            undo: VecDeque::new(),
            redo: Vec::new(),
            cost: 0,
            revision: 0,
            behind: false,
        })
    }

    pub fn text(&self) -> &[u16] {
        &self.text
    }

    /// Call after every change with the control's whole text. Without memory
    /// the undo history is dropped, but the user's text is not affected.
    pub fn edited(&mut self, now: &[u16]) -> Result<(), OutOfMemory> {
        if self.behind {
            // `text` skipped an edit, so a step from it would undo too much.
            self.replace(now)?;
            self.behind = false;
            self.revision += 1;
            return Ok(());
        }
        let result = self.record(now);
        if result.is_err() {
            self.undo = VecDeque::new();
            self.redo = Vec::new();
            self.cost = 0;
            self.revision += 1;
            self.behind = self.replace(now).is_err();
        }
        result
    }

    fn record(&mut self, now: &[u16]) -> Result<(), OutOfMemory> {
        let Some(step) = Step::between(&self.text, now)? else {
            return Ok(());
        };
        self.text
            .try_reserve(now.len().saturating_sub(self.text.len()))?;
        self.undo.try_reserve(1)?;
        let merge = self
            .undo
            .back_mut()
            .filter(|last| last.typed && step.typed && last.at + last.inserted.len() == step.at);
        let added = match merge {
            Some(last) => {
                last.inserted.try_reserve(step.inserted.len())?;
                last.inserted.extend_from_slice(&step.inserted);
                step.inserted.len()
            }
            None => {
                let cost = step.cost();
                self.undo.push_back(step);
                cost
            }
        };
        self.cost += added;
        while self.cost > HISTORY && self.undo.len() > 1 {
            self.cost -= self.undo.pop_front().map_or(0, |old| old.cost());
        }
        self.redo.clear();
        self.revision += 1;
        self.replace(now)
    }

    fn replace(&mut self, now: &[u16]) -> Result<(), OutOfMemory> {
        self.text
            .try_reserve(now.len().saturating_sub(self.text.len()))?;
        self.text.clear();
        self.text.extend_from_slice(now);
        Ok(())
    }

    /// What was typed so far is a step of its own, whatever comes next.
    pub fn end_step(&mut self) {
        if let Some(last) = self.undo.back_mut() {
            last.typed = false;
        }
    }

    /// Another one after every change of the text.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn undo(&mut self) -> Result<Option<Change<'_>>, OutOfMemory> {
        let Some(step) = self.undo.back() else {
            return Ok(None);
        };
        self.text
            .try_reserve(step.removed.len().saturating_sub(step.inserted.len()))?;
        self.redo.try_reserve(1)?;
        let step = self.undo.pop_back().unwrap();
        self.cost -= step.cost();
        let range = step.at..step.at + step.inserted.len();
        self.text
            .splice(range.clone(), step.removed.iter().copied());
        self.revision += 1;
        self.redo.push(step);
        Ok(self.redo.last().map(|step| Change {
            range,
            text: &step.removed,
        }))
    }

    pub fn redo(&mut self) -> Result<Option<Change<'_>>, OutOfMemory> {
        let Some(step) = self.redo.last() else {
            return Ok(None);
        };
        self.text
            .try_reserve(step.inserted.len().saturating_sub(step.removed.len()))?;
        self.undo.try_reserve(1)?;
        let step = self.redo.pop().unwrap();
        self.cost += step.cost();
        let range = step.at..step.at + step.removed.len();
        self.text
            .splice(range.clone(), step.inserted.iter().copied());
        self.revision += 1;
        self.undo.push_back(step);
        Ok(self.undo.back().map(|step| Change {
            range,
            text: &step.inserted,
        }))
    }

    /// None if the range holds no text. Leave the clipboard alone then
    /// (SC-REQ-814, SC-EDGE-811).
    pub fn copy(&self, range: Range<usize>) -> Result<Option<Copy>, OutOfMemory> {
        if self.behind {
            return Err(OutOfMemory);
        }
        let range = range.start..range.end.min(self.text.len());
        if range.is_empty() {
            return Ok(None);
        }
        Ok(Some(Copy {
            text: normalized(&self.text[range.clone()])?,
            whole: range == (0..self.text.len()),
            range,
            revision: self.revision,
        }))
    }

    /// The clipboard took the copy. Only a copy of the whole text counts, and
    /// edits made while it was waiting still need copying.
    pub fn copied(&mut self, copy: Copy) {
        if copy.whole {
            self.kept = copy.text;
        }
    }

    /// The text as it is now came from the program, not from the user, so
    /// nothing is lost with it.
    pub fn keep(&mut self) -> Result<(), OutOfMemory> {
        if !self.behind {
            self.kept = normalized(&self.text)?;
        }
        Ok(())
    }

    /// What to delete once a cut has reached the clipboard, or None if
    /// the text has changed since and the range may cover something else.
    pub fn cut(&self, copy: &Copy) -> Option<Range<usize>> {
        (copy.revision == self.revision).then(|| copy.range.clone())
    }

    /// Closing now would lose an edit that was never copied in full.
    pub fn dirty(&self) -> bool {
        self.behind || !crlf(&self.text).eq(self.kept.iter().copied())
    }
}

fn normalized(text: &[u16]) -> Result<Vec<u16>, TryReserveError> {
    let mut out = Vec::new();
    out.try_reserve_exact(crlf(text).count())?;
    out.extend(crlf(text));
    Ok(out)
}
