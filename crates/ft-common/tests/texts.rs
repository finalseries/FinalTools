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
    s.chars().any(|c| matches!(c, '\u{3400}'..='\u{9fff}'))
}

/// Han, or punctuation that only stands in Chinese text.
fn chinese(s: &str) -> bool {
    han(s) || s.chars().any(|c| matches!(c, '\u{3000}'..='\u{303f}' | '\u{ff00}'..='\u{ffef}'))
}

struct Literal {
    text: String,
    line: usize,
    /// The code just before it and just after it, without white space.
    before: String,
    after: String,
    /// The brackets that are open around it, each by its number in the file.
    within: Vec<usize>,
}

impl Literal {
    /// The call whose argument in parentheses it is a part of: `trf!(` of the texts in `trf!(zh: (..), en: (..))`.
    fn call(&self) -> Option<usize> {
        self.within.iter().rev().nth(1).copied()
    }
}

/// Where the text of a string that starts at `i` starts, and how many `#` a raw one has. A name can end with `r` too.
fn opens(s: &[char], i: usize) -> Option<(usize, usize)> {
    if s[i] == '"' {
        return Some((i + 1, 0));
    }
    let named = i.checked_sub(1).is_some_and(|b| s[b].is_alphanumeric() || s[b] == '_') && s[i - 1] != 'b';
    let hashes = s[i + 1..].iter().take_while(|c| **c == '#').count();
    (!named && s.get(i + 1 + hashes) == Some(&'"')).then_some((i + 2 + hashes, hashes))
}

/// What a string says, its escapes read.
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

/// The string literals outside comments and modules of tests.
fn literals(source: &str) -> Vec<Literal> {
    let s: Vec<char> = source.chars().collect();
    let (mut i, mut line, mut code, mut found) = (0, 1, String::new(), Vec::<Literal>::new());
    let (mut within, mut brackets) = (Vec::new(), 0usize);
    // How many `{` are open, and at how many the module of tests we are in began.
    let (mut braces, mut tests) = (0usize, None::<usize>);
    while i < s.len() {
        let next = s.get(i + 1).copied();
        match s[i] {
            '/' if next == Some('/') => {
                while i < s.len() && s[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            // Block comments nest.
            '/' if next == Some('*') => {
                let mut open = 0;
                loop {
                    match (s.get(i), s.get(i + 1)) {
                        (Some('/'), Some('*')) => (open, i) = (open + 1, i + 2),
                        (Some('*'), Some('/')) => (open, i) = (open - 1, i + 2),
                        (Some(c), _) => (line, i) = (line + usize::from(*c == '\n'), i + 1),
                        (None, _) => break,
                    }
                    if open == 0 {
                        break;
                    }
                }
                continue;
            }
            // A character: 'x', '\n', '\''. A lifetime has no closing quote there.
            '\'' if next == Some('\\') => {
                i += 3;
                while i < s.len() && s[i] != '\'' {
                    i += 1;
                }
            }
            '\'' if s.get(i + 2) == Some(&'\'') => i += 2,
            '"' | 'r' if opens(&s, i).is_some() => {
                let (from, hashes) = opens(&s, i).unwrap_or_default();
                let raw = s[i] == 'r';
                let mut to = from;
                while to < s.len() && !(s[to] == '"' && s[to + 1..].iter().take(hashes).filter(|c| **c == '#').count() == hashes) {
                    to += if s[to] == '\\' && !raw { 2 } else { 1 };
                }
                let written: String = s[from..to.min(s.len())].iter().collect();
                let at = line;
                line += written.matches('\n').count();
                i = to + hashes + 1;
                if tests.is_some() {
                    continue;
                }
                if let Some(last) = found.last_mut() {
                    last.after = std::mem::take(&mut code);
                }
                let before = found.last().map_or_else(|| std::mem::take(&mut code), |l| l.after.clone());
                found.push(Literal { text: if raw { written } else { read(&written) }, line: at, before, after: String::new(), within: within.clone() });
                continue;
            }
            c => {
                line += usize::from(c == '\n');
                match c {
                    '(' | '[' | '{' => {
                        within.push(brackets);
                        brackets += 1;
                    }
                    ')' | ']' | '}' => _ = within.pop(),
                    _ => {}
                }
                match c {
                    '{' => {
                        if tests.is_none() && starts_tests(&code) {
                            tests = Some(braces);
                        }
                        braces += 1;
                    }
                    '}' => {
                        braces = braces.saturating_sub(1);
                        tests = tests.filter(|at| *at != braces);
                    }
                    _ => {}
                }
                if !c.is_whitespace() {
                    // A macro can be called with any of the three.
                    let call = matches!(c, '[' | '{') && ["tr!", "trf!"].iter().any(|m| code.ends_with(m));
                    code.push(if call { '(' } else { c });
                }
            }
        }
        i += 1;
    }
    if let Some(last) = found.last_mut() {
        last.after = code;
    }
    found
}

/// The code just before a `{` starts a module of tests.
fn starts_tests(code: &str) -> bool {
    code.rsplit_once("#[cfg(test)]").is_some_and(|(_, head)| {
        let head = head.strip_prefix("pub").map_or(head, |h| h.split_once(')').map_or(h, |(_, h)| h));
        head.starts_with("mod") && head.chars().all(|c| c.is_alphanumeric() || c == '_')
    })
}

/// What a text in both languages is written in: its Chinese comes first, its English next.
const PAIRS: &[&str] = &["tr!(", "trf!(", "Text::new("];

/// The texts of one file that miss a language, with their lines. With `alone`, Chinese outside of a text is allowed.
fn one_sided(source: &str, alone: bool) -> Vec<(usize, String)> {
    let all = literals(source);
    let mut out = Vec::new();
    // The brackets of what only the Chinese reads, `zh: (..)`, and of what the English does.
    let (mut chinese_in, mut english_in) = (Vec::new(), Vec::new());
    for (i, l) in all.iter().enumerate() {
        let inside = |of: &[usize]| l.within.iter().any(|b| of.contains(b));
        // Whatever holds the call that the Chinese is of, the English never reads that.
        let only_chinese = inside(&chinese_in);
        let in_english = !only_chinese && inside(&english_in);
        let next = all.get(i + 1).filter(|_| l.after == ",");
        // The same in both languages, so it is the English too.
        if l.before.ends_with("Text::same(") {
            if chinese(&l.text) {
                out.push((l.line, l.text.clone()));
            }
            continue;
        }
        // A macro that makes a table takes the two at the end of its row.
        let (text, english) = if PAIRS.iter().any(|p| l.before.ends_with(p)) {
            // What follows the two is in the English as well.
            if l.before.ends_with("trf!(") {
                english_in.extend(l.within.last());
            }
            (true, next)
        } else if l.before.ends_with("trf!(zh:(") {
            let en = (i + 1..all.len()).find(|n| all[*n].call() == l.call() && all[*n].before.ends_with("en:("));
            chinese_in.extend(l.within.last());
            english_in.extend(en.and_then(|n| all[n].within.last()));
            (true, en.map(|n| &all[n]))
        } else {
            let row = next.filter(|e| l.before.ends_with(',') && e.after.starts_with(';'));
            (row.is_some() || in_english || !(alone || only_chinese), row)
        };
        let blank = |s: &str| s.trim().is_empty();
        let whole = match english {
            // What stands between two texts, a comma say, may be nothing in Chinese.
            Some(e) => !chinese(&e.text) && if blank(&l.text) { !e.text.chars().any(char::is_alphanumeric) } else { !blank(&e.text) },
            None => false,
        };
        // Outside of a text only Chinese is one; `tr!` can pick among values that are no literals too.
        if text && !whole && (han(&l.text) || english.is_some() || in_english && chinese(&l.text)) {
            out.push((l.line, l.text.clone()));
        }
    }
    out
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
    assert_eq!(lines("tr!(\"一\", \"一\")"), [1, 1], "the English is Chinese");
    assert_eq!(lines("Text::new(\"保存\", \"\");\ntr!(\"保存\", \" \")"), [1, 2], "the English is empty");
    assert_eq!(lines("/* \"一\" /* \" */\n\"二\" */ a(\"三\")"), [2], "after a block comment");
    assert_eq!(lines("tr!(\"打开「设置」\", \"Open 「Settings」\")"), [1], "and so is its punctuation");
    assert_eq!(lines("format!(\"打开 {}\", \"FinalTools\")"), [1], "a value is no translation");
    assert_eq!(lines("a: b = c, \"一\", \"one\";"), [0; 0], "a row of a table");
    assert_eq!(lines("a(r\"\\\", \"一\")"), [1], "after a raw string");
    assert_eq!(lines("a(r\"一\");\nText::new(\"一\", r\"one\");\nb(r##\"\"#二\"##);\nvar(\"三\")"), [1, 3, 4], "a raw one is read");
    assert_eq!(lines(r#"Text::new("一", "\n"); a("\u{4e00}")"#), [1, 1], "escapes are read");
    assert_eq!(lines(r#"Text::new("一", "\x20"); a("\u{4e_00}")"#), [1, 1], "and the rare ones");
    assert_eq!(lines("Text::new(\"\", \"Save\"); tr!(\" \", \"Save\"); tr!(\"\", \" \")"), [1, 1], "the Chinese is empty");
    assert_eq!(lines("x(\"one\");\n#[cfg(test)]\nmod tests {\n\"一\";\n}\n\"二\""), [6], "after the tests");
    assert_eq!(lines("#[cfg(test)]\nmod tests {\n\"一\";\n}\n\"二\""), [5], "tests at the start");
    assert_eq!(lines("#[cfg(test)]\npub(crate) mod a_tests {\nif x { \"一\" } else { '}' }\n} // mod tests\n\"二\";\nfn b() {}"), [5], "their end has a comment");
    assert_eq!(lines("trf!(zh: (\"{}个\", if one { \"一\" } else { \"两\" }), en: (\"{}\", if one { \"One\" } else { \"Two\" })); a(\"三\")"), [1], "values of the Chinese");
    assert_eq!(lines("trf!(zh: (\"一{}\", trf!(zh: (\"二\"), en: (\"two\"))), en: (\"\"))"), [1], "the English of a text within");
    assert_eq!(lines("trf!(zh: (\"{}{}\", trf!(zh: (\"一\"), en: (\"one\")), \"二\"), en: (\"one two\"))"), [0; 0], "a value after a text within");
    assert_eq!(lines("trf!(\"{}\", \"{}\", trf!(zh: (\"{}\", \"一\"), en: (\"one\")))"), [0; 0], "a value of the Chinese in a value of both");
    assert_eq!(lines("trf!(\"保存{}\", \"Save{}\", \"。\");\ntrf!(zh: (\"一{}\", \"。\"), en: (\"one{}\", \"。\"));\na(\"。\")"), [1, 2], "punctuation in the English");
    let unread = "trf!(zh: (\"一\"), en: (concat!(\"one\")));\nlet label = \"二\";\ntrf!(zh: (\"三\"), en: (\"three\"))";
    assert_eq!(lines(unread), [1, 2], "the English of another text is not taken");
    assert_eq!(lines("tr![\"一\", \"one\"]; tr! { \"一\", \"one\" }; trf![\"一\", \"one\"]; trf! { zh: (\"一\"), en: (\"one\") }"), [0; 0], "any brackets");
    assert_eq!(lines("tr![\"一\", \"二\"];\ntr! { \"一\", \"二\" };\ntrf! { zh: (\"一\"), en: (\"二\") }"), [1, 1, 2, 2, 3, 3], "and their English is read");
}

#[test]
fn a_name_may_stand_alone_but_a_text_beside_it_may_not() {
    let lines = |s: &str| one_sided(s, true).into_iter().map(|(line, _)| line).collect::<Vec<_>>();
    assert_eq!(lines("names: &[\"一\", \"二\"],\ndisplay: Text::new(\"一\", \"one\"),"), [0; 0]);
    assert_eq!(lines("names: &[\"一\"],\ndisplay: Text::new(\"一\", \"二\"),"), [2]);
    assert_eq!(lines("names: &[\"一\"],\ntrf!(zh: (\"{}\", \"一\"), en: (\"{}\", \"二\")),\n\"三\""), [2], "a value in the English");
    assert_eq!(lines("names: &[\"一\"],\ntrf!(\"{}\", \"{}\", \"一\"),\n\"二\""), [2], "a value in both");
    assert_eq!(lines("names: &[\"一\"],\ntr![\"一\", \"二\"],\ntr! { \"一\", \"二\" }"), [2, 3]);
    assert_eq!(lines("names: &[\"一\"],\ndisplay: Text::same(\"一\"),\ndisplay: Text::same(\"TinyImg\"),"), [2]);
}
