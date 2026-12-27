//! 04's REQ-442: no text of the interface is in one language only. The sources are read, so a new text without its
//! English stops here, and so does an English one with Chinese left in it.

use std::fs;
use std::path::{Path, PathBuf};

/// The crates whose texts are in both languages.
const CRATES: &[&str] = &[
    "ft-actions-core",
    "ft-actions-win",
    "ft-clip-core",
    "ft-clip-win",
    "ft-common",
    "ft-launcher-core",
    "ft-notes-core",
    "ft-notes-win",
    "ft-plugin-core",
    "ft-plugin-host",
    "ft-plugin-store",
    "ft-prefs-core",
    "ft-shot-core",
    "ft-update-core",
    "ft-update-win",
    "ft-win-common",
];

/// Files with Chinese that is no text of the interface: names things are found by, tables, and words to measure with.
/// It may stand alone there; what is written as a text still needs its English.
const NOT_SHOWN: &[&str] = &[
    "ft-actions-core/src/registry.rs",
    "ft-actions-core/src/search.rs",
    "ft-clip-core/src/search/bench.rs",
    "ft-common/src/concepts.rs",
    "ft-common/src/reading.rs",
    "ft-launcher-core/src/bench.rs",
    "ft-launcher-core/src/system_names.rs",
];

fn han(s: &str) -> bool {
    s.chars().any(|c| matches!(c, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}'))
}

/// Han, or punctuation that only stands in Chinese text.
fn chinese(s: &str) -> bool {
    han(s) || s.chars().any(|c| matches!(c, '\u{3000}'..='\u{303f}' | '\u{ff00}'..='\u{ffef}'))
}

/// A piece of the source, comments left out.
#[derive(Debug)]
enum Piece {
    Text { says: String, line: usize },
    /// A character of its own, as `'。'`.
    Char { says: String, line: usize },
    Word(String),
    Sign(char),
    /// What stands between two brackets, of any of the three kinds.
    Group(Vec<Piece>),
}

impl Piece {
    fn is(&self, sign: char) -> bool {
        matches!(self, Piece::Sign(c) if *c == sign)
    }

    fn named(&self, word: &str) -> bool {
        matches!(self, Piece::Word(w) if w == word)
    }
}

/// What a string or a character says, its escapes read.
fn read(written: &str) -> String {
    let (mut out, mut rest) = (String::new(), written.chars());
    while let Some(c) = rest.next() {
        let escaped = if c == '\\' { rest.next() } else { None };
        match escaped {
            None => out.push(c),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('0') => out.push('\0'),
            Some('x') => {
                let code: String = rest.by_ref().take(2).collect();
                out.extend(u8::from_str_radix(&code, 16).ok().map(char::from));
            }
            Some('u') => {
                let code: String = rest.by_ref().skip(1).take_while(|c| *c != '}').filter(|c| *c != '_').collect();
                out.extend(u32::from_str_radix(&code, 16).ok().and_then(char::from_u32));
            }
            // The rest of the line is left out, and the space the next one starts with.
            Some('\n') => rest = rest.as_str().trim_start().chars(),
            Some(c) => out.push(c),
        }
    }
    out
}

/// The source as a tree of its brackets.
fn pieces(source: &str) -> Vec<Piece> {
    let s: Vec<char> = source.chars().collect();
    let (mut i, mut line) = (0, 1);
    let mut open = vec![Vec::new()];
    while i < s.len() {
        let from = i;
        let next = s.get(i + 1).copied();
        let piece = match s[i] {
            '/' if next == Some('/') => {
                i += s[i..].iter().take_while(|c| **c != '\n').count();
                None
            }
            // Block comments nest.
            '/' if next == Some('*') => {
                let mut deep = 0;
                while i < s.len() {
                    match (s[i], s.get(i + 1)) {
                        ('/', Some('*')) => (deep, i) = (deep + 1, i + 2),
                        ('*', Some('/')) => (deep, i) = (deep - 1, i + 2),
                        _ => i += 1,
                    }
                    if deep == 0 {
                        break;
                    }
                }
                None
            }
            // A character: 'x', '\n', '\''. A lifetime has no closing quote there.
            '\'' if next == Some('\\') || s.get(i + 2) == Some(&'\'') => {
                i += if next == Some('\\') { 3 } else { 2 };
                i += s[i.min(s.len())..].iter().take_while(|c| **c != '\'').count() + 1;
                Some(Piece::Char { says: read(&s[from + 1..(i - 1).min(s.len())].iter().collect::<String>()), line })
            }
            '"' => {
                i += 1;
                while i < s.len() && s[i] != '"' {
                    i += if s[i] == '\\' { 2 } else { 1 };
                }
                i += 1;
                Some(Piece::Text { says: read(&s[from + 1..(i - 1).min(s.len())].iter().collect::<String>()), line })
            }
            c if c.is_alphanumeric() || c == '_' => {
                i += s[i..].iter().take_while(|c| c.is_alphanumeric() || **c == '_').count();
                let word: String = s[from..i].iter().collect();
                let hashes = s[i..].iter().take_while(|c| **c == '#').count();
                if matches!(word.as_str(), "r" | "br" | "cr") && s.get(i + hashes) == Some(&'"') {
                    let start = i + hashes + 1;
                    let ends = |at: usize| s[at] == '"' && s[at + 1..].iter().take(hashes).filter(|c| **c == '#').count() == hashes;
                    let to = (start..s.len()).find(|at| ends(*at)).unwrap_or(s.len());
                    i = to + hashes + 1;
                    Some(Piece::Text { says: s[start..to].iter().collect(), line })
                } else {
                    Some(Piece::Word(word))
                }
            }
            c => {
                i += 1;
                match c {
                    '(' | '[' | '{' => {
                        open.push(Vec::new());
                        None
                    }
                    ')' | ']' | '}' if open.len() > 1 => open.pop().map(Piece::Group),
                    c => (!c.is_whitespace()).then_some(Piece::Sign(c)),
                }
            }
        };
        i = i.min(s.len());
        line += s[from..i].iter().filter(|c| **c == '\n').count();
        if let Some(last) = open.last_mut() {
            last.extend(piece);
        }
    }
    // Every bracket of a source that compiles is closed; what is not is read all the same.
    while open.len() > 1 {
        let inner = open.pop().map(Piece::Group);
        open.last_mut().unwrap().extend(inner);
    }
    open.remove(0)
}

/// Who reads what is written at a place.
#[derive(Clone, Copy, PartialEq)]
enum Reader {
    /// Not said there, so Chinese is a text without its English.
    Anyone,
    /// The same, in a file where Chinese may stand alone.
    Nobody,
    Chinese,
    English,
}

struct Scan {
    /// The texts that miss a language, with their lines.
    wrong: Vec<(usize, String)>,
}

/// The arguments of a call. A comma in `::<A, B>` parts none, and none in the `|a, b|` of a closure.
fn arguments(of: &[Piece]) -> Vec<&[Piece]> {
    let (mut out, mut from, mut types, mut closure) = (Vec::new(), 0, 0usize, false);
    for (i, p) in of.iter().enumerate() {
        let after = |sign: char| i > 0 && of[i - 1].is(sign);
        if p.is('|') && (closure || of[from..i].iter().all(|b| b.named("move"))) {
            closure = !closure;
        } else if closure {
            continue;
        } else if p.is('<') && (types > 0 || after(':')) {
            types += 1;
        } else if p.is('>') && !after('-') {
            types = types.saturating_sub(1);
        } else if p.is(',') && types == 0 {
            out.push(&of[from..i]);
            from = i + 1;
        }
    }
    out.push(&of[from..]);
    out.retain(|a| !a.is_empty());
    out
}

/// What a value says that is one literal, or `concat!` of some, in brackets or not.
fn alone(of: &[Piece]) -> Option<(String, usize)> {
    match of {
        [Piece::Text { says, line }] => Some((says.clone(), *line)),
        [Piece::Group(inner)] => alone(inner),
        [word, bang, Piece::Group(inner)] if word.named("concat") && bang.is('!') => {
            let parts: Vec<_> = arguments(inner).into_iter().map(alone).collect::<Option<_>>()?;
            Some((parts.iter().map(|(says, _)| says.as_str()).collect(), parts.first().map_or(0, |(_, line)| *line)))
        }
        _ => None,
    }
}

/// `zh: ..` or `en: ..`: what is after the colon.
fn field<'a>(argument: &'a [Piece], name: &str) -> Option<&'a [Piece]> {
    match argument {
        [word, colon, value @ ..] if word.named(name) && colon.is(':') => Some(value),
        _ => None,
    }
}

/// `zh: (..)` or `en: (..)`: what is in its brackets.
fn of_language<'a>(argument: &'a [Piece], name: &str) -> Option<&'a [Piece]> {
    match field(argument, name)? {
        [Piece::Group(inner)] => Some(inner),
        _ => None,
    }
}

/// How many pieces at the start of `at` are a module of tests.
fn tests(at: &[Piece]) -> Option<usize> {
    let [hash, Piece::Group(attribute), rest @ ..] = at else { return None };
    let [cfg, Piece::Group(when)] = &attribute[..] else { return None };
    if !(hash.is('#') && cfg.named("cfg") && matches!(&when[..], [only] if only.named("test"))) {
        return None;
    }
    let public = match rest {
        [word, Piece::Group(_), ..] if word.named("pub") => 2,
        [word, ..] if word.named("pub") => 1,
        _ => 0,
    };
    matches!(&rest[public..], [word, Piece::Word(_), Piece::Group(_), ..] if word.named("mod")).then_some(2 + public + 3)
}

impl Scan {
    /// A text in both languages, each written as its argument is.
    fn both(&mut self, zh: &[Piece], en: &[Piece]) {
        self.read(zh, Reader::Chinese);
        self.read(en, Reader::English);
        // What stands between two texts, a comma say, may be nothing in Chinese.
        let blank = |s: &str| s.trim().is_empty();
        match (alone(zh), alone(en)) {
            (Some((zh, at)), Some((en, by))) if if blank(&zh) { en.chars().any(char::is_alphanumeric) } else { blank(&en) } => {
                self.wrong.push((if at == 0 { by } else { at }, zh));
            }
            // A value on one side says something: beside it nothing is no text.
            (None, Some((nothing, line))) | (Some((nothing, line)), None) if blank(&nothing) => self.wrong.push((line, nothing)),
            _ => {}
        }
    }

    /// The call at the start of `at`, when it makes a text, and how many pieces it is.
    fn call(&mut self, at: &[Piece]) -> Option<usize> {
        let (name, inner, length) = match at {
            [text, Piece::Group(inner), ..] if text.named("Text") => {
                let arguments = arguments(inner);
                let of = |name| arguments.iter().find_map(|a| field(a, name));
                match (of("zh"), of("en")) {
                    (Some(zh), Some(en)) => self.both(zh, en),
                    // The other one is a name or another text's.
                    (Some(zh), None) => self.read(zh, Reader::Chinese),
                    (None, Some(en)) => self.read(en, Reader::English),
                    (None, None) => return None,
                }
                return Some(2);
            }
            [Piece::Word(name), bang, Piece::Group(inner), ..] if bang.is('!') => (name.as_str(), inner, 3),
            [text, a, b, Piece::Word(name), Piece::Group(inner), ..] if text.named("Text") && a.is(':') && b.is(':') => (name.as_str(), inner, 5),
            _ => return None,
        };
        let arguments = arguments(inner);
        match (name, length, &arguments[..]) {
            ("trf", 3, [zh, en]) if of_language(zh, "zh").is_some() => {
                let (zh, en) = (of_language(zh, "zh")?, of_language(en, "en")?);
                let first = |of| self::arguments(of).first().copied().unwrap_or_default();
                self.both(first(zh), first(en));
                self.read(&zh[first(zh).len()..], Reader::Chinese);
                self.read(&en[first(en).len()..], Reader::English);
            }
            ("tr", 3, [zh, en]) | ("new", 5, [zh, en]) => self.both(zh, en),
            // It has two. Read as more, all of it counts as English, so that nothing hides.
            ("tr", 3, _) => self.read(inner, Reader::English),
            // What follows the two is in the English as well.
            ("trf", 3, [zh, en, values @ ..]) => {
                self.both(zh, en);
                values.iter().for_each(|v| self.read(v, Reader::English));
            }
            // The same in both languages, so it is the English too.
            ("same", 5, _) => self.read(inner, Reader::English),
            _ => return None,
        }
        Some(length)
    }

    fn read(&mut self, of: &[Piece], reader: Reader) {
        let mut i = 0;
        while i < of.len() {
            if let Some(length) = tests(&of[i..]).or_else(|| self.call(&of[i..])) {
                i += length;
                continue;
            }
            match &of[i..] {
                // A macro that makes a table takes the two at the end of its row.
                [before, zh @ Piece::Text { .. }, comma, en @ Piece::Text { .. }, end, ..] if before.is(',') && comma.is(',') && end.is(';') => {
                    self.both(std::slice::from_ref(zh), std::slice::from_ref(en));
                    i += 4;
                    continue;
                }
                [Piece::Text { says, line }, ..] if reader == Reader::Anyone && han(says) || reader == Reader::English && chinese(says) => {
                    self.wrong.push((*line, says.clone()));
                }
                // On its own a character is what code compares with, and no text.
                [Piece::Char { says, line }, ..] if reader == Reader::English && chinese(says) => self.wrong.push((*line, says.clone())),
                [Piece::Group(inner), ..] => self.read(inner, reader),
                _ => {}
            }
            i += 1;
        }
    }
}

/// The texts of one file that miss a language, with their lines. With `alone`, Chinese outside of a text is allowed.
fn one_sided(source: &str, alone: bool) -> Vec<(usize, String)> {
    let mut scan = Scan { wrong: Vec::new() };
    scan.read(&pieces(source), if alone { Reader::Nobody } else { Reader::Anyone });
    scan.wrong
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|x| x == "rs") && !path.file_stem().is_some_and(|n| n.to_string_lossy().ends_with("tests")) {
            out.push(path);
        }
    }
}

#[test]
fn every_text_is_in_both_languages() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut wrong = Vec::new();
    for name in CRATES {
        let mut files = Vec::new();
        sources(&crates.join(name).join("src"), &mut files);
        assert!(!files.is_empty(), "{name} has sources");
        for file in files {
            let shown = file.strip_prefix(crates).unwrap().to_string_lossy().replace('\\', "/");
            let source = fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
            wrong.extend(one_sided(&source, NOT_SHOWN.contains(&shown.as_str())).into_iter().map(|(line, text)| format!("{shown}:{line}: {text}")));
        }
    }
    assert!(wrong.is_empty(), "write these with tr!, trf! or Text::new, in both languages:\n{}", wrong.join("\n"));
}

#[test]
fn a_text_without_its_english_is_found() {
    let lines = |s: &str| one_sided(s, false).into_iter().map(|(line, _)| line).collect::<Vec<_>>();
    assert_eq!(lines("// 注释 \"注释\"\nlet a = tr!(\"一\", \"one\");\nlet q = '\"';\nlet b = \"二\";"), [4]);
    assert_eq!(lines("trf!(zh: (\"{n} 项\"), en: (\"{}\", count(n, \"item\", \"items\")))"), [0; 0]);
    assert_eq!(lines("tr!(\"一\", \"一\")"), [1], "the English is Chinese");
    assert_eq!(lines("Text::new(\"保存\", \"\");\ntr!(\"保存\", \" \")"), [1, 2], "the English is empty");
    assert_eq!(lines("/* \"一\" /* \" */\n\"二\" */ a(\"三\")"), [2], "after a block comment");
    assert_eq!(lines("tr!(\"打开「设置」\", \"Open 「Settings」\")"), [1], "and so is its punctuation");
    assert_eq!(lines("format!(\"打开 {}\", \"FinalTools\")"), [1], "a value is no translation");
    assert_eq!(lines("a: b = c, \"一\", \"one\";\nd: e = f, \"一\", \"二\";"), [2], "a row of a table");
    assert_eq!(lines("a(r\"\\\", \"一\")"), [1], "after a raw string");
    assert_eq!(lines("a(r\"一\");\nText::new(\"一\", r\"one\");\nb(r##\"\"#二\"##);\nvar(\"三\")"), [1, 3, 4], "a raw one is read");
    assert_eq!(lines(r#"Text::new("一", "\n"); a("\u{4e00}")"#), [1, 1], "escapes are read");
    assert_eq!(lines(r#"Text::new("一", "\x20"); a("\u{4e_00}")"#), [1, 1], "and the rare ones");
    assert_eq!(lines("\"a\\\nb\";\n\"一\""), [3], "a string over two lines");
    assert_eq!(lines("Text::new(\"\", \"Save\"); tr!(\" \", \"Save\"); tr!(\"\", \" \")"), [1, 1], "the Chinese is empty");
    assert_eq!(lines("x(\"one\");\n#[cfg(test)]\nmod tests {\n\"一\";\n}\n\"二\""), [6], "after the tests");
    assert_eq!(lines("#[cfg(test)]\nmod tests {\n\"一\";\n}\n\"二\""), [5], "tests at the start");
    assert_eq!(lines("#[cfg(test)]\npub(crate) mod a_tests {\nif x { \"一\" } else { '}' }\n} // mod tests\n\"二\";\nfn b() {}"), [5], "their end has a comment");
}

#[test]
fn what_the_english_reads_is_told_from_what_the_chinese_does() {
    let lines = |s: &str| one_sided(s, false).into_iter().map(|(line, _)| line).collect::<Vec<_>>();
    assert_eq!(lines("trf!(zh: (\"{}个\", if one { \"一\" } else { \"两\" }), en: (\"{}\", if one { \"One\" } else { \"Two\" })); a(\"三\")"), [1], "values of the Chinese");
    assert_eq!(lines("trf!(zh: (\"一{}\", trf!(zh: (\"二\"), en: (\"two\"))), en: (\"\"))"), [1], "the English of a text within");
    assert_eq!(lines("trf!(zh: (\"{}{}\", trf!(zh: (\"一\"), en: (\"one\")), \"二\"), en: (\"one two\"))"), [0; 0], "a value after a text within");
    assert_eq!(lines("trf!(\"{}\", \"{}\", trf!(zh: (\"{}\", \"一\"), en: (\"one\")))"), [0; 0], "a value of the Chinese in a value of both");
    assert_eq!(lines("trf!(\"保存{}\", \"Save{}\", \"。\");\ntrf!(zh: (\"一{}\", \"。\"), en: (\"one{}\", \"。\"));\na(\"。\")"), [1, 2], "punctuation in the English");
    assert_eq!(lines("trf!(\"一{}\", \"one{}\", '。');\ntrf!(\"一{}\", \"one{}\", '\\u{4e00}');\ntrf!(zh: (\"一{}\", '。'), en: (\"one{}\", '\\''));\n('一', '\\u{9fff}')"), [1, 2], "a character");
    assert_eq!(lines("tr!(name, \"。\");\ntr!(a.name(1, 2), if b { \"one\" } else { \"二\" });\ntr!(\"一\", ONE);\nText::new(NAME, \"二\")"), [1, 2, 4], "one of the two is no string");
    assert_eq!(lines("tr!(a::<B<u8, u8>>(), \"。\");\ntr!(\"一\", a::<u8, u8>(\"二\"));\ntr!(a::<&str, B<()>>::Ok(\"保存\"), \"Save\")"), [1, 2], "a comma between types");
    assert_eq!(lines("tr!(a < b, \"一\");\ntr!(|a: fn() -> u8, b| 1, \"二\")"), [1, 2], "no types");
    assert_eq!(lines("tr!(|_, _| \"保存\", move |_, _| \"Save\");\ntr!(|_, _| \"保存\", |_, _| \"存\");\ntr!(a || b, \"一\")"), [2, 3], "closures");
    assert_eq!(lines("tr!(\"保存\", concat!(\"\"));\ntr!(concat!(\" \", \"\"), \"Save\");\ntr!(concat!(\"保\", \"存\"), concat!(\"\", \"Save\"));\ntr!(\"保存\", concat!());\ntr!(concat!(), \"Save\")"), [1, 2, 4, 5], "put together");
    assert_eq!(lines("Text { zh: \"保存\", en: \"保存\" };\nText { zh: \"保存\", en: \"\" };\nText { en: \"Save\", zh: \"保存\" };\nimpl Text { fn a() { \"一\" } }"), [1, 2, 4], "made of its fields");
    assert_eq!(lines("tr!(\"保存\", (\"\"));\ntr!((\"保存\"), {\" \"});\ntr!((\"\"), \"Save\");\ntr!(name, \"\");\ntr!((\"一\"), (\"one\"))"), [1, 2, 3, 4], "nothing, in brackets");
    assert_eq!(lines("tr!(\"吉\", \"\u{20bb7}\");\ntr!(\"吉\", \"\\u{20bb7}\");\na(\"\u{20bb7}\");\na(\"\u{f900}\")"), [1, 2, 3, 4], "rare Han");
    let spoken = "trf!(zh: (\"一\"), en: (concat!(\"one\")));\nlet label = \"二\";\ntrf!(zh: (\"三\"), en: (\"three\"))";
    assert_eq!(lines(spoken), [2], "the English of another text is not taken");
    assert_eq!(lines("tr![\"一\", \"one\"]; tr! { \"一\", \"one\" }; trf![\"一\", \"one\"]; trf! { zh: (\"一\"), en: (\"one\"), }"), [0; 0], "any brackets");
    assert_eq!(lines("tr![\"一\", \"二\"];\ntr! { \"一\", \"二\" };\ntrf! { zh: (\"一\"), en: (\"二\") }"), [1, 2, 3], "and their English is read");
}

#[test]
fn a_name_may_stand_alone_but_a_text_beside_it_may_not() {
    let lines = |s: &str| one_sided(s, true).into_iter().map(|(line, _)| line).collect::<Vec<_>>();
    assert_eq!(lines("names: &[\"一\", \"二\"],\ndisplay: Text::new(\"一\", \"one\"),"), [0; 0]);
    assert_eq!(lines("names: &[\"一\"],\ndisplay: Text::new(\"一\", \"二\"),"), [2]);
    assert_eq!(lines("names: &[\"一\"],\ntrf!(zh: (\"{}\", \"一\"), en: (\"{}\", \"二\")),\n\"三\""), [2], "a value in the English");
    assert_eq!(lines("names: &[\"一\"],\ntrf!(\"{}\", \"{}\", \"一\"),\n\"二\""), [2], "a value in both");
    assert_eq!(lines("names: &[\"一\"],\ntr![\"一\", \"二\"],\ntr! { \"一\", \"二\" },\ntr!(name, \"必应\"),\nText { zh: \"一\", en: \"二\" }"), [2, 3, 4, 5]);
    assert_eq!(lines("Text { en: \"保存\", ..other },\nText { zh, en: \"保存\" },\nText { zh: \"保存\", ..other }"), [1, 2], "one of its fields");
    assert_eq!(lines("names: &[\"一\"],\ndisplay: Text::same(\"一\"),\ndisplay: Text::same(\"TinyImg\"),"), [2]);
}
