//! Finding places in a block of names. Plain loops over fixed pieces: the compiler turns them into vector code.

const STEP: usize = 64;

/// How common a byte is in file names, roughly: the search looks for the two rarest of a word.
fn common(b: u8) -> u8 {
    match b {
        b'e' => 9,
        b'a' | b'i' | b'n' | b'o' | b'r' | b's' | b't' => 8,
        b'c' | b'd' | b'l' | b'm' | b'p' | b'u' | b'.' | b'-' | b'_' => 6,
        b'0'..=b'9' => 6,
        b'b' | b'f' | b'g' | b'h' => 5,
        // Han characters begin with E4 to E9.
        0xE4..=0xE9 => 7,
        0x80.. => 4,
        _ => 3,
    }
}

/// A word to look for. ASCII letters are found in either case; the word itself is folded.
pub struct Needle {
    word: Box<[u8]>,
    /// The places of the two bytes that are compared first.
    at: [usize; 2],
}

impl Needle {
    /// `word` is not empty.
    pub fn new(word: &[u8]) -> Needle {
        let mut order: Vec<usize> = (0..word.len()).collect();
        order.sort_by_key(|i| (common(word[*i]), *i));
        Needle { at: [order[0], *order.get(1).unwrap_or(&order[0])], word: word.into() }
    }

    pub fn word(&self) -> &[u8] {
        &self.word
    }

    fn here(&self, d: &[u8], p: usize) -> bool {
        d.get(p..p + self.word.len()).is_some_and(|d| d.eq_ignore_ascii_case(&self.word))
    }

    /// Calls `f` with every place of the word at or after `from`, in order.
    pub fn each(&self, d: &[u8], from: usize, mut f: impl FnMut(usize)) {
        let [i, k] = self.at;
        let case = |b: u8| if b.is_ascii_lowercase() { 32u8 } else { 0 };
        let (a, z) = (self.word[i], self.word[k]);
        let (ca, cz) = (case(a), case(z));
        let mut p = from;
        while let (Some(x), Some(y)) = (piece(d, p + i), piece(d, p + k)) {
            let mut same = [0u8; STEP];
            for n in 0..STEP {
                same[n] = u8::from(x[n] | ca == a) & u8::from(y[n] | cz == z);
            }
            places(&same, |n| {
                if self.here(d, p + n) {
                    f(p + n);
                }
            });
            p += STEP;
        }
        (p..(d.len() + 1).saturating_sub(self.word.len())).filter(|p| self.here(d, *p)).for_each(f);
    }

    pub fn is_in(&self, d: &[u8]) -> bool {
        let first = self.word[0];
        let last = d.len().saturating_sub(self.word.len() - 1);
        d[..last].iter().enumerate().any(|(p, b)| b.to_ascii_lowercase() == first && self.here(d, p))
    }
}

fn piece(d: &[u8], p: usize) -> Option<&[u8; STEP]> {
    d.get(p..p + STEP)?.try_into().ok()
}

/// Calls `f` with the places of the ones.
#[inline(always)]
fn places(same: &[u8; STEP], mut f: impl FnMut(usize)) {
    if same.iter().fold(0, |all, b| all | b) == 0 {
        return;
    }
    for (n, eight) in same.as_chunks::<8>().0.iter().enumerate() {
        let mut bits = u64::from_le_bytes(*eight);
        while bits != 0 {
            f(n * 8 + bits.trailing_zeros() as usize / 8);
            bits &= bits - 1;
        }
    }
}

/// Calls `f` with the place of every tag that is followed by a byte of `E3` or more: names that may begin with a
/// Han character are among them.
pub fn wide_starts(d: &[u8], mut f: impl FnMut(usize)) {
    let mut p = 0;
    while let (Some(x), Some(y)) = (piece(d, p), piece(d, p + 1)) {
        let mut same = [0u8; STEP];
        for n in 0..STEP {
            same[n] = u8::from(x[n] < 32) & u8::from(y[n] >= 0xE3);
        }
        places(&same, |n| f(p + n));
        p += STEP;
    }
    (p..d.len().saturating_sub(1)).filter(|p| d[*p] < 32 && d[p + 1] >= 0xE3).for_each(f);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_every_place_wherever_it_stands() {
        let words: [&[u8]; 6] = [b"in", b"a", b".md", "报告".as_bytes(), b"[]", b"report"];
        for word in words {
            for len in 0..300 {
                let mut d: Vec<u8> = b"..xi{Nn}bREPORt".iter().cycle().take(len).copied().collect();
                for at in [0, 1, 63, 64, 65, 200, len.saturating_sub(word.len())] {
                    if at + word.len() <= len {
                        d[at..at + word.len()].copy_from_slice(&word.to_ascii_uppercase());
                    }
                }
                let want: Vec<usize> = (0..len).filter(|p| d[*p..].to_ascii_lowercase().starts_with(word)).collect();
                let needle = Needle::new(word);
                for from in [0, 5] {
                    let mut got = Vec::new();
                    needle.each(&d, from, |p| got.push(p));
                    assert_eq!(got, want.iter().copied().filter(|p| *p >= from).collect::<Vec<_>>());
                }
                assert_eq!(needle.is_in(&d), !want.is_empty());
            }
        }
    }

    #[test]
    fn finds_names_that_begin_wide() {
        for before in 0..140 {
            let mut d = vec![b'x'; before];
            d.extend("\0报\0a\x01字".as_bytes());
            let mut got = Vec::new();
            wide_starts(&d, |p| got.push(p));
            assert_eq!(got, [before, before + 6]);
        }
    }
}
