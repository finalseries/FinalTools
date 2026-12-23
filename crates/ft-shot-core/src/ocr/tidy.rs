//! What the 整理 and 提取 menus of a result do to a text. Text with a broken
//! surrogate pair is left alone.
use super::text::wide;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tidy {
    BlankLines,
    Spaces,
    HalfWidth,
    ChineseMarks,
    Upper,
    Lower,
}

impl Tidy {
    pub fn label(self) -> &'static str {
        match self {
            Self::BlankLines => "删除空行",
            Self::Spaces => "删除多余空格",
            Self::HalfWidth => "全角字母和数字转半角",
            Self::ChineseMarks => "英文标点转中文标点",
            Self::Upper => "转成大写",
            Self::Lower => "转成小写",
        }
    }

    /// None if nothing changes.
    pub fn apply(self, text: &[u16]) -> Option<Vec<u16>> {
        let old = String::from_utf16(text).ok()?;
        let new = match self {
            Self::BlankLines => blank_lines(&old),
            Self::Spaces => spaces(&old),
            Self::HalfWidth => old.chars().map(half).collect(),
            Self::ChineseMarks => chinese_marks(&old),
            Self::Upper => old.to_uppercase(),
            Self::Lower => old.to_lowercase(),
        };
        (new != old).then(|| new.encode_utf16().collect())
    }
}

fn blank_lines(text: &str) -> String {
    let lines = text.lines().filter(|l| !l.trim().is_empty());
    let mut out = lines.collect::<Vec<_>>().join("\r\n");
    // A selection may end with the break before the next line.
    if text.ends_with('\n') && !out.is_empty() {
        out.push_str("\r\n");
    }
    out
}

/// Tabs stay: they separate the columns of a table.
fn spaces(text: &str) -> String {
    let space = |c: char| c != '\t' && c != '\n' && c != '\r' && c.is_whitespace();
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if !space(c) {
            out.push(c);
            continue;
        }
        while chars.next_if(|c| space(*c)).is_some() {}
        let edge = |c: Option<char>| c.is_none_or(|c| matches!(c, '\t' | '\n' | '\r'));
        let (before, after) = (out.chars().next_back(), chars.peek().copied());
        let chinese = before.is_some_and(wide) && after.is_some_and(wide);
        if !edge(before) && !edge(after) && !chinese {
            out.push(' ');
        }
    }
    out
}

/// https://www.unicode.org/charts/PDF/UFF00.pdf
fn half(c: char) -> char {
    match c {
        '\u{3000}' => ' ',
        '０'..='９' | 'Ａ'..='Ｚ' | 'ａ'..='ｚ' => {
            char::from_u32(c as u32 - 0xFEE0).unwrap_or(c)
        }
        _ => c,
    }
}

/// Only beside Chinese text, so that numbers and code stay whole, and never
/// within an address, whatever its path is written in.
fn chinese_marks(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut address = 0;
    let at = |i: Option<usize>| i.and_then(|i| chars.get(i)).copied();
    let mut out = String::with_capacity(text.len());
    // Whether each open bracket became a Chinese one, so that its partner does too.
    let mut open = Vec::new();
    for (i, &c) in chars.iter().enumerate() {
        if i >= address && scheme(&chars[i..], i.checked_sub(1).map(|i| chars[i])).is_some() {
            address = i + address_len(&chars[i..]);
        }
        if i < address {
            out.push(c);
            continue;
        }
        let before = at(i.checked_sub(1)).is_some_and(wide);
        let after = at(Some(i + 1)).is_some_and(wide);
        let ends = at(Some(i + 1)).is_none_or(char::is_whitespace);
        let sentence = before && (after || ends);
        out.push(match c {
            ',' if sentence => '，',
            '.' if sentence => '。',
            '!' if before => '！',
            '?' if before => '？',
            ':' if sentence => '：',
            ';' if sentence => '；',
            '(' => {
                open.push(before || after);
                if before || after {
                    '（'
                } else {
                    c
                }
            }
            ')' if open.pop().unwrap_or(before) => '）',
            _ => c,
        });
    }
    out
}

/// What an address begins with, if one begins here.
fn scheme<T: Copy + Into<u32>>(text: &[T], before: Option<T>) -> Option<&'static str> {
    let ascii = |c: T| u8::try_from(c.into()).ok().filter(u8::is_ascii);
    if before.and_then(ascii).is_some_and(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    let starts = |s: &&str| {
        let mut own = text.iter().map(|c| ascii(*c));
        s.bytes().all(|b| own.next().flatten().is_some_and(|c| c.eq_ignore_ascii_case(&b)))
    };
    ["https://", "http://", "www."].into_iter().find(starts)
}

/// How far an address reaches that may have Chinese in it: up to a space, a
/// Chinese mark or a bracket that belongs to the text around it. The end of
/// the sentence is not a part of it.
fn address_len(text: &[char]) -> usize {
    let mut open = [0usize; 2];
    let mut len = 0;
    for &c in text {
        let known = c.is_ascii_graphic() && !"\"<>`{}|\\^".contains(c);
        if !known && (c.is_ascii() || !c.is_alphanumeric()) {
            break;
        }
        match c {
            '(' => open[0] += 1,
            '[' => open[1] += 1,
            ')' if open[0] == 0 => break,
            ']' if open[1] == 0 => break,
            ')' => open[0] -= 1,
            ']' => open[1] -= 1,
            _ => {}
        }
        len += 1;
    }
    len - text[..len].iter().rev().take_while(|c| ".,;:!?'".contains(**c)).count()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Find {
    Link,
    Mail,
    Phone,
}

impl Find {
    pub const ALL: [Self; 3] = [Self::Link, Self::Mail, Self::Phone];

    pub fn label(self) -> &'static str {
        match self {
            Self::Link => "网址",
            Self::Mail => "邮箱",
            Self::Phone => "电话",
        }
    }

    /// Where they are, in UTF-16 units and in order.
    pub fn all(self, text: &[u16]) -> Vec<Range<usize>> {
        // Everything looked for is ASCII, so a unit is a character. Any other
        // one, half of a pair included, ends what is found.
        let bytes: Vec<u8> = text.iter().map(|&u| u8::try_from(u).map_or(0, |b| if b < 128 { b } else { 0 })).collect();
        match self {
            Self::Link => links(&bytes),
            Self::Mail => mails(&bytes),
            Self::Phone => phones(&bytes),
        }
    }
}

fn links(text: &[u8]) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let Some(scheme) = scheme(rest, at.checked_sub(1).map(|i| text[i])) else {
            at += 1;
            continue;
        };
        let inside = |b: &u8| b.is_ascii_graphic() && !b"\"<>`{}|\\^".contains(b);
        let mut len = rest.iter().take_while(|b| inside(b)).count();
        // The end of the sentence is not a part of it, nor is a bracket around it.
        let count = |b: u8| rest[..len].iter().filter(|c| **c == b).count();
        let mut round = count(b')').saturating_sub(count(b'('));
        let mut square = count(b']').saturating_sub(count(b'['));
        while let Some(&last) = rest[..len].last() {
            match last {
                b')' if round > 0 => round -= 1,
                b']' if square > 0 => square -= 1,
                _ if b".,;:!?'".contains(&last) => {}
                _ => break,
            }
            len -= 1;
        }
        if len > scheme.len() {
            found.push(at..at + len);
        }
        at += len.max(1);
    }
    found
}

fn mails(text: &[u8]) -> Vec<Range<usize>> {
    let mut found: Vec<Range<usize>> = Vec::new();
    for at in (0..text.len()).filter(|&i| text[i] == b'@') {
        let name = |b: &&u8| b.is_ascii_alphanumeric() || b"._%+-".contains(b);
        let host = |b: &&u8| b.is_ascii_alphanumeric() || b".-".contains(b);
        let mut start = at - text[..at].iter().rev().take_while(name).count();
        let mut end = at + 1 + text[at + 1..].iter().take_while(host).count();
        // The other marks may begin a name.
        while start < at && text[start] == b'.' {
            start += 1;
        }
        while end > at + 1 && b".-".contains(&text[end - 1]) {
            end -= 1;
        }
        let domain = &text[at + 1..end];
        let last = domain.rsplit(|b| *b == b'.').next().unwrap_or_default();
        let whole = domain.contains(&b'.') && last.len() > 1 && last.iter().all(u8::is_ascii_alphabetic);
        if start < at && whole && found.last().is_none_or(|f| f.end <= start) {
            found.push(start..end);
        }
    }
    found
}

/// Mobile and landline numbers of mainland China, and any number that begins
/// with a country code. A date or an amount is not one.
fn phones(text: &[u8]) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let fresh = at == 0 || !(text[at - 1].is_ascii_alphanumeric() || b".+-".contains(&text[at - 1]));
        if !fresh || !(text[at].is_ascii_digit() || text[at] == b'+') {
            at += 1;
            continue;
        }
        let (whole, group) = phone(text, at);
        found.extend(whole.map(|end| at..end));
        at = whole.unwrap_or(group);
    }
    found
}

/// Where the number that begins here ends, if it is one, and its first group.
fn phone(text: &[u8], at: usize) -> (Option<usize>, usize) {
    let abroad = text[at] == b'+';
    let mut digits = usize::from(!abroad);
    let mut end = at + 1;
    let mut whole = None;
    let mut group = None;
    // One separator at a time between the digits. The next number may
    // follow after a space as well.
    loop {
        if text.get(end).is_some_and(u8::is_ascii_digit) {
            digits += 1;
            end += 1;
            continue;
        }
        let first = *group.get_or_insert(end);
        let known = match text[at..end] {
            [b'+', ..] => (8..=15).contains(&digits),
            [b'1', b'3'..=b'9', ..] => digits == 11,
            [b'0', b'1'..=b'9', ..] => (10..=12).contains(&digits),
            _ => false,
        };
        if known && text.get(end).is_none_or(|b| !b.is_ascii_alphanumeric()) {
            whole = Some(end);
        }
        let more = text.get(end).is_some_and(|b| b" -".contains(b))
            && text.get(end + 1).is_some_and(u8::is_ascii_digit);
        // With a country code only the length says when it is whole, so look
        // whether another number begins here. That one has none.
        let next = || whole == Some(end) && text[end] == b' ' && phone(text, end + 1).0.is_some();
        if !more || digits > 15 || (whole.is_some() && !abroad) || next() {
            return (whole, first);
        }
        end += 1;
    }
}
