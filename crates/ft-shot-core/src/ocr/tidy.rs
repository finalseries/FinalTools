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

/// How far the server reaches: a user, its name and a port, which ends it.
/// Chinese right behind a name that is whole without it, such as `a.cn`, is
/// the text going on, unless a path comes after it.
// https://www.rfc-editor.org/rfc/rfc3986#section-3.2
fn server_len(text: &[char]) -> usize {
    let part = |c: char| c.is_alphanumeric() || ".-_~:@%".contains(c);
    let plain = |c: char| c.is_ascii() && part(c);
    let reach = |from: usize, f: &dyn Fn(char) -> bool| from + text[from..].iter().take_while(|c| f(**c)).count();
    // Everything that is returned covers this much, so it is read only once.
    let ascii = reach(0, &plain);
    let user = text[..ascii].iter().rposition(|c| *c == '@').map_or(0, |i| i + 1);
    if user == ascii && text.get(ascii) == Some(&'[') {
        let end = reach(ascii + 1, &plain);
        return if text.get(end) == Some(&']') { reach(end + 1, &|c| c == ':' || c.is_ascii_digit()) } else { ascii };
    }
    // Far above what a name in another script may have.
    let all = ascii + text[ascii..].iter().take(300).take_while(|c| part(**c)).count();
    let port = (user..all).filter(|i| text[*i] == ':').find_map(|colon| {
        let end = reach(colon + 1, &|c| c.is_ascii_digit());
        (end > colon + 1 && text.get(end).is_none_or(|c| !plain(*c))).then_some(end)
    });
    if let Some(end) = port {
        return end;
    }
    let name = &text[user..ascii];
    let name = name.strip_prefix(&['w', 'w', 'w', '.']).unwrap_or(name);
    // The last label of a whole one is a country, a kind or a number.
    let last = name.rsplit(|c| *c == '.').next().unwrap_or_default();
    let whole = last.len() < name.len() && (last.len() > 1 || last.iter().any(char::is_ascii_digit));
    let whole = whole || name == ['l', 'o', 'c', 'a', 'l', 'h', 'o', 's', 't'];
    if whole && text.get(all) != Some(&'/') {
        ascii
    } else {
        all
    }
}

/// How far an address reaches that may have Chinese in it: up to a space,
/// a Chinese mark or a bracket that belongs to the text around it. The end of
/// the sentence is not a part of it.
fn address_len(text: &[char]) -> usize {
    let scheme = text.windows(3).take(6).position(|w| w == [':', '/', '/']).map_or(0, |i| i + 3);
    let mut len = scheme + server_len(&text[scheme..]);
    let path = text.get(len).is_some_and(|c| "/?#".contains(*c));
    let mut open = [0usize; 2];
    for &c in text[len..].iter().take_while(|_| path) {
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
    if text[at] != b'+' {
        return local(text, at);
    }
    let mut digits = 0;
    let mut end = at + 1;
    let mut group = None;
    let mut best = None;
    // Only the length says when such a number is whole, so there can be several
    // ends. The best is where whole numbers follow, or nothing, then the last.
    loop {
        if text.get(end).is_some_and(u8::is_ascii_digit) {
            digits += 1;
            end += 1;
            continue;
        }
        group.get_or_insert(end);
        if (8..=15).contains(&digits) && ends(text, end) {
            best = best.max(Some((follow(text, end), end)));
        }
        if !goes_on(text, end) || digits > 15 {
            return (best.map(|(_, end)| end), group.unwrap_or(end));
        }
        end += 1;
    }
}

/// The same for a number without a country code: it ends as soon as it is whole.
fn local(text: &[u8], at: usize) -> (Option<usize>, usize) {
    let mut digits = 0;
    let mut end = at;
    let mut group = None;
    // The next number may follow after a space as well.
    loop {
        if text.get(end).is_some_and(u8::is_ascii_digit) {
            digits += 1;
            end += 1;
            continue;
        }
        let first = *group.get_or_insert(end);
        let known = match text[at..end] {
            [b'1', b'3'..=b'9', ..] => digits == 11,
            [b'0', b'1'..=b'9', ..] => (10..=12).contains(&digits),
            _ => false,
        };
        if known && ends(text, end) {
            return (Some(end), first);
        }
        if !goes_on(text, end) || digits > 15 {
            return (None, first);
        }
        end += 1;
    }
}

fn ends(text: &[u8], at: usize) -> bool {
    text.get(at).is_none_or(|b| !b.is_ascii_alphanumeric())
}

/// Whether one separator and more digits come here.
fn goes_on(text: &[u8], at: usize) -> bool {
    text.get(at).is_some_and(|b| b" -".contains(b)) && text.get(at + 1).is_some_and(u8::is_ascii_digit)
}

/// What the digits behind a number are: 2 for whole numbers up to their end or
/// none at all, 1 for one whole number at least, 0 for anything else.
fn follow(text: &[u8], mut at: usize) -> u8 {
    let mut found = 0;
    while goes_on(text, at) {
        let next = (text[at] == b' ').then(|| local(text, at + 1).0).flatten();
        let Some(end) = next else { return found };
        (at, found) = (end, 1);
    }
    2
}
