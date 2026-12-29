//! Steps in a line of text: characters as the person sees them, and words.

pub(super) use crate::text_field::utf8_in as from_utf16;
use std::borrow::Cow;

use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

/// Where the character before `at` begins.
pub(super) fn before(text: &str, at: usize) -> usize {
    let mut cursor = GraphemeCursor::new(at, text.len(), true);
    cursor.prev_boundary(text, 0).ok().flatten().unwrap_or(0)
}

/// Where the character after `at` ends.
pub(super) fn after(text: &str, at: usize) -> usize {
    let mut cursor = GraphemeCursor::new(at, text.len(), true);
    cursor
        .next_boundary(text, 0)
        .ok()
        .flatten()
        .unwrap_or(text.len())
}

/// `at`, or the beginning of the character it lies in.
pub(super) fn whole(text: &str, at: usize) -> usize {
    let mut cursor = GraphemeCursor::new(at, text.len(), true);
    match cursor.is_boundary(text, 0) {
        Ok(false) => before(text, at),
        _ => at,
    }
}

/// What a word is made of. Chinese and Japanese have no blanks between words, so a run of them up to the next mark
/// counts as one, and it ends where Latin letters or digits begin.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Blank,
    Letters,
    Han,
    Marks,
}

fn kind(character: &str) -> Kind {
    match character.chars().next() {
        None => Kind::Blank,
        Some(c) if c.is_whitespace() => Kind::Blank,
        // From here to the letters: every letter and number that Unicode (Script_Extensions) has in Han, Hiragana, Katakana or
        // Bopomofo. These two are among the kana, but they stand between words.
        Some('\u{30A0}' | '\u{30FB}') => Kind::Marks,
        // Kana in half width, for other languages, and of old; the phonetic signs of Chinese with their tones.
        Some('\u{FF66}'..='\u{FF9F}' | '\u{31F0}'..='\u{31FF}' | '\u{1AFF0}'..='\u{1B16F}') => {
            Kind::Han
        }
        Some('\u{2E80}'..='\u{2FDF}' | '\u{3005}'..='\u{3007}' | '\u{3040}'..='\u{30FF}') => {
            Kind::Han
        }
        Some('\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}') => {
            Kind::Han
        }
        Some('\u{20000}'..='\u{3FFFF}') => Kind::Han,
        // Numbers of merchants, signs that repeat, notes beside old texts, numbers in brackets and in circles.
        Some('\u{3021}'..='\u{302F}' | '\u{3031}'..='\u{3035}' | '\u{3038}'..='\u{303C}') => {
            Kind::Han
        }
        Some('\u{3190}'..='\u{319F}' | '\u{3220}'..='\u{3229}' | '\u{3280}'..='\u{3289}') => {
            Kind::Han
        }
        Some('\u{16FE3}' | '\u{16FF0}'..='\u{16FFF}' | '\u{1D360}'..='\u{1D371}') => Kind::Han,
        Some('\u{3100}'..='\u{312F}' | '\u{31A0}'..='\u{31BF}') => Kind::Han,
        Some('\u{2C7}' | '\u{2C9}'..='\u{2CB}' | '\u{2D9}' | '\u{2EA}' | '\u{2EB}') => Kind::Han,
        Some(c) if c.is_alphanumeric() || c == '_' => Kind::Letters,
        Some(_) => Kind::Marks,
    }
}

/// How many bytes at the beginning of `characters` are of the kind `wanted`.
fn run<'a>(characters: impl Iterator<Item = &'a str>, wanted: Kind) -> usize {
    characters
        .take_while(|c| kind(c) == wanted)
        .map(str::len)
        .sum()
}

/// Between two ASCII word bytes there is always a grapheme boundary. Leave the
/// last byte to the grapheme iterator: a combining mark may follow it on the
/// right, or a Unicode Prepend character may precede it on the left.
fn ascii_letters(bytes: impl Iterator<Item = u8>, wanted: Kind) -> usize {
    if wanted != Kind::Letters {
        return 0;
    }
    bytes
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .count()
        .saturating_sub(1)
}

fn run_left(text: &str, wanted: Kind) -> usize {
    let skip = ascii_letters(text.bytes().rev(), wanted);
    skip + run(text[..text.len() - skip].graphemes(true).rev(), wanted)
}

fn run_right(text: &str, wanted: Kind) -> usize {
    let skip = ascii_letters(text.bytes(), wanted);
    skip + run(text[skip..].graphemes(true), wanted)
}

/// The beginning of the word before `at`: back over blanks, then over the word.
pub(super) fn word_before(text: &str, at: usize) -> usize {
    let at = at - run(text[..at].graphemes(true).rev(), Kind::Blank);
    match text[..at].graphemes(true).next_back() {
        Some(last) => at - run_left(&text[..at], kind(last)),
        None => 0,
    }
}

/// The beginning of the word after the one at `at`: over the word, then over blanks.
pub(super) fn word_after(text: &str, at: usize) -> usize {
    let Some(first) = text[at..].graphemes(true).next() else {
        return text.len();
    };
    let end = at + run_right(&text[at..], kind(first));
    end + run(text[end..].graphemes(true), Kind::Blank)
}

/// The word at `at`, for a double click: the one after the place, or the one before it at the end of the line.
pub(super) fn word_at(text: &str, at: usize) -> std::ops::Range<usize> {
    let Some(here) = text[at..]
        .graphemes(true)
        .next()
        .or_else(|| text[..at].graphemes(true).next_back())
    else {
        return 0..0;
    };
    let wanted = kind(here);
    at - run_left(&text[..at], wanted)..at + run_right(&text[at..], wanted)
}

/// The text as it can be drawn on one row, every byte where it was: characters that break a line or have no picture
/// become blanks of the same length.
pub(super) fn drawable(text: &str) -> Cow<'_, str> {
    let odd = |c: char| (c.is_control() && c != '\t') || matches!(c, '\u{2028}' | '\u{2029}');
    if !text.contains(odd) {
        return Cow::Borrowed(text);
    }
    let blank = |c: char| match c.len_utf8() {
        _ if !odd(c) => c,
        1 => ' ',
        2 => '\u{A0}',
        _ => '\u{2003}',
    };
    Cow::Owned(text.chars().map(blank).collect())
}

/// Text from elsewhere, without what cannot be seen or typed. Every way to end a line ends one.
pub(super) fn clean(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .filter_map(|c| match c {
            '\r' | '\u{B}' | '\u{C}' | '\u{85}' | '\u{2028}' | '\u{2029}' => Some('\n'),
            '\n' | '\t' => Some(c),
            c => (!c.is_control()).then_some(c),
        })
        .collect()
}

pub(super) fn to_utf16(text: &str, at: usize) -> usize {
    text[..at].encode_utf16().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_is_what_is_seen_as_one() {
        let text = "a👨‍👩‍👧é";
        let family = 1 + "👨‍👩‍👧".len();
        assert_eq!((after(text, 0), after(text, 1)), (1, family));
        assert_eq!(
            (before(text, text.len()), before(text, family)),
            (family, 1)
        );
        assert_eq!((before(text, 0), after(text, text.len())), (0, text.len()));
        assert_eq!((whole(text, 5), whole(text, family)), (1, family));
    }

    #[test]
    fn a_word_ends_at_a_blank_a_mark_or_another_script() {
        let text = "明天用GPUI 画图，再看 x_1";
        let stops = |mut at: usize, next: fn(&str, usize) -> usize| {
            let mut all = vec![];
            while next(text, at) != at {
                at = next(text, at);
                all.push(&text[at..]);
            }
            all
        };
        let forward = [
            "GPUI 画图，再看 x_1",
            "画图，再看 x_1",
            "，再看 x_1",
            "再看 x_1",
            "x_1",
            "",
        ];
        assert_eq!(stops(0, word_after), forward);
        let back = [
            "x_1",
            "再看 x_1",
            "，再看 x_1",
            "画图，再看 x_1",
            "GPUI 画图，再看 x_1",
            text,
        ];
        assert_eq!(stops(text.len(), word_before), back);
        assert_eq!(&text[word_at(text, 3)], "明天用");
        assert_eq!(&text[word_at(text, text.len())], "x_1");
        assert_eq!(word_at("", 0), 0..0);
        for (own, text) in [
            ("カㇰ", "カㇰabc"),
            ("ア\u{1AFF0}", "ア\u{1AFF0}abc"),
            ("〡〢〸", "〡〢〸abc"),
            ("各〻㈠㊁", "各〻㈠㊁abc"),
            ("各\u{16FE3}", "各\u{16FE3}abc"),
            ("花\u{16FF2}鳥\u{16FF3}", "花\u{16FF2}鳥\u{16FF3}abc"),
            ("ㄅㄆ", "ㄅㄆabc"),
            ("ㄅㄚˉ", "ㄅㄚˉabc"),
            ("ㄇㄚˊㄋㄧˇㄕˋㄇㄚ˙", "ㄇㄚˊㄋㄧˇㄕˋㄇㄚ˙abc"),
        ] {
            let end = own.len();
            assert_eq!(
                (word_before(text, text.len()), word_after(text, 0)),
                (end, end),
                "{text}"
            );
            assert_eq!(
                (word_at(text, 0), word_at(text, end)),
                (0..end, end..text.len())
            );
        }
        for text in [
            "東京・大阪",
            "トーキョー・オーサカ",
            "ﾄｰｷｮｰ･ｵｰｻｶ",
            "東京゠大阪",
        ] {
            let mark = text.find(['・', '･', '゠']).unwrap();
            let last = after(text, mark);
            assert_eq!(word_before(text, text.len()), last, "{text}");
            assert_eq!(word_at(text, last), last..text.len());
            assert_eq!(word_at(text, 0), 0..mark);
        }
    }

    #[test]
    fn ascii_runs_match_graphemes_in_both_directions() {
        let check = |text: &str| {
            let letters = Kind::Letters;
            assert_eq!(
                run_left(text, letters),
                run(text.graphemes(true).rev(), letters),
                "{text:?}"
            );
            assert_eq!(
                run_right(text, letters),
                run(text.graphemes(true), letters),
                "{text:?}"
            );
        };
        for a in 0..=127u8 {
            for b in 0..=127u8 {
                check(std::str::from_utf8(&[a, b]).unwrap());
            }
        }
        for middle in ["", "\u{600}", "\u{301}", "é", "字", "👩‍💻", "\r\n", ".", " "] {
            let text = format!("ab_1{middle}2_CD");
            for (at, _) in text.char_indices() {
                check(&text[..at]);
                check(&text[at..]);
            }
        }
    }

    #[test]
    fn what_cannot_be_drawn_keeps_its_length() {
        for text in ["a\u{B}b\u{2028}c\u{85}d\u{0}", "一二\t三"] {
            let drawn = drawable(text);
            assert_eq!(drawn.len(), text.len());
            assert!(!drawn.contains(|c: char| c.is_control() && c != '\t'));
        }
        assert_eq!(clean("a\r\nb\rc\u{2028}d\u{0}e\tf\u{1b}"), "a\nb\nc\nde\tf");
    }

    #[test]
    fn offsets_go_to_utf_16_and_back() {
        let text = "a好😀b";
        for (at, wide) in [(0, 0), (1, 1), (4, 2), (8, 4), (9, 5)] {
            assert_eq!((to_utf16(text, at), from_utf16(text, wide)), (wide, at));
        }
        assert_eq!(from_utf16(text, 99), text.len());
    }
}
