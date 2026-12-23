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

/// Only beside Chinese text, so that numbers, addresses and code stay whole.
fn chinese_marks(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let at = |i: Option<usize>| i.and_then(|i| chars.get(i)).copied();
    let mut out = String::with_capacity(text.len());
    // Whether each open bracket became a Chinese one, so that its partner does too.
    let mut open = Vec::new();
    for (i, &c) in chars.iter().enumerate() {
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

fn starts(bytes: &[u8], what: &str) -> bool {
    bytes.get(..what.len()).is_some_and(|b| b.eq_ignore_ascii_case(what.as_bytes()))
}

fn links(text: &[u8]) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let fresh = at == 0 || !text[at - 1].is_ascii_alphanumeric();
        let scheme = ["https://", "http://", "www."].into_iter().find(|s| fresh && starts(rest, s));
        let Some(scheme) = scheme else {
            at += 1;
            continue;
        };
        let inside = |b: &u8| b.is_ascii_graphic() && !b"\"<>`{}|\\^".contains(b);
        let mut len = rest.iter().take_while(|b| inside(b)).count();
        // The end of the sentence is not a part of it, nor is a bracket around it.
        while let Some(&last) = rest[..len].last() {
            let count = |b: u8| rest[..len].iter().filter(|c| **c == b).count();
            let loose = match last {
                b')' => count(b')') > count(b'('),
                b']' => count(b']') > count(b'['),
                _ => b".,;:!?'".contains(&last),
            };
            if !loose {
                break;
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
        while start < at && b".-%+".contains(&text[start]) {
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
            group.get_or_insert(end);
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
            if !more || digits > 15 || (whole.is_some() && !abroad) {
                break;
            }
            end += 1;
        }
        found.extend(whole.map(|end| at..end));
        at = whole.or(group).unwrap_or(end);
    }
    found
}
