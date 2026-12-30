//! 04's REQ-442: no text of the interface is in one language only. The sources are read, so a new text without its
//! English stops here, and so does an English one with Chinese left in it.
//!
//! This keeps a translation from being forgotten. It knows the ways the sources of this repository are written in, not all
//! of Rust: Chinese in a place it does not know is reported, and is then written plainly. That a language is not left
//! empty is asked by `lang::check`, wherever a text is made; here it is only told sooner, for `Text::new(..)` as it is
//! written everywhere. Other ways to reach it, `<Text>::new` or the function as a value, are not looked for.

use std::fs;
use std::path::{Path, PathBuf};

use ft_common::lang::in_both;

/// The crates whose texts are in both languages.
const CRATES: &[&str] = &[
    "ft-actions-core",
    "ft-actions-win",
    "ft-clip-core",
    "ft-clip-win",
    "ft-common",
    "ft-launcher-core",
    "ft-launcher-win",
    "ft-notes-core",
    "ft-notes-win",
    "ft-plugin-core",
    "ft-plugin-host",
    "ft-plugin-store",
    "ft-prefs-core",
    "ft-screenshot",
    "ft-shots-core",
    "ft-shot-core",
    "ft-ui",
    "ft-update-core",
    "ft-update-win",
    "ft-win-common",
];

/// Files with Chinese that is no text of the interface: names things are found by, names of files, tables, and words to
/// measure with.
/// It may stand alone there; what is written as a text still needs its English.
const NOT_SHOWN: &[&str] = &[
    "ft-actions-core/src/registry.rs",
    "ft-actions-core/src/search.rs",
    "ft-clip-core/src/search/bench.rs",
    "ft-common/src/concepts.rs",
    "ft-common/src/reading.rs",
    "ft-launcher-core/src/bench.rs",
    "ft-launcher-core/src/system_names.rs",
    "ft-notes-win/src/export.rs",
    "ft-launcher-win/src/app/plugins/amount.rs",
    "ft-launcher-win/src/app/plugins/mock.rs",
    "ft-launcher-win/src/app/shot/launcher.rs",
    "ft-launcher-win/src/shots/system.rs",
    "ft-screenshot/src/acceptance.rs",
    "ft-screenshot/src/acceptance/ocr.rs",
    "ft-screenshot/src/ocr/fake.rs",
    "ft-shots-core/src/class.rs",
    "ft-shots-core/src/query.rs",
    "ft-shot-core/src/ocr/names.rs",
];

/// 04's REQ-442 has these the same in both languages: the names of files, the name of the setting, and that of Chinese in
/// its own script.
const IN_BOTH: &[&str] = &["截圖 {:04}{:02}{:02}-{:02}{:02}{:02}", "錄屏 ", "（未完成，錄製中）", "（未完成）", "（整理中）", "FinalTools 笔记", "图片.{extension}", "Language / 界面语言", "简体中文"];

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
    /// What stands between two brackets, with the first of them.
    Group(char, Vec<Piece>),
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
    // What is read of each bracket that is still open; the source itself stands in none.
    let mut open = vec![(' ', Vec::new())];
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
                } else if word == "r" && hashes == 1 {
                    // `r#name` is the name.
                    let start = i + 1;
                    i = start + s[start..].iter().take_while(|c| c.is_alphanumeric() || **c == '_').count();
                    Some(Piece::Word(s[start..i].iter().collect()))
                } else {
                    Some(Piece::Word(word))
                }
            }
            c => {
                i += 1;
                match c {
                    '(' | '[' | '{' => {
                        open.push((c, Vec::new()));
                        None
                    }
                    ')' | ']' | '}' if open.len() > 1 => open.pop().map(|(c, inner)| Piece::Group(c, inner)),
                    c => (!c.is_whitespace()).then_some(Piece::Sign(c)),
                }
            }
        };
        i = i.min(s.len());
        line += s[from..i].iter().filter(|c| **c == '\n').count();
        if let Some((_, last)) = open.last_mut() {
            last.extend(piece);
        }
    }
    // Every bracket of a source that compiles is closed; what is not is read all the same.
    while open.len() > 1 {
        let inner = open.pop().map(|(c, inner)| Piece::Group(c, inner));
        open.last_mut().unwrap().1.extend(inner);
    }
    open.remove(0).1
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

/// The arguments of a call.
fn arguments(of: &[Piece]) -> Vec<&[Piece]> {
    of.split(|p| p.is(',')).filter(|a| !a.is_empty()).collect()
}

/// `zh: (..)` or `en: (..)`: what is in its brackets.
fn of_language<'a>(argument: &'a [Piece], name: &str) -> Option<&'a [Piece]> {
    match argument {
        [word, colon, Piece::Group(_, inner)] if word.named(name) && colon.is(':') => Some(inner),
        _ => None,
    }
}

/// Whether a condition can hold, and whether it has to, in what is not built for the tests.
fn without_test(when: &[Piece]) -> (bool, bool) {
    let [word, Piece::Group('(', of)] = when else {
        return (!matches!(when, [test] if test.named("test")), false);
    };
    let of: Vec<_> = arguments(of).into_iter().map(without_test).collect();
    if word.named("not") {
        of.first().map_or((true, false), |(can, must)| (!must, !can))
    } else if word.named("all") {
        (of.iter().all(|(can, _)| *can), of.iter().all(|(_, must)| *must))
    } else if word.named("any") {
        (of.iter().any(|(can, _)| *can), of.iter().any(|(_, must)| *must))
    } else {
        (true, false)
    }
}

/// Whether an attribute leaves what it is on to the tests: `test`, or a `cfg` that needs it.
fn only_tests(attribute: &[Piece]) -> bool {
    match attribute {
        [test] => test.named("test"),
        [cfg, Piece::Group('(', when)] if cfg.named("cfg") => arguments(when).into_iter().any(|w| !without_test(w).0),
        _ => false,
    }
}

/// How many pieces at the start of `at` are an item that only the tests have: the attribute, what else is said of the
/// item, and the item to its end. `#![cfg(test)]` stands in what it is about, so all that follows is that. Only an item
/// is left out. On anything less, a field or an arm, the words are read as the program's: those of a test belong in an
/// item of its own.
fn tests(at: &[Piece]) -> Option<usize> {
    match at {
        [hash, bang, Piece::Group('[', attribute), ..] if hash.is('#') && bang.is('!') && only_tests(attribute) => return Some(at.len()),
        [hash, Piece::Group('[', attribute), ..] if hash.is('#') && only_tests(attribute) => {}
        _ => return None,
    }
    let mut i = 2;
    while matches!(&at[i..], [hash, Piece::Group('[', _), ..] if hash.is('#')) {
        i += 2;
    }
    if at.get(i)?.named("pub") {
        i += if matches!(at.get(i + 1), Some(Piece::Group('(', _))) { 2 } else { 1 };
    }
    let named = |p: &Piece, words: &[&str]| words.iter().any(|w| p.named(w));
    // `const fn`, `unsafe impl`, `extern "C" fn`: a later word says what it is.
    let kind = at[i..].iter().find(|p| !matches!(p, Piece::Text { .. }) && !named(p, &["const", "async", "unsafe", "extern"]))?;
    // `a!(..)`, `a::b!(..)` and `macro_rules! a {..}`.
    let mut name = i;
    while matches!(&at[name..], [Piece::Word(_), a, b, Piece::Word(_), ..] if a.is(':') && b.is(':')) {
        name += 3;
    }
    let call = matches!(&at[name..], [Piece::Word(_), bang, Piece::Group(..), ..] if bang.is('!'))
        || matches!(&at[name..], [rules, bang, Piece::Word(_), Piece::Group(..), ..] if rules.named("macro_rules") && bang.is('!'));
    let braced = named(kind, &["mod", "fn", "impl", "struct", "enum", "trait"]);
    let ends: fn(&Piece) -> bool = if braced {
        |p| p.is(';') || matches!(p, Piece::Group('{', _))
    } else if named(at.get(i)?, &["const", "static", "type"]) && matches!(at.get(i + 1), Some(Piece::Word(_))) || at[i].named("use") {
        // One with a name: `const { .. }` is a block.
        |p| p.is(';')
    } else if call {
        |p| matches!(p, Piece::Group(..))
    } else {
        return None;
    };
    // Brackets among types, `A<{ 1 }>`, are no end.
    let typed = |n: usize| braced && matches!(at[n], Piece::Group('{', _)) && at.get(n + 1).is_some_and(|p| p.is('>') || p.is(','));
    (i..at.len()).find(|n| ends(&at[*n]) && !typed(*n)).map(|end| end + 1)
}

impl Scan {
    /// A text in both languages: neither is left out, and each is read as what it is. The macros take nothing but
    /// literals and refuse an empty one themselves, as a constant `Text` does; one that is made as the program runs is
    /// told here. What a value of `trf!` turns out to be is not asked.
    fn both(&mut self, zh: &[Piece], en: &[Piece]) {
        if let ([Piece::Text { says: zh, line }, ..], [Piece::Text { says: en, .. }, ..]) = (zh, en) {
            if !in_both(zh, en) {
                self.wrong.push((*line, format!("{zh:?}, {en:?}")));
            }
        }
        self.read(zh, Reader::Chinese);
        self.read(en, Reader::English);
    }

    /// The call at the start of `at`, when it makes a text, and how many pieces it is.
    fn call(&mut self, at: &[Piece]) -> Option<usize> {
        if at[0].named("Text") {
            return self.made(&at[1..]).map(|length| 1 + length);
        }
        let [Piece::Word(name), bang, Piece::Group(_, inner), ..] = at else { return None };
        if !bang.is('!') {
            return None;
        }
        match (name.as_str(), &arguments(inner)[..]) {
            ("trf", [zh, en]) if of_language(zh, "zh").is_some() => self.both(of_language(zh, "zh")?, of_language(en, "en")?),
            // What follows the two is in the English as well.
            ("trf", [zh, en, values @ ..]) => {
                self.both(zh, en);
                values.iter().for_each(|v| self.read(v, Reader::English));
            }
            ("tr" | "wtr", [zh, en]) => self.both(zh, en),
            _ => return None,
        }
        Some(3)
    }

    /// The same of what stands after `Text`: `::new(..)` or `::same(..)`.
    fn made(&mut self, at: &[Piece]) -> Option<usize> {
        let [a, b, Piece::Word(name), rest @ ..] = at else { return None };
        if !(a.is(':') && b.is(':') && (name == "new" || name == "same")) {
            return None;
        }
        let Some(Piece::Group('(', inner)) = rest.first() else { return None };
        match (name.as_str(), &arguments(inner)[..]) {
            ("new", [zh @ [Piece::Text { .. }], en @ [Piece::Text { .. }]]) => self.both(zh, en),
            // The same in both languages, so it is the English too.
            ("same", [s @ [Piece::Text { .. }]]) => self.read(s, Reader::English),
            (_, of) => self.wrong.push((0, format!("Text::{name} takes literals: {of:?}"))),
        }
        Some(4)
    }

    fn read(&mut self, of: &[Piece], reader: Reader) {
        let mut i = 0;
        while i < of.len() {
            if let Some(length) = tests(&of[i..]).or_else(|| self.call(&of[i..])) {
                i += length;
                continue;
            }
            match &of[i..] {
                [Piece::Text { says, .. }, ..] if IN_BOTH.contains(&says.as_str()) => {}
                // By another name it would not be known here.
                [text, renamed, Piece::Word(name), after @ ..] if text.named("Text") && renamed.named("as") && after.first().is_none_or(|p| p.is(',') || p.is(';')) => self.wrong.push((0, format!("Text as {name}"))),
                [kind, Piece::Word(name), rest @ ..] if kind.named("type") && rest.split(|p| p.is(';')).next().and_then(|of| of.last()).is_some_and(|p| p.named("Text")) => {
                    self.wrong.push((0, format!("type {name} = Text")));
                }
                // What the log says stays as it is.
                [log, Piece::Group('(', inner), ..] if log.named("log") && reader == Reader::Anyone => {
                    self.read(inner, Reader::Nobody);
                    i += 1;
                }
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
                [Piece::Group(_, inner), ..] => self.read(inner, reader),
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

/// A file of tests, `tests.rs` or `.._tests.rs`, is no source.
fn of_tests(path: &Path) -> bool {
    path.file_stem().is_some_and(|n| n == "tests" || n.to_string_lossy().ends_with("_tests"))
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|x| x == "rs") && !of_tests(&path) {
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
fn only_a_file_of_tests_is_left_out() {
    let left = |name: &str| of_tests(Path::new(name));
    assert!(left("a/tests.rs") && left("a/panel_tests.rs") && !left("a/contests.rs") && !left("tests/a.rs"));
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
    assert_eq!(lines("log(\"一\"); super::log(&format!(\"二 {}\", 1));\nlog(tr!(\"一\", \"二\"));\nlogged(\"一\")"), [2, 3], "the log");
    assert_eq!(lines("if log { show(\"一\"); }"), [1], "a block after a value named log");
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
    assert_eq!(lines("#[cfg(test)]\n#[test]\nfn a() -> [u8; 2] {\n\"一\";\n}\n\"二\";"), [6], "after a test on its own");
    assert_eq!(lines("#[cfg(test)]\n#[allow(dead_code)]\npub(super) const fn a(b: &str) -> &str {\n\"一\"\n}\nfn b() {\n\"二\"\n}"), [7], "after a function for the tests");
    assert_eq!(lines("#[cfg(test)]\nimpl A {\nconst B: &str = \"一\";\n}\n#[cfg(test)]\nconst C: &[&str] = &[\"一\"];\n#[cfg(test)]\nmod d;\na(\"二\")"), [9], "after the other items");
    assert_eq!(lines("#[cfg(test)]\na: B,\nc: \"一\",\nd: { \"二\" }"), [3, 4], "after a field");
    assert_eq!(lines("#[cfg(not(test))]\nfn a() {\n\"一\"\n}\n#[derive(Debug)]\nstruct B;\nfn b() { \"二\" }"), [3, 7], "what is not for the tests alone");
    assert_eq!(lines("#[test]\nfn a() {\nassert_eq!(b(), \"一\");\n}\nfn b() { \"二\" }\n#[test]\n#[ignore]\nfn c() { \"三\" }\n\"四\""), [5, 9], "a test needs no cfg");
    assert_eq!(lines("#[cfg(all(test, windows))]\nmod a {\n\"一\"\n}\n\"二\";\n#[cfg(all(windows, test))]\nfn b() { \"三\" }\n#[cfg(any(test, windows))]\nfn c() { \"四\" }\n#[cfg(all(windows, not(test)))]\nfn d() { \"五\" }"), [5, 9, 11], "tests on one system");
    assert_eq!(lines("#![cfg(test)]\nconst A: &str = \"一\";"), [0; 0], "a file for the tests");
    assert_eq!(lines("mod a {\n#![allow(dead_code)]\n#![cfg(all(test, windows))]\n\"一\"\n}\n\"二\";\nmod b {\n#![cfg(windows)]\n\"三\"\n}"), [6, 9], "a module that says so itself");
    assert_eq!(lines("#[cfg(test)]\nmacro_rules! a { () => { \"一\" } }\n\"二\";\n#[cfg(test)]\nmacro_rules! b ( () => { \"三\" } );\n\"四\""), [3, 6], "a macro for the tests");
    assert_eq!(lines("#[cfg(test,)]\nfn a() { \"一\" }\n#[cfg(all(windows, test,),)]\nfn b() { \"二\" }\n\"三\""), [5], "a comma at the end");
    assert_eq!(lines("#[cfg(test)]\na!(\"一\");\n#[cfg(test)]\nb::a! { \"二\" }\nc!(\"三\");"), [5], "a call of a macro");
    assert_eq!(lines("#[cfg(test)]\nfn a() -> A<{ 1 + 1 }, { 2 }> { \"一\" }\nfn b() { \"二\" }"), [3], "brackets among the types");
    assert_eq!(lines("[#[cfg(test)] a!{\"a\"}, a!(\"一\")];\n#[cfg(all(windows, all(test, b)))]\nfn c() { \"二\" }\n#[cfg(any(test, all(test, b)))]\nfn d() { \"三\" }\n#[cfg(all(windows, any(test, b)))]\nfn e() { \"四\" }"), [1, 7], "conditions within conditions");
    assert_eq!(lines("#[cfg(not(any(windows, not(test))))]\nfn a() { \"一\" }\n#[cfg(not(all(windows, test)))]\nfn b() { \"二\" }\n#[cfg(not(windows))]\nfn c() { \"三\" }"), [4, 6], "and what they are not");
    assert_eq!(lines("match a {\n#[cfg(test)]\nA => \"一\",\nB => \"二\",\n}"), [3, 4], "an arm is no item");
    assert_eq!(lines("A { #[cfg(test)] b: !c, d: \"一\".to_owned() };\nA { #[cfg(test)]\nb: c!(), d: \"二\" }"), [1, 3], "nor is a field with a `!`");
    assert_eq!(lines("fn a() -> &str {\n#[cfg(test)]\nconst { assert!(true); }\nreturn \"一\";\n}\n#[cfg(test)]\nstatic mut A: &str = \"二\";"), [4], "nor a block");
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
    assert_eq!(lines("tr!(\"吉\", \"\u{20bb7}\");\ntr!(\"吉\", \"\\u{20bb7}\");\na(\"\u{20bb7}\");\na(\"\u{f900}\")"), [1, 2, 3, 4], "rare Han");
    assert_eq!(lines("Text::new(NAME, \"one\");\nText::same(concat!(\"one\"));\nText::new($zh, $en);\nText::same($name)"), [0, 0, 0, 0], "a text is written out");
    assert_eq!(lines("lang::Text::new(\"\", \"Save\");\na::lang::Text::same(\"一\")"), [1, 2], "by its path too");
    assert_eq!(lines("let a = Vec::<Text>::new();\nlet b: Vec<Text> = Vec::new(); Box::<Text>::new(Text::new(\"保存\", \"Save\"));\nlet c = if a.len() < Text::new(\"\", \"Save\").len() { 1 };\nA { b: Text::new(\"\", \"Save\") };\nlet d = a < b; let e = \"一\"; let f = Text::new(\"保存\", \"Save\");"), [3, 4, 5], "but not where a type is told");
    assert_eq!(lines("Text::r#new(\"\", \"Save\");\nr#tr!(\"保存\", \"保存\");\na(r#\"一\"#);\nnew!(42);\nsame!(b)"), [1, 2, 3], "a raw name, and a macro that only sounds like one");
    assert_eq!(lines("use a::{lang::Text as Label, Text};\ntype Name = Text;\ntype Full = a::lang::Text;\ntype Other = Texts;"), [0, 0, 0], "a text keeps its name");
    assert_eq!(lines("use a::Text as Label;\n<Text as AsRef<str>>::as_ref(&a);\n<Text as Deref>::deref(&a)"), [0], "a trait is no name");
    assert_eq!(lines("trf!(\"保存{}\", \"\", a);\ntrf!(zh: (\"保存\"), en: (\" \"));\ntrf!(zh: (\"\"), en: (\"{}\", a));\nwtr!(\"保存\", \"\");\ntrf!(\"{}项\", \"{}\", a)"), [1, 2, 3, 4], "a language that is left out");
    let spoken = "trf!(zh: (\"一\"), en: (ONE));\nlet label = \"二\";\ntrf!(zh: (\"三\"), en: (\"three\"))";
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
    assert_eq!(lines("names: &[\"一\"],\nwtr!(\"一\", \"二\")"), [2]);
    assert_eq!(lines("names: &[\"一\"],\ntr![\"一\", \"二\"],\ntr! { \"一\", \"二\" },\ntr!(name, \"必应\")"), [2, 3, 4]);
    assert_eq!(lines("names: &[\"一\"],\ndisplay: Text::same(\"一\"),\ndisplay: Text::same(\"TinyImg\"),"), [2]);
}
