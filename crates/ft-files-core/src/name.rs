//! How names are kept: one after another, each after a tag byte below 32, which no kept name contains.
//!
//! A name is UTF-8. Windows also allows names that are not valid UTF-16, and other systems can write control
//! characters into one: a lone surrogate is kept as the three bytes its number gives, a control character as `C0`
//! and a second byte, so every name comes back exactly as it was.
//!
//! The search compares bytes and ignores the case of ASCII letters only. A name that folds to anything else (01's
//! REQ-41: full-width letters, `É`) is followed by its folded form under [`FOLDED`].

use ft_common::text::fold_into;

pub const FILE: u8 = 0;
pub const FOLDER: u8 = 1;
/// The folded form of the name before it.
pub const FOLDED: u8 = 3;
/// Begins the names of one folder: its number and the count of its rewrites, see `block`.
pub const HEADER: u8 = 4;
/// When the file before it changed last, see `kinds`: [`DATE`] bytes with the tag, after the folded form if there is one.
pub const DATED: u8 = 5;
/// The tag and a number of 35 bits in seven bits a byte, all with the top bit set, so that none is a tag or ASCII.
pub const DATE: usize = 1 + 5;
/// The latest date there is, in seconds since 1601. 0 stands for none.
pub const LAST_DATE: u64 = (1 << 35) - 1;

pub fn is_tag(b: u8) -> bool {
    b < 32
}

fn push_unit(out: &mut Vec<u8>, c: Result<char, u16>) {
    match c {
        Ok(c) if (c as u32) < 32 => out.extend([0xC0, 0x80 | c as u8]),
        Ok(c) => out.extend(c.encode_utf8(&mut [0; 4]).as_bytes()),
        Err(lone) => out.extend([0xE0 | (lone >> 12) as u8, 0x80 | (lone >> 6 & 63) as u8, 0x80 | (lone & 63) as u8]),
    }
}

/// Appends one entry of a folder: its tag, its name and, if needed, the folded form.
pub fn push_entry(out: &mut Vec<u8>, folder: bool, name: &[u16]) {
    out.push(if folder { FOLDER } else { FILE });
    if name.iter().all(|c| (32..128).contains(c)) {
        out.extend(name.iter().map(|c| *c as u8));
        return;
    }
    let from = out.len();
    for c in char::decode_utf16(name.iter().copied()) {
        push_unit(out, c.map_err(|e| e.unpaired_surrogate()));
    }
    let folded = fold(&out[from..]);
    if !folded.eq_ignore_ascii_case(&out[from..]) {
        out.push(FOLDED);
        out.extend(folded);
    }
}

/// Appends the date of the entry before it.
pub fn push_date(out: &mut Vec<u8>, date: u64) {
    let date = date.min(LAST_DATE);
    out.push(DATED);
    out.extend((0..5).map(|i| 0x80 | (date >> (7 * i)) as u8));
}

/// The date at the end of a whole entry.
pub fn date_of(entry: &[u8]) -> Option<u64> {
    let date = &entry[entry.len().checked_sub(DATE)?..];
    (date[0] == DATED).then(|| date[1..].iter().rev().fold(0, |n, b| n << 7 | u64::from(b & 127)))
}

/// The first character of kept bytes and its length: `Err` for what is not valid text.
pub fn first_char(b: &[u8]) -> Option<(Result<char, u16>, usize)> {
    let one = *b.first()?;
    if one < 0x80 {
        return Some((Ok(one as char), 1));
    }
    let next = |i: usize| b.get(i).map_or(0, |b| u32::from(b & 63));
    let (n, len) = match one {
        0xC0 => (next(1), 2),
        0..=0xDF => (u32::from(one & 31) << 6 | next(1), 2),
        0xE0..=0xEF => (u32::from(one & 15) << 12 | next(1) << 6 | next(2), 3),
        _ => (u32::from(one & 7) << 18 | next(1) << 12 | next(2) << 6 | next(3), 4),
    };
    Some((char::from_u32(n).ok_or(n as u16), len.min(b.len())))
}

pub fn chars(mut b: &[u8]) -> impl Iterator<Item = Result<char, u16>> + '_ {
    std::iter::from_fn(move || {
        let (c, len) = first_char(b)?;
        b = &b[len..];
        Some(c)
    })
}

/// The kept bytes with every character folded.
pub fn fold(name: &[u8]) -> Vec<u8> {
    let (mut out, mut buf) = (Vec::with_capacity(name.len()), Vec::new());
    for c in chars(name) {
        match c {
            Ok(c) => {
                buf.clear();
                fold_into(c, &mut buf);
                buf.iter().for_each(|c| push_unit(&mut out, Ok(*c)));
            }
            lone => push_unit(&mut out, lone),
        }
    }
    out
}

/// The name as Windows has it.
pub fn to_wide(name: &[u8]) -> Vec<u16> {
    let mut out = Vec::with_capacity(name.len());
    for c in chars(name) {
        match c {
            Ok(c) => out.extend_from_slice(c.encode_utf16(&mut [0; 2])),
            Err(lone) => out.push(lone),
        }
    }
    out
}

/// The name to show: what is not text becomes U+FFFD.
pub fn to_text(name: &[u8]) -> String {
    chars(name).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
}

pub fn char_count(name: &[u8]) -> usize {
    // Every character has one byte that is not a continuation.
    name.iter().filter(|b| **b & 0xC0 != 0x80).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &[u16]) -> Vec<u8> {
        let mut out = Vec::new();
        push_entry(&mut out, false, name);
        out
    }

    #[test]
    fn every_name_comes_back_as_it_was() {
        let names: [&[u16]; 6] = [
            &"readme.md".encode_utf16().collect::<Vec<_>>(),
            &"季度报告 🖼 É.docx".encode_utf16().collect::<Vec<_>>(),
            &[0xD800, 65, 0xDC00],
            &[1, 31, 65],
            &[0xDBFF],
            &[],
        ];
        for name in names {
            let kept = entry(name);
            let end = kept[1..].iter().position(|b| is_tag(*b)).map_or(kept.len(), |p| p + 1);
            assert_eq!(to_wide(&kept[1..end]), name);
            assert_eq!(char_count(&kept[1..end]), char::decode_utf16(name.iter().copied()).count());
        }
    }

    #[test]
    fn dates_come_back_and_hold_no_tag() {
        for date in [0, 1, 127, 128, 13_443_000_000, LAST_DATE] {
            let mut kept = entry(&[65]);
            assert_eq!(date_of(&kept), None);
            push_date(&mut kept, date);
            assert_eq!((kept.len(), date_of(&kept)), (2 + DATE, Some(date)));
            assert!(kept[3..].iter().all(|b| *b >= 0x80));
        }
        assert_eq!(date_of(b"\0longer than a date"), None);
    }

    #[test]
    fn the_folded_form_is_kept_only_where_ascii_case_is_not_enough() {
        let kept = |s: &str| entry(&s.encode_utf16().collect::<Vec<_>>());
        for plain in ["README.md", "报告A.docx", "é.txt"] {
            assert!(!kept(plain).contains(&FOLDED), "{plain}");
        }
        for (name, folded) in [("É.TXT", "é.txt"), ("ＡＢ１", "ab1"), ("\u{212A}ey", "key")] {
            assert!(kept(name).ends_with(&[&[FOLDED], folded.as_bytes()].concat()), "{name}");
        }
    }
}
