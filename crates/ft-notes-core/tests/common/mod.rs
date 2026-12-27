//! Notes written as text, for the tests: one entry for each line, `# ` a heading, `- ` an item, `[ ] ` and `[x] ` a
//! to-do, `<7>` picture 7, and anything else body text. `|` is the caret, and `^` where a selection began.
#![allow(dead_code)]

use ft_notes_core::edit::{Editor, NewId, Pos, Selection};
use ft_notes_core::note::{Body, Digest, Format, Line, LineId, Mark, Picture, Style};

pub fn picture(n: u8) -> Picture {
    Picture {
        sha256: Digest([n; 32]),
        format: Format::Png,
        width: 40,
        height: 30,
    }
}

pub fn ids(first: u64) -> impl FnMut() -> [u8; 16] {
    let mut next = first;
    move || {
        next += 1;
        u128::from(next).to_be_bytes()
    }
}

pub fn line(id: LineId, entry: &str) -> Line {
    let number = entry
        .strip_prefix('<')
        .and_then(|e| e.strip_suffix('>')?.parse().ok());
    if let Some(n) = number {
        return Line {
            id,
            body: Body::Picture(picture(n)),
            rival: None,
        };
    }
    let todo = |done| Mark {
        style: Style::Todo,
        done,
    };
    let marks = [
        ("# ", Mark::new(Style::Heading)),
        ("- ", Mark::new(Style::Item)),
        ("[ ] ", todo(false)),
        ("[x] ", todo(true)),
    ];
    let marked = marks
        .into_iter()
        .find_map(|(start, mark)| Some((mark, entry.strip_prefix(start)?)));
    let (mark, text) = marked.unwrap_or((Mark::BODY, entry));
    Line::new(id, mark, text)
}

pub fn lines(entries: &[&str]) -> Vec<Line> {
    let mut new = ids(0);
    entries.iter().map(|e| line(LineId(new()), e)).collect()
}

/// The editor of a note with its caret. In a picture's entry the caret stands before or after it: `|<7>`, `<7>|`.
pub fn editor(entries: &[&str]) -> Editor {
    let mut places = [None, None];
    let mut plain = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let mut text = (*entry).to_owned();
        for (place, mark) in places.iter_mut().zip(['|', '^']) {
            if let Some(at) = text.find(mark) {
                text.remove(at);
                // The other mark, when it stands before this one, is taken out later.
                let before = text[..at].contains('^');
                *place = Some((i, at - usize::from(before)));
            }
        }
        plain.push(text);
    }
    let lines = lines(&plain.iter().map(String::as_str).collect::<Vec<_>>());
    let pos = |(i, at): (usize, usize)| {
        let start = plain[i].len() - lines[i].words().map_or(plain[i].len(), |w| w.text.len());
        Pos::new(
            i,
            if lines[i].picture().is_some() {
                usize::from(at > 0)
            } else {
                at - start
            },
        )
    };
    let caret = pos(places[0].expect("a caret"));
    let selection = Selection::new(places[1].map_or(caret, pos), caret);
    let new_id: NewId = Box::new(ids(1000));
    let mut editor = Editor::open(lines, new_id);
    editor.select(selection);
    editor
}

/// The note as entries, with the caret.
pub fn show(e: &Editor) -> Vec<String> {
    let Selection { anchor, caret } = e.selection();
    let line = |(i, line): (usize, &Line)| {
        let (start, mut text) = match &line.body {
            Body::Picture(p) => ("", format!("<{}>", p.sha256.0[0])),
            Body::Words(w) => (
                match (w.mark.style, w.mark.done) {
                    (Style::Body, _) => "",
                    (Style::Heading, _) => "# ",
                    (Style::Item, _) => "- ",
                    (Style::Todo, false) => "[ ] ",
                    (Style::Todo, true) => "[x] ",
                },
                w.text.clone(),
            ),
        };
        let mut put = |pos: Pos, mark: char| {
            if pos.line == i {
                let at = if line.picture().is_some() && pos.at == 1 {
                    text.len()
                } else {
                    pos.at
                };
                text.insert(at, mark);
            }
        };
        let mut marks = vec![(caret, '|')];
        if anchor != caret {
            marks.push((anchor, '^'));
        }
        marks.sort_by_key(|(pos, _)| std::cmp::Reverse(*pos));
        for (pos, mark) in marks {
            put(pos, mark);
        }
        format!("{start}{text}")
    };
    e.lines().iter().enumerate().map(line).collect()
}

/// The number of each line's id: its place in the note it was opened with, or above 1000 for a new line.
pub fn numbers(e: &Editor) -> Vec<u128> {
    e.lines()
        .iter()
        .map(|l| u128::from_be_bytes(l.id.0))
        .collect()
}
