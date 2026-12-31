//! The index in a file: the folder table and where each block is in the store. Blocks not in the store yet are
//! written into it whole. The caller puts the file in the place of the one before and only then calls
//! [`Index::saved`]: until then nothing the old file refers to is written over.

use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};

use crate::block::{sum, Block, Data, Place, Space, BLOCK, FILTER};
use crate::index::{Dir, Drive, Index, DENIED, MANY, NONE};
use crate::rules::{Rules, Zone};
use crate::tier::Tier;

const MAGIC: &[u8; 8] = b"FTfiles2";
/// The same without dates and without what is written last. It is good for searching until every folder is read again.
const UNDATED: &[u8; 8] = b"FTfiles1";
/// Bytes of the table that are checked together.
const PIECE: usize = 1 << 20;

/// Writes in pieces, each after its length and its sum.
struct Out<W: Write> {
    to: W,
    piece: Vec<u8>,
}

impl<W: Write> Out<W> {
    fn put(&mut self, mut d: &[u8]) -> io::Result<()> {
        while !d.is_empty() {
            let n = d.len().min(PIECE - self.piece.len());
            self.piece.extend(&d[..n]);
            d = &d[n..];
            if self.piece.len() == PIECE {
                self.flush()?;
            }
        }
        Ok(())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.to.write_all(&(self.piece.len() as u32).to_le_bytes())?;
        self.to.write_all(&sum(&self.piece).to_le_bytes())?;
        self.to.write_all(&self.piece)?;
        self.piece.clear();
        Ok(())
    }
    fn n4(&mut self, n: u32) -> io::Result<()> {
        self.put(&n.to_le_bytes())
    }
    fn n8(&mut self, n: u64) -> io::Result<()> {
        self.put(&n.to_le_bytes())
    }
    fn bytes(&mut self, d: &[u8]) -> io::Result<()> {
        self.n4(d.len() as u32)?;
        self.put(d)
    }
}

struct In<R: Read> {
    from: R,
    piece: Vec<u8>,
    at: usize,
}

fn damaged() -> io::Error {
    io::Error::from(io::ErrorKind::InvalidData)
}

impl<R: Read> In<R> {
    fn get(&mut self, mut to: &mut [u8]) -> io::Result<()> {
        while !to.is_empty() {
            if self.at == self.piece.len() {
                let mut head = [0; 12];
                self.from.read_exact(&mut head)?;
                let len = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
                if len == 0 || len > PIECE {
                    return Err(damaged());
                }
                self.piece.resize(len, 0);
                self.from.read_exact(&mut self.piece)?;
                if sum(&self.piece).to_le_bytes() != head[4..] {
                    return Err(damaged());
                }
                self.at = 0;
            }
            let n = to.len().min(self.piece.len() - self.at);
            to[..n].copy_from_slice(&self.piece[self.at..self.at + n]);
            self.at += n;
            to = &mut to[n..];
        }
        Ok(())
    }
    fn n4(&mut self) -> io::Result<u32> {
        let mut b = [0; 4];
        self.get(&mut b)?;
        Ok(u32::from_le_bytes(b))
    }
    fn n8(&mut self) -> io::Result<u64> {
        let mut b = [0; 8];
        self.get(&mut b)?;
        Ok(u64::from_le_bytes(b))
    }
    fn bytes(&mut self) -> io::Result<Vec<u8>> {
        let len = self.n4()? as usize;
        // Grows as it is read: a length is not to be trusted with memory.
        let mut out = Vec::new();
        while out.len() < len {
            let from = out.len();
            out.resize(len.min(from + PIECE), 0);
            self.get(&mut out[from..])?;
        }
        out.shrink_to_fit();
        Ok(out)
    }
}

impl Index {
    pub fn save(&mut self, to: impl Write) -> io::Result<()> {
        self.settle();
        self.sort();
        let mut to = Out { to, piece: Vec::with_capacity(PIECE) };
        to.put(MAGIC)?;
        to.n4(self.drives.len() as u32)?;
        for d in &self.drives {
            to.bytes(d.letter.as_bytes())?;
            to.n8(d.serial)?;
            to.n8(d.journal)?;
            to.n8(d.next as u64)?;
        }
        let there = |f: &&(u8, u64)| self.folder(f.0, f.1).is_some();
        let unread: Vec<_> = self.unread.iter().filter(there).copied().collect();
        to.n4(unread.len() as u32)?;
        for (drive, file) in unread {
            to.n4(drive.into())?;
            to.n8(file)?;
        }
        to.n4(self.dirs.len() as u32)?;
        for d in &self.dirs {
            for n in [d.file[0], d.file[1], d.parent, d.name, d.block, d.folders, d.entries, d.state()] {
                to.n4(n)?;
            }
        }
        to.n4(self.sorted.len() as u32)?;
        for d in &self.sorted {
            to.n4(*d)?;
        }
        to.bytes(&self.texts)?;
        to.n4(self.texts_then)?;
        to.n4(self.many.len() as u32)?;
        for (d, places) in &self.many {
            to.n4(*d)?;
            to.n4(places.len() as u32)?;
            for (b, n) in places {
                to.n4(*b)?;
                to.n4(*n)?;
            }
        }
        to.n4(self.blocks.len() as u32)?;
        for b in &self.blocks {
            let Some(b) = b else {
                to.put(&[0])?;
                continue;
            };
            let kind = match (&b.data, b.place) {
                (Data::Open(_), _) => 1,
                (_, Some(_)) => 2,
                (Data::Plain(_), None) => 3,
                (Data::Packed(_), None) => 4,
                (Data::Away, None) => return Err(damaged()),
            };
            to.put(&[kind, b.zone as u8])?;
            for n in [b.len, b.entries, b.dead] {
                to.n4(n)?;
            }
            to.bytes(&b.filter)?;
            match (&b.data, b.place) {
                (_, Some(p)) => {
                    to.n8(p.at)?;
                    to.n4(p.len)?;
                    to.n8(p.sum)?;
                }
                (Data::Open(d), _) => to.bytes(d)?,
                (Data::Plain(d) | Data::Packed(d), _) => to.bytes(d)?,
                (Data::Away, None) => {}
            }
        }
        to.n4(self.dated.len() as u32)?;
        for w in &self.dated {
            to.n8(*w)?;
        }
        to.put(MAGIC)?;
        to.flush()?;
        to.to.flush()?;
        let retired = std::mem::take(&mut self.retired);
        self.saved.extend(retired);
        Ok(())
    }

    /// The file [`Index::save`] wrote is in its place.
    pub fn saved(&mut self) {
        let mut space = self.space.lock().unwrap_or_else(|e| e.into_inner());
        self.saved.drain(..).for_each(|(at, len)| space.give(at, len));
    }

    /// The index of a saved file, with everything in the store left there: it can be searched at once. The work
    /// [`Index::job`] hands out brings it into the form of `tier`. An error means that it has to be built again.
    pub fn load(from: impl Read, rules: Rules, tier: Tier) -> io::Result<Index> {
        let mut from = In { from, piece: Vec::new(), at: 0 };
        let mut magic = [0; 8];
        from.get(&mut magic)?;
        let first = magic;
        if ![MAGIC, UNDATED].contains(&&first) {
            return Err(damaged());
        }
        let mut ix = Index::new(rules, tier);
        ix.undated = &first == UNDATED;
        for _ in 0..from.n4()? {
            let letter = String::from_utf8(from.bytes()?).map_err(|_| damaged())?;
            ix.drives.push(Drive { letter, serial: from.n8()?, journal: from.n8()?, next: from.n8()? as i64 });
        }
        for _ in 0..from.n4()? {
            ix.unread.push((from.n4()? as u8, from.n8()?));
        }
        for _ in 0..from.n4()? {
            let mut p = [0; 8];
            for n in &mut p {
                *n = from.n4()?;
            }
            ix.dirs.push(Dir::from_parts(p));
        }
        for _ in 0..from.n4()? {
            ix.sorted.push(from.n4()?);
        }
        ix.texts = from.bytes()?;
        ix.texts_then = from.n4()?;
        for _ in 0..from.n4()? {
            let d = from.n4()?;
            let mut places = Vec::new();
            for _ in 0..from.n4()? {
                places.push((from.n4()?, from.n4()?));
            }
            ix.many.insert(d, places);
        }
        for i in 0..from.n4()? {
            let block = block(&mut from, i)?;
            if let Some(Block { data: Data::Open(_), zone, .. }) = &block {
                ix.open[*zone as usize] = i;
            }
            ix.blocks.push(block);
        }
        if !ix.undated {
            for _ in 0..from.n4()? {
                ix.dated.push(from.n8()?);
            }
        }
        from.get(&mut magic)?;
        if magic != first || !sound(&ix) {
            return Err(damaged());
        }
        ix.space = Arc::new(Mutex::new(Space::new(
            ix.blocks.iter().flatten().filter_map(|b| b.place).map(|p| (p.at, u64::from(p.len))),
        )));
        Ok(ix.restored())
    }
}

fn block(from: &mut In<impl Read>, i: u32) -> io::Result<Option<Block>> {
    let mut kind = [0; 2];
    from.get(&mut kind[..1])?;
    if kind[0] == 0 {
        return Ok(None);
    }
    from.get(&mut kind[1..])?;
    let zone = *Zone::ALL.get(usize::from(kind[1])).ok_or_else(damaged)?;
    let (len, entries, dead) = (from.n4()?, from.n4()?, from.n4()?);
    let filter: Box<[u8]> = from.bytes()?.into();
    if len as usize > BLOCK || !(filter.is_empty() || filter.len() == FILTER) {
        return Err(damaged());
    }
    let mut place = None;
    let data = match kind[0] {
        2 => {
            place = Some(Place { at: from.n8()?, len: from.n4()?, sum: from.n8()? });
            Data::Away
        }
        1 => Data::Open(from.bytes()?),
        3 => Data::Plain(from.bytes()?.into()),
        4 => Data::Packed(from.bytes()?.into()),
        _ => return Err(damaged()),
    };
    Ok(Some(Block { zone, len, entries, dead, data, filter, place, stamp: i }))
}

/// Whether every number that is used as an index is one: the sums catch damage, this catches a file of ours that
/// was written wrong.
fn sound(ix: &Index) -> bool {
    let dirs = ix.dirs.len() as u32;
    let text = |at: u32| {
        let at = at as usize;
        ix.texts
            .get(at..at + 4)
            .is_some_and(|l| u32::from_le_bytes([l[0], l[1], l[2], l[3]]) as usize <= ix.texts.len() - at - 4)
    };
    let block = |b: u32| matches!(b, NONE | MANY | DENIED) || (b as usize) < ix.blocks.len();
    ix.sorted.iter().all(|d| *d < dirs)
        && ix.dirs.iter().all(|d| {
            (d.parent == NONE || d.parent < dirs)
                && text(d.name)
                && block(d.block)
                && usize::from(d.drive()) < ix.drives.len()
        })
        && ix.many.values().flatten().all(|p| (p.0 as usize) < ix.blocks.len())
}
