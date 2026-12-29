//! Readings (01's REQ-44, REQ-45): a name that begins with a Han character is also found by the full readings of its
//! Han characters written together, or by their initials, or by a beginning of either. The answers are those of
//! `ft_common::matcher`, whose analysed names cost far too much memory for every file; this walks the kept bytes.

use std::sync::OnceLock;

use ft_common::reading::{readings, WORDS};
use unicode_general_category::{get_general_category, GeneralCategory as G};

use crate::name::{chars, first_char};

/// A typed reading has at most this many letters: the places reached are the bits of one number.
const MOST: usize = 127;

const FIRST: u32 = 0x3400;
const LAST: u32 = 0x9FFF;

/// The readings of the Han characters nearly all names use, looked up by the character's number.
struct Table {
    /// Into `lists`; 0 is "none".
    of: Vec<u16>,
    lists: Vec<Vec<&'static str>>,
    /// The letters the readings of a character begin with, a bit for each.
    first: Vec<u32>,
}

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut lists = vec![Vec::new()];
        let mut seen = std::collections::HashMap::from([(Vec::new(), 0u16)]);
        let of = (FIRST..=LAST).map(|n| {
            let list = char::from_u32(n).map(readings).unwrap_or_default();
            *seen.entry(list).or_insert_with_key(|list| {
                lists.push(list.clone());
                (lists.len() - 1) as u16
            })
        });
        let of: Vec<u16> = of.collect();
        let bit = |r: &&str| r.bytes().next().map_or(0, letter_bit);
        let begins: Vec<u32> = lists.iter().map(|l| l.iter().map(bit).fold(0, |all, b| all | b)).collect();
        Table { first: of.iter().map(|l| begins[usize::from(*l)]).collect(), of, lists }
    })
}

/// No reading begins with `ü`.
fn letter_bit(b: u8) -> u32 {
    if b.is_ascii_lowercase() {
        1 << (b - b'a')
    } else {
        0
    }
}

fn with_readings<T>(c: char, f: impl FnOnce(&[&'static str]) -> T) -> T {
    match (c as u32).checked_sub(FIRST) {
        Some(i) if i <= LAST - FIRST => {
            let t = table();
            f(&t.lists[usize::from(t.of[i as usize])])
        }
        _ if c.is_ascii() => f(&[]),
        _ => f(&readings(c)),
    }
}

/// Characters that stand between two Han characters without ending the readings (01's REQ-83).
fn passed_over(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_punctuation() || c.is_ascii_whitespace();
    }
    c.is_whitespace()
        || matches!(
            get_general_category(c),
            G::ConnectorPunctuation
                | G::DashPunctuation
                | G::OpenPunctuation
                | G::ClosePunctuation
                | G::InitialPunctuation
                | G::FinalPunctuation
                | G::OtherPunctuation
                | G::MathSymbol
                | G::CurrencySymbol
                | G::ModifierSymbol
                | G::OtherSymbol
        )
}

/// The Han characters readings can use, each with the reading that counts as its common one when a word fixes it.
fn han(name: &[u8]) -> impl Iterator<Item = (char, Option<&'static str>)> + '_ {
    let mut prev = None;
    let begins = first_char(name).and_then(|(c, _)| c.ok()).is_some_and(has_reading);
    let mut left = chars(if begins { name } else { &[] });
    std::iter::from_fn(move || loop {
        let c = left.next()?.ok()?;
        let before = prev.replace(c);
        if has_reading(c) {
            let word = |p| WORDS.iter().find(|(w, _)| w.chars().eq([p, c]));
            return Some((c, before.and_then(word).and_then(|(_, r)| r.get(1).copied())));
        }
        if !passed_over(c) {
            return None;
        }
    })
}

fn has_reading(c: char) -> bool {
    with_readings(c, |r| !r.is_empty())
}

/// A typed letter against one of a reading. `ü` can be typed as `ü`, `v` or `u`.
fn eq(q: u8, r: char) -> bool {
    if q == UMLAUT {
        r == 'ü'
    } else {
        q as char == r || (r == 'ü' && (q == b'v' || q == b'u'))
    }
}

/// `ü` as typed, in one byte.
const UMLAUT: u8 = 1;

/// What was typed, as letters of readings.
pub struct Letters(Box<[u8]>);

/// `None`: no match. Else whether an uncommon reading was needed (01's REQ-47).
pub type Matched = Option<bool>;

impl Letters {
    /// `typed` is folded, without white space. `None` when it cannot be a reading.
    pub fn new(typed: &str) -> Option<Letters> {
        let letters: Option<Vec<u8>> = typed
            .chars()
            .map(|c| match c {
                'a'..='z' => Some(c as u8),
                'ü' => Some(UMLAUT),
                _ => None,
            })
            .collect();
        letters.filter(|l| !l.is_empty() && l.len() <= MOST).map(|l| Letters(l.into()))
    }

    pub fn matches(&self, name: &[u8]) -> Matched {
        // On a computer with Chinese names most are ruled out here, by their first character.
        if let Some((Ok(c), _)) = first_char(name) {
            let begins = (c as u32).checked_sub(FIRST).and_then(|i| table().first.get(i as usize));
            if begins.is_some_and(|b| b & letter_bit(self.0[0]) == 0) {
                return None;
            }
        }
        match (self.full(name), self.initials(name)) {
            (Some(a), Some(b)) => Some(a && b),
            (a, b) => a.or(b),
        }
    }

    fn full(&self, name: &[u8]) -> Matched {
        let q = &*self.0;
        // Bit i: the first i letters are used up. The first set has common readings only.
        let (mut plain, mut any) = (1u128, 1u128);
        let mut found = None;
        for (c, fixed) in han(name) {
            let (mut plain2, mut any2) = (0, 0);
            with_readings(c, |list| {
                for (k, r) in list.iter().enumerate() {
                    let common = fixed.map_or(k == 0, |f| f == *r);
                    let mut left = any;
                    while left != 0 {
                        let i = left.trailing_zeros() as usize;
                        left &= left - 1;
                        let ok = r.chars().zip(&q[i..]).take_while(|(r, q)| eq(**q, *r)).count();
                        let len = r.chars().count();
                        let clean = common && plain >> i & 1 == 1;
                        if i + ok == q.len() && ok > 0 {
                            found = Some(found.unwrap_or(true) && !clean);
                        } else if ok == len {
                            any2 |= 1 << (i + len);
                            plain2 |= u128::from(clean) << (i + len);
                        }
                    }
                }
            });
            (plain, any) = (plain2, any2);
            if any == 0 || found == Some(false) {
                break;
            }
        }
        found
    }

    fn initials(&self, name: &[u8]) -> Matched {
        let mut odd = false;
        let mut left = self.0.iter();
        for (c, fixed) in han(name) {
            let Some(q) = left.next() else { return Some(odd) };
            let used = with_readings(c, |list| {
                let fits = |r: &&str| r.chars().next().is_some_and(|r| eq(*q, r));
                let common = fixed.or(list.first().copied());
                common.filter(|r| fits(r)).map(|_| false).or_else(|| list.iter().any(fits).then_some(true))
            });
            odd |= used?;
        }
        left.next().is_none().then_some(odd)
    }

    /// The first letters in the two kinds [`beginnings`] gives.
    pub fn beginning(&self) -> [Vec<u8>; 2] {
        let start: Vec<u8> = self.0.iter().take(3).map(|b| plain_letter(*b)).collect();
        [[&[FULL], &start[..]].concat(), [&[INITIALS], &start[..]].concat()]
    }
}

const FULL: u8 = 5;
const INITIALS: u8 = 6;

fn plain_letter(b: u8) -> u8 {
    if b == UMLAUT || b == b'v' {
        b'u'
    } else {
        b
    }
}

/// Calls `f` with every beginning of up to three letters that finds `name` by its readings, marked as full readings
/// or initials: what [`Letters::beginning`] gives for a query that matches is among them. Some may come twice.
pub fn beginnings(name: &[u8], mut f: impl FnMut(&[u8])) {
    let mut first = ['\0'; 3];
    let mut n = 0;
    for (c, _) in han(name).take(3) {
        first[n] = c;
        n += 1;
    }
    extend(&first[..n], [FULL, 0, 0, 0], 1, false, &mut f);
    extend(&first[..n], [INITIALS, 0, 0, 0], 1, true, &mut f);
}

/// Goes on from the first `len` bytes of `so_far` with every reading of the first of `left`, and so on.
fn extend(left: &[char], so_far: [u8; 4], len: usize, initials: bool, f: &mut dyn FnMut(&[u8])) {
    let Some((c, left)) = left.split_first() else { return };
    with_readings(*c, |list| {
        for r in list {
            let (mut now, mut n) = (so_far, len);
            for c in r.chars().take(if initials { 1 } else { usize::MAX }) {
                if n == now.len() {
                    break;
                }
                now[n] = if c == 'ü' { b'u' } else { c as u8 };
                n += 1;
                f(&now[..n]);
            }
            if n < now.len() {
                extend(left, now, n, initials, f);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_common::matcher::{Form, Matcher};
    use ft_common::name::IndexedName;
    use ft_common::text::Query;

    const NAMES: [&str; 18] = [
        "季度报告.docx",
        "银行流水 2026",
        "音乐",
        "长城",
        "重庆行",
        "女儿",
        "绿色旅行",
        "略",
        "微信WeChat",
        "a报告",
        " 报告",
        "《报告》",
        "报《告》单",
        "报a告",
        "报 告-书",
        "报\u{301}告",
        "行",
        "〇一二",
    ];

    /// The shared matcher's answer by readings alone.
    fn shared(q: &str, name: &str) -> Matched {
        // The matcher returns its best form; a reading is what is left when the name cannot match as written.
        let m = Matcher::new().match_name(&Query::parse(q)?, &IndexedName::new(name))?;
        matches!(m.form, Form::Readings | Form::ReadingInitials).then_some(m.alt > 0)
    }

    #[test]
    fn answers_like_the_shared_matcher() {
        let mut hits = 0;
        for name in NAMES {
            let mut typed: Vec<String> = Vec::new();
            beginnings(name.as_bytes(), |b| typed.push(String::from_utf8(b[1..].to_vec()).unwrap()));
            for q in [
                "jidubaogao",
                "jidubaog",
                "jdbg",
                "jdbgx",
                "yinhangliu",
                "yinxing",
                "yhls",
                "yinyue",
                "yinle",
                "yl",
                "changcheng",
                "zhangcheng",
                "cc",
                "chongqinghang",
                "zhongqing",
                "cqh",
                "nver",
                "nuer",
                "nüer",
                "lvse",
                "luse",
                "lüsel",
                "lslx",
                "lue",
                "lve",
                "l",
                "baogao",
                "bg",
                "baogaodan",
                "baogaoshu",
                "bgs",
                "h",
                "x",
                "xing",
                "heng",
                "wx",
                "weixinw",
                "yi",
                "lingyier",
            ] {
                typed.push(q.to_owned());
            }
            for q in typed {
                let own = Letters::new(&q).unwrap().matches(name.as_bytes());
                assert_eq!(own, shared(&q, name), "{q} in {name}");
                hits += usize::from(own.is_some());
                if own.is_some() {
                    let mut all = Vec::new();
                    beginnings(name.as_bytes(), |b| all.push(b.to_vec()));
                    assert!(Letters::new(&q).unwrap().beginning().iter().any(|b| all.contains(b)), "{q} in {name}");
                }
            }
        }
        assert!(hits > 100, "{hits}");
    }

    #[test]
    fn only_letters_can_be_a_reading() {
        for q in ["", "bao gao", "bg1", "é", &"a".repeat(MOST + 1)] {
            assert!(Letters::new(q).is_none(), "{q}");
        }
    }
}
