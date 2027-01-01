//! Folders, the order of the notes, and 最近删除 (specs 2.4 and 2.5). It knows the notes' heads, never their lines.
//!
//! Every method that changes notes gives back the ids of the notes it changed: those are the files to save.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use crate::note::{FolderId, Head, NoteId};
use ft_common::lang::Text;

/// REQ-1133.
pub const TRASH_DAYS: u64 = 30;
const DAY: u64 = 24 * 60 * 60 * 1000;

/// REQ-1124: the entries that are always there, whose names no folder can have.
pub const ALL: Text = Text::new("全部笔记", "All Notes");
pub const UNFILED: Text = Text::new("未分类", "Uncategorized");
/// What the folder of its notes is called when they are exported: the same in both languages, as the name of any file is
/// (04's REQ-442).
pub const UNFILED_EXPORTED: &str = UNFILED.both()[0];
pub const TRASH: Text = Text::new("最近删除", "Recently Deleted");

/// REQ-442: neither name of a fixed place, whichever the language shows.
pub(crate) fn reserved_folder_names() -> impl Iterator<Item = String> {
    [ALL, UNFILED, TRASH]
        .into_iter()
        .flat_map(Text::both)
        .map(str::to_lowercase)
}

#[derive(Clone, PartialEq, Eq)]
pub struct Folder {
    pub id: FolderId,
    pub name: String,
    /// REQ-1157: the folders that became one with this one, because two computers had given them one name. A note that still
    /// names one of them is in here: a computer that was not connected may write such a note much later.
    pub also: Vec<FolderId>,
}

/// Never the name (SAFE-1105).
impl std::fmt::Debug for Folder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Folder({}, {} bytes)", self.id, self.name.len())
    }
}

/// What the list shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    All,
    Unfiled,
    Folder(FolderId),
    Trash,
}

/// REQ-1125: why a folder cannot be made or renamed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderError {
    EmptyName,
    NameTaken,
    /// There is a folder with this id: make another id.
    IdTaken,
    /// The folders' file could not be read, or was not read yet, and must stay as it is (SAFE-1102, SAFE-1103).
    Unreadable,
}

#[derive(Default)]
pub struct Library {
    folders: Vec<Folder>,
    // Only membership matters here. Renaming and reordering leave the index valid.
    folder_ids: OnceLock<HashSet<FolderId>>,
    /// Some folder is more than one: see [`Folder::also`]. Most people never have such a folder.
    joined: bool,
    heads: Vec<Head>,
    // Positions in heads, kept only while the notes window is open.
    all_order: OnceLock<Vec<usize>>,
}

fn list_key(h: &Head) -> impl Ord {
    (!h.pinned, Reverse(h.modified), Reverse(h.created), h.id)
}

// For a few ids a short scan costs less than building a table for one operation.
const BULK: usize = 64;

fn selection(ids: &[NoteId]) -> impl Fn(&NoteId) -> bool + '_ {
    let set = (ids.len() >= BULK).then(|| ids.iter().copied().collect::<HashSet<_>>());
    move |id| match &set {
        Some(set) => set.contains(id),
        None => ids.contains(id),
    }
}

impl Library {
    pub fn new(folders: Vec<Folder>, heads: Vec<Head>) -> Library {
        Library {
            joined: folders.iter().any(|f| !f.also.is_empty()),
            folders,
            folder_ids: OnceLock::new(),
            heads,
            all_order: OnceLock::new(),
        }
    }

    /// In the order the user gave them.
    pub fn folders(&self) -> &[Folder] {
        &self.folders
    }

    pub fn head(&self, id: NoteId) -> Option<&Head> {
        self.heads.iter().find(|h| h.id == id)
    }

    /// Look up many heads with the same first match as `head`.
    pub(crate) fn lookup<'a>(&'a self, count: usize) -> impl Fn(NoteId) -> Option<&'a Head> {
        let index = (count >= BULK).then(|| {
            let mut index = HashMap::with_capacity(self.heads.len());
            for head in &self.heads {
                index.entry(head.id).or_insert(head);
            }
            index
        });
        move |id| match &index {
            Some(index) => index.get(&id).copied(),
            None => self.head(id),
        }
    }

    /// Only the ids in `needed` will be queried. A sparse batch can stop at their first matches.
    pub(crate) fn lookup_needed<'a>(
        &'a self,
        count: usize,
        needed: impl Iterator<Item = NoteId>,
    ) -> impl Fn(NoteId) -> Option<&'a Head> {
        let mut index = HashMap::new();
        let all = if (BULK..self.heads.len()).contains(&count) {
            index.reserve(count);
            index.extend(needed.map(|id| (id, None)));
            let mut missing = index.len();
            for head in &self.heads {
                if missing == 0 {
                    break;
                }
                if let Some(slot @ None) = index.get_mut(&head.id) {
                    *slot = Some(head);
                    missing -= 1;
                }
            }
            None
        } else {
            Some(self.lookup(count))
        };
        move |id| match &all {
            Some(lookup) => lookup(id),
            None => index.get(&id).copied().flatten(),
        }
    }

    // A change can shift positions, reorder notes or change which ones are in All.
    fn heads_mut(&mut self) -> &mut Vec<Head> {
        self.forget_order();
        &mut self.heads
    }

    pub(crate) fn forget_order(&mut self) {
        self.all_order.take();
    }

    /// Adds a note, in place of the one with its id if there is one: that is one file.
    pub fn add(&mut self, head: Head) {
        let heads = self.heads_mut();
        heads.retain(|h| h.id != head.id);
        heads.push(head);
    }

    /// Takes out a note that was never written (REQ-1106).
    pub fn remove(&mut self, id: NoteId) {
        self.heads_mut().retain(|h| h.id != id);
    }

    pub fn into_heads(self) -> Vec<Head> {
        self.heads
    }

    /// The folder a note is shown in: none when its folder does not exist.
    pub fn folder_of(&self, head: &Head) -> Option<FolderId> {
        let id = head.folder?;
        if self.has_folder(id) {
            return Some(id);
        }
        if !self.joined {
            return None;
        }
        let holds = |f: &&Folder| f.also.contains(&id);
        self.folders.iter().find(holds).map(|f| f.id)
    }

    fn has_folder(&self, id: FolderId) -> bool {
        // Scanning a few folders is cheaper than hashing each note's folder id.
        if self.folders.len() <= 32 {
            return self.index(id).is_some();
        }
        self.folder_ids
            .get_or_init(|| self.folders.iter().map(|f| f.id).collect())
            .contains(&id)
    }

    /// The open window needs the same order for navigation and drawing.
    pub(crate) fn window_all(&self) -> impl Iterator<Item = &Head> {
        let order = self.all_order.get_or_init(|| {
            let mut order: Vec<_> = (0..self.heads.len())
                .filter(|&i| self.holds(Place::All, &self.heads[i]))
                .collect();
            order.sort_by_key(|&i| list_key(&self.heads[i]));
            order
        });
        order.iter().map(|&i| &self.heads[i])
    }

    /// REQ-1128: pinned notes first, then the one changed last.
    pub fn list(&self, place: Place) -> Vec<&Head> {
        if place == Place::All && self.all_order.get().is_some() {
            return self.window_all().collect();
        }
        if let Place::Folder(id) = place {
            if !self.has_folder(id) {
                return Vec::new();
            }
        }
        let mut heads: Vec<&Head> = self.heads.iter().filter(|h| self.holds(place, h)).collect();
        heads.sort_by_key(|h| list_key(h));
        heads
    }

    fn holds(&self, place: Place, head: &Head) -> bool {
        match place {
            Place::Trash => head.trashed.is_some(),
            _ if head.trashed.is_some() => false,
            Place::All => true,
            Place::Unfiled => self.folder_of(head).is_none(),
            // list already checked the folder exists.
            Place::Folder(id) => {
                head.folder == Some(id) || (self.joined && self.folder_of(head) == Some(id))
            }
        }
    }

    // ---- Notes ----

    /// The lines of a note changed.
    pub fn touch(&mut self, id: NoteId, now: u64) {
        self.change(&[id], |h| {
            h.trashed.is_none() && std::mem::replace(&mut h.modified, now) != now
        });
    }

    /// REQ-1129. Offer Unpin only when every selected id has a pinned head.
    pub fn all_pinned(&self, ids: &[NoteId]) -> bool {
        let pinned = |id: &NoteId| self.head(*id).is_some_and(|h| h.pinned);
        if ids.len() < BULK {
            return ids.iter().all(pinned);
        }
        // The list puts pinned notes first. Check both ends before building an index,
        // but still check the middle since callers can supply ids in any order.
        let last = ids.len() - 1;
        if !pinned(&ids[0]) || !pinned(&ids[last]) {
            return false;
        }
        let lookup = self.lookup_needed(ids.len(), ids.iter().copied());
        ids[1..last]
            .iter()
            .all(|&id| lookup(id).is_some_and(|h| h.pinned))
    }

    /// REQ-1129.
    pub fn pin(&mut self, ids: &[NoteId], pinned: bool) -> Vec<NoteId> {
        self.change(ids, |h| {
            h.trashed.is_none() && std::mem::replace(&mut h.pinned, pinned) != pinned
        })
    }

    /// REQ-1126. A folder that does not exist takes nothing.
    pub fn move_to(&mut self, ids: &[NoteId], folder: Option<FolderId>) -> Vec<NoteId> {
        if folder.is_some_and(|id| self.index(id).is_none()) {
            return Vec::new();
        }
        self.change(ids, |h| {
            h.trashed.is_none() && std::mem::replace(&mut h.folder, folder) != folder
        })
    }

    /// REQ-1132. [`Library::restore`] with the ids this gives back undoes it.
    pub fn trash(&mut self, ids: &[NoteId], now: u64) -> Vec<NoteId> {
        self.change(ids, |h| {
            let changed = h.trashed.is_none();
            h.trashed.get_or_insert(now);
            changed
        })
    }

    /// REQ-1133: back to the folder each note was in, or to 未分类 when that folder is gone.
    pub fn restore(&mut self, ids: &[NoteId]) -> Vec<NoteId> {
        let folders = self
            .folders
            .iter()
            .flat_map(|f| f.also.iter().chain([&f.id]));
        let folders: Vec<FolderId> = folders.copied().collect();
        // Restore accepts aliases too, so the primary folder_ids cache is not enough.
        if ids.len() >= BULK && folders.len() >= BULK {
            let index: HashSet<_> = folders.into_iter().collect();
            self.restore_in(ids, |id| index.contains(id))
        } else {
            self.restore_in(ids, |id| folders.contains(id))
        }
    }

    fn restore_in(&mut self, ids: &[NoteId], exists: impl Fn(&FolderId) -> bool) -> Vec<NoteId> {
        self.change(ids, |h| {
            let changed = h.trashed.take().is_some();
            if changed {
                h.with_folder = false;
                h.folder = h.folder.filter(&exists);
            }
            changed
        })
    }

    /// REQ-1134: takes notes in 最近删除 out for good, and gives back the ones whose files are to be deleted.
    pub fn forget(&mut self, ids: &[NoteId]) -> Vec<NoteId> {
        let selected = selection(ids);
        let mut gone = Vec::new();
        self.heads_mut().retain(|h| {
            if h.trashed.is_some() && selected(&h.id) {
                gone.push(h.id);
                return false;
            }
            true
        });
        gone
    }

    /// REQ-1133: the notes whose 30 days are over.
    pub fn expired(&self, now: u64) -> Vec<NoteId> {
        self.heads
            .iter()
            .filter(|h| days_left(h, now) == Some(0))
            .map(|h| h.id)
            .collect()
    }

    fn change(&mut self, ids: &[NoteId], mut edit: impl FnMut(&mut Head) -> bool) -> Vec<NoteId> {
        let selected = selection(ids);
        let heads = self.heads_mut().iter_mut().filter(|h| selected(&h.id));
        heads.filter_map(|h| edit(h).then_some(h.id)).collect()
    }

    // ---- Folders ----

    /// REQ-1125: a new folder, after the others.
    pub fn create_folder(&mut self, id: FolderId, name: &str) -> Result<(), FolderError> {
        let name = self.check_name(name, None)?;
        let taken = |f: &Folder| f.id == id || f.also.contains(&id);
        if self.folders.iter().any(taken) {
            return Err(FolderError::IdTaken);
        }
        let also = Vec::new();
        self.folders.push(Folder { id, name, also });
        self.folder_ids.take();
        Ok(())
    }

    /// REQ-1125.
    pub fn rename_folder(&mut self, id: FolderId, name: &str) -> Result<(), FolderError> {
        let name = self.check_name(name, Some(id))?;
        if let Some(at) = self.index(id) {
            self.folders[at].name = name;
        }
        Ok(())
    }

    /// REQ-1125: puts a folder at a place among the folders.
    pub fn move_folder(&mut self, id: FolderId, to: usize) {
        if let Some(at) = self.index(id) {
            let folder = self.folders.remove(at);
            self.folders.insert(to.min(self.folders.len()), folder);
        }
    }

    /// REQ-1127: the folder goes, and its notes go to 最近删除. They keep its id, which leads nowhere from now on, so
    /// they come back to 未分类.
    pub fn delete_folder(&mut self, id: FolderId, now: u64) -> Vec<NoteId> {
        let notes: Vec<NoteId> = self.list(Place::Folder(id)).iter().map(|h| h.id).collect();
        self.folders.retain(|f| f.id != id);
        self.folder_ids.take();
        self.change(&notes, |h| {
            h.trashed = Some(now);
            h.with_folder = true;
            true
        })
    }

    fn index(&self, id: FolderId) -> Option<usize> {
        self.folders.iter().position(|f| f.id == id)
    }

    /// The name without the white space around it, when a folder other than `own` can have it.
    fn check_name(&self, name: &str, own: Option<FolderId>) -> Result<String, FolderError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(FolderError::EmptyName);
        }
        let others = self
            .folders
            .iter()
            .filter(|f| Some(f.id) != own)
            .map(|f| f.name.to_lowercase());
        let wanted = name.to_lowercase();
        if reserved_folder_names().chain(others).any(|n| n == wanted) {
            return Err(FolderError::NameTaken);
        }
        Ok(name.to_owned())
    }
}

/// REQ-1133: the days a note stays in 最近删除, a part of a day counted as one. `None` for a note that is not there.
pub fn days_left(head: &Head, now: u64) -> Option<u64> {
    let gone = now.saturating_sub(head.trashed?);
    Some((TRASH_DAYS * DAY).saturating_sub(gone).div_ceil(DAY))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_order_matches_a_fresh_list_after_head_changes() {
        let id = |n| NoteId([n; 16]);
        let head = |n| Head {
            id: id(n),
            folder: None,
            pinned: false,
            created: 1,
            modified: 1,
            trashed: None,
            with_folder: false,
        };
        let mut library = Library::new(vec![], vec![head(3), head(1), head(2)]);
        let check = |library: &Library| {
            let fresh = Library::new(vec![], library.heads.clone());
            let expected = fresh.list(Place::All);
            assert_eq!(library.window_all().collect::<Vec<_>>(), expected);
            assert_eq!(library.list(Place::All), expected);
        };
        check(&library);
        library.touch(id(2), 5);
        check(&library);
        library.pin(&[id(3)], true);
        check(&library);
        library.trash(&[id(3), id(1)], 6);
        check(&library);
        library.restore(&[id(1)]);
        check(&library);
        // Removing a trashed head shifts the positions of live ones.
        library.forget(&[id(3)]);
        check(&library);
        library.add(head(1));
        check(&library);
        library.remove(id(2));
        check(&library);
    }

    #[test]
    fn only_the_open_window_keeps_the_order() {
        use crate::desk::Desk;
        use crate::notes::Now;
        use std::cell::Cell;

        let next = Cell::new(0_u128);
        let mut desk = Desk::new(
            move || {
                next.set(next.get() + 1);
                next.get().to_le_bytes()
            },
            None,
        );
        let now = Now { date: 1, tick: 0 };
        let a = desk.add_text("a", now).unwrap();
        let b = desk.add_text("b", now).unwrap();
        assert_eq!(desk.list(), [a, b]);
        assert!(desk.library().all_order.get().is_none());
        desk.open();
        desk.step(1, false);
        assert_eq!(desk.shown(), Some(b));
        assert!(desk.library().all_order.get().is_some());
        desk.close();
        assert_eq!(desk.library().list(Place::All).len(), 2);
        assert!(desk.library().all_order.get().is_none());
        desk.pin(&[b], true, now);
        assert!(desk.open_on(a));
        assert_eq!(desk.list(), [b, a]);
    }

    #[test]
    fn sparse_lookup_indexes_only_needed_ids_and_keeps_the_first_match() {
        let id = |n| NoteId([n; 16]);
        let mut heads: Vec<_> = (1..=65)
            .map(|n| Head {
                id: id(n),
                folder: None,
                pinned: false,
                created: 1,
                modified: 1,
                trashed: None,
                with_folder: false,
            })
            .collect();
        heads[1].id = id(1);
        heads[1].modified = 2;
        let library = Library::new(vec![], heads);
        let needed = [id(1), id(1), id(65), id(99)];
        let lookup = library.lookup_needed(64, needed.into_iter());
        for note in needed {
            assert_eq!(lookup(note), library.head(note));
        }
        assert_eq!(lookup(id(3)), None, "an unrelated head was indexed");
    }
}
