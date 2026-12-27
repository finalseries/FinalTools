//! A typed amount of something, which summons the plug-in for it with no keyword (`amounts` in `plugin.json`): `100 usd`,
//! `$99`, `1.5万日元`. Only whether it is one is looked at here; what it comes to is the plug-in's to say.

use ft_common::han::simplify;
use ft_common::text::is_mark;
use windows::Win32::Globalization::{NormalizationKC, NormalizeString};

/// Longer than any amount that is typed.
const MAX_TEXT: usize = 200;

/// The one of `units` that `text` has an amount of, right after the amount or right before it. What follows is the plug-in's:
/// `100 usd to jpy`.
pub fn unit<'a>(units: &'a [String], text: &str) -> Option<&'a str> {
    if units.is_empty() || text.chars().nth(MAX_TEXT).is_some() {
        return None;
    }
    let text = plain(text);
    let text = text.trim();
    let after = amounts(text);
    let is = |unit: &&String| {
        let unit = plain(unit);
        let first = text.strip_prefix(&unit).is_some_and(|rest| starts_amount(rest.trim_start()));
        first || after.iter().filter_map(|&at| text[at..].strip_prefix(&unit)).any(|rest| ends_word(&unit, rest))
    };
    units.iter().find(is).map(String::as_str)
}

/// `text` with its width, letter case and script aside. An upper-case letter can be that of two lower-case ones (`μ` and the
/// micro sign), and a lower-case one that of two upper-case ones (`ẞ` and `SS`), so it goes to lower case, upper and lower
/// again; that takes some letters and their accents apart, which are put together again.
fn plain(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let lower: String = compose(text).to_lowercase().to_uppercase().chars().flat_map(char::to_lowercase).collect();
    simplify(&compose(&lower))
}

/// `text` in Unicode's form KC: full-width and half-width forms and every kind of space as the usual ones, and a letter and
/// its accent as one.
fn compose(text: &str) -> String {
    let from: Vec<u16> = text.encode_utf16().collect();
    // KC makes a character 18 long at most.
    let mut to = vec![0; from.len() * 18];
    // SAFETY: both slices live through the call, which is given their lengths.
    let len = unsafe { NormalizeString(NormalizationKC, &from, Some(&mut to)) };
    match usize::try_from(len) {
        Ok(len @ 1..) => String::from_utf16_lossy(&to[..len]),
        _ => text.to_string(),
    }
}

/// Whether a number or a finished sum is first, or a number that is still being typed: `1,2` on the way to `1,299`.
fn starts_amount(text: &str) -> bool {
    let typing = text.rsplit_once(',').filter(|(_, last)| (1..3).contains(&last.len()) && run(last) == last.len());
    !amounts(typing.map_or(text, |(before, _)| before)).is_empty()
}

/// What a sum read so far ends in.
#[derive(Clone, Copy, PartialEq)]
enum End {
    /// Nothing, a sign or an open bracket: a number has to come.
    Wanting,
    Digits,
    /// 百, 千, 万 or 亿, after which there may be more digits: `1万5千`.
    Numeral,
    /// A closed bracket, or the `k` of `20k`.
    Whole,
}

/// Where what follows the number or the sum may begin that the text begins with. There is more than one answer: `100m` is an
/// amount of `m`, or a hundred million of something, and `3万事达` may be 3 of `万事达`. A sum has to be all there: `100 +` and
/// `(100` are not.
fn amounts(text: &str) -> Vec<usize> {
    let mut found = Vec::new();
    let (mut end, mut open, mut at) = (End::Wanting, 0, 0);
    loop {
        let rest = &text[at..];
        let next = rest.chars().next();
        if end != End::Wanting && open == 0 && !next.is_some_and(char::is_whitespace) {
            found.push(at);
        }
        let Some(c) = next else { break };
        let mut length = c.len_utf8();
        end = match (c, end) {
            ('0'..='9' | '.', End::Wanting | End::Numeral) => {
                let Some(number) = number(rest) else { break };
                length = number;
                End::Digits
            }
            // `20k usd`, but not `20krw`.
            ('k' | 'w' | 'm', End::Digits) if text[..at].ends_with(|c: char| c.is_ascii_digit()) && !rest[1..].starts_with(in_word) => End::Whole,
            ('百' | '千' | '万' | '亿', End::Digits | End::Numeral) => End::Numeral,
            ('(', End::Wanting) => {
                open += 1;
                End::Wanting
            }
            (')', End::Digits | End::Numeral | End::Whole) if open > 0 => {
                open -= 1;
                End::Whole
            }
            ('+' | '-', _) => End::Wanting,
            ('*' | '/' | '×' | '÷', End::Digits | End::Numeral | End::Whole) => End::Wanting,
            (c, end) if c.is_whitespace() => end,
            _ => break,
        };
        at += length;
    }
    found
}

/// The length of the number first in the text: `1,299.50`, `1 299.50`. One point at most, and the thousands in threes.
fn number(text: &str) -> Option<usize> {
    let mut at = run(text);
    if let Some(comma) = text[at..].chars().next().filter(|c| matches!(c, ',' | ' ') && (1..=3).contains(&at)) {
        while text[at..].strip_prefix(comma).is_some_and(|group| run(group) == 3) {
            at += comma.len_utf8() + 3;
        }
    }
    if let Some(part) = text[at..].strip_prefix('.') {
        let digits = run(part);
        if at + digits == 0 {
            return None;
        }
        at += 1 + digits;
    }
    let more = text[at..].strip_prefix(['.', ',']);
    let ended = !text[at..].starts_with('.') && more.is_none_or(|rest| run(rest) == 0);
    ended.then_some(at)
}

/// How many digits are first.
fn run(text: &str) -> usize {
    text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len())
}

/// A word goes on until something else: `100 users` is no amount of `us`.
fn ends_word(unit: &str, rest: &str) -> bool {
    !(unit.ends_with(in_word) && rest.starts_with(in_word))
}

/// A digit, or a letter with its marks and joiners, but for the scripts in which a word goes on without a space: Han, kana,
/// Hangul, whose particles follow at once, and those of South-East Asia.
fn in_word(c: char) -> bool {
    let unspaced = matches!(c, '\u{e00}'..='\u{109f}' | '\u{1100}'..='\u{11ff}' | '\u{1780}'..='\u{17ff}' | '\u{1950}'..='\u{1aaf}' | '\u{2e80}'..='\u{a4cf}')
        || matches!(c, '\u{a960}'..='\u{a9df}' | '\u{ac00}'..='\u{d7ff}' | '\u{f900}'..='\u{faff}' | '\u{1b000}'..='\u{1b2ff}' | '\u{20000}'..);
    (c.is_alphanumeric() || is_mark(c) || matches!(c, '\u{200c}' | '\u{200d}')) && !unspaced
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_letter_is_the_same_in_either_case() {
        for c in '\0'..=char::MAX {
            let (lower, upper): (String, String) = (c.to_lowercase().collect(), c.to_uppercase().collect());
            for other in [lower, upper].iter().filter(|other| !other.chars().eq([c])) {
                assert_eq!(plain(&c.to_string()), plain(other), "{c:?} {other:?}");
            }
        }
    }

    #[test]
    fn an_amount_is_a_number_beside_a_unit() {
        let units = ["usd", "krw", "$", "hk$", "¥", "日元", "港幣", "zł", "₩", "¢", "m", "萬事達", "मन", "ドル", "ト", "원", "µs", "straße", "λίρες", "ΐ"].map(String::from);
        for (text, found) in [
            ("100 usd", "usd"),
            (" 100USD ", "usd"),
            ("１００ ｕｓｄ", "usd"),
            ("usd 100", "usd"),
            ("$1,299.50", "$"),
            ("$ .5", "$"),
            ("HK$88", "hk$"),
            ("￥100", "¥"),
            ("1.5万日元", "日元"),
            ("1.5 萬 日元换人民币", "日元"),
            ("20k usd", "usd"),
            ("20krw", "krw"),
            ("(100+20)*3 usd to jpy", "usd"),
            ("100 usd, jpy", "usd"),
            ("100 港币", "港幣"),
            ("100m", "m"),
            ("50Ｍ", "m"),
            ("20m usd", "usd"),
            ("3万事达", "萬事達"),
            ("3*-2 usd", "usd"),
            ("1 000 usd", "usd"),
            ("1 000 000.5 usd", "usd"),
            ("1\u{202f}000 usd", "usd"),
            ("１\u{3000}２９９．５０\u{3000}ｕｓｄ", "usd"),
            ("1\u{2009}000 usd", "usd"),
            ("1\u{a0}000 usd", "usd"),
            ("20k+5 usd", "usd"),
            ("(20k) usd", "usd"),
            ("(20K + 5m)*2 usd", "usd"),
            ("20k$", "$"),
            ("100 मन", "मन"),
            ("100 मन।", "मन"),
            ("100ﾄﾞﾙ", "ドル"),
            ("ﾄﾞﾙ100", "ドル"),
            ("100ﾄﾙ", "ト"),
            ("100원을", "원"),
            ("100 µs", "µs"),
            ("100 ΜS", "µs"),
            ("100 μs", "µs"),
            ("100 STRASSE", "straße"),
            ("100 STRAẞE", "straße"),
            ("100 ΛΊΡΕΣ", "λίρες"),
            ("100 λι\u{301}ρες", "λίρες"),
            ("100 Ϊ\u{301}", "ΐ"),
            ("usd (100)", "usd"),
            ("usd 100 +", "usd"),
            ("$1,2", "$"),
            ("$1,299,5", "$"),
            ("-100 usd", "usd"),
            ("(-2+3) usd", "usd"),
            ("usd -100", "usd"),
            ("1万5千日元", "日元"),
            ("(1万)日元", "日元"),
            ("1,299,000.5 usd", "usd"),
            ("5. usd", "usd"),
            ("100日元を", "日元"),
            ("100 zł", "zł"),
            ("100zł换人民币", "zł"),
            ("￦100", "₩"),
            ("100￦", "₩"),
            ("100￠", "¢"),
            ("￠100", "¢"),
        ] {
            assert_eq!(unit(&units, text), Some(found), "{text:?}");
        }
        for text in ["", "100", "usd", "usd jpy", "100 usdt", "100 u", "7zip", "360", "a 100 usd", "() usd", "- usd", "2026-12-24", "100 k", "$", "$HOME", "100 文件 usd", "100 + usd", "100 / usd", "(100 usd", "100) usd", "100 + k usd", "100 złoty", "100 usdé", "100 usdⱥ", "100 usdꙁ", "100 mł", "100 मन्त्र", "100 मन\u{93c}", "100 usd\u{301}", "100 ﾄﾞ", "100 ト\u{3099}", "100 m²", "20k5 usd", "20k 5 usd", "20k万 usd", "1万k usd", "20 k+5 usd", "(20k usd", "1.2.3 usd", "100 + 2..3 usd", "1,5 usd", "1,,000 usd", ",5 usd", "1.5,000 usd", ". usd", "1 2 usd", "(1)2 usd", "10 00 usd", "1000 000 usd", "1000,000 usd", "usd (100", "usd (100 +", "usd 1.2.3", "$1,5 jpy", "$,5"] {
            assert_eq!(unit(&units, text), None, "{text:?}");
        }
        assert_eq!(unit(&[], "100 usd"), None);
        assert_eq!(unit(&units, &format!("{} usd", "1".repeat(MAX_TEXT))), None);
    }
}
