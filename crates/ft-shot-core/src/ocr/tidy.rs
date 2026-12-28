//! What the 整理 and 提取 menus of a result do to a text. Text with a broken
//! surrogate pair is left alone.
use ft_common::tr;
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
            Self::BlankLines => tr!("删除空行", "Remove Blank Lines"),
            Self::Spaces => tr!("删除多余空格", "Remove Extra Spaces"),
            Self::HalfWidth => tr!("全角字母和数字转半角", "Convert Full-Width Letters and Digits to Half-Width"),
            Self::ChineseMarks => tr!("英文标点转中文标点", "Convert English Punctuation to Chinese"),
            Self::Upper => tr!("转成大写", "Make Uppercase"),
            Self::Lower => tr!("转成小写", "Make Lowercase"),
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
    // Where the address ends that was found last.
    let mut whole = 0;
    let at = |i: Option<usize>| i.and_then(|i| chars.get(i)).copied();
    let mut out = String::with_capacity(text.len());
    // Whether each open bracket became a Chinese one, so that its partner does too.
    let mut open = Vec::new();
    for (i, &c) in chars.iter().enumerate() {
        if i >= whole {
            whole = i + address(&chars, i).unwrap_or(0);
        }
        if i < whole {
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

/// How long the address is that begins at this character, if one does. All of
/// it may be in another script than Latin: the name of the server as well as
/// the path, the query or the fragment, which may follow the name directly.
fn address(text: &[char], at: usize) -> Option<usize> {
    let before = at.checked_sub(1).map(|i| text[i]);
    if before.is_some_and(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let text = &text[at..];
    let starts = |s: &&str| {
        let mut own = text.iter();
        s.chars().all(|c| own.next().is_some_and(|o| o.eq_ignore_ascii_case(&c)))
    };
    let scheme = ["https://", "http://", "www."].into_iter().find(starts)?.len();
    // The `www.` is a part of the name.
    let server = if text[scheme - 1] == '/' { scheme } else { 0 };
    let mut len = server + server_len(&text[server..]);
    if text.get(len).is_some_and(|c| "/?#".contains(*c)) {
        len += path_len(&text[len..]);
    }
    // The end of the sentence is not a part of it.
    len -= text[..len].iter().rev().take_while(|c| ".,;:!?'".contains(**c)).count();
    (len > scheme).then_some(len)
}

/// How far the server reaches: a user, its name and a port, which ends it.
/// Chinese right behind a name that is whole without it, such as `a.cn`, is
/// the text going on, unless a path comes after it, or a query or a fragment
/// after more labels: `shop.my例子.中国?x=1`.
// https://www.rfc-editor.org/rfc/rfc3986#section-3.2
fn server_len(text: &[char]) -> usize {
    let part = |c: char| c.is_alphanumeric() || ".-_~:@%".contains(c);
    let plain = |c: char| c.is_ascii() && part(c);
    let reach = |from: usize, f: &dyn Fn(char) -> bool| from + text[from..].iter().take_while(|c| f(**c)).count();
    // Everything that is returned covers this much, so it is read only once.
    let ascii = reach(0, &plain);
    // A password has more marks. Far above what one may be long.
    let more = |c: char| plain(c) || "!$&'*+=".contains(c);
    let far = text.iter().take(ascii.max(200)).take_while(|c| more(**c)).count();
    let user = text[..far].iter().rposition(|c| *c == '@').map_or(0, |i| i + 1);
    let ascii = reach(user, &plain);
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
    let goes_on = match text.get(all) {
        Some('/') => true,
        Some('?' | '#') => text[ascii..all].contains(&'.'),
        _ => false,
    };
    if whole && !goes_on {
        ascii
    } else {
        all
    }
}

/// How far a path reaches with its query and fragment: up to a space, a mark
/// of a Chinese sentence or a bracket that belongs to the text around it.
/// Anything else that is not ASCII, such as a picture character, may be in it.
fn path_len(text: &[char]) -> usize {
    // Quotation marks and brackets of any script, and the wide forms of the
    // ASCII marks.
    // https://www.unicode.org/charts/PDF/U2000.pdf, U3000.pdf and UFF00.pdf
    let mark = |c: char| {
        matches!(c, '«' | '»' | '‹' | '›' | '\u{2018}'..='\u{201F}' | '—' | '…' | '\u{200B}' | '\u{FEFF}')
            || matches!(c, '、'..='〃' | '〈'..='】' | '〔'..='〟')
            || matches!(c, '！'..='／' | '：'..='＠' | '［'..='｀' | '｛'..='､')
    };
    let mut open = [0usize; 2];
    let ends = |c: char| {
        if !c.is_ascii() {
            return c.is_whitespace() || c.is_control() || mark(c);
        }
        let kind = usize::from(matches!(c, '[' | ']'));
        match c {
            '(' | '[' => open[kind] += 1,
            ')' | ']' if open[kind] == 0 => return true,
            ')' | ']' => open[kind] -= 1,
            _ => {}
        }
        !c.is_ascii_graphic() || "\"<>`{}|\\^".contains(c)
    };
    text.iter().copied().position(ends).unwrap_or(text.len())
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
            Self::Link => tr!("网址", "Web address"),
            Self::Mail => tr!("邮箱", "Email"),
            Self::Phone => tr!("电话", "Phone"),
        }
    }

    /// Where they are, in UTF-16 units and in order.
    pub fn all(self, text: &[u16]) -> Vec<Range<usize>> {
        match self {
            Self::Link => links(text),
            Self::Mail => mails(&units(text)),
            Self::Phone => phones(&units(text)),
        }
    }
}

fn links(text: &[u16]) -> Vec<Range<usize>> {
    // Half of a pair ends an address, as a control character does.
    let chars: Vec<char> = char::decode_utf16(text.iter().copied()).map(|c| c.unwrap_or('\0')).collect();
    let mut found = Vec::new();
    let (mut at, mut unit) = (0, 0);
    while at < chars.len() {
        let len = address(&chars, at);
        let next = at + len.unwrap_or(1);
        let end = unit + chars[at..next].iter().map(|c| c.len_utf16()).sum::<usize>();
        if len.is_some() {
            found.push(unit..end);
        }
        (at, unit) = (next, end);
    }
    found
}

/// A letter such as é, which belongs to the word that it is in.
const LETTER: u8 = 0xFF;

/// Mail addresses and numbers are ASCII, so for them a unit is a character.
/// Any other one, half of a pair included, ends what is found.
fn units(text: &[u16]) -> Vec<u8> {
    let unit = |&u: &u16| match u {
        0..=0x7F => u as u8,
        // Latin, Greek and Cyrillic, but not the × and ÷ among them, and the
        // accents that follow a letter as characters of their own.
        // https://www.unicode.org/charts/PDF/U0080.pdf and those up to U0500
        0x300..=0x36F => LETTER,
        0xC0..=0x52F if char::from_u32(u.into()).is_some_and(char::is_alphabetic) => LETTER,
        _ => 0,
    };
    text.iter().map(unit).collect()
}

// https://www.rfc-editor.org/rfc/rfc5322#section-3.2.3
fn mails(text: &[u8]) -> Vec<Range<usize>> {
    let mut found: Vec<Range<usize>> = Vec::new();
    for at in (0..text.len()).filter(|&i| text[i] == b'@') {
        // A name may have `=/?{|}` and a backtick as well, but in a text they
        // stand before one: MAIL=me@example.org.
        let name = |b: &&u8| b.is_ascii_alphanumeric() || b"._%+-'!#$&*^~".contains(b);
        let host = |b: &&u8| b.is_ascii_alphanumeric() || b".-".contains(b);
        // The address before this one may end right here: a@b.cn&c@d.cn.
        let from = found.last().map_or(0, |f| f.end).min(at);
        let mut start = at - text[from..at].iter().rev().take_while(name).count();
        let mut end = at + 1 + text[at + 1..].iter().take_while(host).count();
        let cut = text.get(end) == Some(&LETTER);
        // A quotation mark or the like is around the name.
        while start < at && !text[start].is_ascii_alphanumeric() && !b"_%+-".contains(&text[start]) {
            start += 1;
        }
        // The end of a name with other letters is somebody else's.
        let cut = cut || start.checked_sub(1).is_some_and(|i| text[i] == LETTER);
        while end > at + 1 && b".-".contains(&text[end - 1]) {
            end -= 1;
        }
        let domain = &text[at + 1..end];
        let last = domain.rsplit(|b| *b == b'.').next().unwrap_or_default();
        let whole = domain.contains(&b'.') && last.len() > 1 && last.iter().all(u8::is_ascii_alphabetic);
        if start < at && whole && !cut {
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

/// Neither more of the same nor the decimals of an amount come here.
fn ends(text: &[u8], at: usize) -> bool {
    let decimals = text.get(at) == Some(&b'.') && text.get(at + 1).is_some_and(u8::is_ascii_digit);
    !decimals && text.get(at).is_none_or(|b| !b.is_ascii_alphanumeric())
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
