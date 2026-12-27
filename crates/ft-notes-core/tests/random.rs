//! Many random edits, each compared with what it must do to the text, and all of them undone and done again.

mod common;

use std::collections::HashSet;

use common::{ids, line, picture};
use ft_notes_core::edit::{Editor, Pos, Selection};
use ft_notes_core::file::{read_note, write_note};
use ft_notes_core::fragment::Fragment;
use ft_notes_core::note::{Body, Head, Line, LineId, NoteId, Style};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<'a, T: ?Sized>(&mut self, all: &[&'a T]) -> &'a T {
        all[self.below(all.len())]
    }
}

const ENTRIES: &[&str] = &[
    "",
    "",
    "买牛奶",
    "a😀b",
    "# 标题",
    "- 项目",
    "- ",
    "[ ] 待办",
    "[x] 做完",
    "[ ] ",
    "<6>",
    "<7>",
];
const TEXTS: &[&str] = &[
    "x",
    "牛奶",
    " ",
    "- ",
    "#",
    "[] ",
    "a\nb",
    "\n",
    "一\r\n二\n",
];

/// The characters of some lines, a picture as one character, without the breaks between the lines.
fn content(lines: &[Line], from: Pos, to: Pos) -> String {
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate().take(to.line + 1).skip(from.line) {
        let start = if i == from.line { from.at } else { 0 };
        let end = if i == to.line { to.at } else { line.end() };
        match &line.body {
            Body::Words(w) => out.push_str(&w.text[start..end]),
            Body::Picture(p) if start < end => {
                out.push(char::from_u32(0xE000 + u32::from(p.sha256.0[0])).unwrap())
            }
            Body::Picture(_) => {}
        }
    }
    out
}

fn end(lines: &[Line]) -> Pos {
    Pos::new(lines.len() - 1, lines[lines.len() - 1].end())
}

fn sound(e: &Editor) {
    let lines = e.lines();
    assert!(!lines.is_empty());
    assert_eq!(
        lines.iter().map(|l| l.id).collect::<HashSet<_>>().len(),
        lines.len(),
        "every id once"
    );
    let text: usize = lines
        .iter()
        .filter_map(Line::words)
        .map(|w| w.text.len())
        .sum();
    assert_eq!(e.size(), text + lines.len() - 1);
    for words in lines.iter().filter_map(Line::words) {
        assert!(!words.text.contains(['\r', '\n']));
        assert!(!words.mark.done || words.mark.style == Style::Todo);
    }
    let selection = e.selection();
    for pos in [selection.anchor, selection.caret] {
        let line = &lines[pos.line];
        assert!(
            pos.at <= line.end() && line.words().is_none_or(|w| w.text.is_char_boundary(pos.at))
        );
    }
}

/// One random edit, checked against the text before it.
fn edit(e: &mut Editor, rng: &mut Rng, kept: &mut Fragment) {
    let old = e.lines().to_vec();
    let (from, to) = e.selection().ends();
    let around = (
        content(&old, Pos::default(), from),
        content(&old, to, end(&old)),
    );
    let selected = from != to;
    let with = |middle: &str| format!("{}{middle}{}", around.0, around.1);
    let whole = |lines: &[Line]| content(lines, Pos::default(), end(lines));
    let kind = rng.below(12);
    let expected = match kind {
        0 | 1 => {
            let text = rng.pick(TEXTS);
            e.type_text(text).unwrap();
            let plain = with(&text.replace(['\r', '\n'], ""));
            // A mark that made the line a list is gone from the text.
            let made = whole(e.lines()) != plain && text.ends_with(' ');
            if made {
                assert!(e.undo());
                assert_eq!(whole(e.lines()), plain);
                assert!(e.redo());
                whole(e.lines())
            } else {
                plain
            }
        }
        2 => {
            e.enter().unwrap();
            with("")
        }
        3 => {
            let start = e.lines()[from.line]
                .words()
                .and_then(|w| w.text[..from.at].chars().next_back());
            e.backspace(
                from.at
                    - if selected {
                        0
                    } else {
                        start.map_or(0, char::len_utf8)
                    },
            );
            let mut before = around.0.clone();
            if !selected && from.at > 0 {
                before.pop();
            }
            before + &around.1
        }
        4 => {
            let after = old[to.line]
                .words()
                .and_then(|w| w.text[to.at..].chars().next());
            e.delete_forward(to.at + after.map_or(0, char::len_utf8));
            let skip = usize::from(!selected && to.at < old[to.line].end());
            around.0.clone() + &around.1.chars().skip(skip).collect::<String>()
        }
        5 => {
            *kept = e.copy();
            e.delete_selection();
            with("")
        }
        6 => {
            let part = std::mem::take(kept);
            let mut other = Editor::blank(Box::new(ids(0)));
            other.paste(part).unwrap();
            other.select_all();
            let middle = whole(other.lines());
            let part = other.copy();
            let nothing = part.is_empty();
            e.paste(part).unwrap();
            if nothing {
                whole(&old)
            } else {
                with(&middle)
            }
        }
        7 => {
            let spot = e.spot();
            e.insert_pictures(spot, vec![picture(9)]).unwrap();
            let at = Pos::new(e.selection().ends().0.line, 0);
            assert_eq!(e.lines()[at.line].picture(), Some(&picture(9)));
            let mut rest = e.lines().to_vec();
            rest.remove(at.line);
            assert!(rest == old, "nothing else changed");
            return;
        }
        8 => {
            e.switch_style([Style::Body, Style::Heading, Style::Item, Style::Todo][rng.below(4)]);
            whole(&old)
        }
        9 => {
            e.tick_selected();
            whole(&old)
        }
        up => {
            if up == 10 {
                e.move_up()
            } else {
                e.move_down()
            }
            let same = |lines: &[Line]| lines.iter().map(|l| l.id).collect::<HashSet<_>>();
            assert_eq!(same(&old), same(e.lines()));
            return;
        }
    };
    assert_eq!(whole(e.lines()), expected, "edit {kind}");
}

fn wander(e: &mut Editor, rng: &mut Rng) {
    let mut place = || Pos::new(rng.below(e.lines().len()), rng.below(12));
    let (a, b) = (place(), place());
    match rng.below(4) {
        0 => e.select(Selection::at(a)),
        1 => e.select(Selection::new(a, b)),
        _ => {}
    }
}

#[test]
fn random_edits_do_what_they_say_and_can_all_be_undone() {
    // Four threads, a quarter of the seeds each. A panic in one fails the test.
    std::thread::scope(|scope| {
        for part in 1..=4 {
            scope.spawn(move || random_edits((part..=3_000).step_by(4)));
        }
    });
}

fn random_edits(seeds: impl Iterator<Item = u64>) {
    for seed in seeds {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut new = ids(0);
        let lines: Vec<Line> = (0..1 + rng.below(5))
            .map(|_| line(LineId(new()), rng.pick(ENTRIES)))
            .collect();
        let mut e = Editor::open(lines.clone(), Box::new(ids(1000)));
        let mut kept = Fragment::default();
        for _ in 0..40 {
            wander(&mut e, &mut rng);
            sound(&e);
            edit(&mut e, &mut rng, &mut kept);
            sound(&e);
            // A few steps back and on again in between.
            if rng.below(8) == 0 {
                let now = e.lines().to_vec();
                let steps = (0..rng.below(4)).filter(|_| e.undo()).count();
                sound(&e);
                assert_eq!((0..steps).filter(|_| e.redo()).count(), steps);
                assert!(e.lines() == now);
            }
        }
        let last = e.lines().to_vec();
        while e.undo() {
            sound(&e);
        }
        assert!(e.lines() == lines, "seed {seed}: back to the beginning");
        while e.redo() {}
        assert!(e.lines() == last, "seed {seed}: and to the end again");

        let head = Head {
            id: NoteId(new()),
            folder: None,
            pinned: seed % 2 == 0,
            created: seed,
            modified: seed,
            trashed: None,
            with_folder: false,
        };
        assert!(
            read_note(&write_note(&head, &last)) == Ok((head, last)),
            "seed {seed}: kept in a file"
        );
    }
}
