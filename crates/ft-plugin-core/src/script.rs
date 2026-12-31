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

type Ranges = &'static [RangeInclusive<char>];

struct Script {
    name: &'static str,
    letters: Ranges,
    /// What is only written after one of its letters, or after another of these: vowel signs, points, the mark of a long sound. They
    /// do not say by themselves what a text is written in.
    marks: Ranges,
}

/// One more is one more line. The place of a line is its bit in [`Scripts`], which is not kept anywhere.
#[rustfmt::skip]
const ALL: &[Script] = &[
    Script { name: "kana", letters: &['\u{3041}'..='\u{3096}', '\u{309f}'..='\u{309f}', '\u{30a1}'..='\u{30fa}', '\u{30ff}'..='\u{30ff}', '\u{31f0}'..='\u{31ff}', '\u{ff66}'..='\u{ff6f}', '\u{ff71}'..='\u{ff9d}'], marks: &['\u{3099}'..='\u{309a}', '\u{309d}'..='\u{309e}', '\u{30fc}'..='\u{30fe}', '\u{ff70}'..='\u{ff70}', '\u{ff9e}'..='\u{ff9f}'] },
    Script { name: "hangul", letters: &['\u{1100}'..='\u{115e}', '\u{3131}'..='\u{3163}', '\u{3165}'..='\u{318e}', '\u{a960}'..='\u{a97c}', '\u{ac00}'..='\u{d7a3}'], marks: &['\u{1161}'..='\u{11ff}', '\u{d7b0}'..='\u{d7c6}', '\u{d7cb}'..='\u{d7fb}'] },
    Script { name: "cyrillic", letters: &['\u{400}'..='\u{481}', '\u{48a}'..='\u{52f}', '\u{1c80}'..='\u{1c8a}', '\u{a640}'..='\u{a66e}', '\u{a67f}'..='\u{a69d}'], marks: &['\u{483}'..='\u{489}', '\u{2de0}'..='\u{2dff}', '\u{a66f}'..='\u{a672}', '\u{a674}'..='\u{a67d}', '\u{a69e}'..='\u{a69f}'] },
    Script { name: "greek", letters: &['\u{370}'..='\u{373}', '\u{376}'..='\u{377}', '\u{37b}'..='\u{37d}', '\u{37f}'..='\u{37f}', '\u{386}'..='\u{386}', '\u{388}'..='\u{38a}', '\u{38c}'..='\u{38c}', '\u{38e}'..='\u{3a1}', '\u{3a3}'..='\u{3e1}', '\u{3f0}'..='\u{3f5}', '\u{3f7}'..='\u{3ff}', '\u{1f00}'..='\u{1f15}', '\u{1f18}'..='\u{1f1d}', '\u{1f20}'..='\u{1f45}', '\u{1f48}'..='\u{1f4d}', '\u{1f50}'..='\u{1f57}', '\u{1f59}'..='\u{1f59}', '\u{1f5b}'..='\u{1f5b}', '\u{1f5d}'..='\u{1f5d}', '\u{1f5f}'..='\u{1f7d}', '\u{1f80}'..='\u{1fb4}', '\u{1fb6}'..='\u{1fbc}', '\u{1fc2}'..='\u{1fc4}', '\u{1fc6}'..='\u{1fcc}', '\u{1fd0}'..='\u{1fd3}', '\u{1fd6}'..='\u{1fdb}', '\u{1fe0}'..='\u{1fec}', '\u{1ff2}'..='\u{1ff4}', '\u{1ff6}'..='\u{1ffc}'], marks: &[] },
    Script { name: "hebrew", letters: &['\u{5d0}'..='\u{5ea}', '\u{5ef}'..='\u{5f2}'], marks: &['\u{591}'..='\u{5bd}', '\u{5bf}'..='\u{5bf}', '\u{5c1}'..='\u{5c2}', '\u{5c4}'..='\u{5c5}', '\u{5c7}'..='\u{5c7}', '\u{5f3}'..='\u{5f4}'] },
    Script { name: "arabic", letters: &['\u{620}'..='\u{63f}', '\u{641}'..='\u{64a}', '\u{66e}'..='\u{66f}', '\u{671}'..='\u{6d3}', '\u{6d5}'..='\u{6d5}', '\u{6e5}'..='\u{6e6}', '\u{6ee}'..='\u{6ef}', '\u{6fa}'..='\u{6fc}', '\u{6ff}'..='\u{6ff}', '\u{750}'..='\u{77f}', '\u{8a0}'..='\u{8c9}'], marks: &['\u{610}'..='\u{61a}', '\u{640}'..='\u{640}', '\u{64b}'..='\u{65f}', '\u{670}'..='\u{670}', '\u{6d6}'..='\u{6dc}', '\u{6df}'..='\u{6e4}', '\u{6e7}'..='\u{6e8}', '\u{6ea}'..='\u{6ed}', '\u{8ca}'..='\u{8e1}', '\u{8e3}'..='\u{8ff}', '\u{200c}'..='\u{200c}'] },
    Script { name: "devanagari", letters: &['\u{904}'..='\u{939}', '\u{93d}'..='\u{93d}', '\u{950}'..='\u{950}', '\u{958}'..='\u{961}', '\u{971}'..='\u{97f}'], marks: &['\u{900}'..='\u{903}', '\u{93a}'..='\u{93c}', '\u{93e}'..='\u{94f}', '\u{951}'..='\u{957}', '\u{962}'..='\u{963}', '\u{200c}'..='\u{200d}'] },
    Script { name: "thai", letters: &['\u{e01}'..='\u{e30}', '\u{e32}'..='\u{e33}', '\u{e40}'..='\u{e46}'], marks: &['\u{e31}'..='\u{e31}', '\u{e34}'..='\u{e3a}', '\u{e47}'..='\u{e4e}'] },
];

/// Some of the writing systems, by their names in a manifest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scripts(u16);

impl Scripts {
    /// One this host does not know is as not there.
    pub fn named<'a>(names: impl IntoIterator<Item = &'a str>) -> Scripts {
        Scripts(names.into_iter().filter_map(|name| ALL.iter().position(|script| script.name == name)).fold(0, |all, at| all | 1 << at))
    }

    pub fn is_empty(&self) -> bool {
        self.0 == 0
    }

    fn each(&self) -> impl Iterator<Item = &'static Script> + '_ {
        ALL.iter().enumerate().filter(|(at, _)| self.0 >> at & 1 == 1).map(|(_, script)| script)
    }

    /// Whether `text` is a word or a few in them: a letter of one of them is in it, and nothing that a word is not written with. There
    /// may be Han, plain letters and digits beside it, as in 食べる, Tシャツ and 20歳から.
    pub(crate) fn wrote(&self, text: &str) -> bool {
        // The script whose letter, or a mark on it, was just before.
        let mut after: Option<&Script> = None;
        let (mut letters, mut joins, mut stand) = (false, false, 0);
        for (at, c) in text.chars().enumerate() {
            if at == *TYPED.end() {
                return false;
            }
            let join = is_join(c);
            // が is one character, in two pieces too.
            stand += usize::from(!join && !matches!(c, '\u{3099}' | '\u{309a}'));
            if let Some(script) = self.each().find(|script| has(script.letters, c)) {
                (after, letters, joins) = (Some(script), true, false);
            } else if joins {
                return false;
            } else if after.is_some_and(|script| has(script.marks, c)) {
                joins = join;
            } else if is_beside(c) {
                after = None;
            } else {
                return false;
            }
        }
        letters && !joins && stand >= *TYPED.start()
    }
}

fn has(ranges: Ranges, c: char) -> bool {
    ranges.iter().any(|r| r.contains(&c))
}

/// Not seen, and only between two letters: how they are joined in Persian and Hindi.
fn is_join(c: char) -> bool {
    matches!(c, '\u{200c}' | '\u{200d}')
}

/// What a word in another writing system has in it too, and what is between two words. No full stop, slash or colon: those are of
/// sentences, files and addresses.
fn is_beside(c: char) -> bool {
    let wide = matches!(c, '０'..='９' | 'Ａ'..='Ｚ' | 'ａ'..='ｚ');
    let han = matches!(c, '々' | '〆' | '〇' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}');
    // The point is between the parts of a foreign name in Japanese.
    c.is_ascii_alphanumeric() || wide || han || matches!(c, ' ' | '-' | '\'' | '’' | '・')
}

impl Serialize for Scripts {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_seq(self.each().map(|script| script.name))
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
            ("kana", "食べる|ありがとう|ねこ|テレビ|ﾃﾚﾋﾞ|Tシャツ|Ｔシャツ|20歳から|スティーブ・ジョブズ|ラーメン|ﾗｰﾒﾝ|こゝろ|か\u{3099}く|は\u{309a}ん|お元気 ですか|人々の"),
            ("hangul", "사랑|안녕하세요|한국 사람|ㅋㅋ|大韓민국"),
            ("cyrillic", "любовь|бг\u{483}ъ|Привет мир|кто-то|об'єкт|ћирилица"),
            ("greek", "αγάπη|Καλημέρα|ἀγάπη"),
            ("hebrew", "אהבה|צ׳יפס|שָׁלוֹם"),
            ("arabic", "حب|كـتاب|كِتَاب|مِن\u{6e1}|السلام عليكم|می\u{200c}خواهم|پاکستان"),
            ("devanagari", "प्यार|हिन्दी|मैं|क्‍ष"),
            ("thai", "ความรัก|ที่นี่"),
        ] {
            let others = Scripts::named(ALL.iter().map(|s| s.name).filter(|name| *name != script));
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
        let all = Scripts::named(ALL.iter().map(|script| script.name));
        let longest = "あ".repeat(48);
        assert!(all.wrote(&longest) && !all.wrote(&(longest + "あ")));
        // What is not seen is of the length too.
        let joined = |letters: usize, end: &str| "ب\u{200c}".repeat(letters) + end;
        assert!(all.wrote(&joined(23, "بب")) && !all.wrote(&joined(24, "ب")));
        for text in [
            "", "か\u{3099}", "あ", "я", "love", "hello world", "苹果树", "東京", "手紙", "12", "1日", "café", "食べる。", "ねこ？", "レポート.pdf", "C:\\ねこ", "ねこ/いぬ", "あ\nい", "あ\tい",
            "https://пример.рф", "あ@い", "ねこ🐈", "你好・世界",
            // Coptic, whose letters are among the Greek ones.
            "Ϣϣ", "ϢϣϢ",
            // No letter, or what is not seen after one or before it.
            "手紙\u{3099}", "手紙ー", "ーー", "あ\u{200d}", "あ\u{200c}", "\u{200d}あ", "あ\u{200d}い", "手紙\u{200d}", "ب\u{200c}", "\u{200c}ب", "ب\u{200c}\u{200c}ب", "بب\u{200c}",
            "क\u{200d}", "कक\u{200d}", "क\u{200d}\u{200d}क", "ᅠᅠ", "ㅤㅤ", "가\u{3164}",
        ] {
            assert!(!all.wrote(text), "{text:?}");
        }
    }

    #[test]
    fn letters_are_letters_of_one_script_and_marks_are_not_enough() {
        let every = |ranges: Ranges| ranges.iter().cloned().flatten().collect::<Vec<char>>();
        for script in ALL {
            let own = Scripts::named([script.name]);
            for c in every(script.letters) {
                assert!(c.is_alphabetic(), "{}: {c:?} U+{:04X}", script.name, c as u32);
                assert_eq!(ALL.iter().filter(|s| has(s.letters, c) || has(s.marks, c)).count(), 1, "{c:?}");
                assert!(own.wrote(&format!("字{c}")) && !own.wrote(&c.to_string()), "{c:?}");
            }
            for c in every(script.marks) {
                assert!(!has(script.letters, c));
                for text in [format!("手紙{c}"), format!("{c}{c}"), format!("love{c}"), format!("{c}手紙")] {
                    assert!(!own.wrote(&text), "{}: U+{:04X} in {text:?}", script.name, c as u32);
                }
            }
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
