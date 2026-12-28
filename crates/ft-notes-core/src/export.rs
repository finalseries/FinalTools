//! A note as a Markdown file (REQ-1137), and names for the files.

use crate::fragment::list_mark;
use crate::note::{Body, Line, Mark, Picture, Style};

/// The most characters of a note's or a folder's name that go into a file name.
const NAME_CHARS: usize = 80;

pub struct Markdown {
    pub text: String,
    /// The pictures the text refers to, each once, with its file name in the pictures' folder.
    pub pictures: Vec<(Picture, String)>,
}

/// The note, one line for each of its lines. `folder` is where its pictures go, beside the file.
///
/// Characters that Markdown would read as something else are written with a `\` before them, so that a reader shows
/// what the note shows, and takes no HTML from it (SAFE-1106).
pub fn markdown(lines: &[Line], folder: &str) -> Markdown {
    let mut out = Markdown {
        text: String::new(),
        pictures: Vec::new(),
    };
    let mut before = Block::Gap;
    let folder = link_path(folder);
    for line in lines {
        let (block, text) = match &line.body {
            Body::Picture(picture) => (
                Block::Picture,
                format!("![](<{folder}/{}>)", out.name(picture)),
            ),
            Body::Words(w) if w.mark == Mark::BODY && w.text.trim().is_empty() => {
                (Block::Gap, String::new())
            }
            Body::Words(w) => match w.mark.style {
                Style::Heading => (Block::Heading, format!("# {}", escape(&w.text))),
                Style::Item | Style::Todo => (
                    Block::List,
                    format!("{}{}", list_mark(w.mark), escape(&w.text)),
                ),
                Style::Body => (Block::Body, escape(&w.text)),
            },
        };
        let text = text.trim_end();
        match (before, block) {
            // Right under a paragraph, an empty item would be the line that makes it a heading.
            (Block::Body | Block::Picture, Block::List) if text == "-" => out.text.push('\n'),
            // Two spaces: the next line of the same paragraph begins on a line of its own.
            (Block::Body, Block::Body) => out.text.insert_str(out.text.len() - 1, "  "),
            // Without an empty line these would be read as one paragraph, or as a part of the list.
            (Block::List | Block::Picture, Block::Body)
            | (Block::Body | Block::List | Block::Picture, Block::Picture) => {
                out.text.push('\n');
            }
            _ => {}
        }
        out.text.push_str(text);
        out.text.push('\n');
        before = block;
    }
    out
}

#[derive(Clone, Copy)]
enum Block {
    Gap,
    Heading,
    List,
    Body,
    Picture,
}

impl Markdown {
    fn name(&mut self, picture: &Picture) -> String {
        if let Some((_, name)) = self
            .pictures
            .iter()
            .find(|(p, _)| p.sha256 == picture.sha256)
        {
            return name.clone();
        }
        let name = format!("{}.{}", self.pictures.len() + 1, picture.format.extension());
        self.pictures.push((*picture, name.clone()));
        name
    }
}

/// One line of text so that Markdown shows it as it is. What Markdown would show anyway stays readable: `a_b`, `3 * 4`
/// and `C:\folder` are left alone.
fn escape(text: &str) -> String {
    // Four spaces or a tab at the beginning would make the line code, and fewer are not shown.
    let text = text.trim();
    let mut out = String::with_capacity(text.len());
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let mut before = ' ';
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let next = chars.peek().map_or(' ', |(_, c)| *c);
        let special = match c {
            '`' | '[' | '<' => true,
            '\\' => next.is_ascii_punctuation() || chars.peek().is_none(),
            '*' => at == 0 || !(before.is_whitespace() && next.is_whitespace()),
            '_' => at == 0 || !(before.is_alphanumeric() && next.is_alphanumeric()),
            '~' => at == 0 || before == '~' || next == '~',
            '&' => is_entity(&text[at + 1..]),
            // What makes a heading, a list, a quotation, a rule or a table at the beginning of a line. A heading may end
            // with `#` too.
            '#' => at == 0 || (before.is_whitespace() && text[at..].bytes().all(|b| b == b'#')),
            '-' | '=' | '>' | '|' | ':' => at == 0,
            '+' => at == 0 && next.is_whitespace(),
            '.' | ')' => at == digits && digits > 0 && next.is_whitespace(),
            _ => false,
        };
        if special {
            out.push('\\');
        }
        out.push(c);
        before = c;
    }
    out
}

/// Whether what follows an `&` makes it a character reference, such as `amp;`.
fn is_entity(rest: &str) -> bool {
    let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '#');
    end.is_some_and(|end| end > 0 && rest[end..].starts_with(';'))
}

/// A folder's name inside `<` and `>` in a link: only what a link reads as something else is encoded.
fn link_path(folder: &str) -> String {
    folder
        .replace('%', "%25")
        .replace('#', "%23")
        .replace('&', "%26")
}

/// A name that Windows takes for a file or a folder, without its extension; `fallback` when nothing is left of it.
pub fn file_name(name: &str, fallback: &str) -> String {
    let allowed = |c: char| {
        if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
            ' '
        } else {
            c
        }
    };
    let name: String = name.chars().map(allowed).take(NAME_CHARS).collect();
    let name = name.trim_matches(|c: char| c.is_whitespace() || c == '.');
    if name.is_empty() {
        return fallback.to_owned();
    }
    // Windows keeps these names for devices, with any extension.
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end()
        .to_uppercase();
    let number = |device: &str| {
        let rest = stem.strip_prefix(device)?;
        matches!(
            rest,
            "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
        )
        .then_some(())
    };
    let device = matches!(&*stem, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || number("COM").or(number("LPT")).is_some();
    if device {
        format!("_{name}")
    } else {
        name.to_owned()
    }
}

/// `name`, or `name (2)` and so on: the first one that is not taken (REQ-1137: no file is replaced).
pub fn free_name(name: &str, mut taken: impl FnMut(&str) -> bool) -> String {
    free_name_from(name, 1, |_, n| taken(n))
}

/// Like [`free_name`], starting at the first candidate not already known to be taken.
/// Number 1 is the name itself, and each later number is its suffix.
pub fn free_name_from(name: &str, first: u64, mut taken: impl FnMut(u64, &str) -> bool) -> String {
    if first <= 1 && !taken(1, name) {
        return name.to_owned();
    }
    (first.max(2)..)
        .find_map(|number| {
            let candidate = format!("{name} ({number})");
            (!taken(number, &candidate)).then_some(candidate)
        })
        .expect("the numbers do not run out")
}
