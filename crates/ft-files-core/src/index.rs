//! The index: the folders in a table, the names in blocks. Everything that changes it is quick; what takes longer,
//! reading folders and packing blocks, is handed out as work and its result brought back.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use crate::block::{
    self, header, push_header, runs, Block, Data, Done, Form, Job, Listing, Ready, Space, Trouble, BLOCK, HEAD,
};
use crate::name::{to_text, to_wide, DATED};
use crate::query::entry;
use crate::rules::{Rules, Zone};
use crate::tier::Tier;

pub(crate) const NONE: u32 = u32::MAX;
/// No path is this deep; a chain that is longer goes round in a circle, which a half-read move can cause.
const DEEPEST: usize = 20_000;

/// One folder, 32 bytes. Numbers of folders stay the same for as long as the folder is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Dir {
    /// Its number on its drive.
    pub file: [u32; 2],
    /// `NONE` for a root.
    pub parent: u32,
    /// Its name, or a root's full path, in `Index::texts`.
    pub name: u32,
    /// The block with its names, `MANY` when they are in several, `NONE` when it has none, `DENIED` when it cannot be
    /// read.
    pub block: u32,
    /// How many folders have it as their parent.
    pub folders: u32,
    pub entries: u32,
    state: u32,
}

pub(crate) const MANY: u32 = u32::MAX - 1;
pub(crate) const DENIED: u32 = u32::MAX - 2;
const REWRITES: u32 = (1 << 21) - 1;

impl Dir {
    fn new(drive: u8, file: u64, parent: u32, name: u32, zone: Zone) -> Dir {
        let file = [file as u32, (file >> 32) as u32];
        let mut d = Dir { file, parent, name, block: NONE, folders: 0, entries: 0, state: u32::from(drive) << 27 };
        d.set_zone(zone);
        d
    }
    pub fn file(&self) -> u64 {
        u64::from(self.file[0]) | u64::from(self.file[1]) << 32
    }
    pub fn drive(&self) -> u8 {
        (self.state >> 27) as u8
    }
    pub fn key(&self) -> (u8, u64) {
        (self.drive(), self.file())
    }
    pub fn rewrites(&self) -> u32 {
        self.state & REWRITES
    }
    pub fn zone(&self) -> Zone {
        Zone::ALL[(self.state >> 25 & 3).min(2) as usize]
    }
    fn set_zone(&mut self, z: Zone) {
        self.state = self.state & !(3 << 25) | (z as u32) << 25;
    }
    pub fn gone(&self) -> bool {
        self.state >> GONE & 1 == 1
    }
    /// It has folders that are not searched.
    fn partial(&self) -> bool {
        self.state >> PARTIAL & 1 == 1
    }
    /// It has a cache mark.
    fn cache(&self) -> bool {
        self.state >> CACHE & 1 == 1
    }
    /// A rule is, or was when the folder was read, about something below it.
    fn below(&self) -> bool {
        self.state >> BELOW & 1 == 1
    }
    fn set(&mut self, bit: u32, yes: bool) {
        self.state = self.state & !(1 << bit) | u32::from(yes) << bit;
    }
    pub(crate) fn state(&self) -> u32 {
        self.state
    }
    pub(crate) fn from_parts(p: [u32; 8]) -> Dir {
        Dir { file: [p[0], p[1]], parent: p[2], name: p[3], block: p[4], folders: p[5], entries: p[6], state: p[7] }
    }
}

const GONE: u32 = 24;
const PARTIAL: u32 = 23;
const CACHE: u32 = 22;
const BELOW: u32 = 21;

/// A drive, and how far its changes are known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    /// `C:`
    pub letter: String,
    pub serial: u64,
    pub journal: u64,
    pub next: i64,
}

pub struct Index {
    pub(crate) rules: Rules,
    pub(crate) tier: Tier,
    pub drives: Vec<Drive>,
    /// Folders by drive and file number whose changes are not in the index yet, for the program that goes on with it
    /// after a save. Those that are not in the index are left out when it is saved.
    pub unread: Vec<(u8, u64)>,
    pub(crate) dirs: Vec<Dir>,
    /// Folders by drive and file number: a sorted part and the ones since.
    pub(crate) sorted: Vec<u32>,
    pub(crate) recent: HashMap<(u8, u64), u32>,
    /// The names of folders, each once when many are read at the same time.
    pub(crate) texts: Vec<u8>,
    known: HashMap<Box<[u8]>, u32>,
    /// The length of `texts` when the names no folder has any more were last left out.
    pub(crate) texts_then: u32,
    pub(crate) many: HashMap<u32, Vec<(u32, u32)>>,
    /// A bit for each folder that has files with dates.
    pub(crate) dated: Vec<u64>,
    /// It comes from a file without dates.
    pub(crate) undated: bool,
    pub(crate) blocks: Vec<Option<Block>>,
    free: Vec<u32>,
    /// Numbers of folders that are gone and in no list any more.
    spare: Vec<u32>,
    /// The block being filled for each zone.
    pub(crate) open: [u32; 3],
    stamp: u32,
    pub(crate) space: Arc<Mutex<Space>>,
    /// Places the saved index still refers to.
    pub(crate) retired: Vec<(u64, u64)>,
    pub(crate) saved: Vec<(u64, u64)>,
    working: HashSet<u32>,
    /// Folders in which fewer folders were found than have them as their parent, with those that were found.
    short: HashMap<u32, HashSet<u32>>,
    /// Roots of an earlier choice. The walk from another root should come to them.
    old_roots: Vec<u32>,
    /// Folders whose path is another now, for which the rules are to be asked again about what is in them.
    again: HashSet<u32>,
    /// Folders were moved, removed or left out and not everything has been read since: a hit may be in none.
    pub(crate) moving: bool,
    names: u64,
    worn: bool,
    unwritten: bool,
}

/// A folder to begin at, one of `Rules::roots`.
pub struct Root {
    /// Its place in [`Index::drives`].
    pub drive: u8,
    pub file: u64,
    /// The full path as Windows has it, without a separator at the end.
    pub path: Vec<u16>,
}

/// Folders whose entries are to be read, by their numbers in the index.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ToRead(pub Vec<u32>);

impl Index {
    pub fn new(rules: Rules, tier: Tier) -> Index {
        Index {
            rules,
            tier,
            drives: Vec::new(),
            unread: Vec::new(),
            dirs: Vec::new(),
            sorted: Vec::new(),
            recent: HashMap::new(),
            texts: Vec::new(),
            known: HashMap::new(),
            texts_then: 0,
            many: HashMap::new(),
            dated: Vec::new(),
            undated: false,
            blocks: Vec::new(),
            free: Vec::new(),
            spare: Vec::new(),
            open: [NONE; 3],
            stamp: 0,
            space: Arc::default(),
            retired: Vec::new(),
            saved: Vec::new(),
            working: HashSet::new(),
            short: HashMap::new(),
            old_roots: Vec::new(),
            again: HashSet::new(),
            moving: false,
            names: 0,
            worn: false,
            unwritten: false,
        }
    }

    /// Completes an index read from a file.
    pub(crate) fn restored(mut self) -> Index {
        self.names = self.dirs.iter().filter(|d| !d.gone()).map(|d| u64::from(d.entries)).sum();
        self.free = (0..self.blocks.len() as u32).filter(|b| self.blocks[*b as usize].is_none()).collect();
        self.spare = (0..self.dirs.len() as u32).filter(|d| self.dirs[*d as usize].gone()).collect();
        self.stamp = self.blocks.iter().flatten().map(|b| b.stamp).max().unwrap_or(0);
        self
    }

    /// The number of files and folders.
    pub fn names(&self) -> u64 {
        self.names
    }

    pub fn tier(&self) -> Tier {
        self.tier
    }

    /// Something was rewritten so often that its count begins again: the index is to be built anew.
    pub fn worn(&self) -> bool {
        self.worn
    }

    /// Whether the files have no dates yet, the index being one from before there were any: every folder has to be read
    /// again. Said once.
    pub fn take_undated(&mut self) -> bool {
        std::mem::take(&mut self.undated)
    }

    /// Whether a folder has files whose dates are kept.
    pub fn has_dates(&self, folder: u32) -> bool {
        self.dated.get(folder as usize / 64).is_some_and(|w| w >> (folder % 64) & 1 == 1)
    }

    fn set_dated(&mut self, folder: u32, yes: bool) {
        let at = folder as usize / 64;
        if at >= self.dated.len() {
            if !yes {
                return;
            }
            self.dated.resize(at + 1, 0);
        }
        self.dated[at] = self.dated[at] & !(1 << (folder % 64)) | u64::from(yes) << (folder % 64);
    }

    // ---- folders

    pub(crate) fn text(&self, at: u32) -> &[u8] {
        text(&self.texts, at)
    }

    fn keep_text(&mut self, text: &[u8]) -> u32 {
        if let Some(at) = self.known.get(text) {
            return *at;
        }
        let at = self.texts.len() as u32;
        self.texts.extend((text.len() as u32).to_le_bytes());
        self.texts.extend(text);
        self.known.insert(text.into(), at);
        at
    }

    /// The folder with this number on a drive.
    pub fn folder(&self, drive: u8, file: u64) -> Option<u32> {
        let key = (drive, file);
        let found = self.recent.get(&key).copied().or_else(|| {
            let i = self.sorted.binary_search_by_key(&key, |d| self.dirs[*d as usize].key()).ok()?;
            Some(self.sorted[i])
        });
        found.filter(|d| !self.dirs[*d as usize].gone())
    }

    /// All folders of a drive, for reading them again.
    pub fn folders(&self, drive: u8) -> impl Iterator<Item = u32> + '_ {
        let all = self.dirs.iter().enumerate();
        all.filter(move |(_, d)| !d.gone() && d.drive() == drive).map(|(id, _)| id as u32)
    }

    /// How many names a folder has.
    pub fn entries(&self, folder: u32) -> u32 {
        self.dirs[folder as usize].entries
    }

    /// The number of folders this user may not read.
    pub fn denied(&self) -> u64 {
        self.dirs.iter().filter(|d| !d.gone() && d.block == DENIED).count() as u64
    }

    /// The drive and file number of a folder, for opening it.
    pub fn file(&self, folder: u32) -> Option<(u8, u64)> {
        self.dirs.get(folder as usize).filter(|d| !d.gone()).map(Dir::key)
    }

    fn chain(&self, folder: u32) -> Option<Vec<u32>> {
        let mut out = Vec::new();
        let mut at = folder;
        while at != NONE {
            let d = self.dirs.get(at as usize).filter(|d| !d.gone())?;
            out.push(d.name);
            if out.len() > DEEPEST {
                return None;
            }
            at = d.parent;
        }
        out.reverse();
        Some(out)
    }

    /// The full path as Windows has it; `None` when the folder or one over it is gone.
    pub fn path(&self, folder: u32) -> Option<Vec<u16>> {
        let parts: Vec<Vec<u16>> = self.chain(folder)?.into_iter().map(|n| to_wide(self.text(n))).collect();
        Some(parts.join(&u16::from(b'\\')))
    }

    /// The full path to show or compare.
    pub fn shown_path(&self, folder: u32) -> Option<String> {
        let parts: Vec<String> = self.chain(folder)?.into_iter().map(|n| to_text(self.text(n))).collect();
        Some(parts.join("\\"))
    }

    /// Whether what is in this folder can be shown: it has a path, and none of the folders of it is excluded. `known`
    /// has what was found out before: how many folders the path of each has, 0 when that was not asked yet.
    pub(crate) fn has_path(&self, folder: u32, known: &mut Vec<u16>) -> bool {
        const NO: u16 = u16::MAX;
        known.resize(self.dirs.len(), 0);
        let (mut chain, mut at) = (Vec::new(), folder);
        let mut depth = loop {
            match self.dirs.get(at as usize) {
                _ if at == NONE => break 0,
                Some(d) if !d.gone() && known[at as usize] == 0 => {
                    // It stands when the way up goes round in a circle and comes here again.
                    known[at as usize] = NO;
                    chain.push(at);
                    at = d.parent;
                }
                Some(d) if !d.gone() => break known[at as usize],
                _ => break NO,
            }
        };
        for id in chain.into_iter().rev() {
            let d = &self.dirs[id as usize];
            let left_out = || d.parent != NONE && self.is_excluded(d.parent, self.text(d.name));
            depth = if usize::from(depth) >= DEEPEST || left_out() { NO } else { depth + 1 };
            known[id as usize] = depth;
        }
        depth != NO
    }

    /// Whether the folder `name` in `folder` is one of those not to be searched.
    pub(crate) fn is_excluded(&self, folder: u32, name: &[u8]) -> bool {
        self.rules.excludes_any()
            && self
                .rules
                .excluded_in(&self.own_name(folder), || self.shown_path(folder))
                .contains(&&*to_text(name).to_lowercase())
    }

    fn own_name(&self, id: u32) -> Cow<'_, str> {
        let name = self.text(self.dirs[id as usize].name);
        // Only lone surrogates and escaped control characters need the index's decoder.
        std::str::from_utf8(name).map(Cow::Borrowed).unwrap_or_else(|_| Cow::Owned(to_text(name)))
    }

    fn is_below(&self, id: u32) -> bool {
        self.rules.below(&self.own_name(id), || self.shown_path(id))
    }

    /// The rules are asked about what is in the folder, with the path it has now. The folders of that path which a
    /// rule goes through are marked: should one of them move, what was said is to be asked again.
    fn mark_below(&mut self, id: u32) {
        let mut at = id;
        for n in 0..DEEPEST {
            if at == NONE || self.dirs[at as usize].gone() {
                break;
            }
            if self.is_below(at) {
                self.dirs[at as usize].set(BELOW, true);
            } else if n > 0 {
                break;
            }
            at = self.dirs[at as usize].parent;
        }
    }

    fn add(&mut self, drive: u8, file: u64, parent: u32, text: &[u8], zone: Zone) -> u32 {
        let name = self.keep_text(text);
        let mut dir = Dir::new(drive, file, parent, name, zone);
        let id = match self.spare.pop() {
            Some(id) => {
                // Its count goes on: old names with this number may still stand in a block.
                dir.state |= self.dirs[id as usize].rewrites();
                self.dirs[id as usize] = dir;
                id
            }
            None => {
                if self.dirs.len() == self.dirs.capacity() {
                    // Not twice as many as there are: that would take as much memory again for one new folder.
                    self.dirs.reserve_exact(self.dirs.len() / 32 + 1024);
                }
                self.dirs.push(dir);
                self.dirs.len() as u32 - 1
            }
        };
        self.recent.insert((drive, file), id);
        if parent != NONE {
            self.dirs[parent as usize].folders += 1;
        }
        id
    }

    /// A folder the walk begins at. A folder that is known already becomes one.
    fn add_root(&mut self, root: &Root, to_read: &mut ToRead) {
        let mut text = Vec::new();
        crate::name::push_entry(&mut text, true, &root.path);
        let text = entry(&text[1..]).0.to_vec();
        let Some(id) = self.folder(root.drive, root.file) else {
            to_read.0.push(self.add(root.drive, root.file, NONE, &text, Zone::Usual));
            return;
        };
        let name = self.keep_text(&text);
        self.leave_parent(id);
        let d = &mut self.dirs[id as usize];
        (d.parent, d.name) = (NONE, name);
    }

    fn leave_parent(&mut self, id: u32) {
        let parent = self.dirs[id as usize].parent;
        if parent != NONE {
            let p = &mut self.dirs[parent as usize];
            p.folders = p.folders.saturating_sub(1);
        }
    }

    /// The zone of the folder, whatever is in it; `None` when it is not searched.
    fn own_zone(&self, id: u32) -> Option<Zone> {
        let d = self.dirs[id as usize];
        if d.parent == NONE {
            self.rules.place(&self.own_name(id))
        } else {
            let parent = self.dirs[d.parent as usize].zone();
            self.rules.child(parent, &self.own_name(id), || self.shown_path(d.parent))
        }
    }

    /// The zone of what is in the folder; `None` when that is not searched.
    fn zone_of(&self, id: u32) -> Option<Zone> {
        let zone = self.own_zone(id)?;
        if self.dirs[id as usize].cache() {
            self.rules.cache()
        } else {
            Some(zone)
        }
    }

    // ---- names

    /// Takes in what a folder was found to have; `file` is what [`Index::file`] gave when it was read. The folders
    /// to read are those not known before, those whose zone is another now, and those that were moved when a rule is
    /// about something in them.
    pub fn replace(&mut self, id: u32, file: (u8, u64), listing: &Listing) -> ToRead {
        let mut to_read = ToRead::default();
        if self.file(id) != Some(file) {
            return to_read;
        }
        let moved_over = self.again.remove(&id);
        self.mark_below(id);
        self.dirs[id as usize].set(CACHE, listing.cache);
        let zone = self.zone_of(id);
        self.forget_names(id);
        let empty = Listing::default();
        // A folder that is not searched has no names here; its own is in the folder over it.
        let listing = if zone.is_some() { listing } else { &empty };
        let mut partial = zone.is_none();
        let zone = zone.unwrap_or(Zone::Secondary);
        self.dirs[id as usize].set_zone(zone);
        let excluded = self.rules.excluded_in(&self.own_name(id), || self.shown_path(id));
        let (kept, entries) = without(listing, &excluded);
        partial |= entries < listing.entries;
        self.write_names(id, zone, &kept, entries);
        if listing.denied {
            self.dirs[id as usize].block = DENIED;
        }

        let had = self.dirs[id as usize].folders;
        let mut still = 0;
        let mut here = HashSet::new();
        let drive = file.0;
        for (at, file) in &listing.folders {
            let (name, _, _) = entry(&listing.kept[*at as usize + 1..]);
            let child_zone = self.rules.child(zone, &to_text(name), || self.shown_path(id));
            let known = self.folder(drive, *file).filter(|c| *c != id);
            let Some(child_zone) = child_zone else {
                partial = true;
                continue;
            };
            let Some(child) = known else {
                to_read.0.push(self.add(drive, *file, id, name, child_zone));
                continue;
            };
            here.insert(child);
            let mut moved = moved_over;
            if self.dirs[child as usize].parent == id {
                still += 1;
            } else {
                (moved, self.moving) = (true, true);
                self.leave_parent(child);
                self.dirs[child as usize].parent = id;
                self.dirs[id as usize].folders += 1;
            }
            if self.text(self.dirs[child as usize].name) != name {
                self.dirs[child as usize].name = self.keep_text(name);
                moved = true;
            }
            let was = self.dirs[child as usize];
            let below = moved && self.is_below(child);
            // One without names may have been left out where it was.
            let again = moved && (below || was.below() || (was.partial() && was.entries == 0));
            if again {
                self.dirs[child as usize].set(BELOW, below);
                (self.moving, _) = (true, self.again.insert(child));
            }
            if again || was.zone() != child_zone {
                self.dirs[child as usize].set_zone(child_zone);
                to_read.0.push(child);
            }
        }
        self.dirs[id as usize].set(PARTIAL, partial);
        if still < had {
            here.extend(&to_read.0);
            self.short.insert(id, here);
            self.moving = true;
        } else {
            self.short.remove(&id);
        }
        to_read
    }

    fn children(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        (0..self.dirs.len() as u32).filter(move |c| {
            let d = &self.dirs[*c as usize];
            d.parent == id && !d.gone()
        })
    }

    /// Takes the names of a folder away. The bytes stay until their block is written again.
    fn forget_names(&mut self, id: u32) {
        self.set_dated(id, false);
        let d = &mut self.dirs[id as usize];
        let places = match std::mem::replace(&mut d.block, NONE) {
            NONE | DENIED => return,
            MANY => self.many.remove(&id).unwrap_or_default(),
            one => vec![(one, d.entries)],
        };
        self.names -= u64::from(std::mem::take(&mut d.entries));
        let next = d.rewrites() + 1;
        self.worn |= next > REWRITES;
        d.state = d.state & !REWRITES | next & REWRITES;
        for (b, entries) in places {
            if let Some(block) = &mut self.blocks[b as usize] {
                block.dead += entries;
                if block.dead >= block.entries {
                    self.drop_block(b);
                }
            }
        }
    }

    fn drop_block(&mut self, b: u32) {
        let Some(block) = self.blocks[b as usize].take() else { return };
        self.retired.extend(block.place.map(|p| (p.at, u64::from(p.len))));
        self.open.iter_mut().filter(|o| **o == b).for_each(|o| *o = NONE);
        self.free.push(b);
    }

    fn write_names(&mut self, id: u32, zone: Zone, mut kept: &[u8], entries: u32) {
        let mut places: Vec<(u32, u32)> = Vec::new();
        let rewrites = self.dirs[id as usize].rewrites();
        if kept.contains(&DATED) {
            self.set_dated(id, true);
        }
        while !kept.is_empty() {
            let b = self.open_block(zone);
            let Some(Block { data: Data::Open(d), entries: count, len, .. }) = &mut self.blocks[b as usize] else {
                return;
            };
            let room = (BLOCK - d.len()).saturating_sub(HEAD);
            // A folder with few names goes to the next block whole; one with many fills this one.
            let (part, n) = if kept.len() <= room {
                (kept.len(), None)
            } else if kept.len() < BLOCK / 16 && !d.is_empty() {
                (0, None)
            } else {
                let (part, n) = split(kept, room);
                (part, Some(n))
            };
            if part > 0 {
                push_header(d, id, rewrites);
                d.extend(&kept[..part]);
                kept = &kept[part..];
                let n = n.unwrap_or(entries - places.iter().map(|p| p.1).sum::<u32>());
                *count += n;
                *len = d.len() as u32;
                places.push((b, n));
            }
            if !kept.is_empty() {
                self.close(zone);
            }
        }
        self.names += u64::from(entries);
        self.set_places(id, places);
    }

    fn set_places(&mut self, id: u32, places: Vec<(u32, u32)>) {
        let d = &mut self.dirs[id as usize];
        d.entries = places.iter().map(|p| p.1).sum();
        d.block = match &places[..] {
            [] => NONE,
            [one] => one.0,
            _ => MANY,
        };
        if places.len() > 1 {
            self.many.insert(id, places);
        } else {
            self.many.remove(&id);
        }
    }

    fn open_block(&mut self, zone: Zone) -> u32 {
        let open = self.open[zone as usize];
        if open != NONE {
            return open;
        }
        self.stamp = self.stamp.wrapping_add(1);
        let data = Data::Open(Vec::new());
        let block =
            Block { zone, len: 0, entries: 0, dead: 0, data, filter: Box::default(), place: None, stamp: self.stamp };
        let b = self.free.pop().unwrap_or(self.blocks.len() as u32);
        if b as usize == self.blocks.len() {
            self.blocks.push(None);
        }
        self.blocks[b as usize] = Some(block);
        self.open[zone as usize] = b;
        b
    }

    fn close(&mut self, zone: Zone) {
        let b = std::mem::replace(&mut self.open[zone as usize], NONE);
        if let Some(Some(block)) = self.blocks.get_mut(b as usize) {
            if let Data::Open(d) = &mut block.data {
                block.data = Data::Plain(std::mem::take(d).into());
            }
        }
    }

    /// A folder that was deleted. Its own folders are told of by themselves.
    pub fn deleted(&mut self, drive: u8, file: u64) {
        if let Some(id) = self.folder(drive, file) {
            if self.dirs[id as usize].folders > 0 {
                // A folder can only be deleted when it is empty: these were moved before.
                self.short.insert(id, HashSet::new());
                self.moving = true;
            }
            self.leave_parent(id);
            self.remove(id);
        }
    }

    fn remove(&mut self, id: u32) {
        self.forget_names(id);
        self.dirs[id as usize].set(GONE, true);
        let key = self.dirs[id as usize].key();
        self.recent.remove(&key);
        self.again.remove(&id);
    }

    /// To be called when every folder that was to be read has been: folders that turned up nowhere are gone, with
    /// everything in them.
    pub fn settle(&mut self) {
        let short = std::mem::take(&mut self.short);
        let old_roots = std::mem::take(&mut self.old_roots);
        self.moving = false;
        if short.is_empty() && old_roots.is_empty() {
            return;
        }
        let mut is_short = vec![false; self.dirs.len()];
        short.keys().for_each(|id| is_short[*id as usize] = true);
        let went = |c: &u32| {
            let d = &self.dirs[*c as usize];
            !d.gone() && d.parent != NONE && is_short[d.parent as usize] && !short[&d.parent].contains(c)
        };
        let mut lost: HashSet<u32> = (0..self.dirs.len() as u32).filter(went).collect();
        lost.extend(old_roots.iter().filter(|r| {
            let d = &self.dirs[**r as usize];
            !d.gone() && d.parent == NONE
        }));
        self.remove_trees(&lost);
    }

    fn remove_trees(&mut self, tops: &HashSet<u32>) {
        if tops.is_empty() {
            return;
        }
        // 0: not looked at, 1: stays, 2: goes.
        let mut fate = vec![0u8; self.dirs.len()];
        let mut chain = Vec::new();
        for id in 0..self.dirs.len() as u32 {
            let mut at = id;
            let end = loop {
                if at == NONE || chain.len() > DEEPEST {
                    break 1;
                }
                match fate[at as usize] {
                    0 if tops.contains(&at) => break 2,
                    0 => {
                        chain.push(at);
                        at = self.dirs[at as usize].parent;
                    }
                    known => break known,
                }
            };
            chain.drain(..).for_each(|c| fate[c as usize] = end);
            if tops.contains(&id) {
                fate[id as usize] = 2;
            }
        }
        for id in 0..self.dirs.len() as u32 {
            let d = self.dirs[id as usize];
            if fate[id as usize] != 2 || d.gone() {
                continue;
            }
            self.leave_parent(id);
            self.remove(id);
        }
    }

    // ---- another choice

    /// Another range, or other folders, with the roots that belong to them. What is no longer searched is gone at
    /// once. The folders to read are new roots, those that held something left out before or do so now, and those whose
    /// zone is another.
    pub fn set_rules(&mut self, rules: Rules, roots: &[Root]) -> ToRead {
        self.rules = rules;
        self.moving = true;
        let mut to_read = ToRead::default();
        roots.iter().for_each(|r| self.add_root(r, &mut to_read));
        let now: HashSet<u32> = roots.iter().filter_map(|r| self.folder(r.drive, r.file)).collect();
        self.old_roots = self.children(NONE).filter(|d| !now.contains(d)).collect();
        // Each folder after the one over it.
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Visit {
            New,
            Seen,
            Cache,
        }
        let mut visit = vec![Visit::New; self.dirs.len()];
        let mut has_caches = false;
        let mut lost = HashSet::new();
        let mut chain = Vec::new();
        for id in 0..self.dirs.len() as u32 {
            let mut at = id;
            while at != NONE && visit[at as usize] == Visit::New && chain.len() <= DEEPEST {
                chain.push(at);
                visit[at as usize] = Visit::Seen;
                at = self.dirs[at as usize].parent;
            }
            while let Some(d) = chain.pop() {
                let dir = self.dirs[d as usize];
                if dir.gone() {
                    continue;
                }
                let below = self.is_below(d);
                self.dirs[d as usize].set(BELOW, below);
                match self.zone_of(d) {
                    // A cache: the folder itself stays, and is looked at again when its mark goes.
                    None if self.own_zone(d).is_some() => {
                        self.forget_names(d);
                        self.dirs[d as usize].set(PARTIAL, true);
                        visit[d as usize] = Visit::Cache;
                        has_caches = true;
                    }
                    None => {
                        lost.insert(d);
                        if dir.parent != NONE {
                            self.dirs[dir.parent as usize].set(PARTIAL, true);
                        }
                    }
                    Some(zone) => {
                        let excluded = self.rules.excluded_in(&self.own_name(d), || self.shown_path(d));
                        if zone != dir.zone() || dir.partial() || !excluded.is_empty() {
                            self.dirs[d as usize].set_zone(zone);
                            to_read.0.push(d);
                        }
                    }
                }
            }
        }
        // Find the children of all caches in one pass. A move can put a child before its parent in the table.
        if has_caches {
            for (id, dir) in self.dirs.iter().enumerate() {
                if !dir.gone() && dir.parent != NONE && visit[dir.parent as usize] == Visit::Cache {
                    lost.insert(id as u32);
                }
            }
        }
        self.remove_trees(&lost);
        to_read.0.retain(|d| !self.dirs[*d as usize].gone());
        to_read.0.sort_unstable();
        to_read.0.dedup();
        to_read
    }

    /// Another tier: the work [`Index::job`] hands out from now on brings the names into its form.
    pub fn set_tier(&mut self, tier: Tier) {
        self.tier = tier;
    }

    // ---- work

    fn form(&self, zone: Zone) -> Form {
        match self.tier {
            Tier::Plain => Form::Plain,
            Tier::Packed => Form::Packed,
            Tier::Drive if zone == Zone::Personal => Form::Plain,
            Tier::Drive => Form::Away,
        }
    }

    /// The next block to pack, to write, to bring into another form or to rid of dead names. `None`: nothing to do,
    /// or everything is being worked on.
    pub fn job(&mut self) -> Option<Job> {
        let (b, form) = (0..self.blocks.len() as u32).find_map(|b| {
            let block = self.blocks[b as usize].as_ref()?;
            if self.working.contains(&b) || matches!(block.data, Data::Open(_)) {
                return None;
            }
            if block.dead > block.entries / 2 {
                return Some((b, None));
            }
            let want = self.form(block.zone);
            let fits = match &block.data {
                Data::Plain(_) => want == Form::Plain,
                Data::Packed(_) => want == Form::Packed || (want == Form::Away && self.unwritten),
                _ => want == Form::Away,
            };
            let ready = !block.filter.is_empty() && (block.place.is_some() || self.unwritten);
            (!fits || !ready).then_some((b, Some(want)))
        })?;
        let block = self.blocks[b as usize].as_ref()?;
        self.working.insert(b);
        Some(Job {
            block: b,
            stamp: block.stamp,
            data: block.data.clone(),
            place: block.place,
            len: block.len,
            filtered: !block.filter.is_empty(),
            form,
            space: self.space.clone(),
        })
    }

    /// Takes the result of a [`Job`]. After an error the same work would be handed out again: the index is damaged and
    /// has to be built anew.
    pub fn finish(&mut self, done: Done) -> Result<(), Trouble> {
        self.working.remove(&done.block);
        let same = self.blocks[done.block as usize].as_mut().filter(|b| b.stamp == done.stamp);
        let ready = done.result;
        let Some(block) = same else {
            // Its names went while it was worked on.
            if let Ok(Ready::Kept { place: Some(p), written: true, .. }) = ready {
                self.space.lock().unwrap_or_else(|e| e.into_inner()).give(p.at, u64::from(p.len));
            }
            return Ok(());
        };
        match ready? {
            Ready::Kept { data, filter, place, failed, .. } => {
                block.data = data;
                block.filter = filter.unwrap_or_else(|| std::mem::take(&mut block.filter));
                block.place = place;
                self.unwritten |= failed;
            }
            Ready::Names(d) => self.move_live(done.block, &d),
        }
        Ok(())
    }

    /// Writes the live runs of a block again and drops it.
    fn move_live(&mut self, b: u32, d: &[u8]) {
        let mut live = Vec::new();
        runs(d, |at, end| live.extend(header(&d[at..]).filter(|h| self.is_live(*h)).map(|h| (h.0, at + HEAD, end))));
        for (id, at, end) in live {
            let dir = self.dirs[id as usize];
            let all = match dir.block {
                MANY => self.many.get(&id).cloned().unwrap_or_default(),
                one => vec![(one, dir.entries)],
            };
            // What it has in this block is taken off with the first run and added run by run.
            self.names -= all.iter().filter(|p| p.0 == b).map(|p| u64::from(p.1)).sum::<u64>();
            let mut n = 0;
            block::entries(&d[at..end], |_, _, _, _| n += 1);
            self.write_names(id, dir.zone(), &d[at..end], n);
            let moved = match self.dirs[id as usize].block {
                MANY => self.many.get(&id).cloned().unwrap_or_default(),
                one => vec![(one, n)],
            };
            let rest = all.into_iter().filter(|p| p.0 != b);
            self.set_places(id, rest.chain(moved).collect());
        }
        self.drop_block(b);
    }

    pub(crate) fn is_live(&self, (id, rewrites): (u32, u32)) -> bool {
        self.dirs.get(id as usize).is_some_and(|d| !d.gone() && d.rewrites() == rewrites)
    }

    /// Whether blocks could not be written, the drive being full for example; they are kept in memory.
    pub fn unwritten(&self) -> bool {
        self.unwritten
    }

    /// Blocks that could not be written are tried again.
    pub fn write_again(&mut self) {
        self.unwritten = false;
    }

    /// Most of the table is folders that are gone, after another choice for example. Their places are used again, but
    /// until then they take memory.
    pub fn is_loose(&self) -> bool {
        let gone = self.dirs.iter().filter(|d| d.gone()).count();
        gone > 4096 && gone * 2 > self.dirs.len()
    }

    /// Makes the table as small as it can be. Folders have other numbers afterwards, and every name is written again:
    /// nothing may be waiting to be read, and no [`Job`] may be out. After an error the index is damaged.
    pub fn tighten(&mut self, store: &dyn block::Store) -> Result<(), Trouble> {
        self.settle();
        let old = std::mem::take(&mut self.dirs);
        let mut to = vec![NONE; old.len()];
        for (id, d) in old.iter().enumerate().filter(|(_, d)| !d.gone()) {
            to[id] = self.dirs.len() as u32;
            let mut d = *d;
            d.state &= !REWRITES;
            d.entries = 0;
            d.block = if d.block == DENIED { DENIED } else { NONE };
            self.dirs.push(d);
        }
        for d in self.dirs.iter_mut().filter(|d| d.parent != NONE) {
            d.parent = to[d.parent as usize];
        }
        let blocks = std::mem::take(&mut self.blocks);
        (self.free, self.spare, self.open, self.names) = (Vec::new(), Vec::new(), [NONE; 3], 0);
        self.many = HashMap::new();
        self.dated = Vec::new();
        for b in blocks.iter().flatten() {
            let d = b.names(store)?;
            let mut live = Vec::new();
            runs(&d, |at, end| {
                let known = |h: &(u32, u32)| old.get(h.0 as usize).is_some_and(|d| !d.gone() && d.rewrites() == h.1);
                live.extend(header(&d[at..]).filter(known).map(|h| (to[h.0 as usize], at + HEAD, end)));
            });
            for (id, at, end) in live {
                self.add_run(id, &d[at..end]);
            }
            self.retired.extend(b.place.map(|p| (p.at, u64::from(p.len))));
        }
        self.texts_then = 0;
        self.sort();
        Ok(())
    }

    /// Adds names to those a folder has.
    fn add_run(&mut self, id: u32, kept: &[u8]) {
        let dir = self.dirs[id as usize];
        let had = match dir.block {
            NONE | DENIED => Vec::new(),
            MANY => self.many.get(&id).cloned().unwrap_or_default(),
            one => vec![(one, dir.entries)],
        };
        let mut n = 0;
        block::entries(kept, |_, _, _, _| n += 1);
        self.write_names(id, dir.zone(), kept, n);
        let new = match self.dirs[id as usize].block {
            MANY => self.many.get(&id).cloned().unwrap_or_default(),
            one => vec![(one, n)],
        };
        self.set_places(id, had.into_iter().chain(new).collect());
    }

    /// Check the IDs too: tightening can renumber folders, and a loaded table may be out of order.
    fn folders_in_order(&self) -> bool {
        let mut previous = None;
        for &id in &self.sorted {
            let Some(key) = self.file(id) else { return false };
            if previous.is_some_and(|p| p >= key) {
                return false;
            }
            previous = Some(key);
        }
        true
    }

    /// Puts the recent folders among the sorted ones.
    pub(crate) fn sort(&mut self) {
        self.spare = (0..self.dirs.len() as u32).filter(|d| self.dirs[*d as usize].gone()).collect();
        // File changes leave the order alone. Strict order and the live count prove every folder occurs once.
        let live = self.dirs.len() - self.spare.len();
        if !self.recent.is_empty() || self.sorted.len() != live || !self.folders_in_order() {
            let mut all: Vec<u32> = (0..self.dirs.len() as u32).filter(|d| !self.dirs[*d as usize].gone()).collect();
            all.sort_unstable_by_key(|d| self.dirs[*d as usize].key());
            self.sorted = all;
        }
        self.recent = HashMap::new();
        self.known = HashMap::new();
        if self.texts.len() > self.texts_then as usize * 2 + (1 << 20) {
            let old = std::mem::take(&mut self.texts);
            for id in 0..self.dirs.len() {
                let d = self.dirs[id];
                let text = if d.gone() { &[] } else { text(&old, d.name) };
                self.dirs[id].name = self.keep_text(text);
            }
            self.known = HashMap::new();
            self.texts.shrink_to_fit();
            self.texts_then = self.texts.len() as u32;
        }
        self.dirs.shrink_to_fit();
    }

    /// What the index has in memory, in bytes, roughly.
    pub fn memory(&self) -> u64 {
        let block = |b: &Block| {
            let data = match &b.data {
                Data::Open(d) => d.capacity(),
                Data::Plain(d) | Data::Packed(d) => d.len(),
                Data::Away => 0,
            };
            data + b.filter.len() + size_of::<Block>()
        };
        let blocks: usize = self.blocks.iter().flatten().map(block).sum();
        let folders = self.dirs.capacity() * size_of::<Dir>() + self.sorted.len() * 4 + self.recent.capacity() * 24 + self.dated.capacity() * 8;
        (blocks + folders + self.texts.capacity()) as u64
    }

    /// The drive space the names take.
    pub fn stored(&self) -> u64 {
        self.space.lock().unwrap_or_else(|e| e.into_inner()).end()
    }

    /// Every file and folder with its path. For tests and for comparing the index with the drive.
    pub fn each(&self, store: &dyn block::Store, mut f: impl FnMut(&str, &[u8], bool)) -> Result<(), Trouble> {
        for b in self.blocks.iter().flatten() {
            let d = b.names(store)?;
            runs(&d, |at, end| {
                let Some(h) = header(&d[at..]).filter(|h| self.is_live(*h)) else { return };
                let Some(path) = self.shown_path(h.0) else { return };
                block::entries(&d[at + HEAD..end], |_, folder, name, _| f(&path, name, folder));
            });
        }
        Ok(())
    }
}

impl Block {
    /// The names, unpacked and read from the drive if need be.
    pub(crate) fn names(&self, store: &dyn block::Store) -> Result<std::borrow::Cow<'_, [u8]>, Trouble> {
        Ok(match &self.data {
            Data::Open(d) => d.as_slice().into(),
            Data::Plain(d) => (**d).into(),
            Data::Packed(p) => block::names(p, self.len)?.into(),
            Data::Away => block::names(&block::read(store, self.place.ok_or(Trouble)?)?, self.len)?.into(),
        })
    }
}

fn text(texts: &[u8], at: u32) -> &[u8] {
    let at = at as usize;
    let len = u32::from_le_bytes([texts[at], texts[at + 1], texts[at + 2], texts[at + 3]]) as usize;
    &texts[at + 4..at + 4 + len]
}

/// The entries of a folder without the folders in it that are not to be searched, whose names are given in lower case.
fn without<'a>(listing: &'a Listing, excluded: &[&str]) -> (std::borrow::Cow<'a, [u8]>, u32) {
    if excluded.is_empty() {
        return (listing.kept.as_slice().into(), listing.entries);
    }
    let (mut kept, mut n, mut at) = (Vec::with_capacity(listing.kept.len()), 0, 0);
    while at < listing.kept.len() {
        let (name, _, used) = entry(&listing.kept[at + 1..]);
        let end = at + 1 + used;
        if listing.kept[at] != crate::name::FOLDER || !excluded.contains(&&*to_text(name).to_lowercase()) {
            kept.extend(&listing.kept[at..end]);
            n += 1;
        }
        at = end;
    }
    (kept.into(), n)
}

/// As many whole entries as fit into `room` bytes: their length and number.
fn split(kept: &[u8], room: usize) -> (usize, u32) {
    let (mut at, mut n) = (0, 0);
    while at < kept.len() {
        let used = 1 + entry(&kept[at + 1..]).2;
        if at + used > room {
            break;
        }
        at += used;
        n += 1;
    }
    (at, n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{tests::choice, Range};

    #[test]
    fn saving_keeps_only_a_complete_order_of_live_folders() {
        let rules = || Rules::new(&choice(Range::All));
        let mut ix = Index::new(rules(), Tier::Plain);
        ix.drives.push(Drive { letter: "C:".into(), serial: 1, journal: 1, next: 0 });
        let root = ix.add(0, 1, NONE, b"C:", Zone::Usual);
        let a = ix.add(0, 8, root, b"a", Zone::Usual);
        let b = ix.add(0, 3, root, b"b", Zone::Usual);
        ix.sort();
        assert_eq!(ix.sorted, [root, b, a]);

        let mut listing = Listing::default();
        listing.push(false, &"new.txt".encode_utf16().collect::<Vec<_>>(), None);
        ix.replace(a, (0, 8), &listing);
        let mut saved = Vec::new();
        ix.save(&mut saved).unwrap();
        for stale in [vec![root, a, b], vec![root, b, b], vec![root, b], vec![root, b, NONE]] {
            ix.sorted = stale;
            let mut rebuilt = Vec::new();
            ix.save(&mut rebuilt).unwrap();
            assert_eq!(rebuilt, saved);
        }

        ix.deleted(0, 3);
        assert!(ix.recent.is_empty());
        ix.sort();
        assert_eq!(ix.sorted, [root, a]);
        assert_eq!(ix.add(0, 2, root, b"c", Zone::Usual), b);
        let mut changed = Vec::new();
        ix.save(&mut changed).unwrap();
        let reopened = Index::load(&changed[..], rules(), Tier::Plain).unwrap();
        assert_eq!(reopened.folder(0, 3), None);
        assert_eq!(reopened.folder(0, 2), Some(b));
        assert_eq!(reopened.folder(0, 8), Some(a));
    }

    #[test]
    fn exclusions_match_unicode_and_escaped_folder_names() {
        let mut c = choice(Range::All);
        let mut ix = Index::new(Rules::new(&c), Tier::Plain);
        let roots = [Root { drive: 0, file: 1, path: "C:".encode_utf16().collect() }];
        let root = ix.set_rules(Rules::new(&c), &roots).0[0];
        let mut listing = Listing::default();
        listing.push(true, &"CAFÉ".encode_utf16().collect::<Vec<_>>(), Some(2));
        listing.push(true, &[0xD800, 65, 0xDC00], Some(3));
        listing.push(true, &[1, 66, 31], Some(4));
        ix.replace(root, (0, 1), &listing);
        ix.settle();
        assert_eq!(ix.folders(0).count(), 4);

        c.excluded = vec![r"C:\café".into(), "C:\\\u{fffd}a\u{fffd}".into(), "C:\\\u{1}b\u{1f}".into()];
        assert_eq!(ix.set_rules(Rules::new(&c), &roots).0, [root]);
        assert_eq!(ix.folders(0).collect::<Vec<_>>(), [root]);
    }

    #[test]
    fn narrowing_keeps_the_caches_but_drops_their_trees() {
        fn read(ix: &mut Index, file: u64, entries: &[(&str, Option<u64>)]) {
            let mut listing = Listing::default();
            for &(name, number) in entries {
                listing.push(number.is_some(), &name.encode_utf16().collect::<Vec<_>>(), number);
            }
            ix.replace(ix.folder(0, file).unwrap(), (0, file), &listing);
        }

        let rules = |range| Rules::new(&choice(range));
        let roots = [Root { drive: 0, file: 1, path: "C:".encode_utf16().collect() }];
        let mut ix = Index::new(rules(Range::All), Tier::Plain);
        let root = ix.set_rules(rules(Range::All), &roots).0[0];
        // Move an older folder into a newer cache, so its number comes before its parent's.
        read(&mut ix, 1, &[("moved", Some(2))]);
        read(&mut ix, 1, &[("a", Some(3)), ("b", Some(4)), ("keep", Some(5))]);
        let mark = ("CACHEDIR.TAG", None);
        read(&mut ix, 3, &[mark, ("moved", Some(2)), ("gone", Some(6))]);
        read(&mut ix, 4, &[mark, ("nested", Some(7))]);
        read(&mut ix, 7, &[mark, ("inner", Some(8))]);
        read(&mut ix, 8, &[("hidden.txt", None)]);
        read(&mut ix, 5, &[("visible.txt", None)]);
        ix.deleted(0, 6);
        ix.settle();

        let [a, b, keep] = [3, 4, 5].map(|file| ix.folder(0, file).unwrap());
        assert!(ix.set_rules(rules(Range::Usual), &roots).0.is_empty());
        assert_eq!(ix.folders(0).collect::<Vec<_>>(), [root, a, b, keep]);
        assert_eq!([a, b, keep].map(|id| ix.entries(id)), [0, 0, 1]);
        assert_eq!(ix.names(), 4);
        assert_eq!(ix.shown_path(keep).as_deref(), Some(r"C:\keep"));
        assert!(ix.set_rules(rules(Range::Usual), &roots).0.is_empty());

        assert_eq!(ix.set_rules(rules(Range::All), &roots).0, [a, b]);
        read(&mut ix, 3, &[mark, ("moved", Some(2))]);
        assert_eq!(ix.shown_path(ix.folder(0, 2).unwrap()).as_deref(), Some(r"C:\a\moved"));
    }

    /// The search and the path agree on what is too deep, whichever folder is asked about first.
    #[test]
    fn a_path_is_there_for_the_search_when_it_can_be_shown() {
        let mut ix = Index::new(Rules::new(&choice(Range::All)), Tier::Plain);
        let name = ix.keep_text(b"a");
        let deep = DEEPEST as u32 + 3;
        // One in the other, then two that are in each other, and one in those.
        ix.dirs =
            (0..deep).map(|n| Dir::new(0, n.into(), n.checked_sub(1).unwrap_or(NONE), name, Zone::Usual)).collect();
        for (n, parent) in [(0, deep + 1), (1, deep), (2, deep)] {
            ix.dirs.push(Dir::new(0, u64::from(deep) + n, parent, name, Zone::Usual));
        }
        let ask = [0, 7, deep - 5, deep - 4, deep - 3, deep - 1, deep, deep + 1, deep + 2];
        let shown = ask.map(|d| ix.shown_path(d).is_some());
        assert_eq!(shown, [true, true, true, true, false, false, false, false, false]);
        for turn in 0..ask.len() {
            let mut known = Vec::new();
            for n in (turn..ask.len()).chain(0..turn) {
                assert_eq!(ix.has_path(ask[n], &mut known), shown[n], "{n} after {turn}");
            }
            let mut known = Vec::new();
            for n in (0..=turn).rev().chain((turn + 1..ask.len()).rev()) {
                assert_eq!(ix.has_path(ask[n], &mut known), shown[n], "{n} back from {turn}");
            }
        }
    }
}
