//! Blocks of names. The entries of one folder stand together as a run: a header with the folder's number and the
//! count of its rewrites, then the entries. A run whose count is not the folder's any more is dead: its folder was
//! read again and its names stand elsewhere. A folder with many entries has several runs.

use std::io;
use std::sync::{Arc, Mutex};

use crate::name::{is_tag, FILE, FOLDED, FOLDER, HEADER};
use crate::pack::{pack, unpack};
use crate::query::{entry, Query};
use crate::reading::{beginnings, Letters};
use crate::rules::Zone;

/// The most a block holds before it is packed.
pub const BLOCK: usize = 256 << 10;
const FILTER_BITS: u32 = 15;
pub const FILTER: usize = 1 << FILTER_BITS >> 3;

/// The header's tag and two numbers in seven bits a byte, all with the top bit set, so that none is a tag or ASCII.
pub const HEAD: usize = 1 + 5 + 4;

pub fn push_header(out: &mut Vec<u8>, folder: u32, rewrites: u32) {
    out.push(HEADER);
    out.extend((0..5).map(|i| 0x80 | (folder >> (7 * i)) as u8));
    out.extend((0..4).map(|i| 0x80 | (rewrites >> (7 * i)) as u8));
}

/// The folder and count of the header at the front of `d`.
pub fn header(d: &[u8]) -> Option<(u32, u32)> {
    let number = |d: &[u8]| d.iter().rev().fold(0u32, |n, b| n << 7 | u32::from(b & 127));
    (d.len() >= HEAD && d[0] == HEADER).then(|| (number(&d[1..6]), number(&d[6..HEAD])))
}

/// The entries of one folder as read from the drive, in the kept form.
#[derive(Default)]
pub struct Listing {
    pub kept: Vec<u8>,
    pub entries: u32,
    /// The folders in it that are searched too: the place of their entry in `kept`, and their file number.
    pub folders: Vec<(u32, u64)>,
    /// It has a cache mark.
    pub cache: bool,
    /// Windows did not let this user read it.
    pub denied: bool,
}

impl Listing {
    /// `number` is given for a folder that is to be searched, not for a link to one.
    pub fn push(&mut self, folder: bool, name: &[u16], number: Option<u64>) {
        if let Some(number) = number {
            self.folders.push((self.kept.len() as u32, number));
        }
        let mark = crate::rules::CACHE_MARK;
        self.cache |= !folder && name.len() == mark.len() && String::from_utf16_lossy(name).eq_ignore_ascii_case(mark);
        crate::name::push_entry(&mut self.kept, folder, name);
        self.entries += 1;
    }

    /// When the entry pushed last changed last, in seconds since 1601. Kept for files of a common kind only.
    pub fn date(&mut self, date: u64) {
        let Some(at) = self.kept.iter().rposition(|b| matches!(*b, FILE | FOLDER)) else { return };
        let (name, folded, _) = entry(&self.kept[at + 1..]);
        if self.kept[at] == FILE && crate::kinds::of(folded.unwrap_or(name)).is_some() {
            crate::name::push_date(&mut self.kept, date);
        }
    }
}

/// Where a packed block is on the drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub at: u64,
    pub len: u32,
    pub sum: u64,
}

#[derive(Clone)]
pub enum Data {
    /// Still being filled.
    Open(Vec<u8>),
    Plain(Arc<[u8]>),
    Packed(Arc<[u8]>),
    /// Only at its [`Place`].
    Away,
}

pub struct Block {
    pub zone: Zone,
    pub len: u32,
    pub entries: u32,
    /// How many of `entries` are in dead runs.
    pub dead: u32,
    pub data: Data,
    /// Which pieces of names are in it, [`FILTER`] bytes; empty until it is packed, and then nothing is ruled out.
    pub filter: Box<[u8]>,
    pub place: Option<Place>,
    /// Told from a later block in the same slot.
    pub stamp: u32,
}

/// The file with the packed blocks.
pub trait Store: Sync {
    fn read(&self, at: u64, to: &mut [u8]) -> io::Result<()>;
    fn write(&self, at: u64, from: &[u8]) -> io::Result<()>;
}

/// The free parts of the store.
#[derive(Default)]
pub struct Space {
    end: u64,
    /// Sorted; no two touch.
    free: Vec<(u64, u64)>,
}

impl Space {
    /// Everything but `used`.
    pub fn new(used: impl Iterator<Item = (u64, u64)>) -> Space {
        let mut used: Vec<_> = used.collect();
        used.sort_unstable();
        let mut s = Space::default();
        for (at, len) in used {
            if at > s.end {
                s.free.push((s.end, at - s.end));
            }
            s.end = s.end.max(at + len);
        }
        s
    }

    /// The length of the file.
    pub fn end(&self) -> u64 {
        self.end
    }

    pub fn take(&mut self, len: u64) -> u64 {
        let best = self.free.iter().enumerate().filter(|(_, f)| f.1 >= len).min_by_key(|(_, f)| f.1).map(|(i, _)| i);
        let Some(i) = best else {
            self.end += len;
            return self.end - len;
        };
        let (at, free) = self.free[i];
        if free == len {
            self.free.remove(i);
        } else {
            self.free[i] = (at + len, free - len);
        }
        at
    }

    pub fn give(&mut self, mut at: u64, mut len: u64) {
        let i = self.free.partition_point(|f| f.0 < at);
        if self.free.get(i).is_some_and(|f| at + len == f.0) {
            len += self.free.remove(i).1;
        }
        if let Some(before) = i.checked_sub(1).map(|i| self.free[i]).filter(|f| f.0 + f.1 == at) {
            self.free.remove(i - 1);
            (at, len) = (before.0, before.1 + len);
        }
        if at + len == self.end {
            self.end = at;
        } else {
            let i = self.free.partition_point(|f| f.0 < at);
            self.free.insert(i, (at, len));
        }
    }
}

/// Tells damaged bytes from good ones; not a protection against anyone.
pub fn sum(d: &[u8]) -> u64 {
    let step = |h: u64, w: u64| (h ^ w).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29);
    let (words, rest) = d.as_chunks::<8>();
    let h = words.iter().fold(d.len() as u64, |h, w| step(h, u64::from_le_bytes(*w)));
    rest.iter().fold(h, |h, b| step(h, u64::from(*b)))
}

fn bit(piece: impl Iterator<Item = u8>) -> usize {
    let h = piece.fold(0u32, |h, b| h.wrapping_mul(0x0100_0193) ^ u32::from(b));
    (h.wrapping_mul(0x9E37_79B1) >> (32 - FILTER_BITS)) as usize
}

/// The bits of the threes in a text. A text of two has none and rules nothing out.
fn threes(text: &[u8], mut f: impl FnMut(usize)) {
    text.windows(3).for_each(|w| f(bit(w.iter().map(u8::to_ascii_lowercase))));
}

pub fn filter(d: &[u8]) -> Box<[u8]> {
    let mut out = vec![0u8; FILTER].into_boxed_slice();
    let mut set = |b: usize| out[b / 8] |= 1 << (b % 8);
    entries(d, |_, _, name, folded| {
        threes(name, &mut set);
        folded.into_iter().for_each(|f| threes(f, &mut set));
        if name.first().is_some_and(|b| *b >= 0xE3) {
            beginnings(name, |b| set(bit(b.iter().copied())));
        }
    });
    out
}

/// What a query asks of a [`filter`].
pub struct Asked {
    written: Vec<usize>,
    /// One of these is enough.
    read: Vec<usize>,
}

impl Asked {
    pub fn new(q: &Query) -> Asked {
        let mut written = Vec::new();
        q.needed().for_each(|n| threes(n, |b| written.push(b)));
        let read = q.letters.iter().flat_map(Letters::beginning).map(|b| bit(b.into_iter()));
        Asked { written, read: read.collect() }
    }

    /// Whether the block may have names that match as written, and names that match by their readings.
    pub fn of(&self, filter: &[u8]) -> (bool, bool) {
        if filter.is_empty() {
            return (true, !self.read.is_empty());
        }
        let has = |b: &usize| filter[b / 8] >> (b % 8) & 1 == 1;
        (self.written.iter().all(has), self.read.iter().any(has))
    }
}

/// Calls `f` for every run with its place and end.
pub fn runs(d: &[u8], mut f: impl FnMut(usize, usize)) {
    let mut at = 0;
    while at < d.len() {
        let end = d[at + 1..].iter().position(|b| *b == HEADER).map_or(d.len(), |p| at + 1 + p);
        f(at, end);
        at = end;
    }
}

/// Calls `f` for every entry, dead or not: its tag's place, whether it is a folder, its name and its folded form.
pub fn entries(d: &[u8], mut f: impl FnMut(usize, bool, &[u8], Option<&[u8]>)) {
    let mut at = 0;
    while at < d.len() {
        if d[at] == HEADER {
            at += HEAD;
            continue;
        }
        let (name, folded, used) = entry(&d[at + 1..]);
        f(at, d[at] == FOLDER, name, folded);
        at += 1 + used;
    }
}

/// The start of the entry a place in a block belongs to; `None` within a header or a date.
pub fn entry_at(d: &[u8], p: usize) -> Option<usize> {
    let tag = |p: usize| d[..p].iter().rposition(|b| is_tag(*b));
    let at = tag(p)?;
    match d[at] {
        HEADER => None,
        FOLDED => tag(at),
        FILE | FOLDER => Some(at),
        _ => None,
    }
}

/// How the names of a block are to be kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Plain,
    Packed,
    Away,
}

/// Work on one block that needs no access to the index: packing takes some milliseconds.
pub struct Job {
    pub(crate) block: u32,
    pub(crate) stamp: u32,
    pub(crate) data: Data,
    pub(crate) place: Option<Place>,
    pub(crate) len: u32,
    pub(crate) filtered: bool,
    /// `None`: only its names are wanted, to write the live ones again.
    pub(crate) form: Option<Form>,
    pub(crate) space: Arc<Mutex<Space>>,
}

pub struct Done {
    pub(crate) block: u32,
    pub(crate) stamp: u32,
    pub(crate) result: Result<Ready, Trouble>,
}

pub(crate) enum Ready {
    Names(Arc<[u8]>),
    Kept {
        data: Data,
        filter: Option<Box<[u8]>>,
        place: Option<Place>,
        /// The place was taken for this.
        written: bool,
        failed: bool,
    },
}

/// The store gave back something else than was written, or nothing.
#[derive(Debug, PartialEq, Eq)]
pub struct Trouble;

/// Reads the packed bytes of a block.
pub fn read(store: &dyn Store, place: Place) -> Result<Vec<u8>, Trouble> {
    let mut d = vec![0; place.len as usize];
    store.read(place.at, &mut d).map_err(|_| Trouble)?;
    if sum(&d) == place.sum {
        Ok(d)
    } else {
        Err(Trouble)
    }
}

pub fn names(packed: &[u8], len: u32) -> Result<Vec<u8>, Trouble> {
    let mut d = vec![0; len as usize];
    if unpack(packed, &mut d) == Some(d.len()) {
        Ok(d)
    } else {
        Err(Trouble)
    }
}

impl Job {
    pub fn run(self, store: &dyn Store) -> Done {
        Done { block: self.block, stamp: self.stamp, result: self.work(store) }
    }

    fn work(&self, store: &dyn Store) -> Result<Ready, Trouble> {
        let mut packed: Option<Arc<[u8]>> = match &self.data {
            Data::Packed(d) => Some(d.clone()),
            Data::Away => Some(read(store, self.place.ok_or(Trouble)?)?.into()),
            _ => None,
        };
        let mut plain: Option<Arc<[u8]>> = match &self.data {
            Data::Plain(d) => Some(d.clone()),
            Data::Open(d) => Some(d.as_slice().into()),
            _ => None,
        };
        if plain.is_none() && (self.form.is_none_or(|f| f == Form::Plain) || !self.filtered) {
            plain = Some(names(packed.as_ref().ok_or(Trouble)?, self.len)?.into());
        }
        let Some(form) = self.form else { return plain.map(Ready::Names).ok_or(Trouble) };
        if packed.is_none() && (form != Form::Plain || self.place.is_none()) {
            packed = plain.as_ref().map(|d| pack(d).into());
        }
        let filter = plain.as_ref().filter(|_| !self.filtered).map(|d| filter(d));
        let mut place = self.place;
        let mut failed = false;
        if let (None, Some(p)) = (place, &packed) {
            let len = p.len() as u64;
            let at = self.space.lock().unwrap_or_else(|e| e.into_inner()).take(len);
            if store.write(at, p).is_ok() {
                place = Some(Place { at, len: p.len() as u32, sum: sum(p) });
            } else {
                self.space.lock().unwrap_or_else(|e| e.into_inner()).give(at, len);
                failed = true;
            }
        }
        let data = match form {
            Form::Plain => Data::Plain(plain.ok_or(Trouble)?),
            Form::Away if place.is_some() => Data::Away,
            // Not written: it stays in memory.
            _ => Data::Packed(packed.ok_or(Trouble)?),
        };
        Ok(Ready::Kept { data, filter, place, written: self.place.is_none() && place.is_some(), failed })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_hold_their_numbers_and_no_tag() {
        for (folder, rewrites) in [(0, 0), (1, 2), (u32::MAX, (1 << 28) - 1), (0x1234_5678, 0x0ABC_DEF0)] {
            let mut d = Vec::new();
            push_header(&mut d, folder, rewrites);
            assert_eq!(d.len(), HEAD);
            assert_eq!(header(&d), Some((folder, rewrites)));
            assert!(d[1..].iter().all(|b| *b >= 0x80));
        }
        assert_eq!(header(b"\x04short"), None);
    }

    #[test]
    fn free_space_is_used_again_and_joined() {
        let mut s = Space::new([(10, 5), (0, 4), (20, 10)].into_iter());
        assert_eq!((s.end(), s.free.clone()), (30, vec![(4, 6), (15, 5)]));
        assert_eq!(s.take(5), 15);
        assert_eq!(s.take(4), 4);
        assert_eq!(s.take(7), 30);
        s.give(10, 5);
        assert_eq!(s.free, [(8, 7)]);
        s.give(15, 5);
        s.give(20, 10);
        assert_eq!(s.free, [(8, 22)]);
        s.give(30, 7);
        assert_eq!((s.end(), s.free.len()), (8, 0));
    }

    #[test]
    fn a_filter_never_rules_out_a_block_with_a_match() {
        let mut l = Listing::default();
        for n in ["Annual Report.docx", "季度报告.xlsx", "ＡＢＣ", "绿色"] {
            l.push(false, &n.encode_utf16().collect::<Vec<_>>(), None);
        }
        let f = filter(&l.kept);
        let of = |q: &str| Asked::new(&Query::parse(q).unwrap()).of(&f);
        for q in ["report", "al rep", "docx annual", "abc", "报告", "an"] {
            assert!(of(q).0, "{q}");
        }
        for q in ["jdbg", "jidub", "ji", "lvse", "lüse", "ls"] {
            assert!(of(q).1, "{q}");
        }
        assert_eq!(of("invoice"), (false, false));
    }

    #[test]
    fn finds_the_entry_a_place_belongs_to() {
        let mut d = Vec::new();
        push_header(&mut d, 7, 1);
        let mut l = Listing::default();
        l.push(true, &"ＡＢ".encode_utf16().collect::<Vec<_>>(), Some(9));
        l.push(false, &[98, 99], None);
        l.date(7);
        l.push(false, &"Ｂ.ＰＤＦ".encode_utf16().collect::<Vec<_>>(), None);
        l.date(8);
        l.push(true, &"c.pdf".encode_utf16().collect::<Vec<_>>(), None);
        l.date(9);
        d.extend(&l.kept);
        let mut seen = Vec::new();
        entries(&d, |at, folder, name, folded| seen.push((at, folder, name.len(), folded.map(<[u8]>::len))));
        let third = HEAD + 13;
        let last = third + 1 + 13 + 1 + 5 + crate::name::DATE;
        assert_eq!(
            seen,
            [(HEAD, true, 6, Some(2)), (HEAD + 10, false, 2, None), (third, false, 13, Some(5)), (last, true, 5, None)]
        );
        assert_eq!(d.len(), last + 6);
        assert_eq!(crate::name::date_of(&d[third..last]), Some(8));
        assert_eq!([last - 7, last - 1].map(|p| entry_at(&d, p)), [Some(third), None]);
        assert_eq!(entry_at(&d, HEAD + 8), Some(HEAD));
        assert_eq!(entry_at(&d, HEAD + 11), Some(HEAD + 10));
        assert_eq!(entry_at(&d, 3), None);
    }
}
