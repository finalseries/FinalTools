//! When what changed is written to the disk (REQ-1135, REQ-1136): no clock and no file here, only the times.
//!
//! Times are milliseconds of a clock that never goes back. The clock of the date can be set back by an hour, and
//! nothing would be saved for that hour.

use std::collections::{BTreeMap, BTreeSet};

use crate::note::NoteId;

/// A change is written this long after the last one. The specification allows a second, the writing included.
pub const PAUSE: u64 = 700;
/// While changes go on, the first one waits no longer than this. The specification allows 5 seconds.
pub const LONGEST: u64 = 4_000;
/// How long after a failure the next try is made.
pub const RETRY: u64 = 5_000;

/// One file.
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
pub struct Saves {
    files: BTreeMap<File, State>,
    /// Counts in `files`. The window asks what is due and what failed after each individual write.
    /// A retry in progress counts in both.
    writing: usize,
    failed: usize,
    /// The folders are not written before these are.
    before_folders: BTreeSet<File>,
}

impl Saves {
    /// The file changed by typing: it is written soon.
    pub fn changed(&mut self, file: File, now: u64) {
        let state = self.files.entry(file).or_default();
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
        if let Some(change) = self.files.get_mut(&file).and_then(|s| s.change.as_mut()) {
            change.at_once = true;
        }
    }

    /// A folder was deleted, and these are its notes, changed too. The folders wait until all of them are on the disk, also
    /// when one is being written or fails. So when the program is ended between them, the notes are in 最近删除 and the
    /// folder is still there, and never the other way round (REQ-1127).
    pub fn folders_after(&mut self, notes: &[NoteId]) {
        let unsaved = notes.iter().map(|id| File::Note(*id));
        let unsaved = unsaved.filter(|file| self.files.contains_key(file));
        self.before_folders.extend(unsaved);
    }

    fn due(&self, file: File, state: &State) -> Option<u64> {
        match file {
            File::Folders if !self.before_folders.is_empty() => None,
            _ => state.due(),
        }
    }

    pub fn hurry_all(&mut self) {
        for change in self.files.values_mut().filter_map(|s| s.change.as_mut()) {
            change.at_once = true;
        }
    }

    /// After a folder deletion, only the folders file may be waiting while all the notes
    /// are being written. Avoid scanning those notes again after each completion.
    fn can_skip_scan(&self) -> bool {
        match self.files.len() - self.writing {
            0 => true,
            1 if !self.before_folders.is_empty() => {
                self.files.get(&File::Folders).is_some_and(|s| !s.writing)
            }
            _ => false,
        }
    }

    /// The files to write now. Each stays out of here until [`Saves::done`].
    pub fn take(&mut self, now: u64) -> Vec<File> {
        if self.can_skip_scan() {
            return Vec::new();
        }
        let is_due = |file, state| self.due(file, state).is_some_and(|t| t <= now);
        let files = self.files.iter().filter(|(file, s)| is_due(**file, s));
        let files: Vec<File> = files.map(|(file, _)| *file).collect();
        for file in &files {
            if let Some(state) = self.files.get_mut(file) {
                state.change = None;
                state.writing = true;
                self.writing += 1;
            }
        }
        files
    }

    /// When [`Saves::take`] has something next.
    pub fn next(&self) -> Option<u64> {
        if self.can_skip_scan() {
            return None;
        }
        self.files.iter().filter_map(|(f, s)| self.due(*f, s)).min()
    }

    /// The writing of a file ended. One that failed is tried again.
    pub fn done(&mut self, file: File, written: bool, now: u64) {
        let Some(state) = self.files.get_mut(&file) else {
            return;
        };
        if written && state.change.is_none() {
            self.forget(file);
            return;
        }
        self.writing -= usize::from(state.writing);
        state.writing = false;
        if written {
            self.failed -= usize::from(state.failed.take().is_some());
        } else {
            self.failed += usize::from(state.failed.replace(now).is_none());
            self.changed(file, now);
        }
    }

    /// Nothing is to be written of the file: it is right, or is not to exist and never did.
    pub fn forget(&mut self, file: File) {
        if let Some(state) = self.files.remove(&file) {
            self.writing -= usize::from(state.writing);
            self.failed -= usize::from(state.failed.is_some());
        }
        self.before_folders.remove(&file);
    }

    /// The file is on the disk as it is in the program.
    pub fn saved(&self, file: File) -> bool {
        !self.files.contains_key(&file)
    }

    /// Everything is on the disk.
    pub fn all_saved(&self) -> bool {
        self.files.is_empty()
    }

    /// REQ-1136: something could not be written, and no try has succeeded since.
    pub fn failing(&self) -> bool {
        self.failed != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compare the window's queries with full scans, including the order of files handed out.
    fn pump(saves: &mut Saves, now: u64) {
        let states = saves.files.values();
        assert_eq!(saves.writing, states.clone().filter(|s| s.writing).count());
        assert_eq!(saves.failed, states.filter(|s| s.failed.is_some()).count());
        assert_eq!(
            saves.failing(),
            saves.files.values().any(|s| s.failed.is_some())
        );

        let mut due = Vec::new();
        let mut next = None;
        for (&file, state) in &saves.files {
            if let Some(at) = saves.due(file, state) {
                if at <= now {
                    due.push(file);
                } else {
                    next = Some(next.unwrap_or(at).min(at));
                }
            }
        }
        assert_eq!(saves.can_skip_scan(), due.is_empty() && next.is_none());
        assert_eq!(saves.take(now), due);
        assert_eq!(saves.next(), next);
    }

    #[test]
    fn completions_match_full_scans_through_retries_and_edits() {
        let mut saves = Saves::default();
        let a = File::Note(NoteId([1; 16]));
        let b = File::Note(NoteId([2; 16]));
        saves.changed_at_once(b, 0);
        saves.changed_at_once(a, 0);
        pump(&mut saves, 0);
        saves.changed(a, 1);
        pump(&mut saves, 1);
        saves.done(a, true, 2);
        pump(&mut saves, 2);
        saves.done(b, false, 3);
        pump(&mut saves, 3);
        saves.done(b, false, 4); // A stale answer while waiting to retry.
        pump(&mut saves, 4);
        pump(&mut saves, 1 + PAUSE);
        saves.done(a, false, 2 + PAUSE);
        pump(&mut saves, 4 + RETRY);
        saves.done(b, false, 5 + RETRY);
        saves.hurry_all();
        pump(&mut saves, 6 + RETRY);
        saves.changed_at_once(a, 7 + RETRY);
        saves.done(a, true, 8 + RETRY);
        pump(&mut saves, 8 + RETRY);
        saves.forget(b); // Both failing and being written.
        saves.done(b, false, 9 + RETRY);
        pump(&mut saves, 9 + RETRY);
        saves.done(a, true, 10 + RETRY);
        pump(&mut saves, 10 + RETRY);
        assert!(saves.all_saved());
    }

    #[test]
    fn blocked_folders_do_not_hide_a_pending_note() {
        let mut saves = Saves::default();
        let id = NoteId([1; 16]);
        let note = File::Note(id);
        saves.changed_at_once(note, 0);
        saves.folders_after(&[id]);
        pump(&mut saves, 0); // No folders file yet.
        saves.changed_at_once(File::Folders, 1);
        pump(&mut saves, 1); // Only the blocked folders file is waiting.
        saves.changed(note, 2);
        saves.done(note, true, 3);
        pump(&mut saves, 3);
        assert_eq!(saves.next(), Some(2 + PAUSE));
        pump(&mut saves, 2 + PAUSE);
        saves.done(note, true, 3 + PAUSE);
        assert_eq!(saves.take(3 + PAUSE), [File::Folders]);

        // Another deletion while the previous folders write is still in progress.
        saves.changed_at_once(note, 4 + PAUSE);
        saves.folders_after(&[id]);
        saves.changed_at_once(File::Folders, 4 + PAUSE);
        pump(&mut saves, 4 + PAUSE);
        saves.done(File::Folders, true, 5 + PAUSE);
        pump(&mut saves, 5 + PAUSE);
        saves.done(note, true, 6 + PAUSE);
        assert_eq!(saves.take(6 + PAUSE), [File::Folders]);
    }

    #[test]
    fn folders_wait_for_the_last_retry_or_forget() {
        let mut saves = Saves::default();
        let ids = [NoteId([1; 16]), NoteId([2; 16])];
        for id in ids {
            saves.changed_at_once(File::Note(id), 0);
        }
        saves.changed_at_once(File::Folders, 0);
        saves.folders_after(&ids);
        pump(&mut saves, 0);
        saves.done(File::Note(ids[0]), false, 1);
        saves.forget(File::Note(ids[1]));
        pump(&mut saves, 1);
        assert_eq!(saves.next(), Some(1 + RETRY));
        pump(&mut saves, 1 + RETRY);
        saves.done(File::Note(ids[0]), true, 2 + RETRY);
        assert_eq!(saves.next(), Some(0));
        pump(&mut saves, 2 + RETRY);
        saves.done(File::Folders, true, 3 + RETRY);
        pump(&mut saves, 3 + RETRY);
        assert!(saves.all_saved());
    }
}
