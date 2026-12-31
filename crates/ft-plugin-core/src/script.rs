//! The writing systems a plug-in may name to be asked about what is typed in them ([`crate::manifest::Answers::scripts`]).
//!
//! What a plug-in is told is what it named and nothing else, so each is one that says what it is by its letters alone. Latin has
//! a rule of its own ([`crate::manifest::Typed::Latin`]), since names of programs are in it. Han is none of them: to be asked about
//! Han is to be told most of what is typed in Chinese.

use std::ops::RangeInclusive;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

/// Characters of a text in one of them.
const TYPED: RangeInclusive<usize> = 2..=48;

/// One more is one more line. The place of a line is its bit in [`Scripts`], which is not kept anywhere.
#[rustfmt::skip]
const ALL: &[(&str, &[RangeInclusive<char>])] = &[
    ("kana", &['\u{3041}'..='\u{3096}', '\u{3099}'..='\u{309a}', '\u{309d}'..='\u{309f}', '\u{30a1}'..='\u{30fa}', '\u{30fc}'..='\u{30ff}', '\u{31f0}'..='\u{31ff}', '\u{ff66}'..='\u{ff9f}']),
    ("hangul", &['\u{1100}'..='\u{11ff}', '\u{3131}'..='\u{318e}', '\u{a960}'..='\u{a97c}', '\u{ac00}'..='\u{d7a3}', '\u{d7b0}'..='\u{d7fb}']),
    ("cyrillic", &['\u{400}'..='\u{481}', '\u{483}'..='\u{52f}', '\u{1c80}'..='\u{1c8a}']),
    ("greek", &['\u{370}'..='\u{373}', '\u{376}'..='\u{377}', '\u{37b}'..='\u{37d}', '\u{37f}'..='\u{37f}', '\u{386}'..='\u{386}', '\u{388}'..='\u{3f5}', '\u{3f7}'..='\u{3ff}', '\u{1f00}'..='\u{1fbc}', '\u{1fc2}'..='\u{1fcc}', '\u{1fd0}'..='\u{1fdb}', '\u{1fe0}'..='\u{1fec}', '\u{1ff2}'..='\u{1ffc}']),
    ("hebrew", &['\u{591}'..='\u{5bd}', '\u{5bf}'..='\u{5bf}', '\u{5c1}'..='\u{5c2}', '\u{5d0}'..='\u{5ea}', '\u{5ef}'..='\u{5f2}']),
    ("arabic", &['\u{620}'..='\u{65f}', '\u{66e}'..='\u{6d3}', '\u{6d5}'..='\u{6dc}', '\u{6e1}'..='\u{6e8}', '\u{6ea}'..='\u{6ef}', '\u{6fa}'..='\u{6fc}', '\u{750}'..='\u{77f}', '\u{8a0}'..='\u{8c9}']),
    ("devanagari", &['\u{900}'..='\u{963}', '\u{971}'..='\u{97f}']),
    ("thai", &['\u{e01}'..='\u{e3a}', '\u{e40}'..='\u{e4e}']),
];

/// Some of the writing systems, by their names in a manifest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scripts(u16);

impl Scripts {
    /// One this host does not know is as not there.
    pub fn named<'a>(names: impl IntoIterator<Item = &'a str>) -> Scripts {
        Scripts(names.into_iter().filter_map(|name| ALL.iter().position(|(known, _)| *known == name)).fold(0, |all, at| all | 1 << at))
    }

    pub fn is_empty(&self) -> bool {
        self.0 == 0
    }

    fn each(&self) -> impl Iterator<Item = &'static (&'static str, &'static [RangeInclusive<char>])> + '_ {
        ALL.iter().enumerate().filter(|(at, _)| self.0 >> at & 1 == 1).map(|(_, script)| script)
    }

    /// Whether `text` is a word or a few in them: a letter of one of them is in it, and nothing that a word is not written with. There
    /// may be Han, plain letters and digits beside it, as in 食べる, Tシャツ and 20歳から.
    pub(crate) fn wrote(&self, text: &str) -> bool {
        let own = |c: char| self.each().any(|(_, ranges)| ranges.iter().any(|r| r.contains(&c)));
        TYPED.contains(&text.chars().take(TYPED.end() + 1).count()) && text.contains(own) && text.chars().all(|c| own(c) || is_beside(c))
    }
}

/// What a word in another writing system has in it too, and what is between two words. No full stop, slash or colon: those are of
/// sentences, files and addresses.
fn is_beside(c: char) -> bool {
    let wide = matches!(c, '０'..='９' | 'Ａ'..='Ｚ' | 'ａ'..='ｚ');
    let han = matches!(c, '々' | '〆' | '〇' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}');
    // The point is between the parts of a foreign name in Japanese, and the unseen ones are inside words in Persian and Hindi.
    c.is_ascii_alphanumeric() || wide || han || matches!(c, ' ' | '-' | '\'' | '’' | '・' | '\u{200c}' | '\u{200d}')
}

impl Serialize for Scripts {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_seq(self.each().map(|(name, _)| name))
    }
}

/// What is no list of names is as none, as in [`crate::manifest::Answers::typed`]: a later host may read more there.
impl<'de> Deserialize<'de> for Scripts {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Scripts, D::Error> {
        let names = Value::deserialize(from)?;
        Ok(Scripts::named(names.as_array().into_iter().flatten().filter_map(Value::as_str)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_known_by_the_letters_of_its_script() {
        for (script, words) in [
            ("kana", "食べる|ありがとう|ねこ|テレビ|ﾃﾚﾋﾞ|Tシャツ|Ｔシャツ|20歳から|スティーブ・ジョブズ|お元気 ですか|人々の"),
            ("hangul", "사랑|안녕하세요|한국 사람|ㅋㅋ|大韓민국"),
            ("cyrillic", "любовь|Привет мир|кто-то|об'єкт|ћирилица"),
            ("greek", "αγάπη|Καλημέρα|ἀγάπη"),
            ("hebrew", "אהבה|שָׁלוֹם"),
            ("arabic", "حب|السلام عليكم|می\u{200c}خواهم|پاکستان"),
            ("devanagari", "प्यार|हिन्दी"),
            ("thai", "ความรัก|ที่นี่"),
        ] {
            let others = Scripts::named(ALL.iter().map(|(name, _)| *name).filter(|name| *name != script));
            for word in words.split('|') {
                assert!(Scripts::named([script]).wrote(word), "{script}: {word}");
                assert!(!others.wrote(word), "{script} alone: {word}");
                assert!(!Scripts::default().wrote(word), "{word}");
            }
        }
        assert!(Scripts::named(["kana", "hangul"]).wrote("ねこ 고양이"));
    }

    #[test]
    fn nothing_else_that_is_typed_is_one() {
        let all = Scripts::named(ALL.iter().map(|(name, _)| *name));
        let longest = "あ".repeat(48);
        assert!(all.wrote(&longest) && !all.wrote(&(longest + "あ")));
        for text in [
            "", "あ", "я", "love", "hello world", "苹果树", "東京", "手紙", "12", "1日", "café", "食べる。", "ねこ？", "レポート.pdf", "C:\\ねこ", "ねこ/いぬ", "あ\nい", "あ\tい",
            "https://пример.рф", "あ@い", "ねこ🐈", "你好・世界",
        ] {
            assert!(!all.wrote(text), "{text:?}");
        }
    }

    #[test]
    fn a_name_of_a_later_host_is_passed_over() {
        let read = |json: &str| serde_json::from_str::<Scripts>(json).unwrap();
        let kana = Scripts::named(["kana"]);
        for json in [r#"["kana"]"#, r#"["tifinagh","kana","kana"]"#, r#"[7,null,"kana",["hangul"]]"#] {
            assert_eq!(read(json), kana, "{json}");
        }
        for json in ["[]", "null", "7", r#""kana""#, r#"{"kana":true}"#, r#"["han","latin","Kana"]"#] {
            assert!(read(json).is_empty(), "{json}");
        }
        assert_eq!(serde_json::to_string(&read(r#"["hangul","kana"]"#)).unwrap(), r#"["kana","hangul"]"#);
        assert!(ALL.len() <= u16::BITS as usize);
    }
}
