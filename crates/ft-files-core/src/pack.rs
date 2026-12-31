//! A small byte-wise packer for blocks of names. File names repeat a great deal, and a block has to be unpacked for
//! every search, so what counts is the speed of [`unpack`].
//!
//! Packed form, a series of steps: a head byte (upper four bits: number of literals, lower four: length of the copy
//! less four), more length bytes when a count is 15 (each adds its value, 255 goes on), the literals, and the distance
//! back as two bytes. The last step has distance 0 and no copy.

const MIN: usize = 4;
/// How many earlier places are compared for each position.
const TRIES: usize = 32;
const NONE: u32 = u32::MAX;

fn hash(d: &[u8], i: usize) -> usize {
    let word = u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]);
    (word.wrapping_mul(0x9E37_79B1) >> 16) as usize
}

fn more(out: &mut Vec<u8>, mut n: usize) {
    while n >= 255 {
        out.push(255);
        n -= 255;
    }
    out.push(n as u8);
}

/// `copy` is a length and a distance; `None` ends the packed form.
fn step(out: &mut Vec<u8>, literals: &[u8], copy: Option<(usize, u16)>) {
    let (len, distance) = copy.map_or((0, 0), |(len, distance)| (len - MIN, distance));
    out.push((literals.len().min(15) << 4 | len.min(15)) as u8);
    if literals.len() >= 15 {
        more(out, literals.len() - 15);
    }
    out.extend_from_slice(literals);
    out.extend_from_slice(&distance.to_le_bytes());
    if len >= 15 {
        more(out, len - 15);
    }
}

pub fn pack(d: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(d.len() / 2);
    let mut head = vec![NONE; 1 << 16];
    let mut earlier = vec![NONE; d.len()];
    let (mut at, mut from) = (0, 0);
    while at + MIN <= d.len() {
        let (mut best, mut place) = (0, 0);
        let mut try_at = head[hash(d, at)];
        for _ in 0..TRIES {
            if try_at == NONE || at - try_at as usize > usize::from(u16::MAX) {
                break;
            }
            // Ties keep the nearer copy. A longer one must also match the byte just past it.
            if at + best == d.len() {
                break;
            }
            let t = try_at as usize;
            try_at = earlier[t];
            if d[at + best] != d[t + best] {
                continue;
            }
            let len = d[t..].iter().zip(&d[at..]).take_while(|(a, b)| a == b).count();
            if len > best {
                (best, place) = (len, t);
            }
        }
        let used = if best >= MIN {
            step(&mut out, &d[from..at], Some((best, (at - place) as u16)));
            from = at + best;
            best
        } else {
            1
        };
        let last = (at + used).min(d.len() - (MIN - 1));
        for (i, before) in (at..last).zip(&mut earlier[at..last]) {
            *before = std::mem::replace(&mut head[hash(d, i)], i as u32);
        }
        at += used;
    }
    step(&mut out, &d[from..], None);
    out
}

fn count(s: &[u8], at: &mut usize, first: usize) -> Option<usize> {
    let mut n = first;
    if first == 15 {
        loop {
            let b = *s.get(*at)?;
            *at += 1;
            n += usize::from(b);
            if b != 255 {
                break;
            }
        }
    }
    Some(n)
}

/// Unpacks into the front of `out` and returns the length. `None` when the packed bytes are damaged or do not fit:
/// they may come from a file, so nothing about them is taken for granted.
pub fn unpack(s: &[u8], out: &mut [u8]) -> Option<usize> {
    const FAST: usize = 16;
    let (mut p, mut w) = (0, 0);
    loop {
        let head = usize::from(*s.get(p)?);
        p += 1;
        let lit = count(s, &mut p, head >> 4)?;
        // Most runs are short: sixteen bytes at once, of which the later steps write over what was too much.
        match (s.get(p..p + FAST), out.get_mut(w..w + FAST)) {
            (Some(from), Some(to)) if lit <= FAST => to.copy_from_slice(from),
            _ => out.get_mut(w..w + lit)?.copy_from_slice(s.get(p..p + lit)?),
        }
        p += lit;
        w += lit;
        let distance = usize::from(u16::from_le_bytes([*s.get(p)?, *s.get(p + 1)?]));
        p += 2;
        if distance == 0 {
            return (p == s.len()).then_some(w);
        }
        let len = count(s, &mut p, head & 15)? + MIN;
        let from = w.checked_sub(distance)?;
        let area = out.get_mut(from..)?;
        if distance >= FAST && len <= FAST && area.len() >= distance + FAST {
            let (a, b) = area.split_at_mut(distance);
            b[..FAST].copy_from_slice(&a[..FAST]);
        } else {
            // A copy that overlaps itself is a pattern that repeats: each round has twice as much of it to copy.
            let area = area.get_mut(..distance + len)?;
            let mut done = distance;
            while done < area.len() {
                let n = done.min(area.len() - done);
                area.copy_within(..n, done);
                done += n;
            }
        }
        w += len;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(d: &[u8]) -> usize {
        let packed = pack(d);
        for spare in [0, 64] {
            let mut out = vec![0; d.len() + spare];
            assert_eq!(unpack(&packed, &mut out), Some(d.len()));
            assert_eq!(&out[..d.len()], d);
        }
        packed.len()
    }

    #[test]
    fn nearest_tie_and_longer_match_farther_back() {
        // The last "abcd" ties at distances 5, 10 and 15. Only the oldest copy also has the '0'.
        for (data, last) in [(b"abcd0abcd1abcd2abcd".as_slice(), (4, 5)), (b"abcd0abcd1abcd2abcd0", (5, 15))] {
            let mut expected = Vec::new();
            step(&mut expected, b"abcd0", Some((4, 5)));
            step(&mut expected, b"1", Some((4, 5)));
            step(&mut expected, b"2", Some(last));
            step(&mut expected, b"", None);
            assert_eq!(pack(data), expected);
        }
    }

    #[test]
    fn what_goes_in_comes_out() {
        let mut seed = 7u32;
        let mut random = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        round(b"");
        round(b"abc");
        round(&[b'x'; 5000]);
        round(&b"abcabcabcabcabcabc".repeat(40));
        for n in [1usize, 15, 16, 17, 270, 271, 4000, 70_000] {
            let noise: Vec<u8> = (0..n).map(|_| random() as u8).collect();
            round(&noise);
            let words: Vec<u8> =
                (0..n).flat_map(|_| [b"index", b"main.", b"stylE"][random() as usize % 3].iter().copied()).collect();
            assert!(n < 100 || round(&words) < words.len() / 2);
        }
    }

    #[test]
    fn damaged_bytes_are_refused_and_never_panic() {
        let d = b"readme.md package.json readme.md index.js package.json".repeat(9);
        let packed = pack(&d);
        let mut out = vec![0; d.len()];
        for cut in 0..packed.len() {
            assert_ne!(unpack(&packed[..cut], &mut out), Some(d.len()));
        }
        for at in 0..packed.len() {
            for bit in 0..8 {
                let mut p = packed.clone();
                p[at] ^= 1 << bit;
                let _ = unpack(&p, &mut out);
            }
        }
        assert_eq!(unpack(&packed, &mut out[..d.len() - 1]), None);
    }
}
