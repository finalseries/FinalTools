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
    let after = past_amount(text);
    let is = |unit: &&String| {
        let unit = plain(unit);
        let first = text.strip_prefix(&unit).is_some_and(|rest| starts_number(rest.trim_start()));
        first || after.and_then(|rest| rest.strip_prefix(&unit)).is_some_and(|rest| ends_word(&unit, rest))
    };
    units.iter().find(is).map(String::as_str)
}

fn plain(text: &str) -> String {
    let narrow = |c: char| match c {
        '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
        '￥' => '¥',
        '￡' => '£',
        c => c,
    };
    simplify(&text.chars().map(narrow).collect::<String>()).to_lowercase()
}

fn starts_number(text: &str) -> bool {
    text.strip_prefix('.').unwrap_or(text).starts_with(|c: char| c.is_ascii_digit())
}

/// What comes after the number or the sum the text begins with.
fn past_amount(text: &str) -> Option<&str> {
    let sum = |c: char| c.is_ascii_digit() || c.is_whitespace() || ".,()+-*/×÷百千万亿".contains(c);
    if !starts_number(text.trim_start_matches(['(', ' '])) {
        return None;
    }
    let (amount, rest) = text.split_at(text.find(|c| !sum(c))?);
    // `20k usd`, but not `20krw`.
    let thousands = rest.strip_prefix(['k', 'w', 'm']).filter(|r| amount.ends_with(|c: char| c.is_ascii_digit()) && !r.starts_with(|c: char| c.is_ascii_alphabetic()));
    Some(thousands.unwrap_or(rest).trim_start())
}

/// A word of Latin letters goes on until something else: `100 users` is no amount of `us`.
fn ends_word(unit: &str, rest: &str) -> bool {
    !(unit.ends_with(|c: char| c.is_ascii_alphanumeric()) && rest.starts_with(|c: char| c.is_ascii_alphanumeric()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_amount_is_a_number_beside_a_unit() {
        let units = ["usd", "krw", "$", "hk$", "¥", "日元", "港幣"].map(String::from);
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
        ] {
            assert_eq!(unit(&units, text), Some(found), "{text:?}");
        }
        for text in ["", "100", "usd", "usd jpy", "100 usdt", "100 u", "7zip", "360", "a 100 usd", "() usd", "- usd", "2026-12-24", "100 k", "$", "$HOME", "100 文件 usd"] {
            assert_eq!(unit(&units, text), None, "{text:?}");
        }
        assert_eq!(unit(&[], "100 usd"), None);
        assert_eq!(unit(&units, &format!("{} usd", "1".repeat(MAX_TEXT))), None);
    }
}
