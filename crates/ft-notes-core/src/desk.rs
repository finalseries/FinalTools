//! What the notes' window works on: which folder it looks at, which note is shown and which are chosen, what is searched
//! for, and what can be taken back. It draws nothing and asks nothing; the window does.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use ft_common::matcher::Matcher;

use crate::edit::{Editor, Spot, TooLong};
use crate::library::{Folder, FolderError, Library, Place, UNFILED_EXPORTED};
use crate::note::{title, FolderId, Head, Line, NoteId, Picture, Title};
use crate::notes::{Notes, Now};
use crate::search::{self, Excerpt, Found, Index, Query};

/// How a press on a note of the list, or a key, chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// This one alone.
    Only,
    /// This one too, or not any more.
    Toggle,
    /// All from the one chosen first to this one.
    Through,
}

/// A note that the input window shows (REQ-1131).
pub struct Hit {
    pub id: NoteId,
    /// `None`: it has only pictures.
    pub name: Option<Excerpt>,
    pub text: Excerpt,
}

struct Search {
    raw: String,
    query: Option<Query>,
    everywhere: bool,
    /// The notes that matched when the search was last made. A note that is edited since stays: it would go away under the
    /// person's hands.
    hits: HashSet<NoteId>,
}

pub struct Desk {
    notes: Notes,
    loaded: bool,
    /// Made when a note is searched for the first time, or read from the disk, and thrown away when it changes.
    indexes: HashMap<NoteId, Index>,
    matcher: Matcher,
    open: bool,
    place: Place,
    shown: Option<NoteId>,
    /// The note shown, when it is in 最近删除: it can be selected and copied there, not edited (REQ-1133).
    reader: Option<Editor>,
    chosen: Vec<NoteId>,
    /// Where [`Choice::Through`] begins.
    from: Option<NoteId>,
    search: Search,
    /// What the last deletion took away (REQ-1132).
    removed: Vec<NoteId>,
    /// REQ-1101: the note shown when the window was closed last.
    last: Option<NoteId>,
    reader_id: Box<dyn Fn() -> [u8; 16]>,
}

impl Desk {
    /// `new_id` gives 16 random bytes each time. `last` is what [`Desk::last`] gave when the program ran before.
    pub fn new(new_id: impl Fn() -> [u8; 16] + Clone + 'static, last: Option<NoteId>) -> Desk {
        Desk {
            notes: Notes::new(new_id.clone()),
            loaded: false,
            indexes: HashMap::new(),
            matcher: Matcher::new(),
            open: false,
            place: Place::All,
            shown: None,
            reader: None,
            chosen: Vec::new(),
            from: None,
            search: Search {
                raw: String::new(),
                query: None,
                everywhere: false,
                hits: HashSet::new(),
            },
            removed: Vec::new(),
            last,
            reader_id: Box::new(new_id),
        }
    }

    /// What the files hold ([`Notes::load`]), with the notes' indexes, which take a moment to make and are made elsewhere.
    pub fn load(
        &mut self,
        folders: Option<Vec<Folder>>,
        notes: Vec<(Head, Vec<Line>, Index)>,
        now: Now,
    ) {
        let mut read = Vec::with_capacity(notes.len());
        for (head, lines, index) in notes {
            // One made since then under the same id is another note.
            if self.notes.library().head(head.id).is_none() {
                self.indexes.insert(head.id, index);
            }
            read.push((head, lines));
        }
        self.notes.load(folders, read, now);
        self.loaded = true;
        self.search_more();
        if self.open && self.shown.is_none() {
            // The person may have searched already, or looked at another folder: it is a note of that list.
            let list = self.list();
            let last = self.last.filter(|id| list.contains(id));
            self.show(last.or(list.first().copied()));
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    pub fn library(&self) -> &Library {
        self.notes.library()
    }

    pub fn lines(&self, id: NoteId) -> Option<&[Line]> {
        self.notes.lines(id)
    }

    /// For the saving and the pictures. What changes a note or the list goes through the desk.
    pub fn notes(&self) -> &Notes {
        &self.notes
    }

    /// [`Desk::notes`], for what changes none of the lines, the folders and the list.
    pub fn saving(&mut self) -> &mut Notes {
        &mut self.notes
    }

    // ---- The window ----

    /// REQ-1101: the window comes up, with the note shown last.
    pub fn open(&mut self) {
        if !std::mem::replace(&mut self.open, true) {
            self.show_last();
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// REQ-1131: the window comes up, or is up, with this note, which is not in 最近删除. False when it is not there.
    pub fn open_on(&mut self, id: NoteId) -> bool {
        let head = self.library().head(id);
        if head.is_none_or(|h| h.trashed.is_some()) {
            return false;
        }
        self.open = true;
        self.clear_search();
        if !self.list().contains(&id) {
            self.place = Place::All;
        }
        self.show(Some(id));
        true
    }

    fn show_last(&mut self) {
        let last = self.last.filter(|id| {
            let head = self.library().head(*id);
            head.is_some_and(|h| h.trashed.is_none())
        });
        if let Some(id) = last {
            if !self.list().contains(&id) {
                self.place = Place::All;
            }
            self.show(Some(id));
        } else {
            self.show(self.list().first().copied());
        }
    }

    /// The window is closed: everything is due to be saved (REQ-1135), and the undo steps go (REQ-1113).
    pub fn close(&mut self) {
        if !std::mem::replace(&mut self.open, false) {
            return;
        }
        self.show(None);
        self.clear_search();
        self.removed.clear();
        if self.place == Place::Trash {
            self.place = Place::All;
        }
        self.notes.close();
        self.forget_indexes();
    }

    /// The note that the window shows when it comes up next.
    pub fn last(&self) -> Option<NoteId> {
        self.shown.filter(|_| self.reader.is_none()).or(self.last)
    }

    // ---- The list ----

    pub fn place(&self) -> Place {
        self.place
    }

    /// Looks at another folder. Its first note is shown.
    pub fn go_to(&mut self, place: Place) {
        let there = match place {
            Place::Folder(id) => self.library().folders().iter().any(|f| f.id == id),
            _ => true,
        };
        if !there || place == self.place {
            return;
        }
        self.place = place;
        self.found();
    }

    /// The notes in the list, in its order (REQ-1128).
    pub fn list(&self) -> Vec<NoteId> {
        if self.open && self.place == Place::All && self.search.query.is_none() {
            return self.library().window_all().map(|h| h.id).collect();
        }
        let heads = self.library().list(self.scope()).into_iter().map(|h| h.id);
        match self.search.query {
            Some(_) => heads.filter(|id| self.search.hits.contains(id)).collect(),
            None => heads.collect(),
        }
    }

    /// What the list is made from: all notes, when all are searched.
    fn scope(&self) -> Place {
        match self.search.query {
            Some(_) if self.search.everywhere && self.place != Place::Trash => Place::All,
            _ => self.place,
        }
    }

    pub fn shown(&self) -> Option<NoteId> {
        self.shown
    }

    /// The chosen notes, in the order of the list. The one shown is among them.
    pub fn chosen(&self) -> Vec<NoteId> {
        let chosen: HashSet<NoteId> = self.chosen.iter().copied().collect();
        let list = self.list().into_iter();
        list.filter(|id| chosen.contains(id)).collect()
    }

    pub fn is_chosen(&self, id: NoteId) -> bool {
        self.chosen.contains(&id)
    }

    /// Chooses a note of the list, and shows it.
    pub fn choose(&mut self, id: NoteId, how: Choice) {
        let list = self.list();
        self.choose_from(&list, id, how);
    }

    fn choose_from(&mut self, list: &[NoteId], id: NoteId, how: Choice) {
        let Some(at) = list.iter().position(|n| *n == id) else {
            return;
        };
        match how {
            Choice::Only => self.show(Some(id)),
            Choice::Toggle if self.chosen.contains(&id) => {
                if self.chosen.len() > 1 {
                    self.chosen.retain(|n| *n != id);
                    if self.shown == Some(id) {
                        self.show_among(self.chosen().first().copied());
                    }
                }
                self.from = Some(id);
            }
            Choice::Toggle => {
                self.chosen.push(id);
                self.from = Some(id);
                self.show_among(Some(id));
            }
            Choice::Through => {
                let from = self.from.and_then(|f| list.iter().position(|n| *n == f));
                let from = from.unwrap_or(at);
                self.from = Some(list[from]);
                self.chosen = list[from.min(at)..=from.max(at)].to_vec();
                self.show_among(Some(id));
            }
        }
        self.keep_listed();
    }

    /// Chooses the note this many places further down, or up when `by` is below 0, and shows it. `extend`: the ones between
    /// stay chosen.
    pub fn step(&mut self, by: isize, extend: bool) {
        let list = self.list();
        let Some(last) = list.len().checked_sub(1) else {
            return;
        };
        let at = self.shown.and_then(|id| list.iter().position(|n| *n == id));
        let to = at.map_or(0, |at| at.saturating_add_signed(by).min(last));
        self.choose_from(
            &list,
            list[to],
            if extend {
                Choice::Through
            } else {
                Choice::Only
            },
        );
    }

    pub fn choose_all(&mut self) {
        self.chosen = self.list();
    }

    /// Shows a note and chooses it alone.
    fn show(&mut self, id: Option<NoteId>) {
        self.show_among(id);
        self.choose_only(self.shown);
    }

    fn choose_only(&mut self, id: Option<NoteId>) {
        self.chosen = id.into_iter().collect();
        self.from = id;
    }

    /// Shows a note, and leaves what is chosen.
    fn show_among(&mut self, id: Option<NoteId>) {
        if self.shown == id {
            return;
        }
        if let Some(old) = self.shown.take() {
            if self.reader.take().is_none() {
                // REQ-1135, and REQ-1106.
                self.notes.leave(old);
                if self.library().head(old).is_some() {
                    self.last = Some(old);
                }
            }
            self.forget_if_gone(&[old]);
        }
        self.show_as_it_is(id);
    }

    /// The note shown is this one, as it is now.
    fn show_as_it_is(&mut self, id: Option<NoteId>) {
        self.shown = id.filter(|id| self.library().head(*id).is_some());
        self.reader = None;
        let Some(id) = self.shown else {
            return;
        };
        if self.notes.open(id).is_none() {
            let lines = self.notes.lines(id).map(<[Line]>::to_vec);
            let new_id = (self.reader_id)();
            // It is never edited, so its ids are asked for only when a line has none of its own.
            let mut next = u128::from_le_bytes(new_id);
            self.reader = lines.map(|lines| {
                Editor::open(
                    lines,
                    Box::new(move || {
                        next = next.wrapping_add(1);
                        next.to_le_bytes()
                    }),
                )
            });
        }
    }

    /// After the list changed: chosen is only what is in it, and when the note shown is not in it any more, the one that
    /// took its place is shown. `before` is the list as it was.
    fn settle(&mut self, before: &[NoteId]) {
        let list = self.list();
        // A large selection or a run of removed neighbours can ask about many ids.
        let probes = self.chosen.len() + before.len().saturating_sub(list.len());
        let listed = membership(&list, probes);
        self.chosen.retain(&listed);
        if let Some(shown) = self.shown.filter(|id| !listed(id)) {
            let at = before.iter().position(|id| *id == shown).unwrap_or(0);
            let below = before[at.min(before.len())..].iter();
            let above = before[..at.min(before.len())].iter().rev();
            let next = below.chain(above).find(|id| listed(id));
            self.show(next.or(list.first()).copied());
        } else if self.shown.is_none() {
            self.show(list.first().copied());
        }
        self.keep_listed();
    }

    /// A blank note that was left is gone: nothing may point to it.
    fn keep_listed(&mut self) {
        let head = self.notes.library().lookup(self.chosen.len());
        self.chosen.retain(|id| head(*id).is_some());
        self.from = self.from.filter(|id| head(*id).is_some());
    }

    fn forget_if_gone(&mut self, ids: &[NoteId]) {
        let head = self.notes.library().lookup(ids.len());
        for id in ids {
            if head(*id).is_none() {
                self.indexes.remove(id);
                self.search.hits.remove(id);
            }
        }
    }

    fn forget_indexes(&mut self) {
        // Notes keeps the contents by id, including those in Trash. Looking up each head scans the whole list.
        self.indexes.retain(|id, _| self.notes.lines(*id).is_some());
    }

    // ---- The note shown ----

    pub fn editable(&self) -> bool {
        self.shown.is_some() && self.reader.is_none()
    }

    pub fn read<R>(&mut self, look: impl FnOnce(&Editor) -> R) -> Option<R> {
        match &self.reader {
            Some(reader) => Some(look(reader)),
            None => self.notes.open(self.shown?).map(look),
        }
    }

    /// Changes the note shown, or only what is selected in it. In 最近删除 only that can change.
    pub fn edit<R>(&mut self, now: Now, change: impl FnOnce(&mut Editor) -> R) -> Option<R> {
        if let Some(reader) = &mut self.reader {
            return Some(change(reader));
        }
        let id = self.shown?;
        let revision = |notes: &mut Notes| notes.open(id).map(Editor::revision);
        let before = revision(&mut self.notes);
        let result = self.notes.edit(id, now, change);
        if revision(&mut self.notes) != before {
            self.indexes.remove(&id);
        }
        result
    }

    /// [`Notes::insert_pictures`], for a note that is not shown or is in 最近删除. True as well when it is the one shown there,
    /// which is to be drawn again then.
    pub fn insert_pictures(
        &mut self,
        id: NoteId,
        now: Now,
        spot: Spot,
        pictures: Vec<Picture>,
    ) -> (Option<Result<Range<usize>, TooLong>>, bool) {
        let result = self.notes.insert_pictures(id, now, spot, pictures);
        self.indexes.remove(&id);
        self.forget_if_gone(&[id]);
        let again = self.shown == Some(id);
        if again {
            self.show_as_it_is(Some(id));
        }
        self.keep_listed();
        (result, again)
    }

    /// REQ-1102: a blank note, shown. `here`: in the folder that the window looks at; otherwise in 未分类.
    pub fn create(&mut self, here: bool, now: Now) -> NoteId {
        self.clear_search();
        let folder = match self.place {
            Place::Folder(id) if here => Some(id),
            _ => None,
        };
        let seen = match self.place {
            Place::All | Place::Unfiled => true,
            Place::Folder(_) => here,
            Place::Trash => false,
        };
        if !seen {
            self.place = Place::All;
        }
        let id = self.notes.create(folder, now);
        self.show(Some(id));
        id
    }

    /// REQ-1104: [`Notes::add_text`]. The window, when it is up, goes on with the note it shows.
    pub fn add_text(&mut self, text: &str, now: Now) -> Option<NoteId> {
        let mut made = None;
        self.with_list(|desk| made = desk.notes.add_text(text, now));
        made
    }

    // ---- Searching (REQ-1130) ----

    pub fn searched(&self) -> &str {
        &self.search.raw
    }

    pub fn searches_everywhere(&self) -> bool {
        self.search.everywhere
    }

    /// Searches for a text, or for nothing when it is blank. The note shown stays when it is found.
    pub fn search(&mut self, raw: &str) {
        if self.search.raw == raw {
            return;
        }
        self.search.raw = raw.to_owned();
        self.search.query = Query::parse(raw);
        self.found();
    }

    pub fn search_everywhere(&mut self, everywhere: bool) {
        self.search.everywhere = everywhere;
        self.found();
    }

    fn found(&mut self) {
        self.search_again();
        let list = self.list();
        if self.shown.is_none_or(|id| !list.contains(&id)) {
            self.show(list.first().copied());
        } else {
            self.choose_only(self.shown);
        }
    }

    fn clear_search(&mut self) {
        self.search.raw.clear();
        self.search.query = None;
        self.search.everywhere = false;
        self.search.hits.clear();
    }

    fn search_again(&mut self) {
        let scope = self.scope();
        self.search.hits.clear();
        let Some(query) = &self.search.query else {
            return;
        };
        for head in self.notes.library().list(scope) {
            let index = index_of(&mut self.indexes, &self.notes, head.id);
            if index.matches(query, &mut self.matcher) {
                self.search.hits.insert(head.id);
            }
        }
    }

    /// REQ-1131: the first notes that match, in the order of all notes. It leaves what the window searches for as it is.
    pub fn find(&mut self, raw: &str, most: usize) -> Vec<Hit> {
        let Some(query) = Query::parse(raw) else {
            return Vec::new();
        };
        let mut hits = Vec::new();
        for head in self.notes.library().list(Place::All) {
            if hits.len() == most {
                break;
            }
            let index = index_of(&mut self.indexes, &self.notes, head.id);
            if index.matches(&query, &mut self.matcher) {
                let lines = self.notes.lines(head.id).unwrap_or_default();
                let (name, text) = search::excerpts(lines, index, &query, &mut self.matcher);
                hits.push(Hit {
                    id: head.id,
                    name,
                    text,
                });
            }
        }
        hits
    }

    /// [`Desk::search_again`] after other notes came to the list: what was found stays, also when it was edited since.
    fn search_more(&mut self) {
        let found = std::mem::take(&mut self.search.hits);
        self.search_again();
        let ids = found.iter().copied();
        let head = self.notes.library().lookup_needed(ids.len(), ids.clone());
        self.search
            .hits
            .extend(ids.filter(|id| head(*id).is_some()));
    }

    /// The places to mark in the note shown.
    pub fn marks(&mut self) -> Vec<Found> {
        let (Some(query), Some(id)) = (&self.search.query, self.shown) else {
            return Vec::new();
        };
        let lines = self.notes.lines(id).unwrap_or_default();
        search::marks(lines, query, &mut self.matcher)
    }

    /// The places to mark in the note shown, for a text that was searched for in the input window (K-1108).
    pub fn marks_of(&mut self, raw: &str) -> Vec<Found> {
        let (Some(query), Some(id)) = (Query::parse(raw), self.shown) else {
            return Vec::new();
        };
        let lines = self.notes.lines(id).unwrap_or_default();
        search::marks(lines, &query, &mut self.matcher)
    }

    // ---- Exporting (REQ-1137) ----

    /// Whether [`Desk::sheets`] has any of the notes of a place, or [`Desk::all_sheets`] any at all.
    pub fn has_sheets(&self, place: Place) -> bool {
        let list = self.library().list(place);
        let mut lines = list.iter().filter_map(|h| self.notes.lines(h.id));
        lines.any(|lines| title(lines) != Title::Empty)
    }

    /// These notes as they are now. One with nothing in it is left out.
    pub fn sheets(&self, ids: &[NoteId]) -> Vec<Vec<Line>> {
        let lines = ids.iter().filter_map(|id| self.notes.lines(*id));
        lines
            .filter(|lines| title(lines) != Title::Empty)
            .map(<[Line]>::to_vec)
            .collect()
    }

    /// All notes by their folders, 未分类 first. 最近删除 is not among them, nor is a folder without notes.
    pub fn all_sheets(&self) -> Vec<(String, Vec<Vec<Line>>)> {
        let library = self.library();
        // A few folders need no extra table. For many, partition the ordered list once:
        // every folder uses the same ordering as All, including ties.
        if library.folders().len() > 32 {
            let mut groups: HashMap<_, Vec<_>> = HashMap::new();
            for head in library.list(Place::All) {
                groups
                    .entry(library.folder_of(head))
                    .or_default()
                    .push(head.id);
            }
            let own = library
                .folders()
                .iter()
                .map(|f| (Some(f.id), f.name.as_str()));
            return std::iter::once((None, UNFILED_EXPORTED))
                .chain(own)
                .filter_map(|(folder, name)| {
                    let notes = self.sheets(groups.get(&folder)?);
                    (!notes.is_empty()).then(|| (name.to_owned(), notes))
                })
                .collect();
        }

        let own = library.folders().iter();
        let own = own.map(|f| (Place::Folder(f.id), f.name.as_str()));
        std::iter::once((Place::Unfiled, UNFILED_EXPORTED))
            .chain(own)
            .map(|(place, name)| {
                let ids: Vec<NoteId> = library.list(place).iter().map(|h| h.id).collect();
                (name.to_owned(), self.sheets(&ids))
            })
            .filter(|(_, notes)| !notes.is_empty())
            .collect()
    }

    // ---- What is done with notes ----

    /// REQ-1132. The number of notes that are in 最近删除 now: [`Desk::take_back`] undoes it. A blank one is just gone.
    pub fn trash(&mut self, ids: &[NoteId], now: Now) -> usize {
        self.with_list(|desk| {
            desk.removed = desk.notes.trash(ids, now);
            desk.forget_if_gone(ids);
        });
        self.removed.len()
    }

    /// The number of notes that [`Desk::take_back`] brings back now.
    pub fn to_take_back(&self) -> usize {
        self.removed.len()
    }

    /// Undoes the last deletion, once.
    pub fn take_back(&mut self, now: Now) {
        let removed = std::mem::take(&mut self.removed);
        self.with_list(|desk| {
            desk.notes.restore(&removed, now);
            // A search finds them again.
            desk.search_more();
        });
        let list = self.list();
        let restored = membership(&removed, list.len());
        if let Some(first) = list.into_iter().find(restored) {
            self.show(Some(first));
        }
    }

    /// REQ-1133.
    pub fn restore(&mut self, ids: &[NoteId], now: Now) {
        self.with_list(|desk| desk.notes.restore(ids, now));
        let restored = membership(ids, self.removed.len());
        self.removed.retain(|id| !restored(id));
    }

    /// REQ-1134, after the person confirmed.
    pub fn delete(&mut self, ids: &[NoteId], now: Now) {
        self.with_list(|desk| desk.notes.delete(ids, now));
        self.after_deleting();
    }

    /// REQ-1133: to be called when the day may have changed.
    pub fn expire(&mut self, now: Now) {
        self.with_list(|desk| desk.notes.expire(now));
        self.after_deleting();
    }

    fn after_deleting(&mut self) {
        self.forget_indexes();
        let head = self.notes.library().lookup(self.removed.len());
        self.removed.retain(|id| head(*id).is_some());
    }

    /// REQ-1129.
    pub fn pin(&mut self, ids: &[NoteId], pinned: bool, now: Now) {
        self.notes.pin(ids, pinned, now);
    }

    /// REQ-1126.
    pub fn move_to(&mut self, ids: &[NoteId], folder: Option<FolderId>, now: Now) {
        self.with_list(|desk| desk.notes.move_to(ids, folder, now));
    }

    /// REQ-1125: a new folder, which is looked at.
    pub fn create_folder(&mut self, name: &str, now: Now) -> Result<FolderId, FolderError> {
        let id = self.notes.create_folder(name, now)?;
        self.clear_search();
        self.go_to(Place::Folder(id));
        Ok(id)
    }

    /// REQ-1125.
    pub fn rename_folder(&mut self, id: FolderId, name: &str, now: Now) -> Result<(), FolderError> {
        self.notes.rename_folder(id, name, now)
    }

    /// REQ-1125.
    pub fn move_folder(&mut self, id: FolderId, to: usize, now: Now) -> Result<(), FolderError> {
        self.notes.move_folder(id, to, now)
    }

    /// REQ-1127, after the person confirmed.
    pub fn delete_folder(&mut self, id: FolderId, now: Now) -> Result<(), FolderError> {
        let mut result = Ok(());
        self.with_list(|desk| {
            result = desk.notes.delete_folder(id, now);
            if result.is_ok() {
                if desk.place == Place::Folder(id) {
                    desk.place = Place::All;
                }
                // Its notes are in 最近删除 now, which may be what is searched.
                desk.search_more();
                // What 撤销 would bring back is not only the last deletion any more.
                desk.removed.clear();
            }
        });
        self.forget_indexes();
        result
    }

    /// Does what changes the list, and shows another note when the one shown is not in it any more.
    fn with_list(&mut self, change: impl FnOnce(&mut Desk)) {
        let before = self.list();
        // A note in 最近删除 is shown by a reader, any other by its own editor. One that is gone is left to `settle`, which
        // knows by it where the list was.
        let trashed = self.shown_is_trashed();
        change(self);
        if self.open {
            if self
                .shown_is_trashed()
                .is_some_and(|now| Some(now) != trashed)
            {
                self.show_as_it_is(self.shown);
            }
            self.settle(&before);
        }
    }

    /// `None` when no note is shown, or the one shown is gone.
    fn shown_is_trashed(&self) -> Option<bool> {
        let head = self.shown.and_then(|id| self.library().head(id));
        head.map(|h| h.trashed.is_some())
    }
}

// Keep short scans cheap. Only membership uses the set, never the order of either list.
fn membership(ids: &[NoteId], probes: usize) -> impl Fn(&NoteId) -> bool + '_ {
    let set = (ids.len().min(probes) >= 64).then(|| ids.iter().copied().collect::<HashSet<_>>());
    move |id| match &set {
        Some(set) => set.contains(id),
        None => ids.contains(id),
    }
}

fn index_of<'a>(
    indexes: &'a mut HashMap<NoteId, Index>,
    notes: &Notes,
    id: NoteId,
) -> &'a mut Index {
    let made = || Index::new(notes.lines(id).unwrap_or_default());
    indexes.entry(id).or_insert_with(made)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::TRASH_DAYS;
    use std::cell::Cell;

    fn empty_desk() -> Desk {
        let next = Cell::new(0_u128);
        Desk::new(
            move || {
                next.set(next.get() + 1);
                next.get().to_le_bytes()
            },
            None,
        )
    }

    #[test]
    fn undo_keeps_edited_search_hits_and_drops_deleted_ones() {
        let now = Now { date: 1, tick: 0 };
        let mut desk = empty_desk();
        for _ in 0..80 {
            desk.add_text("meeting", now).unwrap();
        }
        for _ in 0..2 {
            desk.add_text("other", now).unwrap();
        }
        desk.open();
        desk.search("meeting");
        desk.edit(now, |e| {
            e.select_all();
            e.type_text("changed").unwrap();
        })
        .unwrap();
        let mut expected = desk.list();
        assert_eq!(expected.len(), 80);
        let gone = expected.remove(10);
        desk.trash(&[gone], now);
        desk.delete(&[gone], now);
        let restored = expected[20];
        desk.trash(&[restored], now);
        desk.take_back(now);
        assert_eq!(desk.list(), expected);
        assert_eq!(desk.shown(), Some(restored));
        assert!(!desk.search.hits.contains(&gone));
    }

    #[test]
    fn a_large_selection_keeps_its_order_and_anchor_until_expiry() {
        let now = Now { date: 1, tick: 0 };
        let mut desk = empty_desk();
        for _ in 0..160 {
            desk.add_text("note", now).unwrap();
        }
        desk.open();
        desk.search("note");
        let list = desk.list();
        desk.choose(list[20], Choice::Only);
        desk.choose_all();
        desk.expire(now);
        desk.move_to(&list, Some(FolderId([0; 16])), now);
        assert_eq!(desk.chosen(), list);
        assert_eq!(desk.shown(), Some(list[20]));

        let mut batch = list[30..110].to_vec();
        batch.extend([list[30], NoteId([0; 16])]);
        assert_eq!(desk.trash(&batch, now), 80);
        let kept: Vec<_> = list
            .iter()
            .copied()
            .filter(|id| !batch.contains(id))
            .collect();
        assert_eq!(desk.chosen(), kept);
        assert_eq!(desk.chosen, kept);
        assert_eq!(desk.from, Some(list[20]));
        assert!(desk.indexes.contains_key(&list[30]));
        assert!(desk.search.hits.contains(&list[30]));

        desk.go_to(Place::Trash);
        desk.choose_all();
        desk.expire(Now {
            date: now.date + TRASH_DAYS * 86_400_000,
            tick: 1,
        });
        assert!(desk.chosen().is_empty());
        assert_eq!(desk.shown(), None);
        assert_eq!(desk.to_take_back(), 0);
        assert_eq!(desk.trash(&batch, now), 0);
        assert!(!desk.search.hits.contains(&list[30]));
    }

    #[test]
    fn removing_a_long_range_looks_below_then_above_the_shown_note() {
        let now = Now { date: 1, tick: 0 };
        let mut desk = empty_desk();
        for _ in 0..240 {
            desk.add_text("note", now).unwrap();
        }
        desk.open();
        let list = desk.list();
        desk.choose(list[80], Choice::Only);
        desk.trash(&list[80..160], now);
        assert_eq!(desk.chosen(), [list[160]]);
        desk.trash(&list[160..], now);
        assert_eq!(desk.chosen(), [list[79]]);
    }

    #[test]
    fn cleanup_keeps_only_existing_indexes_of_surviving_notes() {
        let mut desk = empty_desk();
        let now = Now { date: 1, tick: 0 };
        let later = Now {
            date: now.date + TRASH_DAYS * 86_400_000,
            tick: 1,
        };
        let old = desk.add_text("note one", now).unwrap();
        let recent = desk.add_text("note two", now).unwrap();
        let edited = desk.add_text("note three", now).unwrap();
        assert_eq!(desk.find("note", 3).len(), 3);
        desk.trash(&[old], now);
        desk.trash(&[recent], later);
        assert!(desk.open_on(edited));
        desk.edit(later, |e| {
            e.select_all();
            e.type_text("changed")
        });
        desk.add_text("unindexed", later).unwrap();
        desk.close();
        assert_eq!(desk.indexes.len(), 2);
        assert!(desk.indexes.contains_key(&old));
        assert!(desk.indexes.contains_key(&recent));

        desk.expire(later);
        assert_eq!(desk.indexes.len(), 1);
        assert!(desk.indexes.contains_key(&recent));
        desk.restore(&[recent], later);
        desk.delete(&[recent, old], later);
        assert!(desk.indexes.contains_key(&recent));
        assert_eq!(desk.find("changed", 1)[0].id, edited);
        desk.trash(&[recent], later);
        desk.delete(&[recent], later);
        assert!(!desk.indexes.contains_key(&recent));
        assert!(desk.indexes.contains_key(&edited));
    }
}
