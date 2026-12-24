//! A typed amount of something, which summons the plug-in for it with no keyword (`amounts` in `plugin.json`): `100 usd`,
//! `$99`, `1.5万日元`. Only whether it is one is looked at here; what it comes to is the plug-in's to say.

use ft_common::han::simplify;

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
    let after = after_amount(text);
    let is = |unit: &&String| {
        let unit = plain(unit);
        let first = text.strip_prefix(&unit).is_some_and(|rest| starts_number(rest.trim_start()));
        first || after.iter().filter_map(|rest| rest.strip_prefix(&unit)).any(|rest| ends_word(&unit, rest))
    };
    units.iter().find(is).map(String::as_str)
}

fn plain(text: &str) -> String {
    let narrow = |c: char| match c {
        '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
        '￠' => '¢',
        '￡' => '£',
        '￥' => '¥',
        '￦' => '₩',
        c => c,
    };
    simplify(&text.chars().map(narrow).collect::<String>()).to_lowercase()
}

/// With signs and brackets before it, as a sum may begin.
fn starts_number(text: &str) -> bool {
    let text = text.trim_start_matches(|c: char| "(+-".contains(c) || c.is_whitespace());
    text.strip_prefix('.').unwrap_or(text).starts_with(|c: char| c.is_ascii_digit())
}

/// What a sum read so far ends in.
#[derive(Clone, Copy, PartialEq)]
enum End {
    /// Nothing, a sign or an open bracket: a number has to come.
    Wanting,
    Digits,
    /// 百, 千, 万 or 亿, after which there may be more digits: `1万5千`.
    Numeral,
    Bracket,
}

/// What may come after the number or the sum the text begins with. There is more than one answer: `100m` is an amount of `m`,
/// or a hundred million of something, and `3万事达` may be 3 of `万事达`. A sum has to be all there: `100 +` and `(100` are not.
fn after_amount(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let (mut end, mut open) = (End::Wanting, 0);
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if end != End::Wanting && open == 0 && !c.is_whitespace() {
            found.push(rest);
            // `20k usd`, but not `20krw`.
            let short = rest.strip_prefix(['k', 'w', 'm']).filter(|r| text[..text.len() - rest.len()].ends_with(|c: char| c.is_ascii_digit()) && !r.starts_with(in_word));
            found.extend(short.map(str::trim_start));
        }
        let mut length = c.len_utf8();
        end = match (c, end) {
            ('0'..='9' | '.', End::Wanting | End::Numeral) => {
                let digits = rest.find(|c: char| !c.is_ascii_digit() && c != '.' && c != ',').unwrap_or(rest.len());
                let number = rest[..digits].trim_end_matches(',');
                if !is_number(number) {
                    break;
                }
                length = number.len();
                End::Digits
            }
            ('百' | '千' | '万' | '亿', End::Digits | End::Numeral) => End::Numeral,
            ('(', End::Wanting) => {
                open += 1;
                End::Wanting
            }
            (')', End::Digits | End::Numeral | End::Bracket) if open > 0 => {
                open -= 1;
                End::Bracket
            }
            ('+' | '-', _) => End::Wanting,
            ('*' | '/' | '×' | '÷', End::Digits | End::Numeral | End::Bracket) => End::Wanting,
            (c, end) if c.is_whitespace() => end,
            _ => break,
        };
        rest = &rest[length..];
    }
    found
}

/// `1,299.50`: one point at most, and commas only before three digits.
fn is_number(text: &str) -> bool {
    let (whole, part) = text.split_once('.').unwrap_or((text, ""));
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    let mut groups = whole.split(',');
    let first = groups.next().unwrap_or_default();
    let grouped = first.len() == whole.len() || (1..=3).contains(&first.len());
    grouped && digits(first) && groups.all(|g| g.len() == 3 && digits(g)) && digits(part) && text != "."
}

/// A word goes on until something else: `100 users` is no amount of `us`.
fn ends_word(unit: &str, rest: &str) -> bool {
    !(unit.ends_with(in_word) && rest.starts_with(in_word))
}

/// A digit, or a letter with its accents, but for the scripts in which a word goes on without a space: Han, kana, Hangul, whose
/// particles follow at once, and those of South-East Asia.
fn in_word(c: char) -> bool {
    let accent = matches!(c, '\u{300}'..='\u{36f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}' | '\u{fe20}'..='\u{fe2f}');
    let unspaced = matches!(c, '\u{e00}'..='\u{109f}' | '\u{1100}'..='\u{11ff}' | '\u{1780}'..='\u{17ff}' | '\u{1950}'..='\u{1aaf}' | '\u{2e80}'..='\u{a4cf}')
        || matches!(c, '\u{a960}'..='\u{a9df}' | '\u{ac00}'..='\u{d7ff}' | '\u{f900}'..='\u{faff}' | '\u{ff66}'..='\u{ffdc}' | '\u{1b000}'..='\u{1b2ff}' | '\u{20000}'..);
    accent || (c.is_alphanumeric() && !unspaced)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_amount_is_a_number_beside_a_unit() {
        let units = ["usd", "krw", "$", "hk$", "¥", "日元", "港幣", "zł", "₩", "¢", "m", "萬事達"].map(String::from);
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
        for text in ["", "100", "usd", "usd jpy", "100 usdt", "100 u", "7zip", "360", "a 100 usd", "() usd", "- usd", "2026-12-24", "100 k", "$", "$HOME", "100 文件 usd", "100 + usd", "100 / usd", "(100 usd", "100) usd", "100 + k usd", "100 złoty", "100 usdé", "100 usdⱥ", "100 usdꙁ", "100 mł", "1.2.3 usd", "100 + 2..3 usd", "1,5 usd", "1,,000 usd", ",5 usd", "1.5,000 usd", ". usd", "1 2 usd", "(1)2 usd"] {
            assert_eq!(unit(&units, text), None, "{text:?}");
        }
        assert_eq!(unit(&[], "100 usd"), None);
        assert_eq!(unit(&units, &format!("{} usd", "1".repeat(MAX_TEXT))), None);
    }
}
