//! What FinalTools keeps about its own screenshots and recordings (REQ-1505 to REQ-1507).

use crate::{Class, FileId, Time};
use serde::{Deserialize, Serialize};
use std::fmt::Write;
use std::sync::OnceLock;

/// The own record of one file, or of an item of the clipboard history, which keeps `file` empty.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Own {
    pub class: Class,
    pub at: Time,
    pub program: Option<String>,
    pub length_ms: Option<u32>,
    pub file: Option<OwnFile>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnFile {
    pub id: FileId,
    /// Where it was last.
    pub path: Vec<u16>,
    pub size: u64,
    /// When its content was last changed, as far as it is known here. `digest` is of that content.
    pub modified: Option<Time>,
    /// SHA-256 of the content, once it was worked out: finds the file on another drive.
    pub digest: Option<[u8; 32]>,
    /// Since when it is known to be gone.
    pub gone: Option<Time>,
}

/// How long the record of a file that is gone is kept (REQ-1507).
pub const KEPT_MS: Time = 30 * 24 * 3_600_000;

/// The first line. A later version adds fields, or gets another number when this one could not make sense of it.
const HEAD: &str = "finaltools shots 1";

/// The own records of files. Those of the clipboard history are kept with its items.
///
/// On the drive each has a line of its own, after a sum of it, so damage costs only the lines it is in.
#[derive(Default)]
pub struct Records {
    /// By the number of the file.
    list: Vec<Own>,
    /// One size per gone file with a digest, sorted. Keep duplicates so finding one can remove just its entry.
    lost_sizes: OnceLock<Vec<u64>>,
}

/// A record as it is written.
#[derive(Serialize, Deserialize)]
struct Line {
    class: Class,
    at: Time,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    program: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    length: Option<u32>,
    volume: u64,
    file: u128,
    path: Path,
    size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    modified: Option<Time>,
    /// In hexadecimal digits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gone: Option<Time>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Path {
    Text(String),
    /// Windows allows names that are no text.
    Units(Vec<u16>),
}

impl Line {
    fn new(own: &Own, file: &OwnFile) -> Line {
        Line {
            class: own.class,
            at: own.at,
            program: own.program.clone(),
            length: own.length_ms,
            volume: file.id.volume,
            file: file.id.file,
            path: String::from_utf16(&file.path).map_or_else(|_| Path::Units(file.path.clone()), Path::Text),
            size: file.size,
            modified: file.modified,
            digest: file.digest.map(|d| {
                d.iter().fold(String::new(), |mut s, b| {
                    let _ = write!(s, "{b:02x}");
                    s
                })
            }),
            gone: file.gone,
        }
    }

    fn own(self) -> Option<Own> {
        let digest = match self.digest {
            Some(d) => Some(digest(&d)?),
            None => None,
        };
        let path = match self.path {
            Path::Text(t) => t.encode_utf16().collect(),
            Path::Units(u) => u,
        };
        let id = FileId { volume: self.volume, file: self.file };
        let file = Some(OwnFile { id, path, size: self.size, modified: self.modified, digest, gone: self.gone });
        Some(Own { class: self.class, at: self.at, program: self.program, length_ms: self.length, file })
    }
}

fn digest(hex: &str) -> Option<[u8; 32]> {
    let mut out = [0; 32];
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[i * 2..][..2], 16).ok()?;
    }
    Some(out)
}

/// FNV-1a: tells a damaged line, not one somebody changed on purpose.
fn sum(line: &[u8]) -> u32 {
    line.iter().fold(0x811C_9DC5, |h, b| (h ^ u32::from(*b)).wrapping_mul(0x0100_0193))
}

fn id(own: &Own) -> Option<FileId> {
    own.file.as_ref().map(|f| f.id)
}

fn is_gone(own: &Own) -> bool {
    own.file.as_ref().is_some_and(|f| f.gone.is_some())
}

impl Records {
    /// What can be read of it, and whether something was damaged (SAFE-1507).
    pub fn decode(bytes: &[u8]) -> (Records, bool) {
        let mut records = Records::default();
        if bytes.is_empty() {
            return (records, false);
        }
        let mut lines = bytes.split(|b| *b == b'\n');
        let mut damaged = lines.next() != Some(HEAD.as_bytes()) || !bytes.ends_with(b"\n");
        for line in lines.filter(|l| !l.is_empty()) {
            match read(line) {
                Some(own) => records.insert(own),
                None => damaged = true,
            }
        }
        (records, damaged)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = format!("{HEAD}\n").into_bytes();
        for own in &self.list {
            let line = own.file.as_ref().and_then(|f| serde_json::to_string(&Line::new(own, f)).ok());
            if let Some(line) = line {
                out.extend_from_slice(format!("{:08x} {line}\n", sum(line.as_bytes())).as_bytes());
            }
        }
        out
    }

    fn place(&self, id_: FileId) -> Result<usize, usize> {
        self.list.binary_search_by_key(&Some(id_), id)
    }

    /// Adds it, or takes the place of the one of the same file. One without a file is not kept here.
    ///
    /// It also takes the place of a lost one that is the same picture: its file is found, so no other one is it.
    pub fn put(&mut self, own: Own) {
        let Some(file) = &own.file else { return };
        let (size, digest) = (file.size, file.digest);
        if digest.is_some() && file.gone.is_none() && self.has_lost_digest(size) {
            let same = |o: &Own| o.file.as_ref().is_some_and(|f| f.gone.is_some() && (f.size, f.digest) == (size, digest));
            let before = self.list.len();
            self.list.retain(|o| !((o.at, o.class) == (own.at, own.class) && same(o)));
            let found = before - self.list.len();
            if let Some(sizes) = self.lost_sizes.get_mut().filter(|_| found != 0) {
                // Every recovered record had this size and a digest.
                let start = sizes.partition_point(|&s| s < size);
                sizes.drain(start..start + found);
                if sizes.len() < sizes.capacity() / 2 {
                    sizes.shrink_to_fit();
                }
            }
        }
        self.insert(own);
    }

    fn insert(&mut self, mut own: Own) {
        let Some(file) = own.file.as_mut() else { return };
        file.path.shrink_to_fit();
        if file.gone.is_some() {
            self.lost_sizes.take();
        }
        match self.place(file.id) {
            Ok(i) => {
                if is_gone(&self.list[i]) {
                    self.lost_sizes.take();
                }
                self.list[i] = own;
            }
            Err(i) => {
                crate::room(&mut self.list);
                self.list.insert(i, own);
            }
        }
    }

    pub fn all(&self) -> impl Iterator<Item = &Own> {
        self.list.iter()
    }

    pub fn of(&self, id: FileId) -> Option<&Own> {
        self.place(id).ok().map(|i| &self.list[i])
    }

    /// Records of files of this size that are not where they were: one of them may be this file on another drive.
    pub fn lost(&self, size: u64) -> Vec<&Own> {
        self.list.iter().filter(|o| is_gone(o) && o.file.as_ref().is_some_and(|f| f.size == size)).collect()
    }

    /// Whether hashing an unfamiliar file of this size could identify a lost one.
    pub fn has_lost_digest(&self, size: u64) -> bool {
        let sizes = self.lost_sizes.get_or_init(|| {
            let mut sizes = Vec::new();
            for file in self.list.iter().filter_map(|o| o.file.as_ref()) {
                if file.gone.is_some() && file.digest.is_some() {
                    crate::room(&mut sizes);
                    sizes.push(file.size);
                }
            }
            sizes.sort_unstable();
            sizes
        });
        sizes.binary_search(&size).is_ok()
    }

    /// It is gone for certain, not only its drive. Returns whether that is news.
    pub fn gone(&mut self, id: FileId, now: Time) -> bool {
        let file = self.place(id).ok().and_then(|i| self.list[i].file.as_mut()).filter(|f| f.gone.is_none());
        let Some(file) = file else { return false };
        file.gone = Some(now);
        if let Some(sizes) = self.lost_sizes.get_mut().filter(|_| file.digest.is_some()) {
            let i = sizes.partition_point(|&s| s < file.size);
            crate::room(sizes);
            sizes.insert(i, file.size);
        }
        true
    }

    /// Drops those gone for [`KEPT_MS`]. Returns whether there were any.
    pub fn tidy(&mut self, now: Time) -> bool {
        let before = self.list.len();
        self.list.retain(|o| !o.file.as_ref().is_some_and(|f| f.gone.is_some_and(|g| now.saturating_sub(g) >= KEPT_MS)));
        let changed = self.list.len() != before;
        if changed {
            self.lost_sizes.take();
        }
        changed
    }
}

fn read(line: &[u8]) -> Option<Own> {
    let (head, body) = line.split_at_checked(9)?;
    let head = std::str::from_utf8(head).ok()?.strip_suffix(' ')?;
    if u32::from_str_radix(head, 16).ok()? != sum(body) {
        return None;
    }
    serde_json::from_slice::<Line>(body).ok()?.own()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(n: u128, path: &str) -> Own {
        let file = OwnFile {
            id: FileId { volume: 7, file: n },
            path: path.encode_utf16().collect(),
            size: 100 + (n as u64 & 0xFFFF),
            modified: None,
            digest: None,
            gone: None,
        };
        Own { class: Class::Shot, at: 1_798_700_000_000 + (n as Time & 0xFFFF), program: None, length_ms: None, file: Some(file) }
    }

    fn some() -> Records {
        let mut r = Records::default();
        r.put(own(u128::MAX, r"C:\圖\截圖 1.png"));
        let mut film = own(2, r"C:\v\a.mp4");
        (film.class, film.program, film.length_ms) = (Class::Film, Some("記事本 \"\n\\".into()), Some(10_250));
        r.put(film);
        let mut odd = own(3, "");
        odd.class = Class::LongShot;
        let f = odd.file.as_mut().unwrap();
        (f.path, f.modified, f.digest, f.gone) = (vec![0x43, 0xD800, 0x41], Some(-7), Some([0xAB; 32]), Some(5));
        r.put(odd);
        r
    }

    fn same(a: &Records, b: &Records) -> bool {
        a.all().eq(b.all())
    }

    #[test]
    fn they_come_back_as_they_were() {
        let r = some();
        let (back, damaged) = Records::decode(&r.encode());
        assert!(!damaged && same(&r, &back) && back.all().count() == 3);
        for none in [&b""[..], &Records::default().encode()] {
            let (back, damaged) = Records::decode(none);
            assert!(!damaged && back.all().next().is_none());
        }
    }

    #[test]
    fn a_lost_one_beside_its_copy_comes_back_too() {
        let mut r = Records::default();
        let same = |n| {
            let mut o = own(n, "");
            o.at = 1;
            let f = o.file.as_mut().unwrap();
            (f.size, f.digest) = (9, Some([1; 32]));
            o
        };
        r.put(same(4));
        r.put(same(5));
        assert!(r.gone(FileId { volume: 7, file: 4 }, 50));
        let (back, damaged) = Records::decode(&r.encode());
        assert!(!damaged && back.all().count() == 2 && self::same(&r, &back));
    }

    #[test]
    fn a_damaged_line_costs_only_itself() {
        let r = some();
        let whole = r.encode();
        let lines: Vec<_> = whole.split_inclusive(|b| *b == b'\n').collect();
        for broken in 1..lines.len() {
            for at in 0..lines[broken].len() - 1 {
                let mut bytes = lines.concat();
                bytes[lines[..broken].concat().len() + at] ^= 1;
                let (back, damaged) = Records::decode(&bytes);
                // Another bit can make a line break of a byte, never a record that was not there.
                assert!(damaged && back.all().count() == 2 && back.all().all(|o| r.all().any(|k| k == o)));
            }
        }
        // Cut anywhere: all the lines before are there.
        for len in 1..whole.len() {
            let (back, damaged) = Records::decode(&whole[..len]);
            let kept = whole[..len].iter().filter(|b| **b == b'\n').count().saturating_sub(1);
            let count = back.all().count();
            // The last line without its end is whole when only the end is missing.
            assert!(count == kept || (count == kept + 1 && damaged), "{len}");
            assert_eq!(damaged, whole[len - 1] != b'\n', "{len}");
        }
    }

    #[test]
    fn another_first_line_is_told_and_the_rest_is_still_read() {
        let text = String::from_utf8(some().encode()).unwrap();
        let (back, damaged) = Records::decode(text.replace("shots 1", "shots 2").as_bytes());
        assert!(damaged && same(&back, &some()));
        let (back, damaged) = Records::decode(&[0; 4096]);
        assert!(damaged && back.all().next().is_none());
        // A field of a later version is no damage.
        let body = text.lines().nth(1).unwrap()[9..].replacen('{', "{\"new\":[1],", 1);
        let later = format!("{HEAD}\n{:08x} {body}\n", sum(body.as_bytes()));
        let (back, damaged) = Records::decode(later.as_bytes());
        assert!(!damaged && back.all().count() == 1);
        // And one of before there was a time in it.
        let body = r#"{"class":"shot","at":5,"volume":7,"file":1,"path":"C:\\a.png","size":3}"#;
        let (back, damaged) = Records::decode(format!("{HEAD}\n{:08x} {body}\n", sum(body.as_bytes())).as_bytes());
        assert!(!damaged && back.all().all(|o| o.file.as_ref().is_some_and(|f| f.modified.is_none())) && back.all().count() == 1);
    }

    #[test]
    fn one_record_for_a_file() {
        let mut r = Records::default();
        r.put(own(1, r"C:\a.png"));
        r.put(own(1, r"C:\b.png"));
        assert_eq!(r.all().count(), 1);
        let id = FileId { volume: 7, file: 1 };
        assert!(r.of(id).unwrap().file.as_ref().unwrap().path.ends_with(&"b.png".encode_utf16().collect::<Vec<_>>()));
        assert!(r.of(FileId { volume: 8, file: 1 }).is_none());
        // One of the clipboard history is not kept here.
        r.put(Own { file: None, ..own(2, "") });
        assert_eq!(r.all().count(), 1);
    }

    #[test]
    fn gone_files_are_forgotten_after_a_month_and_not_before() {
        let mut r = Records::default();
        r.put(own(1, r"C:\a.png"));
        r.put(own(2, r"C:\b.png"));
        let id = FileId { volume: 7, file: 1 };
        assert!(r.lost(101).is_empty());
        assert!(r.gone(id, 1_000));
        // The first time counts.
        assert!(!r.gone(id, 2_000) && !r.gone(FileId { volume: 9, file: 9 }, 1_000));
        assert_eq!(r.lost(101).len(), 1);
        assert!(r.lost(102).is_empty());
        assert!(!r.tidy(1_000 + KEPT_MS - 1));
        assert!(r.tidy(1_000 + KEPT_MS) && r.of(id).is_none() && r.all().count() == 1);
        assert!(!r.tidy(Time::MAX));
        // It is there again: found at the same place, for example.
        r.gone(FileId { volume: 7, file: 2 }, 1_000);
        r.put(own(2, r"C:\b.png"));
        assert!(r.lost(102).is_empty() && !r.tidy(Time::MAX));
    }

    #[test]
    fn only_gone_files_with_a_digest_make_a_size_worth_hashing() {
        let mut r = Records::default();
        let mut first = own(1, "");
        first.file.as_mut().unwrap().digest = Some([1; 32]);
        r.put(first.clone());
        let mut other = own(2, "");
        other.file.as_mut().unwrap().size = 101;
        r.put(other.clone());
        assert!(!r.has_lost_digest(101));
        assert!(r.gone(id(&other).unwrap(), 1));
        assert!(!r.has_lost_digest(101));
        assert!(r.gone(id(&first).unwrap(), 2));
        assert!(r.has_lost_digest(101) && !r.has_lost_digest(102));
        assert!(!r.gone(id(&first).unwrap(), 3));

        // Two lost files of the same size. Replacing one must leave the other a candidate.
        other.file.as_mut().unwrap().digest = Some([2; 32]);
        r.put(other.clone());
        assert!(r.gone(id(&other).unwrap(), 3));
        assert!(r.has_lost_digest(101));
        r.put(first);
        assert!(r.has_lost_digest(101));
        let file = other.file.as_mut().unwrap();
        (file.size, file.gone) = (u64::MAX, Some(4));
        r.put(other);
        assert!(!r.has_lost_digest(101) && r.has_lost_digest(u64::MAX));
        assert!(!r.tidy(KEPT_MS + 3) && r.has_lost_digest(u64::MAX));
        assert!(r.tidy(KEPT_MS + 4) && !r.has_lost_digest(u64::MAX));
    }

    #[test]
    fn a_size_miss_still_updates_the_file_and_leaves_other_sizes_recoverable() {
        let mut r = Records::default();
        let mut moved = own(3, "new");
        moved.file.as_mut().unwrap().digest = Some([1; 32]);
        let mut found = own(2, "found");
        found.file.as_mut().unwrap().digest = Some([2; 32]);
        let mut lost = found.clone();
        let f = lost.file.as_mut().unwrap();
        (f.id.file, f.gone) = (5, Some(1));
        let mut later = lost.clone();
        later.file.as_mut().unwrap().id.file = 1;
        later.at += 1;

        r.put(lost);
        r.put(own(3, "old"));
        r.put(later.clone());
        r.put(moved.clone());
        r.put(found.clone());
        assert!(r.all().eq([&later, &found, &moved]));
        assert!(r.has_lost_digest(102) && !r.has_lost_digest(103));
    }

    #[test]
    fn recovery_removes_all_matches_but_keeps_other_digests_of_the_same_size() {
        let mut r = Records::default();
        let mut found = own(1, "");
        found.file.as_mut().unwrap().digest = Some([1; 32]);
        for n in 2..=4 {
            let mut lost = found.clone();
            let f = lost.file.as_mut().unwrap();
            f.id.file = n;
            f.gone = Some(1);
            if n == 4 {
                f.digest = Some([2; 32]);
            }
            r.put(lost);
        }
        assert!(r.has_lost_digest(101));
        r.put(found.clone());
        assert!(r.has_lost_digest(101) && r.lost(101).len() == 1);
        found.file.as_mut().unwrap().digest = Some([2; 32]);
        r.put(found);
        assert!(!r.has_lost_digest(101) && r.lost(101).is_empty());
    }

    #[test]
    fn only_the_last_line_for_an_id_counts_for_lost_sizes() {
        let mut r = some();
        let mut bytes = r.encode();
        assert!(r.has_lost_digest(103));
        assert_eq!(bytes, r.encode());
        let (back, damaged) = Records::decode(&bytes);
        assert!(!damaged && back.has_lost_digest(103));
        r.put(own(3, ""));
        bytes.extend_from_slice(&r.encode()[HEAD.len() + 1..]);
        let (back, damaged) = Records::decode(&bytes);
        assert!(!damaged && same(&r, &back) && !back.has_lost_digest(103));
    }

    #[test]
    fn a_file_found_on_another_drive_is_lost_no_more() {
        let mut r = Records::default();
        let mut old = own(1, r"C:\a.png");
        old.file.as_mut().unwrap().digest = Some([1; 32]);
        r.put(old.clone());
        let mut new = old.clone();
        let f = new.file.as_mut().unwrap();
        (f.id, f.path) = (FileId { volume: 8, file: 5 }, vec![0x44]);
        // The first one is still there: this is a copy.
        r.put(new.clone());
        assert_eq!(r.all().count(), 2);
        r.gone(FileId { volume: 7, file: 1 }, 1);
        assert!(r.has_lost_digest(101));
        r.put(new);
        assert!(!r.has_lost_digest(101));
        assert_eq!(r.all().count(), 1);
        assert!(r.lost(101).is_empty() && r.of(FileId { volume: 8, file: 5 }).is_some());
    }
}
