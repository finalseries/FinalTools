//! Lines for a label that cuts what it cannot break: a static control breaks only between words and truncates a word
//! longer than its width (SS_LEFT), so a long path or name is broken here first. Pure: the measuring is given.

/// `text` broken into lines that each fit. `fit(units)` says how many leading UTF-16 units of `units` fit the width,
/// or `None` when it could not measure. Each line ends after the last space, path separator, CJK punctuation or CJK
/// character that fits, else after the last unit that fits; never between the two halves of a surrogate pair; and it
/// always takes at least one whole character, so every line makes progress. A line that cannot be measured is kept
/// whole, as the label would show it. The text's own line breaks are kept; a line's trailing spaces and the next
/// line's leading spaces at a break are dropped.
pub fn break_lines(text: &str, mut fit: impl FnMut(&[u16]) -> Option<usize>) -> Vec<String> {
    let mut out = Vec::new();
    for logical in text.split('\n') {
        let units: Vec<u16> = logical.encode_utf16().collect();
        if units.is_empty() {
            out.push(String::new());
            continue;
        }
        let mut start = 0;
        while start < units.len() {
            let rest = &units[start..];
            let Some(n) = fit(rest) else {
                out.push(String::from_utf16_lossy(rest));
                break;
            };
            if n >= rest.len() {
                out.push(String::from_utf16_lossy(rest));
                break;
            }
            let first = if is_high(rest[0]) && rest.len() > 1 { 2 } else { 1 };
            let n = n.max(first);
            let mut cut = rest[..n].iter().rposition(|&c| breaks_after(c)).map_or(n, |i| i + 1);
            if cut < rest.len() && is_high(rest[cut - 1]) {
                cut -= 1;
            }
            if cut == 0 {
                cut = first;
            }
            out.push(String::from_utf16_lossy(&rest[..cut]).trim_end().to_string());
            start += cut;
            while start < units.len() && units[start] == 0x20 {
                start += 1;
            }
        }
    }
    out
}

fn is_high(u: u16) -> bool {
    (0xD800..0xDC00).contains(&u)
}

/// A line may end after this unit: a space, a path separator, CJK punctuation or a CJK character.
fn breaks_after(c: u16) -> bool {
    matches!(c, 0x20 | 0x5C | 0x2F | 0x3000 | 0x3001 | 0x3002 | 0xFF0C | 0xFF1A) || (0x3400..=0x9FFF).contains(&c)
}

#[cfg(test)]
mod tests {
    use super::break_lines;

    /// Every unit 1 wide, `width` units to a line.
    fn by_units(text: &str, width: usize) -> Vec<String> {
        break_lines(text, |u| Some(u.len().min(width)))
    }

    #[test]
    fn a_long_unbroken_name_is_cut_where_it_fits() {
        assert_eq!(by_units("abcdefghijkl", 5), ["abcde", "fghij", "kl"]);
    }

    #[test]
    fn a_path_breaks_after_its_separators_and_text_after_spaces() {
        assert_eq!(by_units(r"C:\Apps\Tool\x.exe", 9), [r"C:\Apps\", r"Tool\", "x.exe"]);
        assert_eq!(by_units("one two three", 8), ["one two", "three"]);
        assert_eq!(by_units("中文名称很长", 4), ["中文名称", "很长"]);
    }

    #[test]
    fn a_supplementary_character_is_never_split() {
        let wide = "\u{20000}";
        // First on a line, with room for only one unit: the pair is taken whole.
        assert_eq!(by_units(&format!("{wide}{wide}ab"), 1), [wide, wide, "a", "b"]);
        // A cut that would fall between the halves backs off by one.
        assert_eq!(by_units(&format!("ab{wide}cd"), 3), ["ab", &format!("{wide}c"), "d"]);
        // Nothing fits at all: one whole character a line, never half of one.
        let lines = break_lines(&format!("{wide}x"), |_| Some(0));
        assert_eq!(lines, [wide, "x"]);
        assert!(lines.iter().all(|l| !l.contains('\u{FFFD}')));
    }

    #[test]
    fn a_line_that_cannot_be_measured_is_kept_whole() {
        assert_eq!(break_lines("abc def", |_| None), ["abc def"]);
    }

    #[test]
    fn line_breaks_and_empty_lines_are_kept() {
        assert_eq!(by_units("ab\n\ncd", 5), ["ab", "", "cd"]);
        assert_eq!(by_units("", 5), [""]);
    }
}
