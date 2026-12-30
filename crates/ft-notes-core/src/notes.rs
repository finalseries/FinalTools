//! All the notes while the program runs: what the window works on, and what has to be written of it.
//!
//! It never touches a file. [`Notes::jobs`] gives the work for the disk, another thread does it, and
//! [`Notes::done`] takes the answer. So the window never waits for the disk, and a note that could not be written is
//! still here, whole (REQ-1136).

use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use crate::edit::{Editor, NewId, Spot, TooLong};
use crate::file::{write_folders, write_note};
use crate::fragment::Fragment;
use crate::library::{Folder, FolderError, Library};
use crate::note::{Digest, FolderId, Head, Line, NoteId, Picture};
use crate::saves::{File, Saves, RETRY};

/// The two clocks, in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    /// Since 1970, UTC: the dates of the notes.
    pub date: u64,
    /// Since any moment, and never going back: when to save.
    pub tick: u64,
}

/// Work for the disk. It holds what the user wrote, so it has no `Debug` (SAFE-1105).
pub enum Job {
    WriteNote {
        id: NoteId,
        text: String,
    },
    WriteFolders {
        text: String,
    },
    /// REQ-1134.
    DeleteNote(NoteId),
    /// REQ-1123: every picture's copy that is not `used` may be deleted. The `chosen` ones are of notes the user
    /// deleted for good.
    Sweep {
        used: HashSet<Digest>,
        chosen: HashSet<Digest>,
    },
}

/// What a [`Job`] is about, for the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    File(File),
    Sweep,
}

impl Job {
    pub fn task(&self) -> Task {
        match self {
            Job::WriteNote { id, .. } | Job::DeleteNote(id) => Task::File(File::Note(*id)),
            Job::WriteFolders { .. } => Task::File(File::Folders),
            Job::Sweep { .. } => Task::Sweep,
        }
    }
}

enum Content {
    Kept(Vec<Line>),
    /// Shown since the window was opened: its undo steps are kept until the window closes (REQ-1113).
    Open(Box<Editor>),
    /// The window was closed while pictures were on their way into it: the editor knows in which order they were asked for.
    /// It has no undo steps.
    Left(Box<Editor>),
}

impl Content {
    fn lines(&self) -> &[Line] {
        match self {
            Content::Kept(lines) => lines,
            Content::Open(editor) | Content::Left(editor) => editor.lines(),
        }
    }

    /// REQ-1106.
    fn written(&self) -> bool {
        match self {
            Content::Kept(_) => true,
            Content::Open(editor) | Content::Left(editor) => editor.written(),
        }
    }

    /// Pictures that were asked for are still to come into it.
    fn waits(&self) -> bool {
        match self {
            Content::Kept(_) => false,
            Content::Open(editor) | Content::Left(editor) => editor.waits(),
        }
    }

    fn close(self) -> Content {
        match self {
            Content::Open(mut editor) if editor.waits() => {
                editor.forget_steps();
                Content::Left(editor)
            }
            Content::Open(editor) => Content::Kept(editor.into_lines()),
            closed => closed,
        }
    }

    /// The pictures of the lines.
    fn shown(&self) -> impl Iterator<Item = Digest> + '_ {
        let pictures = self.lines().iter().filter_map(Line::picture);
        pictures.map(|p| p.sha256)
    }

    /// The pictures of the lines and of the undo steps.
    fn pictures(&self) -> HashSet<Digest> {
        match self {
            Content::Kept(_) => self.shown().collect(),
            Content::Open(editor) | Content::Left(editor) => {
                editor.pictures().map(|p| p.sha256).collect()
            }
        }
    }
}

/// The deleting of copies of pictures that nothing uses.
#[derive(Default)]
struct Sweep {
    wanted: bool,
    running: bool,
    /// Not before this time, after a failure.
    not_before: u64,
    /// The pictures of notes deleted for good since the last sweep.
    chosen: HashSet<Digest>,
    /// The part of `chosen` that is being swept.
    handed: HashSet<Digest>,
}

pub struct Notes {
    library: Library,
    contents: BTreeMap<NoteId, Content>,
    saves: Saves,
    /// The folders' file was read, or there is none: it may be written.
    folders_known: bool,
    loaded: bool,
    sweep: Sweep,
    /// Pictures on their way to the disk that no note names yet.
    arriving: usize,
    /// The pictures of what was copied last inside the program. No note may have them any more when it is pasted.
    copied: HashSet<Digest>,
    new_id: Rc<dyn Fn() -> [u8; 16]>,
}

impl Notes {
    /// No notes, before the files are read. Notes can be made and written in it already, so a new one does not wait for
    /// the others (PERF-1101); folders cannot, and no picture is deleted. `new_id` gives 16 random bytes each time.
    pub fn new(new_id: impl Fn() -> [u8; 16] + 'static) -> Notes {
        Notes {
            library: Library::default(),
            contents: BTreeMap::new(),
            saves: Saves::default(),
            folders_known: false,
            loaded: false,
            sweep: Sweep::default(),
            arriving: 0,
            copied: HashSet::new(),
            new_id: Rc::new(new_id),
        }
    }

    /// What the files hold. `folders` is `None` when their file must stay as it is (SAFE-1102, SAFE-1103): then folders
    /// cannot be made or changed.
    pub fn load(&mut self, folders: Option<Vec<Folder>>, notes: Vec<(Head, Vec<Line>)>, now: Now) {
        self.loaded = true;
        self.folders_known = folders.is_some();
        // The notes that were made while the files were read.
        let made = std::mem::take(&mut self.library);
        let mut heads = Vec::with_capacity(notes.len());
        for (head, lines) in notes {
            if made.head(head.id).is_none() {
                self.contents.insert(head.id, Content::Kept(lines));
                heads.push(head);
            }
        }
        self.library = Library::new(folders.unwrap_or_default(), heads);
        for head in made.into_heads() {
            self.library.add(head);
        }
        self.sweep.wanted = true;
        self.expire(now);
    }

    pub fn library(&self) -> &Library {
        &self.library
    }

    pub fn lines(&self, id: NoteId) -> Option<&[Line]> {
        self.contents.get(&id).map(Content::lines)
    }

    // ---- Writing ----

    /// REQ-1102: a blank note in a folder, open. It is on the disk once something was written in it (REQ-1106).
    pub fn create(&mut self, folder: Option<FolderId>, now: Now) -> NoteId {
        let id = self.unused_id();
        let editor = Editor::blank(self.line_ids());
        self.insert(id, folder, Content::Open(Box::new(editor)), now);
        id
    }

    /// REQ-1104: a text as a new note in 未分类. `None` for a text that cannot be one: only white space, or too long.
    pub fn add_text(&mut self, text: &str, now: Now) -> Option<NoteId> {
        if text.trim().is_empty() {
            return None;
        }
        let mut editor = Editor::blank(self.line_ids());
        editor.paste(Fragment::from_text(text)).ok()?;
        let id = self.unused_id();
        self.insert(id, None, Content::Kept(editor.into_lines()), now);
        self.save_at_once(&[id], now);
        Some(id)
    }

    fn insert(&mut self, id: NoteId, folder: Option<FolderId>, content: Content, now: Now) {
        self.library.add(Head {
            id,
            folder: folder.filter(|id| self.library.folders().iter().any(|f| f.id == *id)),
            pinned: false,
            created: now.date,
            modified: now.date,
            trashed: None,
            with_folder: false,
        });
        self.contents.insert(id, content);
    }

    fn unused_id(&self) -> NoteId {
        loop {
            let id = NoteId((self.new_id)());
            if !self.contents.contains_key(&id) && self.saves.saved(File::Note(id)) {
                return id;
            }
        }
    }

    fn line_ids(&self) -> NewId {
        let new_id = self.new_id.clone();
        Box::new(move || new_id())
    }

    /// The note with its caret and its undo steps, opened if it is not. `None` for a note in 最近删除, which cannot be
    /// edited (REQ-1133), and for one that does not exist.
    pub fn open(&mut self, id: NoteId) -> Option<&Editor> {
        self.editor(id).map(|editor| &*editor)
    }

    fn editor(&mut self, id: NoteId) -> Option<&mut Editor> {
        self.library.head(id).filter(|h| h.trashed.is_none())?;
        self.any_editor(id)
    }

    fn any_editor(&mut self, id: NoteId) -> Option<&mut Editor> {
        let new_id = self.line_ids();
        let content = self.contents.get_mut(&id)?;
        *content = match std::mem::replace(content, Content::Kept(Vec::new())) {
            Content::Kept(lines) => Content::Open(Box::new(Editor::open(lines, new_id))),
            Content::Open(editor) | Content::Left(editor) => Content::Open(editor),
        };
        match content {
            Content::Open(editor) => Some(editor),
            _ => None,
        }
    }

    /// Runs `edit` on a note. When it changed the lines, the note is changed now and saved soon (REQ-1135).
    pub fn edit<R>(
        &mut self,
        id: NoteId,
        now: Now,
        edit: impl FnOnce(&mut Editor) -> R,
    ) -> Option<R> {
        let editor = self.editor(id)?;
        let before = editor.revision();
        let result = edit(editor);
        if editor.revision() != before && editor.written() {
            self.library.touch(id, now.date);
            self.saves.changed(File::Note(id), now.tick);
        }
        Some(result)
    }

    /// REQ-1116: [`Editor::insert_pictures`] for a note that is not shown. It is also for one that was put in 最近删除 since
    /// they were asked for: the user has them when it is restored. `None` when the note is gone.
    pub fn insert_pictures(
        &mut self,
        id: NoteId,
        now: Now,
        spot: Spot,
        pictures: Vec<Picture>,
    ) -> Option<Result<Range<usize>, TooLong>> {
        let trashed = self.library.head(id)?.trashed.is_some();
        let closed = !matches!(self.contents.get(&id)?, Content::Open(_));
        let editor = self.any_editor(id)?;
        let before = editor.revision();
        // The user has gone on to something else, so the caret and what is selected stay.
        let result = editor.insert_pictures(spot.without_caret(), pictures);
        if editor.revision() != before {
            if !trashed {
                self.library.touch(id, now.date);
            }
            self.saves.changed(File::Note(id), now.tick);
        }
        if self.is_unused(id) {
            self.drop_blank(id);
        } else if closed {
            // REQ-1113: a note has undo steps only while the window is open, or since it was opened again.
            self.put_away(id);
        }
        Some(result)
    }

    fn put_away(&mut self, id: NoteId) {
        if let Some(content) = self.contents.remove(&id) {
            self.contents.insert(id, content.close());
            self.sweep.wanted = true;
        }
    }

    /// Another note is shown, or none: this one is saved at once (REQ-1135), or gone if nothing was ever written in it
    /// (REQ-1106) and no picture is still to come.
    pub fn leave(&mut self, id: NoteId) {
        if self.is_unused(id) {
            self.drop_blank(id);
        }
        self.saves.hurry(File::Note(id));
    }

    /// The window is closed: everything is saved at once, and the undo steps go (REQ-1113), with the pictures only they
    /// used (REQ-1123).
    pub fn close(&mut self) {
        self.library.forget_order();
        for id in self.contents.keys().copied().collect::<Vec<_>>() {
            if self.is_unused(id) {
                self.drop_blank(id);
            } else if matches!(self.contents[&id], Content::Open(_)) {
                self.put_away(id);
            }
        }
        self.saves.hurry_all();
    }

    /// Nothing was ever written in it, and no picture is on its way.
    fn is_unused(&self, id: NoteId) -> bool {
        let content = self.contents.get(&id);
        content.is_some_and(|c| !c.written() && !c.waits())
    }

    fn is_blank(&self, id: NoteId) -> bool {
        self.contents.get(&id).is_some_and(|c| !c.written())
    }

    fn drop_blank(&mut self, id: NoteId) {
        self.library.remove(id);
        self.contents.remove(&id);
        self.saves.forget(File::Note(id));
    }

    // ---- Order and folders ----

    /// REQ-1129.
    pub fn pin(&mut self, ids: &[NoteId], pinned: bool, now: Now) {
        let changed = self.library.pin(ids, pinned);
        self.save_at_once(&changed, now);
    }

    /// REQ-1126.
    pub fn move_to(&mut self, ids: &[NoteId], folder: Option<FolderId>, now: Now) {
        let changed = self.library.move_to(ids, folder);
        self.save_at_once(&changed, now);
    }

    /// REQ-1125: a new folder, after the others.
    pub fn create_folder(&mut self, name: &str, now: Now) -> Result<FolderId, FolderError> {
        self.folders_writable()?;
        loop {
            let id = FolderId((self.new_id)());
            match self.library.create_folder(id, name) {
                Err(FolderError::IdTaken) => {}
                made => {
                    made?;
                    self.save_folders(now);
                    return Ok(id);
                }
            }
        }
    }

    /// REQ-1125.
    pub fn rename_folder(&mut self, id: FolderId, name: &str, now: Now) -> Result<(), FolderError> {
        self.folders_writable()?;
        self.library.rename_folder(id, name)?;
        self.save_folders(now);
        Ok(())
    }

    /// REQ-1125.
    pub fn move_folder(&mut self, id: FolderId, to: usize, now: Now) -> Result<(), FolderError> {
        self.folders_writable()?;
        self.library.move_folder(id, to);
        self.save_folders(now);
        Ok(())
    }

    /// REQ-1127: the folder goes and its notes go to 最近删除, after the user confirmed.
    pub fn delete_folder(&mut self, id: FolderId, now: Now) -> Result<(), FolderError> {
        self.folders_writable()?;
        let changed = self.library.delete_folder(id, now.date);
        let trashed = self.save_trashed(changed, now);
        self.saves.folders_after(&trashed);
        self.save_folders(now);
        Ok(())
    }

    fn folders_writable(&self) -> Result<(), FolderError> {
        match self.folders_known {
            true => Ok(()),
            false => Err(FolderError::Unreadable),
        }
    }

    fn save_folders(&mut self, now: Now) {
        self.saves.changed_at_once(File::Folders, now.tick);
    }

    /// A note that nothing was written in has no file yet.
    fn save_at_once(&mut self, ids: &[NoteId], now: Now) {
        for id in ids {
            if !self.is_blank(*id) {
                self.saves.changed_at_once(File::Note(*id), now.tick);
            }
        }
    }

    // ---- 最近删除 ----

    /// REQ-1132. Gives back the notes that are in 最近删除 now: [`Notes::restore`] with them undoes it.
    pub fn trash(&mut self, ids: &[NoteId], now: Now) -> Vec<NoteId> {
        let changed = self.library.trash(ids, now.date);
        self.save_trashed(changed, now)
    }

    /// REQ-1106: a blank note does not stay in 最近删除.
    fn save_trashed(&mut self, ids: Vec<NoteId>, now: Now) -> Vec<NoteId> {
        let (blank, kept): (Vec<_>, Vec<_>) = ids.into_iter().partition(|id| self.is_blank(*id));
        blank.into_iter().for_each(|id| self.drop_blank(id));
        self.save_at_once(&kept, now);
        kept
    }

    /// REQ-1133.
    pub fn restore(&mut self, ids: &[NoteId], now: Now) {
        let changed = self.library.restore(ids);
        self.save_at_once(&changed, now);
    }

    /// REQ-1134: notes in 最近删除 go for good, with the pictures no other note uses, after the user confirmed.
    pub fn delete(&mut self, ids: &[NoteId], now: Now) {
        let mut gone = HashSet::new();
        for id in self.library.forget(ids) {
            if let Some(content) = self.contents.remove(&id) {
                gone.extend(content.shown());
                self.sweep.chosen.extend(content.pictures());
            }
            self.saves.changed_at_once(File::Note(id), now.tick);
            self.sweep.wanted = true;
        }
        if !self.copied.is_disjoint(&gone) {
            // They go although they were copied, if no other note has them. A note that only could have them back does not
            // count, neither here nor above: its undo steps are gone sooner than what was copied.
            let shown = self.contents.values().flat_map(Content::shown);
            let shown: HashSet<Digest> = shown.collect();
            self.copied
                .retain(|p| !gone.contains(p) || shown.contains(p));
        }
    }

    /// REQ-1133: the notes whose 30 days are over go for good. To be called when the day may have changed.
    pub fn expire(&mut self, now: Now) {
        self.delete(&self.library.expired(now.date), now);
    }

    // ---- Pictures ----

    /// A picture's copy is being written, and no note names it yet: none is deleted until
    /// [`Notes::picture_arrived`], which is called after the picture was put in its note, or could not be.
    pub fn picture_arriving(&mut self) {
        self.arriving += 1;
    }

    pub fn picture_arrived(&mut self) {
        self.arriving = self.arriving.saturating_sub(1);
        // Its note may have been deleted meanwhile.
        self.sweep.wanted = true;
    }

    /// These pictures were copied, and nothing else is to be pasted any more. Their copies stay until something else is
    /// copied, or the last note that has them is deleted for good (REQ-1134).
    pub fn copied(&mut self, pictures: impl IntoIterator<Item = Digest>) {
        let old = std::mem::replace(&mut self.copied, pictures.into_iter().collect());
        self.sweep.wanted |= !old.is_subset(&self.copied);
    }

    /// Whether a picture that was copied can still be pasted.
    pub fn can_paste(&self, picture: Digest) -> bool {
        self.copied.contains(&picture)
    }

    fn used(&self) -> HashSet<Digest> {
        self.contents.values().flat_map(Content::pictures).collect()
    }

    fn sweep_ready(&self) -> bool {
        // While a file on the disk may still name a picture its note does not have any more, the picture stays: the
        // program could end before the file is written.
        let settled = self.loaded && self.arriving == 0 && self.saves.all_saved();
        settled && self.sweep.wanted && !self.sweep.running
    }

    fn start_sweep(&mut self) -> Job {
        self.sweep.wanted = false;
        self.sweep.running = true;
        self.sweep.handed = std::mem::take(&mut self.sweep.chosen);
        // What was copied stays for now, and goes once something else is copied.
        let later = self.sweep.handed.intersection(&self.copied);
        self.sweep.chosen.extend(later);
        let mut used = self.used();
        used.extend(&self.copied);
        Job::Sweep {
            used,
            chosen: self.sweep.handed.clone(),
        }
    }

    // ---- Saving ----

    /// The work for the disk that is due, to be done in this order. Each is to be answered with [`Notes::done`].
    pub fn jobs(&mut self, now: Now) -> Vec<Job> {
        let files = self.saves.take(now.tick);
        let mut jobs = self.file_jobs(&files);
        if self.sweep_ready() && self.sweep.not_before <= now.tick {
            jobs.push(self.start_sweep());
        }
        jobs
    }

    fn file_jobs(&self, files: &[File]) -> Vec<Job> {
        let needed = files.iter().filter_map(|file| match file {
            File::Note(id) if self.contents.contains_key(id) => Some(*id),
            _ => None,
        });
        let head = self.library.lookup_needed(files.len(), needed);
        let job = |file| match file {
            File::Folders => Job::WriteFolders {
                text: write_folders(self.library.folders()),
            },
            File::Note(id) => match (head(id), self.contents.get(&id)) {
                (Some(head), Some(content)) => Job::WriteNote {
                    id,
                    text: write_note(head, content.lines()),
                },
                _ => Job::DeleteNote(id),
            },
        };
        files.iter().copied().map(job).collect()
    }

    /// The tick at which [`Notes::jobs`] has something next; `None` while it waits for a change or an answer.
    pub fn next_job(&self) -> Option<u64> {
        let sweep = self.sweep_ready().then_some(self.sweep.not_before);
        self.saves.next().into_iter().chain(sweep).min()
    }

    /// The answer to a [`Job`].
    pub fn done(&mut self, task: Task, succeeded: bool, now: Now) {
        match task {
            Task::File(file) => self.saves.done(file, succeeded, now.tick),
            Task::Sweep => {
                self.sweep.running = false;
                let handed = std::mem::take(&mut self.sweep.handed);
                if !succeeded {
                    self.sweep.chosen.extend(handed);
                    self.sweep.wanted = true;
                    self.sweep.not_before = now.tick + RETRY;
                }
            }
        }
    }

    /// The program ends: everything is due at once (REQ-1135), also what failed before. [`Notes::jobs`] is to be called
    /// again after the answers until it has none, since some work waits for other work. When [`Notes::all_saved`] is
    /// still false then, the user is asked first (REQ-1136).
    pub fn save_all(&mut self) {
        self.saves.hurry_all();
    }

    pub fn all_saved(&self) -> bool {
        self.saves.all_saved()
    }

    /// REQ-1136: something could not be saved, and is tried again and again.
    pub fn failing(&self) -> bool {
        self.saves.failing()
    }
}
