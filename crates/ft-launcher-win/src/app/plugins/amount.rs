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

fn starts_number(text: &str) -> bool {
    text.strip_prefix('.').unwrap_or(text).starts_with(|c: char| c.is_ascii_digit())
}

/// What may come after the number or the sum the text begins with. There is more than one answer: `100m` is an amount of `m`,
/// or a hundred million of something, and `3万事达` may be 3 of `万事达`.
fn after_amount(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    if !starts_number(text.trim_start_matches(['(', ' '])) {
        return found;
    }
    for (at, c) in text.char_indices() {
        let (amount, rest) = text.split_at(at);
        if is_whole(amount) {
            found.push(rest.trim_start());
            // `20k usd`, but not `20krw`.
            let short = rest.strip_prefix(['k', 'w', 'm']).filter(|r| amount.ends_with(|c: char| c.is_ascii_digit()) && !r.starts_with(in_word));
            found.extend(short.map(str::trim_start));
        }
        if !(c.is_ascii_digit() || c.is_whitespace() || ".,()+-*/×÷百千万亿".contains(c)) {
            break;
        }
    }
    found
}

/// Whether a number or a sum is all there: `100 +` and `(100` are not.
fn is_whole(sum: &str) -> bool {
    // Whether a number or a bracket just ended, so that an operator may follow.
    let mut value = false;
    let mut open = 0;
    for c in sum.chars().filter(|c| !c.is_whitespace()) {
        match c {
            '0'..='9' => value = true,
            '.' | ',' => {}
            '百' | '千' | '万' | '亿' if value => {}
            '(' if !value => open += 1,
            ')' if value && open > 0 => open -= 1,
            '+' | '-' | '*' | '/' | '×' | '÷' if value => value = false,
            // A sign.
            '+' | '-' => {}
            _ => return false,
        }
    }
    value && open == 0
}

/// A word goes on until something else: `100 users` is no amount of `us`.
fn ends_word(unit: &str, rest: &str) -> bool {
    !(unit.ends_with(in_word) && rest.starts_with(in_word))
}

/// A digit, or a letter of a script that puts spaces between words: Latin with its accents, Greek, Cyrillic. Han does not.
fn in_word(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}') || (c.is_alphanumeric() && matches!(c, '\0'..='\u{58f}' | '\u{1e00}'..='\u{1fff}'))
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
            ("1 000 usd", "usd"),
            ("100 zł", "zł"),
            ("100zł换人民币", "zł"),
            ("￦100", "₩"),
            ("100￦", "₩"),
            ("100￠", "¢"),
            ("￠100", "¢"),
        ] {
            assert_eq!(unit(&units, text), Some(found), "{text:?}");
        }
        for text in ["", "100", "usd", "usd jpy", "100 usdt", "100 u", "7zip", "360", "a 100 usd", "() usd", "- usd", "2026-12-24", "100 k", "$", "$HOME", "100 文件 usd", "100 + usd", "100 / usd", "(100 usd", "100) usd", "100 + k usd", "100 złoty", "100 usdé", "100 mł"] {
            assert_eq!(unit(&units, text), None, "{text:?}");
        }
        assert_eq!(unit(&[], "100 usd"), None);
        assert_eq!(unit(&units, &format!("{} usd", "1".repeat(MAX_TEXT))), None);
    }
}
