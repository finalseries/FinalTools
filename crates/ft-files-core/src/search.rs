//! One search over all blocks, on several threads.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

use crate::block::{entry_at, header, Asked, Block, Data, Place, Store, Trouble};
use crate::index::Index;
use crate::name::{date_of, is_tag, FOLDED, FOLDER, HEADER};
use crate::pack::unpack;
use crate::query::{entry, Query, Rank};
use crate::rules::Zone;
use crate::scan::wide_starts;

/// Neighbours on the drive are read together, up to this much.
const READ: u64 = 1 << 20;

/// A file or folder that was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub rank: Rank,
    /// In the kept form.
    pub name: Box<[u8]>,
    pub is_folder: bool,
    /// The folder it is in.
    pub folder: u32,
}

impl Ord for Hit {
    /// The same whatever the tier: nothing here depends on where a name is kept.
    fn cmp(&self, o: &Hit) -> Ordering {
        (self.rank, &self.name, self.folder, self.is_folder).cmp(&(o.rank, &o.name, o.folder, o.is_folder))
    }
}

impl PartialOrd for Hit {
    fn partial_cmp(&self, o: &Hit) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// The best ones, best first.
    pub hits: Vec<Hit>,
    /// How many there are altogether.
    pub total: u64,
}

/// Why there is no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stopped {
    /// `stop` was set: something else has been typed.
    Asked,
    /// Kept names are damaged or cannot be read: the index has to be built again.
    Damaged,
}

impl From<Trouble> for Stopped {
    fn from(_: Trouble) -> Stopped {
        Stopped::Damaged
    }
}

struct Best {
    limit: usize,
    total: u64,
    /// The worst one on top.
    hits: BinaryHeap<Hit>,
    /// For [`Index::has_path`].
    known: Vec<u16>,
}

impl Best {
    /// Whether nothing of this rank or a worse one is wanted any more.
    fn is_worse(&self, rank: Rank) -> bool {
        self.hits.len() >= self.limit && self.hits.peek().is_none_or(|worst| worst.rank < rank)
    }

    fn offer(&mut self, rank: Rank, name: &[u8], is_folder: bool, folder: u32) {
        self.total += 1;
        if self.hits.len() >= self.limit {
            let Some(worst) = self.hits.peek() else { return };
            if (rank, name, folder, is_folder) >= (worst.rank, &*worst.name, worst.folder, worst.is_folder) {
                return;
            }
            self.hits.pop();
        }
        self.hits.push(Hit { rank, name: name.into(), is_folder, folder });
    }
}

/// Blocks one thread takes at a time: one in memory, or several that stand together on the drive.
enum Part<'a> {
    Here(&'a Block, (bool, bool)),
    Away(Vec<(&'a Block, Place, (bool, bool))>),
}

impl Index {
    /// The `limit` best names and the number of all. `threads` is at least 1.
    pub fn search(
        &self,
        q: &Query,
        limit: usize,
        threads: usize,
        store: &dyn Store,
        stop: &AtomicBool,
    ) -> Result<Found, Stopped> {
        let parts = self.parts(&Asked::new(q));
        let next = AtomicUsize::new(0);
        let work = || -> Result<Best, Stopped> {
            let mut best = Best { limit, total: 0, hits: BinaryHeap::new(), known: Vec::new() };
            let mut plain = Vec::new();
            while let Some(part) = parts.get(next.fetch_add(1, Relaxed)) {
                if stop.load(Relaxed) {
                    return Err(Stopped::Asked);
                }
                self.look(part, q, store, &mut plain, &mut best)?;
            }
            Ok(best)
        };
        let threads = threads.min(parts.len());
        let all: Vec<_> = if threads < 2 {
            vec![work()]
        } else {
            std::thread::scope(|s| {
                let others: Vec<_> = (1..threads).map(|_| s.spawn(work)).collect();
                let own = work();
                others.into_iter().map(|t| t.join().unwrap_or(Err(Stopped::Damaged))).chain([own]).collect()
            })
        };
        let mut found = Found::default();
        for best in all {
            let best = best?;
            found.total += best.total;
            found.hits.extend(best.hits);
        }
        found.hits.sort_unstable();
        found.hits.truncate(limit);
        Ok(found)
    }

    /// The blocks to look through, those in memory first.
    fn parts(&self, asked: &Asked) -> Vec<Part<'_>> {
        let (mut here, mut away) = (Vec::new(), Vec::new());
        for b in self.blocks.iter().flatten() {
            let which = asked.of(&b.filter);
            match (&b.data, b.place) {
                _ if which == (false, false) => {}
                (Data::Away, Some(p)) => away.push((b, p, which)),
                _ => here.push(Part::Here(b, which)),
            }
        }
        away.sort_by_key(|a| a.1.at);
        let mut last: Vec<(&Block, Place, (bool, bool))> = Vec::new();
        for a in away {
            let joins = last.first().zip(last.last()).is_some_and(|(first, l)| {
                l.1.at + u64::from(l.1.len) == a.1.at && a.1.at + u64::from(a.1.len) - first.1.at <= READ
            });
            if !joins && !last.is_empty() {
                here.push(Part::Away(std::mem::take(&mut last)));
            }
            last.push(a);
        }
        if !last.is_empty() {
            here.push(Part::Away(last));
        }
        here
    }

    fn look(
        &self,
        part: &Part,
        q: &Query,
        store: &dyn Store,
        plain: &mut Vec<u8>,
        best: &mut Best,
    ) -> Result<(), Stopped> {
        let mut open = |packed: &[u8], b: &Block, which, best: &mut Best| {
            let len = b.len as usize;
            plain.resize(plain.len().max(len + 64), 0);
            if unpack(packed, plain) != Some(len) {
                return Err(Stopped::Damaged);
            }
            self.find(&plain[..len], b, which, q, best);
            Ok(())
        };
        match part {
            Part::Here(b, which) => match &b.data {
                Data::Open(d) => self.find(d, b, *which, q, best),
                Data::Plain(d) => self.find(d, b, *which, q, best),
                Data::Packed(p) => open(p, b, *which, best)?,
                Data::Away => return Err(Stopped::Damaged),
            },
            Part::Away(all) => {
                let (Some(first), Some(last)) = (all.first(), all.last()) else { return Ok(()) };
                let from = first.1.at;
                let mut d = vec![0; (last.1.at + u64::from(last.1.len) - from) as usize];
                store.read(from, &mut d).map_err(|_| Stopped::Damaged)?;
                for (b, place, which) in all {
                    let at = (place.at - from) as usize;
                    let packed = &d[at..at + place.len as usize];
                    if crate::block::sum(packed) != place.sum {
                        return Err(Stopped::Damaged);
                    }
                    open(packed, b, *which, best)?;
                }
            }
        }
        Ok(())
    }

    fn find(&self, d: &[u8], b: &Block, (written, read): (bool, bool), q: &Query, best: &mut Best) {
        // `run` has the place of the last header found and how far was looked: each byte is looked at once, however
        // many names of one folder match.
        let give = |run: &mut (usize, usize), at: usize, rank: Rank, name: &[u8], best: &mut Best| {
            run.0 = d[run.1..at].iter().rposition(|b| *b == HEADER).map_or(run.0, |p| run.1 + p);
            run.1 = at;
            if let Some(h) = header(&d[run.0..]).filter(|h| b.dead == 0 || self.is_live(*h)) {
                let left_out = |known| !self.has_path(h.0, known) || (d[at] == FOLDER && self.is_excluded(h.0, name));
                if self.moving && left_out(&mut best.known) {
                    return;
                }
                best.offer(rank.secondary(b.zone == Zone::Secondary), name, d[at] == FOLDER, h.0);
            }
        };
        if written {
            let (mut run, mut last) = ((0, 0), None);
            let least = Rank::INSIDE.secondary(b.zone == Zone::Secondary);
            let quick = q.is_one() && q.kind.is_none() && b.dead == 0 && !self.moving;
            q.anchor().each(d, 0, |p| {
                let Some(at) = entry_at(d, p).filter(|at| Some(*at) != last) else { return };
                last = Some(at);
                // Two letters can be in millions of names. Most are only counted.
                let by_reading = read && d[at + 1] >= 0xE3;
                if quick && p > at + 1 && !by_reading && best.is_worse(least) && !has_folded(d, p) {
                    best.total += 1;
                    return;
                }
                let (name, folded, used) = entry(&d[at + 1..]);
                // A matching extension contains the whole query, even with a dot or the extra x in docx.
                // Its date rank beats both the written name and its reading, even when the date is unknown.
                if q.kind.is_some() && d[at] != FOLDER {
                    let date = date_of(&d[at + 1..at + 1 + used]);
                    if let Some(rank) = q.by_date(folded.unwrap_or(name), date) {
                        give(&mut run, at, rank, name, best);
                        return;
                    }
                }
                if let Some(rank) = q.as_written(name, folded) {
                    // A reading must start with a Han character.
                    let reading = if d[at + 1].is_ascii() { None } else { q.by_reading(name) };
                    give(&mut run, at, reading.map_or(rank, |r| r.min(rank)), name, best);
                }
            });
        }
        if read {
            let mut run = (0, 0);
            wide_starts(d, |at| {
                if d[at] > FOLDER {
                    return;
                }
                let (name, folded, _) = entry(&d[at + 1..]);
                // One that matches as written too is counted above.
                if let Some(rank) = q.by_reading(name).filter(|_| q.as_written(name, folded).is_none()) {
                    give(&mut run, at, rank, name, best);
                }
            });
        }
    }
}

/// Whether the name that has the place `p` is kept in a folded form too: what was typed may be at its beginning in one
/// form and first stand inside the other.
fn has_folded(d: &[u8], p: usize) -> bool {
    let is_folded = |at: Option<usize>| at.is_some_and(|at| d[at] == FOLDED);
    is_folded(d[..p].iter().rposition(|b| is_tag(*b)))
        || is_folded(d[p..].iter().position(|b| is_tag(*b)).map(|n| p + n))
}

#[test]
fn a_type_match_has_one_place_even_when_its_reading_matches_too() {
    use crate::block::Listing;
    use crate::index::Root;
    use crate::name::to_text;
    use crate::rules::{tests::choice, Range, Rules};
    use crate::tier::Tier;

    let rules = || Rules::new(&choice(Range::All));
    let mut ix = Index::new(rules(), Tier::Plain);
    let root = ix.set_rules(rules(), &[Root { drive: 0, file: 1, path: "C:".encode_utf16().collect() }]).0[0];
    let mut list = Listing::default();
    for (name, date) in [
        ("z.md", 7),
        ("a.ＭＤ", 7),
        ("名单.md", 0),
        ("md", 0),
        ("名单.txt", 8),
        ("folder.md", 0),
        ("draft.docx", 9),
    ] {
        list.push(name == "folder.md", &name.encode_utf16().collect::<Vec<_>>(), None);
        if date != 0 {
            list.date(date);
        }
    }
    ix.replace(root, (0, 1), &list);
    ix.settle();
    let block = ix.blocks.iter().flatten().next().unwrap();
    let Data::Open(d) = &block.data else { panic!() };
    let ask = |text, limit| {
        let mut best = Best { limit, total: 0, hits: BinaryHeap::new(), known: Vec::new() };
        ix.find(d, block, (true, true), &Query::parse(text).unwrap(), &mut best);
        (best.total, best.hits.into_sorted_vec())
    };
    let (total, hits) = ask("md", 10);
    assert_eq!(total, 6);
    assert_eq!(
        hits.iter().map(|h| to_text(&h.name)).collect::<Vec<_>>(),
        ["a.ＭＤ", "z.md", "名单.md", "md", "名单.txt", "folder.md"]
    );
    for limit in 0..=hits.len() {
        assert_eq!(ask("md", limit), (total, hits[..limit].to_vec()));
    }
    assert_eq!(ask(".DOC", 1).1[0].rank.date(), Some(9));
}
