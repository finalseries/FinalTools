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

/// What turns a literal into the type asked for, and says nothing.
const ADDS_NOTHING: &[&str] = &["String", "as_str", "from", "into", "to_owned", "to_string"];

/// `String::new()` or `Default::default()` at the start of `of`: nothing, written without a literal.
fn nothing(of: &[Piece]) -> bool {
    matches!(of, [of_type, a, b, make, Piece::Group('(', inner), ..]
        if a.is(':') && b.is(':') && inner.is_empty()
            && (of_type.named("String") && (make.named("new") || make.named("default")) || of_type.named("Default") && make.named("default")))
}

/// What the literals of an argument say together, with the line of the first (0 where nothing is written as one);
/// `None` where a value has a part in it, or there is none.
fn says(of: &[Piece]) -> Option<(String, usize)> {
    let mut all = None::<(String, usize)>;
    let mut i = 0;
    while i < of.len() {
        let part = match &of[i] {
            _ if nothing(&of[i..]) => {
                i += 4;
                Some((String::new(), 0))
            }
            Piece::Text { says, line } | Piece::Char { says, line } => Some((says.clone(), *line)),
            Piece::Sign(_) => None,
            Piece::Group(_, inner) if inner.is_empty() => None,
            Piece::Group(_, inner) => Some(says(inner)?),
            Piece::Word(word) if ADDS_NOTHING.contains(&word.as_str()) => None,
            Piece::Word(_) => return None,
        };
        if let Some((said, line)) = part {
            let all = all.get_or_insert_with(|| (String::new(), line));
            all.0.push_str(&said);
            all.1 = if all.1 == 0 { line } else { all.1 };
        }
        i += 1;
    }
    all
}

/// A value of a format without the `name =` it may have.
fn unnamed(value: &[Piece]) -> &[Piece] {
    match value {
        [Piece::Word(_), equals, value @ ..] if equals.is('=') => value,
        _ => value,
    }
}

/// The same of a format with its values in their places: `{}`, `{0}` and `{name}` with a `name = ..` among the values,
/// cut and written as the place says. Any other `{name}` is a value that is not known here, and so is a precision that is
/// no number.
fn says_formatted(format: &[Piece], values: &[&[Piece]]) -> Option<(String, usize)> {
    let (written, line) = says(format)?;
    let named = |name: &str| values.iter().find(|v| v[0].named(name) && v.len() > 1 && v[1].is('=')).copied();
    let at = |place: &str| place.parse::<usize>().map_or_else(|_| named(place), |n| values.get(n).copied());
    let (mut all, mut rest, mut next) = (String::new(), written.as_str(), 0);
    while let Some(from) = rest.find(['{', '}']) {
        all.push_str(&rest[..from]);
        let (sign, after) = rest[from..].split_at(1);
        if let Some(after) = after.strip_prefix(sign) {
            // A bracket that is written twice is one that is shown.
            all.push_str(sign);
            rest = after;
            continue;
        }
        let (place, after) = after.split_once('}')?;
        rest = after;
        let (name, spec) = place.split_once(':').unwrap_or((place, ""));
        let (name, spec) = (name.trim(), spec.trim());
        let mut in_turn = || {
            next += 1;
            values.get(next - 1).copied()
        };
        // What fills a width comes first, and may be a dot.
        let fills = spec.chars().nth(1).is_some_and(|c| "<^>".contains(c));
        let cut = spec.chars().skip(if fills { 2 } else { 0 }).collect::<String>().split_once('.').map(|(_, cut)| cut.trim_end_matches('?').to_owned());
        // `.*` takes the precision from the values, before the value itself.
        let number = |of: &[Piece]| if let [Piece::Word(n)] = unnamed(of) { n.parse::<usize>().ok() } else { None };
        let kept = match cut.as_deref() {
            None => Some(usize::MAX),
            Some("*") => in_turn().and_then(number),
            Some(cut) => cut.strip_suffix('$').map_or_else(|| cut.parse().ok(), |of| at(of).and_then(number)),
        };
        let value = if name.is_empty() { in_turn() } else { at(name) };
        let said: String = says(unnamed(value?))?.0.chars().take(kept?).collect();
        match (spec.ends_with('?'), fills && !spec.starts_with(' ')) {
            (true, _) => all.push_str(&format!("{said:?}")),
            // Filled up with a sign, even nothing shows something.
            (_, true) => return None,
            _ => all.push_str(&said),
        }
    }
    all.push_str(rest);
    Some((all, line))
}

/// `zh: (..)` or `en: (..)`: what is in its brackets.
fn of_language<'a>(argument: &'a [Piece], name: &str) -> Option<&'a [Piece]> {
    match argument {
        [word, colon, Piece::Group(_, inner)] if word.named(name) && colon.is(':') => Some(inner),
        _ => None,
    }
}

/// The line of the first literal in there.
fn line_of(of: &[Piece]) -> Option<usize> {
    of.iter().find_map(|p| match p {
        Piece::Text { line, .. } | Piece::Char { line, .. } => Some(*line),
        Piece::Group(_, inner) => line_of(inner),
        _ => None,
    })
}

/// Whether a literal is put together in there. A text is written out, so that what it says can be read here; `trf!` is
/// what formats one.
fn puts_together(of: &[Piece]) -> bool {
    of.windows(3).any(|w| (w[0].named("concat") || w[0].named("format")) && w[1].is('!')) || of.iter().any(|p| matches!(p, Piece::Group(_, inner) if puts_together(inner)))
}

/// Whether an attribute leaves what it is on to the tests: `cfg(test)`, `cfg(all(test, ..))` or `test`.
fn only_tests(attribute: &[Piece]) -> bool {
    match attribute {
        [test] => test.named("test"),
        [cfg, Piece::Group('(', when)] if cfg.named("cfg") => match &when[..] {
            [only] => only.named("test"),
            [all, Piece::Group('(', of)] => all.named("all") && arguments(of).iter().any(|a| matches!(a, [one] if one.named("test"))),
            _ => false,
        },
        _ => false,
    }
}

/// How many pieces at the start of `at` are an item that only the tests have: the attribute, what else is said of the
/// item, and the item to its end. What is no item, a field say, is read like the rest. `#![cfg(test)]` stands in what it
/// is about, so all that follows is that.
fn tests(at: &[Piece]) -> Option<usize> {
    match at {
        [hash, bang, Piece::Group('[', attribute), ..] if hash.is('#') && bang.is('!') && only_tests(attribute) => return Some(at.len()),
        [hash, Piece::Group('[', attribute), ..] if hash.is('#') && only_tests(attribute) => {}
        _ => return None,
    }
    let mut i = 2;
    while let [hash, Piece::Group('[', _), ..] = &at[i..] {
        if !hash.is('#') {
            break;
        }
        i += 2;
    }
    if at.get(i)?.named("pub") {
        i += if matches!(at.get(i + 1), Some(Piece::Group('(', _))) { 2 } else { 1 };
    }
    // `const fn`, `unsafe impl`, `extern "C" fn`: the item is said by a later word.
    let first = i;
    while matches!(at.get(i), Some(Piece::Text { .. })) || ["const", "async", "unsafe", "extern"].iter().any(|w| at.get(i).is_some_and(|p| p.named(w))) {
        i += 1;
    }
    let braced = ["mod", "fn", "impl", "struct", "enum", "trait"].iter().any(|w| at.get(i).is_some_and(|p| p.named(w)));
    let ended = ["const", "static", "use", "type"].iter().any(|w| at[first].named(w));
    if !braced && !ended {
        return None;
    }
    let end = at[i..].iter().position(|p| p.is(';') || braced && matches!(p, Piece::Group('{', _)))?;
    Some(i + end + 1)
}

impl Scan {
    /// A text in both languages, each written as its argument is.
    fn both(&mut self, zh: &[Piece], en: &[Piece]) {
        self.read(zh, Reader::Chinese);
        self.read(en, Reader::English);
        self.blank(says(zh), says(en));
    }

    /// What the two say, as far as it is known here: neither is nothing.
    fn blank(&mut self, zh: Option<(String, usize)>, en: Option<(String, usize)>) {
        // What stands between two texts, a comma say, may be nothing in Chinese.
        let blank = |s: &str| s.trim().is_empty();
        match (zh, en) {
            (Some((zh, line)), Some((en, other))) if if blank(&zh) { en.chars().any(char::is_alphanumeric) } else { blank(&en) } => {
                self.wrong.push((if line == 0 { other } else { line }, zh));
            }
            // A value on one side says something: beside it nothing is no text.
            (None, Some((nothing, line))) | (Some((nothing, line)), None) if blank(&nothing) => self.wrong.push((line, nothing)),
            _ => {}
        }
    }

    /// The same of two formats, each with its values.
    fn formatted(&mut self, zh: (&[Piece], &[&[Piece]]), en: (&[Piece], &[&[Piece]])) {
        self.blank(says_formatted(zh.0, zh.1), says_formatted(en.0, en.1));
    }

    /// The call at the start of `at`, when it makes a text, and how many pieces it is. Only what is written plainly is
    /// one: the two languages with one comma between them, and no `concat!` or `format!`. Anything else is reported as it is, and is
    /// written plainly by giving a value a name first. So this has no need to know all of Rust, and nothing hides in what
    /// it does not know. `Text` has private fields, so there is no other way to make one.
    fn call(&mut self, at: &[Piece]) -> Option<usize> {
        let (name, inner, length) = match at {
            [Piece::Word(name), bang, Piece::Group(_, inner), ..] if bang.is('!') => (name.as_str(), inner, 3),
            [text, a, b, Piece::Word(name), Piece::Group(_, inner), ..] if text.named("Text") && a.is(':') && b.is(':') => (name.as_str(), inner, 5),
            _ => return None,
        };
        let arguments = arguments(inner);
        match (name, length, &arguments[..]) {
            ("tr" | "wtr" | "trf", 3, _) | ("new" | "same", 5, _) if puts_together(inner) => self.wrong.push((line_of(inner).unwrap_or(0), "concat! or format!".into())),
            ("trf", 3, [zh, en]) if of_language(zh, "zh").is_some() => {
                let (zh, en) = (of_language(zh, "zh")?, of_language(en, "en")?);
                self.read(zh, Reader::Chinese);
                self.read(en, Reader::English);
                let (zh, en) = (self::arguments(zh), self::arguments(en));
                let ([zh, zh_values @ ..], [en, en_values @ ..]) = (&zh[..], &en[..]) else { return Some(length) };
                self.formatted((zh, zh_values), (en, en_values));
            }
            ("tr" | "wtr", 3, [zh, en]) | ("new", 5, [zh, en]) => self.both(zh, en),
            ("tr" | "wtr", 3, _) | ("new", 5, _) => self.wrong.push((line_of(inner).unwrap_or(0), "more than two sides".into())),
            // What follows the two is in the English as well.
            ("trf", 3, [zh, en, values @ ..]) => {
                self.read(zh, Reader::Chinese);
                values.iter().chain([en]).for_each(|v| self.read(v, Reader::English));
                self.formatted((zh, values), (en, values));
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
                // What the macros of the texts are made of is no text.
                [rules, bang, name, Piece::Group(..), ..] if rules.named("macro_rules") && bang.is('!') && ["tr", "trf", "wtr"].iter().any(|n| name.named(n)) => {
                    i += 4;
                    continue;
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
    assert_eq!(lines("#[cfg(test)]\n#[test]\nfn a() -> [u8; 2] {\n\"一\";\n}\n\"二\";"), [6], "after a test on its own");
    assert_eq!(lines("#[cfg(test)]\n#[allow(dead_code)]\npub(super) const fn a(b: &str) -> &str {\n\"一\"\n}\nfn b() {\n\"二\"\n}"), [7], "after a function for the tests");
    assert_eq!(lines("#[cfg(test)]\nimpl A {\nconst B: &str = \"一\";\n}\n#[cfg(test)]\nconst C: &[&str] = &[\"一\"];\n#[cfg(test)]\nmod d;\na(\"二\")"), [9], "after the other items");
    assert_eq!(lines("#[cfg(test)]\na: B,\nc: \"一\",\nd: { \"二\" }"), [3, 4], "after a field");
    assert_eq!(lines("#[cfg(not(test))]\nfn a() {\n\"一\"\n}\n#[derive(Debug)]\nstruct B;\nfn b() { \"二\" }"), [3, 7], "what is not for the tests alone");
    assert_eq!(lines("#[test]\nfn a() {\nassert_eq!(b(), \"一\");\n}\nfn b() { \"二\" }\n#[test]\n#[ignore]\nfn c() { \"三\" }\n\"四\""), [5, 9], "a test needs no cfg");
    assert_eq!(lines("#[cfg(all(test, windows))]\nmod a {\n\"一\"\n}\n\"二\";\n#[cfg(all(windows, test))]\nfn b() { \"三\" }\n#[cfg(any(test, windows))]\nfn c() { \"四\" }\n#[cfg(all(windows, not(test)))]\nfn d() { \"五\" }"), [5, 9, 11], "tests on one system");
    assert_eq!(lines("#![cfg(test)]\nconst A: &str = \"一\";"), [0; 0], "a file for the tests");
    assert_eq!(lines("mod a {\n#![allow(dead_code)]\n#![cfg(all(test, windows))]\n\"一\"\n}\n\"二\";\nmod b {\n#![cfg(windows)]\n\"三\"\n}"), [6, 9], "a module that says so itself");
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
    assert_eq!(lines("tr!(\"保存\", (\"\"));\ntr!((\"保存\"), {\" \"});\ntr!((\"\"), \"Save\");\ntr!(name, \"\");\ntr!((\"一\"), (\"one\"))"), [1, 2, 3, 4], "nothing, in brackets");
    assert_eq!(lines("tr!(\"吉\", \"\u{20bb7}\");\ntr!(\"吉\", \"\\u{20bb7}\");\na(\"\u{20bb7}\");\na(\"\u{f900}\")"), [1, 2, 3, 4], "rare Han");
    assert_eq!(lines("tr!(a::<u8, u8>(), \"one\");\ntr!(\"一\", concat!(\"\"));\ntrf!(\"一{}\", \"one{}\", f(concat!('一')));\nText::new(\"一\", \"one\", \"二\")"), [1, 2, 3, 4], "not written plainly");
    assert_eq!(lines("tr!(\"保存\".to_owned(), \"\".to_owned());\ntr!(String::from(\"保存\"), String::from(\" \"));\ntr!(\"保存\".to_owned(), \"Save\".to_owned())"), [1, 2], "nothing, as another type");
    assert_eq!(lines("trf!(zh: (\"保存\"), en: (\"{}\", \"\"));\ntrf!(zh: (\"{}\", ' '), en: (\"Save\"));\ntrf!(zh: (\"{}\", \"保存\"), en: (\"{}\", \"Save\"));\ntrf!(zh: (\"第{}\", n), en: (\"{}\", n));\ntrf!(\"第{n}\", \"{n}\")"), [1, 2], "nothing, as a value");
    assert_eq!(lines("trf!(\"保存{}\", \"{}\", \"\");\ntrf!(\"保存{}\", \"{}\", \"FinalTools\");\nText::new(\"空对象\", \"{}\");\ntr!(\"空对象\", \"{name}\");\ntrf!(\"保存\", \"{}\", ' ')"), [1, 5], "nothing, as a value of both");
    assert_eq!(lines("trf!(\"保存{0}\", \"{0}\", \"\");\ntrf!(\"保存{0}{0}\", \"{0} {0}\", ' ');\ntrf!(\"保存{a}\", \"{a}\", a = \"\");\ntrf!(zh: (\"保存\"), en: (\"{1}{0}\", \"\", \" \"));\ntrf!(\"保存{1}\", \"{1}{0}\", \"\", \"FinalTools\");\ntrf!(\"保存{0}\", \"{0}\", n);\ntrf!(\"保存{{}}\", \"{{}}\")"), [1, 2, 3, 4], "in a place with a number or a name");
    assert_eq!(lines("trf!(\"保存{0}\", \"{0:.0}\", \"Save\");\ntrf!(\"保存{}\", \"{:.1}\", \" Save\");\ntrf!(zh: (\"保存\"), en: (\"{:.*}\", 0, \"Save\"));\ntrf!(zh: (\"保存\"), en: (\"{a:.1$}\", 4, 0, a = \"Save\"));\ntrf!(zh: (\"保存\"), en: (\"{:.n$}\", \"Save\", n = 0));\ntrf!(zh: (\"保存\"), en: (\"{:>4}\", \"\"))"), [1, 2, 3, 4, 5, 6], "a value that is cut to nothing");
    assert_eq!(lines("trf!(\"保存{0}\", \"{0:.4}\", \"Save\");\ntrf!(zh: (\"保存\"), en: (\"{:.*}\", 4, \"Save\"));\ntrf!(zh: (\"保存\"), en: (\"{:.n$}\", \"Save\", n = 1));\ntrf!(zh: (\"保存\"), en: (\"{:.*}\", n, \"Save\"));\ntrf!(\"大小 {:.1} {}\", \"Size {:.1} {}\", n, \"MB\");\ntrf!(\"保存{}\", \"{:.>9}\", \"Save\");\ntrf!(\"保存{}\", \"{:->4}\", \"\");\ntrf!(\"保存{}\", \"{:?}\", \"\")"), [0; 0], "a value that is not");
    assert_eq!(lines("tr!(\"保存\".to_string(), format!(\"\"));\ntrf!(\"保存{}\", \"{}\", format!(\"\"));\nlet a = format!(\"{b}\");\ntrf!(\"保存{a}\", \"Save {a}\")"), [1, 2], "trf! is what formats a text");
    assert_eq!(lines("tr!(\"保存\".to_string(), String::new());\ntr!(String::new(), \"Save\".to_string());\ntr!(\"保存\".into(), Default::default());\ntrf!(\"保存{}\", \"{}\", String::new());\ntr!(name, String::new());\ntr!(\"保存\".into(), a.new())"), [1, 2, 3, 4, 0], "nothing, without a literal");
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
