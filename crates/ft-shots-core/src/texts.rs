//! The text in pictures, as it is kept (REQ-1525, SAFE-1504). It is encrypted by whoever writes it to the drive.

use crate::query::push_folded;
use crate::{FileId, TextKey, Time};
use std::collections::{HashMap, HashSet};
use std::io;
use std::ops::Range;

/// Numbered files that hold the texts, each encrypted as a whole by who implements this.
pub trait Drawers: Send {
    fn list(&self) -> Vec<u32>;
    /// `None` when it is missing, damaged or of another account: it is dropped, and its pictures are read again.
    fn read(&self, drawer: u32) -> Option<Vec<u8>>;
    /// Takes the place of the one before in one step.
    fn write(&self, drawer: u32, plain: &[u8]) -> io::Result<()>;
    fn remove(&self, drawer: u32) -> io::Result<()>;
}

/// What became of reading a picture.
#[derive(Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Empty when there is none in it.
    Text(String),
    Failed,
}

/// A drawer takes no more texts from this size or number on. The size weighs two things: every text that is put or
/// deleted writes its drawer anew, and the first search reads them all. The number keeps a drawer of pictures without
/// text from growing far when they are read again in a language that finds some.
const FULL: usize = 128 << 10;
const MANY: usize = 128;

/// All texts. Which pictures were read stays in memory, the texts themselves only from a search until [`Texts::rest`]
/// (PERF-1504).
pub struct Texts {
    drawers: Box<dyn Drawers>,
    /// Those with something in them, by their numbers.
    used: Vec<Used>,
    /// By key.
    read: Vec<Read>,
    /// Tags, which [`Read`] has the numbers of. There are as many as languages were ever chosen.
    languages: Vec<Box<str>>,
    /// Drawers that still hold a second text of a picture that counts in another one: written anew by the next `keep`.
    again: Vec<u32>,
    loaded: Option<Loaded>,
}

struct Used {
    number: u32,
    bytes: usize,
    count: usize,
}

/// That a picture was read.
#[derive(Clone, Copy)]
struct Read {
    key: Key,
    drawer: u32,
    language: u16,
}

/// The texts in memory. They stay in the drawers they came in: thousands of small copies would take the first search
/// longer than looking through them.
#[derive(Default)]
struct Loaded {
    boxes: Vec<Open>,
    at: HashMap<TextKey, Spot>,
}

/// A drawer as it was read, and its texts folded, one after the other.
#[derive(Default)]
struct Open {
    plain: Vec<u8>,
    folded: String,
    /// How many texts of it are still used. The memory of one without any is free.
    used: usize,
}

struct Spot {
    open: usize,
    text: Range<usize>,
    folded: Range<usize>,
}

/// One text in memory.
#[derive(Clone, Copy)]
pub(crate) struct Text<'a> {
    plain: &'a [u8],
    pub folded: &'a str,
}

impl<'a> Text<'a> {
    pub fn as_written(self) -> &'a str {
        // It was text when the drawer was opened.
        std::str::from_utf8(self.plain).unwrap_or_default()
    }
}

impl Loaded {
    /// `false` when the drawer is damaged.
    fn add(&mut self, plain: Vec<u8>, is_here: impl Fn(&TextKey) -> bool) -> bool {
        let Some(list) = decode(&plain) else { return false };
        let mut folded = String::with_capacity(plain.len());
        let open = self.boxes.iter().position(|b| b.used == 0).unwrap_or(self.boxes.len());
        if open == self.boxes.len() {
            self.boxes.push(Open::default());
        }
        for kept in list.into_iter().filter(|k| is_here(&k.key)) {
            let Some(text) = kept.text else { continue };
            let from = folded.len();
            push_folded(&mut folded, text);
            let spot = Spot { open, text: kept.at..kept.at + text.len(), folded: from..folded.len() };
            self.remove(&kept.key);
            self.at.insert(kept.key, spot);
            self.boxes[open].used += 1;
        }
        let open = &mut self.boxes[open];
        if open.used > 0 {
            (open.plain, open.folded) = (plain, folded);
        }
        true
    }

    fn remove(&mut self, key: &TextKey) {
        let Some(open) = self.at.remove(key).and_then(|spot| self.boxes.get_mut(spot.open)) else { return };
        open.used -= 1;
        if open.used == 0 {
            *open = Open::default();
        }
    }

    fn of(&self, key: &TextKey) -> Option<Text<'_>> {
        let spot = self.at.get(key)?;
        let open = &self.boxes[spot.open];
        Some(Text { plain: &open.plain[spot.text.clone()], folded: &open.folded[spot.folded.clone()] })
    }
}

/// A [`TextKey`] without the space its 128-bit number would leave around it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Key {
    Clip(u64),
    File { volume: u64, file: [u64; 2], size: u64, modified: Time },
}

impl From<TextKey> for Key {
    fn from(key: TextKey) -> Key {
        match key {
            TextKey::Clip(id) => Key::Clip(id),
            TextKey::File { id, size, modified } => {
                Key::File { volume: id.volume, file: [(id.file >> 64) as u64, id.file as u64], size, modified }
            }
        }
    }
}

impl From<Key> for TextKey {
    fn from(key: Key) -> TextKey {
        match key {
            Key::Clip(id) => TextKey::Clip(id),
            Key::File { volume, file: [high, low], size, modified } => {
                let id = FileId { volume, file: u128::from(high) << 64 | u128::from(low) };
                TextKey::File { id, size, modified }
            }
        }
    }
}

impl Texts {
    /// Reads every drawer once, to know what is in them.
    pub fn open(drawers: Box<dyn Drawers>) -> Texts {
        let mut texts = Texts { drawers, used: Vec::new(), read: Vec::new(), languages: Vec::new(), again: Vec::new(), loaded: None };
        let mut numbers = texts.drawers.list();
        numbers.sort_unstable();
        numbers.dedup();
        let mut seen = HashSet::new();
        for number in numbers {
            let plain = texts.drawers.read(number);
            let Some(list) = plain.as_deref().and_then(decode) else {
                // Again at the next `keep` when it cannot be removed now.
                let _ = texts.drawers.remove(number);
                continue;
            };
            // Nothing here puts a picture into two drawers. If it is in two all the same, deleting it has to find both.
            let once: Vec<Kept> = list.iter().filter(|k| seen.insert(k.key)).copied().collect();
            if once.is_empty() {
                let _ = texts.drawers.remove(number);
                continue;
            }
            if once.len() != list.len() && texts.save(number, &once).is_err() {
                texts.again.push(number);
            }
            for kept in &once {
                let language = texts.language(kept.language);
                crate::room(&mut texts.read);
                texts.read.push(Read { key: kept.key.into(), drawer: number, language });
            }
            texts.note(number, &once);
        }
        texts.read.sort_unstable_by_key(|r| r.key);
        texts
    }

    /// Whether it was read in this language, or failed in it.
    pub fn is_read(&self, key: &TextKey, language: &str) -> bool {
        self.place(key).is_ok_and(|i| *self.languages[usize::from(self.read[i].language)] == *language)
    }

    /// Kept on the drive when this returns, in the place of what was read before in another language.
    pub fn put(&mut self, key: TextKey, language: &str, outcome: Outcome) -> io::Result<()> {
        let text = match &outcome {
            Outcome::Text(text) => Some(text.as_str()),
            Outcome::Failed => None,
        };
        let old = self.place(&key).ok().map(|i| self.read[i].drawer);
        let number = old.unwrap_or_else(|| self.with_room());
        let there = self.used.iter().any(|u| u.number == number);
        let plain = if there { self.drawers.read(number) } else { None };
        let list = plain.as_deref().and_then(decode);
        if there && list.is_none() {
            self.forget(number);
        }
        // In the same place in one step: at no moment are there two texts of one picture, or none.
        let mut list = list.unwrap_or_default();
        list.retain(|k| k.key != key && self.is_in(&k.key, number));
        list.push(Kept { key, language, text, at: 0 });
        self.save(number, &list)?;
        self.again.retain(|n| *n != number);
        self.note(number, &list);
        let read = Read { key: key.into(), drawer: number, language: self.language(language) };
        match self.place(&key) {
            Ok(i) => self.read[i] = read,
            Err(i) => {
                crate::room(&mut self.read);
                self.read.insert(i, read);
            }
        }
        if let Some(loaded) = &mut self.loaded {
            loaded.remove(&key);
            loaded.add(encode(&[Kept { key, language, text, at: 0 }]), |_| true);
        }
        Ok(())
    }

    /// Deletes those of all other pictures from the drive (SAFE-1504). After an error the rest is deleted all the same,
    /// and what is left when it is called again.
    pub fn keep(&mut self, alive: &dyn Fn(&TextKey) -> bool) -> io::Result<()> {
        let mut dead: Vec<u32> = self.read.iter().filter(|r| !alive(&r.key.into())).map(|r| r.drawer).collect();
        dead.extend(&self.again);
        dead.sort_unstable();
        dead.dedup();
        let mut result = self.drop_unknown();
        for number in dead {
            result = result.and(self.keep_in(number, alive));
        }
        result
    }

    fn keep_in(&mut self, number: u32, alive: &dyn Fn(&TextKey) -> bool) -> io::Result<()> {
        let some = self.read.iter().any(|r| r.drawer == number && alive(&r.key.into()));
        let plain = if some { self.drawers.read(number) } else { None };
        let list = plain.as_deref().and_then(decode).map(|mut list| {
            list.retain(|k| alive(&k.key) && self.is_in(&k.key, number));
            list
        });
        match list.filter(|l| !l.is_empty()) {
            Some(list) => {
                self.save(number, &list)?;
                self.again.retain(|n| *n != number);
                self.note(number, &list);
                let dead = |r: &Read| r.drawer == number && !alive(&r.key.into());
                // What is deleted is not kept in memory either; the rest is read again by the next search.
                self.loaded = None;
                self.read.retain(|r| !dead(r));
            }
            None => {
                self.drawers.remove(number)?;
                self.forget(number);
            }
        }
        Ok(())
    }

    pub fn clear(&mut self) -> io::Result<()> {
        self.loaded = None;
        let mut result = Ok(());
        for number in self.used.iter().map(|u| u.number).collect::<Vec<_>>() {
            match self.drawers.remove(number) {
                Ok(()) => self.forget(number),
                error => result = result.and(error),
            }
        }
        result.and(self.drop_unknown())
    }

    /// Lets go of the texts in memory.
    pub fn rest(&mut self) {
        self.loaded = None;
    }

    /// Takes all texts into memory, if they are not there. A search does it itself; done before, it is not waited for.
    pub fn load(&mut self) {
        if self.loaded.is_some() {
            return;
        }
        let mut loaded = Loaded::default();
        loaded.at.reserve(self.read.len());
        for number in self.used.iter().map(|u| u.number).collect::<Vec<_>>() {
            if !self.drawers.read(number).is_some_and(|plain| loaded.add(plain, |k| self.is_in(k, number))) {
                let _ = self.drawers.remove(number);
                self.forget(number);
            }
        }
        self.loaded = Some(loaded);
    }

    /// The text of a picture, once they are in memory. Nothing for one that has none.
    pub(crate) fn of(&self, key: &TextKey) -> Option<Text<'_>> {
        self.loaded.as_ref()?.of(key)
    }

    fn place(&self, key: &TextKey) -> Result<usize, usize> {
        let key = Key::from(*key);
        self.read.binary_search_by_key(&key, |r| r.key)
    }

    /// Whether this drawer is the one its text counts in.
    fn is_in(&self, key: &TextKey, number: u32) -> bool {
        self.place(key).is_ok_and(|i| self.read[i].drawer == number)
    }

    fn language(&mut self, tag: &str) -> u16 {
        let at = self.languages.iter().position(|l| **l == *tag).unwrap_or_else(|| {
            self.languages.push(tag.into());
            self.languages.len() - 1
        });
        at as u16
    }

    /// The first drawer that takes another text, or the number of a new one.
    fn with_room(&self) -> u32 {
        let free = (0..).zip(&self.used).find(|(n, u)| *n != u.number).map_or(self.used.len() as u32, |(n, _)| n);
        self.used.iter().find(|u| u.bytes < FULL && u.count < MANY).map_or(free, |u| u.number)
    }

    fn save(&self, number: u32, list: &[Kept]) -> io::Result<()> {
        self.drawers.write(number, &encode(list))
    }

    fn note(&mut self, number: u32, list: &[Kept]) {
        let bytes = list.iter().map(Kept::bytes).sum();
        let used = Used { number, bytes, count: list.len() };
        match self.used.binary_search_by_key(&number, |u| u.number) {
            Ok(i) => self.used[i] = used,
            Err(i) => self.used.insert(i, used),
        }
    }

    /// What was in this drawer is unread again.
    fn forget(&mut self, number: u32) {
        self.again.retain(|n| *n != number);
        self.used.retain(|u| u.number != number);
        self.loaded = None;
        self.read.retain(|r| r.drawer != number);
    }

    /// Drawers that could not be removed when they were found to be damaged.
    fn drop_unknown(&self) -> io::Result<()> {
        let unknown = |n: &u32| self.used.binary_search_by_key(n, |u| u.number).is_err();
        let mut result = Ok(());
        for number in self.drawers.list().into_iter().filter(unknown) {
            result = result.and(self.drawers.remove(number));
        }
        result
    }
}

/// One picture in a drawer.
#[derive(Clone, Copy)]
struct Kept<'a> {
    key: TextKey,
    language: &'a str,
    /// `None` when it could not be read.
    text: Option<&'a str>,
    /// Where the text begins in the drawer it was read from.
    at: usize,
}

impl Kept<'_> {
    fn bytes(&self) -> usize {
        64 + self.language.len() + self.text.map_or(0, str::len)
    }
}

/// What a drawer begins with; the last byte is the version. One of another version is as good as damaged: its pictures
/// are read again.
const HEAD: &[u8] = b"ftshots\x01";

fn encode(list: &[Kept]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEAD.len() + list.iter().map(Kept::bytes).sum::<usize>());
    out.extend_from_slice(HEAD);
    for kept in list {
        match kept.key {
            TextKey::Clip(id) => {
                out.push(0);
                out.extend_from_slice(&id.to_le_bytes());
            }
            TextKey::File { id, size, modified } => {
                out.push(1);
                out.extend_from_slice(&id.volume.to_le_bytes());
                out.extend_from_slice(&id.file.to_le_bytes());
                out.extend_from_slice(&size.to_le_bytes());
                out.extend_from_slice(&modified.to_le_bytes());
            }
        }
        push_text(&mut out, kept.language);
        out.push(u8::from(kept.text.is_some()));
        if let Some(text) = kept.text {
            push_text(&mut out, text);
        }
    }
    out
}

fn push_text(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
}

/// `None` when any of it is not as [`encode`] writes it.
fn decode(plain: &[u8]) -> Option<Vec<Kept<'_>>> {
    let mut from = Cursor(plain.strip_prefix(HEAD)?);
    let mut out = Vec::new();
    while !from.0.is_empty() {
        let key = match from.take::<1>()? {
            [0] => TextKey::Clip(u64::from_le_bytes(from.take()?)),
            [1] => {
                let id = FileId { volume: u64::from_le_bytes(from.take()?), file: u128::from_le_bytes(from.take()?) };
                TextKey::File { id, size: u64::from_le_bytes(from.take()?), modified: Time::from_le_bytes(from.take()?) }
            }
            _ => return None,
        };
        let language = from.text()?;
        let text = match from.take::<1>()? {
            [0] => None,
            [1] => Some(from.text()?),
            _ => return None,
        };
        let at = plain.len() - from.0.len() - text.map_or(0, str::len);
        out.push(Kept { key, language, text, at });
    }
    Some(out)
}

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }

    fn text(&mut self) -> Option<&'a str> {
        let len = u32::from_le_bytes(self.take()?) as usize;
        let (text, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        std::str::from_utf8(text).ok()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    /// Drawers in memory, with what was done to them.
    #[derive(Clone, Default)]
    pub struct Shelf(pub Arc<Mutex<Inside>>);

    #[derive(Default)]
    pub struct Inside {
        pub files: BTreeMap<u32, Vec<u8>>,
        pub reads: usize,
        pub written: Vec<usize>,
        pub refuse_writes: bool,
        pub refuse_write_of: Option<u32>,
        pub refuse_removes: bool,
    }

    fn refused(yes: bool) -> io::Result<()> {
        if yes { Err(io::ErrorKind::PermissionDenied.into()) } else { Ok(()) }
    }

    impl Drawers for Shelf {
        fn list(&self) -> Vec<u32> {
            self.0.lock().unwrap().files.keys().rev().copied().collect()
        }
        fn read(&self, drawer: u32) -> Option<Vec<u8>> {
            let mut inside = self.0.lock().unwrap();
            inside.reads += 1;
            inside.files.get(&drawer).cloned()
        }
        fn write(&self, drawer: u32, plain: &[u8]) -> io::Result<()> {
            let mut inside = self.0.lock().unwrap();
            refused(inside.refuse_writes || inside.refuse_write_of == Some(drawer))?;
            inside.written.push(plain.len());
            inside.files.insert(drawer, plain.to_vec());
            Ok(())
        }
        fn remove(&self, drawer: u32) -> io::Result<()> {
            let mut inside = self.0.lock().unwrap();
            refused(inside.refuse_removes)?;
            inside.files.remove(&drawer);
            Ok(())
        }
    }

    impl Shelf {
        pub fn open(&self) -> Texts {
            Texts::open(Box::new(self.clone()))
        }
        fn has(&self, text: &str) -> bool {
            let inside = self.0.lock().unwrap();
            inside.files.values().any(|f| f.windows(text.len()).any(|w| w == text.as_bytes()))
        }
        fn count(&self) -> usize {
            self.0.lock().unwrap().files.len()
        }
    }

    const HANS: &str = "zh-Hans-CN";

    fn key(n: u64) -> TextKey {
        let id = FileId { volume: 3, file: u128::from(n) << 70 | 1 };
        if n.is_multiple_of(2) { TextKey::Clip(n) } else { TextKey::File { id, size: n, modified: -5 } }
    }

    fn text(n: u64) -> String {
        format!("<text {n}> {}", "發票".repeat(250))
    }

    fn put(t: &mut Texts, n: u64) {
        t.put(key(n), HANS, Outcome::Text(text(n))).unwrap();
    }

    fn get(t: &mut Texts, n: u64) -> Option<String> {
        t.load();
        t.of(&key(n)).map(|t| t.as_written().to_owned())
    }

    /// The texts there are in memory, wanted or not.
    fn in_memory(t: &Texts) -> usize {
        t.loaded.iter().flat_map(|l| &l.boxes).map(|b| b.plain.len() + b.folded.len()).sum()
    }

    #[test]
    fn no_text_that_is_replaced_or_deleted_stays_in_memory() {
        let mut t = Shelf::default().open();
        (0..3).for_each(|n| put(&mut t, n));
        t.load();
        let few = in_memory(&t);
        for n in 0..200 {
            t.put(key(n % 3), HANS, Outcome::Text(text(n))).unwrap();
            assert_eq!(get(&mut t, n % 3), Some(text(n)));
        }
        assert!(in_memory(&t) < 2 * few && t.loaded.as_ref().unwrap().boxes.len() < 8, "{} of {few}", in_memory(&t));
        t.keep(&|k| *k == key(1)).unwrap();
        t.load();
        assert!(in_memory(&t) < few && get(&mut t, 1).is_some() && get(&mut t, 2).is_none());
        t.clear().unwrap();
        assert_eq!(in_memory(&t), 0);
    }

    #[test]
    fn they_are_there_after_a_restart() {
        let shelf = Shelf::default();
        let mut t = shelf.open();
        (0..300).for_each(|n| put(&mut t, n));
        t.put(key(300), HANS, Outcome::Failed).unwrap();
        t.put(key(301), HANS, Outcome::Text(String::new())).unwrap();
        for mut t in [t, shelf.open()] {
            assert!((0..302).all(|n| t.is_read(&key(n), HANS) && !t.is_read(&key(n), "en-US")));
            assert!(!t.is_read(&key(302), HANS));
            assert!((0..300).all(|n| get(&mut t, n) == Some(text(n))));
            assert_eq!((get(&mut t, 300), get(&mut t, 301)), (None, Some(String::new())));
        }
        assert!(shelf.count() > 1);
    }

    #[test]
    fn another_language_takes_the_place_and_nothing_stays_of_the_old_text() {
        let shelf = Shelf::default();
        let mut t = shelf.open();
        (0..100).for_each(|n| put(&mut t, n));
        t.load();
        // Until it is read again, the old text is found.
        assert_eq!(get(&mut t, 7), Some(text(7)));
        t.put(key(7), "en-US", Outcome::Text("NEW".into())).unwrap();
        assert!(!shelf.has("<text 7>") && shelf.has("<text 6>") && shelf.has("NEW"));
        t.put(key(8), "en-US", Outcome::Failed).unwrap();
        assert!(!shelf.has("<text 8>"));
        for mut t in [t, shelf.open()] {
            assert!(t.is_read(&key(7), "en-US") && !t.is_read(&key(7), HANS) && t.is_read(&key(8), "en-US"));
            assert_eq!((get(&mut t, 7), get(&mut t, 8)), (Some("NEW".into()), None));
            assert_eq!(get(&mut t, 9), Some(text(9)));
        }
    }

    #[test]
    fn deleted_texts_leave_the_drive() {
        let shelf = Shelf::default();
        let mut t = shelf.open();
        (0..200).for_each(|n| put(&mut t, n));
        t.load();
        let alive = |k: &TextKey| (0..200).any(|n| n % 3 == 0 && key(n) == *k);
        t.keep(&alive).unwrap();
        for n in 0..200 {
            assert_eq!(shelf.has(&format!("<text {n}>")), n % 3 == 0);
            assert_eq!(t.is_read(&key(n), HANS), n % 3 == 0);
            assert_eq!(get(&mut t, n).is_some(), n % 3 == 0);
        }
        // Nothing to delete: nothing is read or written.
        let before = { let i = shelf.0.lock().unwrap(); (i.reads, i.written.len()) };
        t.keep(&alive).unwrap();
        assert_eq!(before, { let i = shelf.0.lock().unwrap(); (i.reads, i.written.len()) });
        // The room is used again.
        let drawers = shelf.count();
        (200..300).for_each(|n| put(&mut t, n));
        assert_eq!(shelf.count(), drawers);
        t.keep(&|_| false).unwrap();
        assert_eq!(shelf.count(), 0);
        put(&mut t, 1);
        t.clear().unwrap();
        assert!(shelf.count() == 0 && !t.is_read(&key(1), HANS) && get(&mut t, 1).is_none());
    }

    #[test]
    fn a_damaged_drawer_costs_only_what_was_in_it() {
        let shelf = Shelf::default();
        let mut t = shelf.open();
        (0..250).for_each(|n| put(&mut t, n));
        let whole = shelf.0.lock().unwrap().files.clone();
        assert!(whole.len() >= 3);
        let lost = |t: &Texts| (0..250).filter(|n| !t.is_read(&key(*n), HANS)).count();
        let one = whole[&1].clone();
        let in_one = decode(&one).unwrap().len();
        let mut wrong_kind = one.clone();
        wrong_kind[HEAD.len()] = 9;
        let mut other_version = one.clone();
        other_version[HEAD.len() - 1] += 1;
        let mut no_text = one.clone();
        *no_text.last_mut().unwrap() = 0xFF;
        for bad in [Vec::new(), one[..one.len() - 1].to_vec(), vec![0; 5000], wrong_kind, other_version, no_text] {
            shelf.0.lock().unwrap().files = whole.clone();
            shelf.0.lock().unwrap().files.insert(1, bad.clone());
            let t = shelf.open();
            assert_eq!((lost(&t), shelf.count()), (in_one, whole.len() - 1));

            // The same while the program runs: found by the first search.
            shelf.0.lock().unwrap().files = whole.clone();
            let mut t = shelf.open();
            assert_eq!(lost(&t), 0);
            shelf.0.lock().unwrap().files.insert(1, bad);
            t.load();
            assert_eq!((lost(&t), shelf.count()), (in_one, whole.len() - 1));
        }
        // Found by a new text for a picture in it, and by deleting.
        for keep in [false, true] {
            shelf.0.lock().unwrap().files = whole.clone();
            let mut t = shelf.open();
            shelf.0.lock().unwrap().files.remove(&1);
            let there = (0..250).find(|n| decode(&one).unwrap().iter().any(|k| k.key == key(*n))).unwrap();
            if keep {
                t.keep(&|k| *k != key(there)).unwrap();
                assert_eq!(lost(&t), in_one);
            } else {
                put(&mut t, there);
                assert_eq!(lost(&t), in_one - 1);
                assert_eq!(get(&mut t, there), Some(text(there)));
            }
        }
    }

    #[test]
    fn a_picture_in_two_drawers_is_deleted_from_both() {
        let shelf = Shelf::default();
        let mut t = shelf.open();
        (0..3).for_each(|n| put(&mut t, n));
        let mut inside = shelf.0.lock().unwrap();
        let copy = inside.files[&0].clone();
        inside.files.insert(5, copy);
        drop(inside);
        let mut t = shelf.open();
        t.keep(&|k| *k != key(1)).unwrap();
        assert!(!shelf.has("<text 1>") && shelf.has("<text 0>"));
        assert_eq!(get(&mut t, 0), Some(text(0)));
    }

    /// The drawer that could not be written anew has the only text of another picture.
    #[test]
    fn a_second_text_that_stays_costs_no_other_one() {
        let shelf = Shelf::default();
        let mut t = shelf.open();
        (0..3).for_each(|n| put(&mut t, n));
        let kept = |n| encode(&[Kept { key: key(n), language: HANS, text: Some(&text(n)), at: 0 }]);
        let both = [kept(1), kept(8)[HEAD.len()..].to_vec()].concat();
        let mut inside = shelf.0.lock().unwrap();
        inside.files.insert(5, both);
        inside.refuse_writes = true;
        drop(inside);
        let mut t = shelf.open();
        assert_eq!((get(&mut t, 1), get(&mut t, 8)), (Some(text(1)), Some(text(8))));
        assert!(t.keep(&|_| true).is_err());
        assert_eq!(get(&mut t, 8), Some(text(8)));
        shelf.0.lock().unwrap().refuse_writes = false;
        t.keep(&|k| *k != key(1)).unwrap();
        assert!(!shelf.has("<text 1>") && shelf.has("<text 8>"));
        assert_eq!((get(&mut t, 0), get(&mut t, 8)), (Some(text(0)), Some(text(8))));
    }

    #[test]
    fn a_text_that_could_not_be_deleted_is_still_found() {
        let shelf = Shelf::default();
        let mut t = shelf.open();
        (0..400).for_each(|n| put(&mut t, n));
        assert!(shelf.count() > 1);
        t.load();
        let first = shelf.0.lock().unwrap().files[&0].clone();
        let there: Vec<u64> = (0..400).filter(|n| decode(&first).unwrap().iter().any(|k| k.key == key(*n))).collect();
        shelf.0.lock().unwrap().refuse_write_of = Some(0);
        assert!(t.keep(&|k| *k == key(there[0]) || *k == key(399)).is_err());
        assert!(t.is_read(&key(there[1]), HANS) && get(&mut t, there[1]) == Some(text(there[1])));
        assert_eq!((get(&mut t, 398), get(&mut t, 399)), (None, Some(text(399))));
    }

    #[test]
    fn errors_of_the_drive_change_nothing_and_the_next_time_does_it() {
        let shelf = Shelf::default();
        let mut t = shelf.open();
        (0..3).for_each(|n| put(&mut t, n));
        shelf.0.lock().unwrap().refuse_writes = true;
        assert!(t.put(key(1), "en-US", Outcome::Failed).is_err() && t.put(key(9), HANS, Outcome::Failed).is_err());
        assert!(t.keep(&|k| *k == key(0)).is_err());
        assert!(t.is_read(&key(1), HANS) && !t.is_read(&key(9), HANS) && get(&mut t, 1) == Some(text(1)));
        shelf.0.lock().unwrap().refuse_writes = false;
        t.keep(&|k| *k == key(0)).unwrap();
        assert!(!shelf.has("<text 1>") && !shelf.has("<text 2>") && shelf.has("<text 0>"));

        shelf.0.lock().unwrap().refuse_removes = true;
        assert!(t.clear().is_err());
        shelf.0.lock().unwrap().files.insert(7, b"damaged <text 7>".to_vec());
        let mut t = shelf.open();
        assert!(t.keep(&|_| true).is_err() && shelf.has("<text 7>"));
        shelf.0.lock().unwrap().refuse_removes = false;
        t.keep(&|_| true).unwrap();
        assert!(!shelf.has("<text 7>") && shelf.has("<text 0>"));
        shelf.0.lock().unwrap().files.insert(7, b"damaged".to_vec());
        t.clear().unwrap();
        assert_eq!(shelf.count(), 0);
    }

    #[test]
    fn few_reads_for_a_search_and_little_written_for_a_text() {
        let shelf = Shelf::default();
        let mut t = shelf.open();
        (0..1000).for_each(|n| put(&mut t, n));
        // Read again in another language, the texts longer than before.
        for n in 0..1000 {
            t.put(key(n), "zh-Hant-TW", Outcome::Text(text(n) + "more")).unwrap();
        }
        let inside = shelf.0.lock().unwrap();
        assert!(inside.files.len() <= 14, "{}", inside.files.len());
        assert!(inside.written.iter().all(|n| *n < FULL + 4000));
        drop(inside);
        shelf.0.lock().unwrap().reads = 0;
        t.load();
        t.load();
        let reads = shelf.0.lock().unwrap().reads;
        assert_eq!(reads, shelf.count());
        t.rest();
        assert!(t.loaded.is_none() && t.is_read(&key(1), "zh-Hant-TW"));
        // Pictures without text take little room, and a drawer still does not take any number of them.
        let shelf = Shelf::default();
        let mut t = shelf.open();
        (0..300).for_each(|n| t.put(key(n), HANS, Outcome::Failed).unwrap());
        assert_eq!(shelf.count(), 3);
    }

    #[test]
    fn keys_stay_the_same() {
        for n in 0..5 {
            assert!(TextKey::from(Key::from(key(n))) == key(n));
        }
        let odd = TextKey::File { id: FileId { volume: 1, file: 5 << 64 | 9 }, size: 2, modified: Time::MIN };
        assert!(TextKey::from(Key::from(odd)) == odd);
        assert!(std::mem::size_of::<Read>() <= 56);
    }
}
