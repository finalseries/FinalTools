//! When what changed is written to the disk (REQ-1135, REQ-1136): no clock and no file here, only the times.
//!
//! Times are milliseconds of a clock that never goes back. The clock of the date can be set back by an hour, and
//! nothing would be saved for that hour.

use std::collections::BTreeMap;

use crate::note::NoteId;

/// A change is written this long after the last one. The specification allows a second, the writing included.
pub const PAUSE: u64 = 700;
/// While changes go on, the first one waits no longer than this. The specification allows 5 seconds.
pub const LONGEST: u64 = 4_000;
/// How long after a failure the next try is made.
pub const RETRY: u64 = 5_000;

/// One file. The notes come before the folders: when the program is ended between the two while a folder is being
/// deleted, its notes are in 最近删除 and the folder is still there, and not the other way round (REQ-1127).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum File {
    Note(NoteId),
    Folders,
}

/// A change that was not handed out for writing yet.
#[derive(Clone, Copy)]
struct Change {
    first: u64,
    last: u64,
    at_once: bool,
}

#[derive(Default)]
struct State {
    change: Option<Change>,
    writing: bool,
    /// When the last try failed. It stays until a try succeeds.
    failed: Option<u64>,
}

impl State {
    /// When the change is to be written; `None` while there is none, or while the file is being written.
    fn due(&self) -> Option<u64> {
        let change = self.change.filter(|_| !self.writing)?;
        Some(match self.failed {
            _ if change.at_once => 0,
            Some(at) => at + RETRY,
            None => (change.last + PAUSE).min(change.first + LONGEST),
        })
    }
}

/// The files that are not on the disk as they are in the program.
#[derive(Default)]
pub struct Saves(BTreeMap<File, State>);

impl Saves {
    /// The file changed by typing: it is written soon.
    pub fn changed(&mut self, file: File, now: u64) {
        let state = self.0.entry(file).or_default();
        let change = state.change.get_or_insert(Change {
            first: now,
            last: now,
            at_once: false,
        });
        change.last = now;
    }

    /// The file changed in a way that is not typing: it is written at once.
    pub fn changed_at_once(&mut self, file: File, now: u64) {
        self.changed(file, now);
        self.hurry(file);
    }

    /// Writes the file at once if it has changed, also after a failure: once, not again and again.
    pub fn hurry(&mut self, file: File) {
        if let Some(change) = self.0.get_mut(&file).and_then(|s| s.change.as_mut()) {
            change.at_once = true;
        }
    }

    pub fn hurry_all(&mut self) {
        for change in self.0.values_mut().filter_map(|s| s.change.as_mut()) {
            change.at_once = true;
        }
    }

    /// The files to write now. Each stays out of here until [`Saves::done`].
    pub fn take(&mut self, now: u64) -> Vec<File> {
        let due = self
            .0
            .iter_mut()
            .filter(|(_, s)| s.due().is_some_and(|t| t <= now));
        due.map(|(file, state)| {
            state.change = None;
            state.writing = true;
            *file
        })
        .collect()
    }

    /// When [`Saves::take`] has something next.
    pub fn next(&self) -> Option<u64> {
        self.0.values().filter_map(State::due).min()
    }

    /// The writing of a file ended. One that failed is tried again.
    pub fn done(&mut self, file: File, written: bool, now: u64) {
        let Some(state) = self.0.get_mut(&file) else {
            return;
        };
        state.writing = false;
        if written {
            state.failed = None;
            if state.change.is_none() {
                self.0.remove(&file);
            }
        } else {
            state.failed = Some(now);
            self.changed(file, now);
        }
    }

    /// A file that is not to exist and never did.
    pub fn forget(&mut self, file: File) {
        self.0.remove(&file);
    }

    /// The file is on the disk as it is in the program.
    pub fn saved(&self, file: File) -> bool {
        !self.0.contains_key(&file)
    }

    /// Everything is on the disk.
    pub fn all_saved(&self) -> bool {
        self.0.is_empty()
    }

    /// REQ-1136: something could not be written, and no try has succeeded since.
    pub fn failing(&self) -> bool {
        self.0.values().any(|s| s.failed.is_some())
    }
}
