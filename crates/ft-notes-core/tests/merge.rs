//! Notes and folders that were changed on two computers (REQ-1154 to REQ-1157), by cases and by many random edits.

mod common;

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};

use common::{ids, line, lines, picture, show};
use ft_notes_core::edit::{Editor, Pos, Selection};
use ft_notes_core::file::{read_folders, read_note, write_folders, write_note};
use ft_notes_core::library::{Folder, FolderError, Library, Place};
use ft_notes_core::merge::{merge_folders, merge_note, outlives, Version};
use ft_notes_core::note::{Body, FolderId, Head, Line, LineId, Mark, NoteId, Style};

fn head() -> Head {
    Head {
        id: NoteId([1; 16]),
        folder: None,
        pinned: false,
        created: 1,
        modified: 1,
        trashed: None,
        with_folder: false,
    }
}

fn merged(base: &[Line], local: &[Line], site: &[Line]) -> Vec<Line> {
    let h = head();
    // As new ids are: never one that was there before, also when merging what came out of merging.
    static NEXT: AtomicU64 = AtomicU64::new(1 << 40);
    let mut new = || u128::from(NEXT.fetch_add(1, Ordering::Relaxed)).to_be_bytes();
    let of = |lines| Version::new(&h, lines);
    let out = merge_note(Some(of(base)), of(local), of(site), &[], &mut new).1;
    let every: HashSet<LineId> = out.iter().map(|l| l.id).collect();
    assert_eq!(every.len(), out.len(), "every id once");
    out
}

/// The lines as entries, with `!` before a line that has a rival.
fn shown(lines: &[Line]) -> Vec<String> {
    let shown = show(&Editor::open(lines.to_vec(), Box::new(ids(9000))));
    let carries = |line: &Line| {
        let same = |l: &&Line| l.rival.is_some() && l.rival == line.rival;
        lines.iter().filter(same).count() > 1
    };
    let mut out: Vec<String> = shown
        .into_iter()
        .zip(lines)
        .map(|(text, line)| format!("{}{text}", if carries(line) { "!" } else { "" }))
        .collect();
    out[0] = out[0].replace('|', "");
    out
}

fn note(entries: &[(u128, &str)]) -> Vec<Line> {
    let made = entries
        .iter()
        .map(|(n, e)| line(LineId(n.to_be_bytes()), e));
    made.collect()
}

fn case(base: &[(u128, &str)], local: &[(u128, &str)], site: &[(u128, &str)]) -> Vec<String> {
    shown(&merged(&note(base), &note(local), &note(site)))
}

#[test]
fn k_1120_a_tick_new_words_and_a_line_each() {
    let base = [(1, "[ ] 牛奶"), (2, "[ ] 鸡蛋")];
    let first = [(1, "[x] 牛奶"), (2, "[ ] 鸡蛋"), (10, "[ ] 面包")];
    let second = [(1, "[ ] 牛奶两盒"), (2, "[ ] 鸡蛋"), (20, "[ ] 茶")];
    let both = ["[x] 牛奶两盒", "[ ] 鸡蛋", "[ ] 面包", "[ ] 茶"];
    assert_eq!(case(&base, &second, &first), both);
    assert_eq!(
        case(&base, &first, &second),
        ["[x] 牛奶两盒", "[ ] 鸡蛋", "[ ] 茶", "[ ] 面包"],
        "what the site had first comes first"
    );
}

#[test]
fn req_1154_what_each_side_did_to_the_lines() {
    let base = [(1, "a"), (2, "b"), (3, "c"), (4, "d")];
    // Moved on one side, changed on the other.
    assert_eq!(
        case(
            &base,
            &[(3, "c"), (1, "a"), (2, "b"), (4, "d")],
            &[(1, "a"), (2, "b"), (3, "# cc"), (4, "d")]
        ),
        ["# cc", "a", "b", "d"]
    );
    // Deleted on one side: gone when the other left it, there when the other changed it.
    let without = [(1, "a"), (4, "d")];
    let changed = [(1, "a"), (2, "b"), (3, "[x] c"), (4, "d")];
    assert_eq!(case(&base, &without, &changed), ["a", "[x] c", "d"]);
    assert_eq!(case(&base, &changed, &without), ["a", "[x] c", "d"]);
    // Moving a line is no change of it.
    let turned = [(1, "a"), (3, "c"), (2, "b"), (4, "d")];
    assert_eq!(case(&base, &without, &turned), ["a", "d"]);
    // Moved to two places, and made two kinds of line: the site's.
    assert_eq!(
        case(
            &base,
            &[(4, "- d"), (1, "a"), (2, "b"), (3, "c")],
            &[(1, "a"), (4, "# d"), (2, "b"), (3, "c")]
        ),
        ["a", "# d", "b", "c"]
    );
    // Several lines at one place, and at the very beginning.
    assert_eq!(
        case(
            &[(1, "a"), (2, "b")],
            &[(10, "l0"), (1, "a"), (11, "l1"), (12, "l2"), (2, "b")],
            &[(20, "s0"), (1, "a"), (21, "s1"), (22, "s2"), (2, "b")]
        ),
        ["s0", "l0", "a", "s1", "s2", "l1", "l2", "b"]
    );
    // A tick goes when the other side made the line something that has none.
    assert_eq!(
        case(&[(1, "[ ] a")], &[(1, "[x] a")], &[(1, "- a")]),
        ["- a"]
    );
    // Two lines next to each other, each kept by one side: as they stood, but not when the site moved the first one.
    let base = [(1, "a"), (2, "b"), (3, "c"), (4, "d"), (5, "e")];
    let local = [(1, "a"), (3, "cc"), (4, "d"), (5, "e")];
    assert_eq!(
        case(&base, &local, &[(1, "a"), (2, "bb"), (4, "d"), (5, "e")]),
        ["a", "bb", "cc", "d", "e"]
    );
    assert_eq!(
        case(&base, &local, &[(1, "a"), (4, "d"), (5, "e"), (2, "bb")]),
        ["a", "cc", "d", "e", "bb"]
    );
    // Nor before what stands above it here, when that went along with a line the site moved.
    let base = [(1, "a"), (2, "b"), (3, "c"), (4, "d"), (5, "e"), (6, "f")];
    let local = [(1, "a"), (3, "c"), (10, "x"), (4, "dd"), (5, "e"), (6, "f")];
    let site = [(1, "a"), (2, "bb"), (5, "e"), (6, "f"), (3, "c")];
    assert_eq!(
        case(&base, &local, &site),
        ["a", "bb", "e", "f", "c", "x", "dd"]
    );
    // A line that goes does not make the one it stood by a moved one.
    assert_eq!(
        case(
            &[(1, "a"), (2, "b"), (3, "c"), (4, "d")],
            &[(3, "c"), (10, "l"), (1, "a"), (2, "b"), (4, "d")],
            &[(3, "c"), (20, "s"), (4, "d")]
        ),
        ["c", "s", "l", "d"]
    );
    // The same two lines are the other way round on both sides, by moving one of them here and the other one there.
    assert_eq!(
        case(
            &[(1, "a"), (2, "b"), (3, "c")],
            &[(2, "b"), (10, "l"), (1, "a"), (3, "c")],
            &[(2, "b"), (20, "s"), (3, "c"), (1, "a")]
        ),
        ["b", "s", "l", "c", "a"]
    );
    // One that was moved here does not pass what the site has added behind it.
    assert_eq!(
        case(
            &[(1, "p"), (2, "a"), (3, "b"), (4, "y"), (5, "c")],
            &[(1, "p"), (4, "y"), (10, "l"), (2, "a"), (3, "b"), (5, "c")],
            &[(2, "a"), (3, "b"), (1, "p"), (4, "y"), (20, "s"), (5, "c")]
        ),
        ["a", "b", "p", "y", "s", "l", "c"]
    );
    // One line moved to two places, whichever other line could be the moved one: the site's.
    let base = [(1, "a"), (2, "b"), (3, "c"), (4, "d")];
    let first = [(3, "c"), (1, "a"), (2, "b"), (4, "d")];
    let last = [(1, "a"), (2, "b"), (4, "d"), (3, "c")];
    assert_eq!(case(&base, &first, &last), ["a", "b", "d", "c"]);
    assert_eq!(case(&base, &last, &first), ["c", "a", "b", "d"]);
    // Also when both moved it the same way, but not as far.
    let near = [(1, "a"), (3, "c"), (2, "b"), (4, "d")];
    assert_eq!(case(&base, &first, &near), ["a", "c", "b", "d"]);
    assert_eq!(case(&base, &near, &first), ["c", "a", "b", "d"]);
    // What both turned the same way is no reason to lose what only one of them turned.
    let base_5 = [(1, "a"), (2, "b"), (3, "c"), (4, "d"), (5, "e")];
    let more = [(4, "d"), (5, "e"), (1, "a"), (3, "c"), (2, "b")];
    let less = [(4, "d"), (5, "e"), (1, "a"), (2, "b"), (3, "c")];
    assert_eq!(case(&base_5, &more, &less), ["d", "e", "a", "c", "b"]);
    assert_eq!(case(&base_5, &less, &more), ["d", "e", "a", "c", "b"]);
    let base_4 = [(1, "a"), (2, "b"), (3, "c"), (4, "d")];
    let more = [(4, "d"), (2, "b"), (1, "a"), (3, "c")];
    let less = [(2, "b"), (1, "a"), (3, "c"), (4, "d")];
    assert_eq!(case(&base_4, &more, &less), ["d", "b", "a", "c"]);
    assert_eq!(case(&base_4, &less, &more), ["d", "b", "a", "c"]);
    // Two lines, each moved to the front on one side: both are.
    let other = [(4, "d"), (1, "a"), (2, "b"), (3, "c")];
    assert_eq!(case(&base, &first, &other), ["d", "c", "a", "b"]);
    // Two that were moved but not to one place: what the site has added after the first one stays between them.
    let base_5 = [(1, "a"), (2, "b"), (3, "c"), (4, "d"), (5, "e")];
    let more = [(1, "a"), (9, "x"), (2, "b"), (3, "c"), (4, "d"), (5, "e")];
    let less = [(3, "c"), (4, "d"), (1, "a"), (5, "e"), (2, "b")];
    assert_eq!(case(&base_5, &less, &more), ["c", "d", "a", "x", "e", "b"]);
    assert_eq!(case(&base_5, &more, &less), ["c", "d", "a", "x", "e", "b"]);
    // Added at two places of which the second was moved before the first: both keep their order, as they can.
    let base_4 = [(1, "a"), (2, "b"), (3, "c"), (4, "d")];
    let more = [(1, "a"), (8, "x"), (2, "b"), (3, "c"), (9, "y"), (4, "d")];
    let less = [(3, "c"), (1, "a"), (4, "d"), (2, "b")];
    assert_eq!(case(&base_4, &less, &more), ["c", "a", "x", "y", "d", "b"]);
    assert_eq!(case(&base_4, &more, &less), ["c", "a", "x", "y", "d", "b"]);
    // Two that were moved together take along what the site has added between them.
    assert_eq!(
        case(
            &[(1, "a"), (2, "b"), (3, "c"), (4, "y"), (5, "z"), (6, "d")],
            &[
                (4, "y"),
                (10, "l"),
                (5, "z"),
                (1, "a"),
                (2, "b"),
                (3, "c"),
                (6, "d")
            ],
            &[
                (1, "a"),
                (2, "b"),
                (3, "c"),
                (4, "y"),
                (20, "s"),
                (5, "z"),
                (6, "d")
            ]
        ),
        ["y", "s", "l", "z", "a", "b", "c", "d"]
    );
    // Nor does what was added here before it.
    assert_eq!(
        case(
            &[(1, "p"), (2, "a"), (3, "b"), (4, "y"), (5, "c")],
            &[(1, "p"), (10, "l"), (4, "y"), (2, "a"), (3, "b"), (5, "c")],
            &[(2, "a"), (3, "b"), (1, "p"), (4, "y"), (20, "s"), (5, "c")]
        ),
        ["a", "b", "p", "l", "y", "s", "c"]
    );
    // Nor does one that goes because its text is there already.
    let of = |entries: &[(u128, &str)], marks: usize| {
        let mut lines = note(entries);
        let marked = lines.iter_mut().filter(|l| [1, 2].contains(&l.id.0[15]));
        marked
            .take(marks)
            .for_each(|l| l.rival = Some(LineId([1; 16])));
        lines
    };
    let had = of(&[(1, "甲"), (2, "乙"), (4, "d")], 2);
    let here = of(&[(2, "乙"), (10, "l"), (1, "乙"), (4, "d")], 2);
    let there = of(&[(2, "乙"), (20, "s"), (4, "d")], 0);
    assert_eq!(shown(&merged(&had, &here, &there)), ["乙", "s", "l", "d"]);
    // With a new line before the two.
    assert_eq!(
        case(
            &[(1, "a"), (2, "b"), (3, "c")],
            &[(1, "a"), (10, "x"), (3, "cc")],
            &[(1, "a"), (20, "y"), (2, "bb"), (21, "z")]
        ),
        ["a", "y", "x", "bb", "z", "cc"]
    );
    // Pictures go the same way.
    assert_eq!(
        case(
            &[(1, "a"), (2, "<7>")],
            &[(1, "a")],
            &[(2, "<7>"), (1, "a"), (3, "<8>")]
        ),
        ["a", "<8>"]
    );
    // Each side deleted what the other had left.
    assert_eq!(
        case(&[(1, "a"), (2, "b")], &[(1, "a")], &[(2, "b")]),
        [""],
        "a note has a line"
    );
}

#[test]
fn k_1121_one_line_with_two_new_texts() {
    let base = note(&[(1, "x"), (2, "旧"), (3, "y")]);
    let first = note(&[(1, "x"), (2, "甲版"), (3, "y")]);
    let second = note(&[(1, "x"), (2, "乙版"), (3, "y")]);
    let both = merged(&base, &second, &first);
    assert_eq!(shown(&both), ["x", "!甲版", "!乙版", "y"]);
    assert_eq!(both[1].id, first[1].id, "the site's words stay in the line");

    // One is chosen: the other computer, which did nothing, has it too.
    let mut chosen = both.clone();
    chosen.remove(1);
    chosen[1].rival = None;
    assert_eq!(shown(&merged(&both, &both, &chosen)), ["x", "乙版", "y"]);
    assert_eq!(shown(&merged(&both, &chosen, &both)), ["x", "乙版", "y"]);
    // Something else was changed there.
    let mut other = both.clone();
    other[3] = line(other[3].id, "yy");
    assert_eq!(shown(&merged(&both, &other, &chosen)), ["x", "乙版", "yy"]);
    // The one that was not chosen was changed there: it stays, to be chosen from once more.
    other[1] = Line {
        rival: other[1].rival,
        ..line(other[1].id, "甲版改")
    };
    let kept = shown(&merged(&both, &other, &chosen));
    assert_eq!(kept, ["x", "!甲版改", "!乙版", "yy"]);
    let kept = shown(&merged(&both, &chosen, &other));
    assert_eq!(kept, ["x", "!甲版改", "!乙版", "yy"]);
    // A third text goes with the two.
    let third = Line {
        rival: both[1].rival,
        ..line(both[1].id, "丙版")
    };
    let (mut a, mut b) = (both.clone(), both.clone());
    a[1] = third;
    b[1] = other[1].clone();
    assert_eq!(
        shown(&merged(&both, &a, &b)),
        ["x", "!甲版改", "!丙版", "!乙版", "y"]
    );
    // With no words left on one side there is nothing to choose.
    let empty = note(&[(1, "x"), (2, ""), (3, "y")]);
    assert_eq!(shown(&merged(&base, &empty, &first)), ["x", "甲版", "y"]);
    assert_eq!(shown(&merged(&base, &first, &empty)), ["x", "甲版", "y"]);
}

#[test]
fn k_1132_chosen_differently_on_two_computers() {
    let base = note(&[(1, "x"), (2, "旧"), (3, "y")]);
    let both = merged(
        &base,
        &note(&[(1, "x"), (2, "乙版"), (3, "y")]),
        &note(&[(1, "x"), (2, "甲版"), (3, "y")]),
    );
    let only = |at: usize| {
        let mut one = both.clone();
        one.remove(3 - at);
        one[1].rival = None;
        one
    };
    let (first, second) = (only(1), only(2));
    assert_eq!(shown(&first), ["x", "甲版", "y"]);
    assert_eq!(shown(&second), ["x", "乙版", "y"]);
    let texts = |lines: &[Line]| {
        let mut texts = shown(lines);
        texts.sort();
        texts
    };
    for (local, site) in [(&first, &second), (&second, &first)] {
        let again = merged(&both, local, site);
        assert_eq!(texts(&again), ["!乙版", "!甲版", "x", "y"]);
        assert_eq!((again[0].id, again[3].id), (both[0].id, both[3].id));
    }
    // Both kept on one side, one on the other.
    let mut two = both.clone();
    two.iter_mut().for_each(|l| l.rival = None);
    assert_eq!(
        texts(&merged(&both, &first, &two)),
        ["!乙版", "!甲版", "x", "y"]
    );
    // The one that both kept was changed on both sides as well: all the words are there to choose from.
    let with = |lines: &[Line], text: &str| {
        let mut lines = lines.to_vec();
        let at = lines.iter().position(|l| l.id == both[2].id).unwrap();
        lines[at] = line(both[2].id, text);
        lines
    };
    let (local, site) = (with(&second, "乙版一"), with(&two, "乙版二"));
    let four = ["!乙版一", "!乙版二", "!甲版", "x", "y"];
    assert_eq!(texts(&merged(&both, &local, &site)), four);
    assert_eq!(texts(&merged(&both, &site, &local)), four);
    // The one that was chosen got a new rival before the other computer came: all of them are there to choose from.
    let rewritten = |lines: &[Line], text: &str| {
        let mut lines = lines.to_vec();
        lines[1] = line(lines[1].id, text);
        lines
    };
    let later =
        |lines: &[Line]| merged(lines, &rewritten(lines, "丙版"), &rewritten(lines, "丁版"));
    let three = ["!丁版", "!丙版", "!乙版", "x", "y"];
    assert_eq!(texts(&merged(&both, &second, &later(&first))), three);
    assert_eq!(texts(&merged(&both, &later(&first), &second)), three);
    let three = ["!丁版", "!丙版", "!甲版", "x", "y"];
    assert_eq!(texts(&merged(&both, &first, &later(&second))), three);
    assert_eq!(texts(&merged(&both, &later(&second), &first)), three);
    // Both chose the same, and it got a new rival afterwards: that one is still to be chosen from.
    for (local, site) in [(&first, &later(&first)), (&later(&first), &first)] {
        let again = texts(&merged(&both, local, site));
        assert_eq!(again, ["!丁版", "!丙版", "x", "y"]);
    }
    // Each side gave another one of the two the same new text: there is nothing to choose between.
    let same = |at: usize| {
        let mut lines = both.clone();
        let rival = lines[at].rival;
        lines[at] = Line {
            rival,
            ..line(lines[at].id, "丙版")
        };
        lines
    };
    for (local, site) in [(same(1), same(2)), (same(2), same(1))] {
        assert_eq!(shown(&merged(&both, &local, &site)), ["x", "丙版", "y"]);
    }
    // The same when only one side did it, and when the one it was changed to is the other one of the two.
    let mut double = both.clone();
    double[2] = Line {
        rival: both[2].rival,
        ..line(both[2].id, "甲版")
    };
    for (local, site) in [(&both, &double), (&double, &both), (&double, &double)] {
        assert_eq!(shown(&merged(&both, local, site)), ["x", "甲版", "y"]);
    }
    // Of two with one text the site's stays as it is there, wherever they stand here.
    let (mut local, mut site) = (same(2), same(1));
    local.swap(1, 2);
    site[1] = Line {
        rival: site[1].rival,
        ..line(site[1].id, "[x] 丙版")
    };
    assert_eq!(shown(&merged(&both, &local, &site)), ["x", "[x] 丙版", "y"]);
    // Deleting the other one is the choice, whether the mark was taken away or not. New words of that one are to be chosen from.
    let mut deleted = both.clone();
    deleted.remove(2);
    let mut chosen = deleted.clone();
    chosen[1].rival = None;
    for mine in [&deleted, &chosen] {
        for (local, site) in [(mine, &both), (&both, mine)] {
            assert_eq!(texts(&merged(&both, local, site)), texts(&chosen));
        }
        for (local, site) in [(mine, &same(2)), (&same(2), mine)] {
            assert_eq!(
                texts(&merged(&both, local, site)),
                ["!丙版", "!甲版", "x", "y"]
            );
        }
    }
    // One side chose the one that the other made the second one the same as.
    for (local, site) in [(&first, &double), (&double, &first)] {
        assert_eq!(shown(&merged(&both, local, site)), ["x", "甲版", "y"]);
    }
    // One of three is chosen, the other two are changed there: all three are to be chosen from. When one is taken out of that and
    // changed on both sides afterwards, its two texts are no choice between four.
    let mut had = note(&[(1, "甲"), (2, "乙"), (3, "丙")]);
    had.iter_mut()
        .for_each(|l| l.rival = Some(LineId(1u128.to_be_bytes())));
    let mark = had[0].rival;
    let mut there = note(&[(1, "甲"), (2, "乙改"), (3, "丙改")]);
    there.iter_mut().for_each(|l| l.rival = mark);
    let mut one = merged(&had, &note(&[(1, "甲")]), &there);
    assert_eq!(shown(&one), ["!甲", "!乙改", "!丙改"]);
    one[0].rival = None;
    let with = |text: &str| {
        let mut lines = one.clone();
        lines[0] = line(one[0].id, text);
        lines
    };
    let four = merged(&one, &with("甲一"), &with("甲二"));
    assert_eq!(shown(&four), ["!甲二", "!甲一", "!乙改", "!丙改"]);
    assert_eq!(four[0].rival, four[1].rival);
    assert_eq!(four[2].rival, four[3].rival);
    assert_ne!(four[0].rival, four[2].rival);
    // Both were kept, and each got a new rival after that: two choices, whatever the other computer did elsewhere.
    let on = |lines: &[Line], text: &str| {
        let mut lines = lines.to_vec();
        lines[1] = line(lines[1].id, &format!("甲{text}"));
        lines[2] = line(lines[2].id, &format!("乙{text}"));
        lines
    };
    let twice = merged(&two, &on(&two, "一"), &on(&two, "二"));
    assert_eq!(
        shown(&twice),
        ["x", "!甲二", "!甲一", "!乙二", "!乙一", "y"]
    );
    let mut elsewhere = both.clone();
    elsewhere[3] = line(both[3].id, "yy");
    for (local, site) in [(&twice, &elsewhere), (&elsewhere, &twice)] {
        let out = merged(&both, local, site);
        assert_eq!(shown(&out), ["x", "!甲二", "!甲一", "!乙二", "!乙一", "yy"]);
        assert!(out[1].rival == out[2].rival && out[3].rival == out[4].rival);
        assert_ne!(out[1].rival, out[3].rival);
    }
    // The one that was chosen, and ticked, stays when a new text there says the same.
    let mut had = note(&[(1, "[ ] 甲"), (2, "[ ] 乙")]);
    had.iter_mut().for_each(|l| l.rival = mark);
    let mut there = note(&[(1, "[ ] 甲"), (3, "[ ] 丙"), (2, "[ ] 乙")]);
    there.iter_mut().for_each(|l| l.rival = mark);
    let chosen = note(&[(1, "[x] 丙")]);
    assert_eq!(shown(&merged(&had, &chosen, &there)), ["[x] 丙"]);
    assert_eq!(shown(&merged(&had, &there, &chosen)), ["[x] 丙"]);
    // Also when it was changed there too, so that this computer's text goes into a new line.
    let mut both_changed = there.clone();
    both_changed[0] = Line {
        rival: mark,
        ..line(there[0].id, "[ ] 丁")
    };
    let out = shown(&merged(&had, &chosen, &both_changed));
    assert!(out.contains(&"![x] 丙".to_owned()), "{out:?}");
    // Each side chose another one, and made the same of it: the site's stays.
    let one = note(&[(1, "[ ] 丙")]);
    let other = note(&[(2, "[x] 丙")]);
    assert_eq!(shown(&merged(&had, &one, &other)), ["[x] 丙"]);
    assert_eq!(shown(&merged(&had, &other, &one)), ["[ ] 丙"]);
    // Of three, one was deleted on each side, which is no choice yet: the one that is left on both stays.
    let mut had = note(&[(1, "甲"), (2, "乙"), (3, "丙")]);
    had.iter_mut().for_each(|l| l.rival = mark);
    let out = merged(&had, &had[..2], &had[1..]);
    assert_eq!(shown(&out), ["乙"]);
    // Not when nothing would be left.
    let mut had = note(&[(1, "甲"), (2, "乙"), (3, "丙"), (4, "丁")]);
    had.iter_mut().for_each(|l| l.rival = mark);
    assert_eq!(
        texts(&merged(&had, &had[..2], &had[2..])),
        ["!丁", "!丙", "!乙", "!甲"]
    );
    // The same choice twice is a choice.
    assert_eq!(shown(&merged(&both, &first, &first)), ["x", "甲版", "y"]);
    let mut elsewhere = first.clone();
    elsewhere[0] = line(elsewhere[0].id, "xx");
    assert_eq!(
        shown(&merged(&both, &first, &elsewhere)),
        ["xx", "甲版", "y"]
    );
}

#[test]
fn req_1143_without_a_common_version_nothing_is_lost_or_doubled() {
    let h = head();
    let local = note(&[(1, "a"), (2, "本机"), (3, "c")]);
    let site = note(&[(1, "a"), (2, "网站"), (4, "d")]);
    let (_, both) = merge_note(
        None,
        Version::new(&h, &local),
        Version::new(&h, &site),
        &[],
        &mut ids(5000),
    );
    assert_eq!(shown(&both), ["a", "!网站", "!本机", "d", "c"]);
    let (_, same) = merge_note(
        None,
        Version::new(&h, &local),
        Version::new(&h, &local),
        &[],
        &mut ids(5000),
    );
    assert!(same == local);

    // What is only here stands between the lines that both have, as it does here.
    let local = note(&[(1, "a"), (10, "x"), (2, "b"), (11, "y"), (3, "c")]);
    let site = note(&[(1, "a"), (2, "b"), (20, "z"), (3, "c")]);
    let (_, both) = merge_note(
        None,
        Version::new(&h, &local),
        Version::new(&h, &site),
        &[],
        &mut ids(5000),
    );
    assert_eq!(shown(&both), ["a", "x", "b", "z", "y", "c"]);

    // The site has both texts of a line already: this computer's is not added once more, whichever of the two stands first.
    let mut two = note(&[(1, "a"), (2, "甲版"), (5, "乙版")]);
    two[1].rival = Some(two[1].id);
    two[2].rival = Some(two[1].id);
    let mut turned = note(&[(1, "a"), (2, "乙版"), (6, "甲版")]);
    turned[1].rival = Some(turned[1].id);
    turned[2].rival = Some(turned[1].id);
    let every = |local: &[Line], site: &[Line]| {
        let of = |lines| Version::new(&h, lines);
        merge_note(None, of(local), of(site), &[], &mut ids(5000)).1
    };
    for text in ["甲版", "乙版"] {
        let one = note(&[(1, "a"), (2, text)]);
        assert!(every(&one, &two) == two);
        // Nothing tells whether the site's was chosen: both are there to choose from.
        let (mark, both) = (|l: &Line| l.rival, every(&two, &one));
        assert_eq!(both.len(), 3, "{text}");
        assert!(mark(&both[1]).is_some() && mark(&both[1]) == mark(&both[2]));
    }
    assert!(every(&turned, &two) == two);
}

#[test]
fn heads() {
    let folder = |n: u8| Some(FolderId([n; 16]));
    let text = note(&[(1, "a")]);
    let changed = note(&[(1, "b")]);
    let both = |base: &Head, local: (&Head, &[Line]), site: (&Head, &[Line])| {
        let (l, s) = (Version::new(local.0, local.1), Version::new(site.0, site.1));
        merge_note(Some(Version::new(base, &text)), l, s, &[], &mut ids(5000)).0
    };
    let base = Head {
        folder: folder(1),
        ..head()
    };
    // Each side's own change, the later date, and the site's folder when both moved it.
    let local = Head {
        pinned: true,
        modified: 9,
        folder: folder(2),
        ..base
    };
    let site = Head {
        modified: 5,
        folder: folder(3),
        ..base
    };
    let got = both(&base, (&local, &text), (&site, &text));
    assert_eq!((got.pinned, got.modified, got.folder), (true, 9, folder(3)));
    assert_eq!(both(&base, (&local, &text), (&base, &text)), local);

    // REQ-1156, both ways round.
    let gone = Head {
        trashed: Some(7),
        ..base
    };
    let with_folder = Head {
        with_folder: true,
        ..gone
    };
    let elsewhere = Head {
        folder: folder(2),
        ..base
    };
    let pinned = Head {
        pinned: true,
        ..base
    };
    for (deleted, other, lines, stays) in [
        (&gone, &base, &text, false),
        (&gone, &base, &changed, true),
        (&gone, &elsewhere, &text, false),
        (&gone, &pinned, &text, false),
        // REQ-1157: it went with its folder, and the other side had moved it out.
        (&with_folder, &elsewhere, &text, true),
        (&with_folder, &base, &text, false),
        (&with_folder, &base, &changed, true),
    ] {
        for got in [
            both(&base, (deleted, &text), (other, lines)),
            both(&base, (other, lines), (deleted, &text)),
        ] {
            let expected = if stays {
                (None, false)
            } else {
                (Some(7), deleted.with_folder)
            };
            assert_eq!((got.trashed, got.with_folder), expected);
            assert_eq!(got.folder, other.folder);
        }
    }
    // Folder 7 is a part of 1: a note that is said to be in 1 now was not moved out of it.
    let one = [Folder {
        id: FolderId([1; 16]),
        name: "工作".to_owned(),
        also: vec![FolderId([7; 16])],
    }];
    let had = Head {
        folder: folder(7),
        ..base
    };
    let went = Head {
        folder: folder(7),
        ..with_folder
    };
    let v = |head| Version::new(head, &text);
    let merge = |local, site| merge_note(Some(v(&had)), v(local), v(site), &one, &mut ids(5000)).0;
    for got in [merge(&base, &went), merge(&went, &base)] {
        assert_eq!((got.trashed, got.with_folder), (Some(7), true));
    }
    assert_eq!(merge(&elsewhere, &went).trashed, None);
    assert_eq!(
        merge(&elsewhere, &base).folder,
        folder(2),
        "moved on one side only"
    );
    assert_eq!(merge(&base, &elsewhere).folder, folder(2));
    // Both moved it into the folder that was then deleted.
    let went = Head {
        folder: folder(2),
        ..with_folder
    };
    for got in [merge(&elsewhere, &went), merge(&went, &elsewhere)] {
        assert_eq!((got.trashed, got.with_folder), (Some(7), true));
    }
    assert_eq!(merge(&base, &had).folder, folder(1));
    assert_eq!(merge(&had, &base).folder, folder(1));
    // Restored on one side; deleted twice.
    assert_eq!(both(&gone, (&base, &text), (&gone, &text)).trashed, None);
    assert_eq!(both(&gone, (&gone, &text), (&base, &text)).trashed, None);
    let later = Head {
        trashed: Some(8),
        ..base
    };
    assert_eq!(
        both(&base, (&gone, &text), (&later, &text)).trashed,
        Some(8)
    );

    // K-1122: deleted for good on one side.
    let lives = |base: &Head, other: &Head, lines: &[Line]| {
        outlives(Version::new(base, &text), Version::new(other, lines))
    };
    assert!(lives(&base, &base, &changed));
    assert!(lives(&gone, &base, &text), "restored");
    assert!(!lives(&base, &base, &text));
    assert!(!lives(&base, &pinned, &text));
    assert!(!lives(&gone, &gone, &text));
    assert!(!lives(&base, &gone, &changed), "deleted here too");
}

// ---- Folders ----

/// A line that has the mark of a conflict which is over is the same line without it.
#[test]
fn a_mark_alone_is_no_change() {
    let plain = note(&[(1, "甲"), (2, "x")]);
    let mut marked = plain.clone();
    marked[0].rival = Some(LineId([7; 16]));
    let (here, gone) = (
        head(),
        Head {
            trashed: Some(5),
            ..head()
        },
    );
    for (base, other) in [(&plain, &marked), (&marked, &plain)] {
        let (had, now) = (Version::new(&here, base), Version::new(&here, other));
        assert!(!outlives(had, now));
        let deleted = Version::new(&gone, base);
        for (local, site) in [(deleted, now), (now, deleted)] {
            let (head, _) = merge_note(Some(had), local, site, &[], &mut ids(5000));
            assert_eq!(head.trashed, Some(5));
        }
    }
    let changed = note(&[(1, "甲"), (2, "y")]);
    assert!(outlives(
        Version::new(&here, &marked),
        Version::new(&here, &changed)
    ));
    // Merging leaves none behind.
    for (local, site) in [(&plain, &marked), (&marked, &plain), (&marked, &marked)] {
        assert!(merged(&plain, local, site) == plain);
        assert!(merged(&marked, local, site) == plain);
    }
}

fn folder(n: u8, name: &str) -> Folder {
    Folder {
        id: FolderId([n; 16]),
        name: name.to_owned(),
        also: vec![],
    }
}

fn names(folders: &[Folder]) -> Vec<(u8, &str, Vec<u8>)> {
    let also = |f: &Folder| f.also.iter().map(|id| id.0[0]).collect();
    folders
        .iter()
        .map(|f| (f.id.0[0], f.name.as_str(), also(f)))
        .collect()
}

#[test]
fn req_1157_folders() {
    let base = [folder(1, "工作"), folder(2, "家"), folder(3, "旅行")];
    // K-1133: two new names. A new folder on each side, and another order.
    let local = [
        folder(1, "乙名"),
        folder(2, "家"),
        folder(3, "旅行"),
        folder(4, "新"),
    ];
    let site = [
        folder(3, "旅行"),
        folder(1, "甲名"),
        folder(2, "家"),
        folder(5, "书"),
    ];
    assert_eq!(
        names(&merge_folders(&base, &local, &site)),
        [
            (3, "旅行", vec![]),
            (4, "新", vec![]),
            (1, "甲名", vec![]),
            (2, "家", vec![]),
            (5, "书", vec![])
        ],
        "a new folder stays behind the one it was made behind"
    );
    // Deleted on one side, only renamed on the other.
    let without = [folder(2, "家"), folder(3, "旅行")];
    let renamed = [folder(1, "办公"), folder(2, "家"), folder(3, "旅行")];
    assert_eq!(
        names(&merge_folders(&base, &without, &renamed)),
        names(&without)
    );
    assert_eq!(
        names(&merge_folders(&base, &renamed, &without)),
        names(&without)
    );
    // K-1136.
    let base = [folder(1, "工作")];
    let first = [folder(4, "专案")];
    let second = [folder(1, "专案")];
    assert_eq!(
        names(&merge_folders(&base, &second, &first)),
        [(4, "专案", vec![])]
    );
    assert_eq!(
        names(&merge_folders(&base, &first, &second)),
        [(4, "专案", vec![])]
    );
    // One became another's name by being renamed.
    let base = [folder(1, "a"), folder(2, "b")];
    let local = [folder(1, "a"), folder(2, "C")];
    let site = [folder(1, "a"), folder(2, "b"), folder(3, "c")];
    assert_eq!(
        names(&merge_folders(&base, &local, &site)),
        [(1, "a", vec![]), (2, "C", vec![3])]
    );
}

#[test]
fn k_1123_two_folders_of_one_name_are_one() {
    let (local, site) = ([folder(7, "工作")], [folder(4, "工作")]);
    let one = merge_folders(&[], &local, &site);
    assert_eq!(names(&one), [(4, "工作", vec![7])]);
    // The notes of both are in it, also one that a third computer writes into the folder that is gone.
    let note = |n: u8, folder: u8| Head {
        id: NoteId([n; 16]),
        folder: Some(FolderId([folder; 16])),
        ..head()
    };
    let mut library = Library::new(one.clone(), vec![note(1, 4), note(2, 7), note(3, 9)]);
    let id = one[0].id;
    let count = |l: &Library, place| l.list(place).len();
    assert_eq!(count(&library, Place::Folder(id)), 2);
    assert_eq!(count(&library, Place::Unfiled), 1);
    assert_eq!(library.folder_of(&note(2, 7)), Some(id));
    let two = NoteId([2; 16]);
    library.trash(&[two], 5);
    library.restore(&[two]);
    assert_eq!(library.folder_of(library.head(two).unwrap()), Some(id));
    // Deleting it takes them all.
    assert_eq!(library.delete_folder(id, 6).len(), 2);
    assert!(library.head(two).unwrap().with_folder);
    library.restore(&[two]);
    assert!(!library.head(two).unwrap().with_folder);
    assert_eq!(count(&library, Place::Unfiled), 2);

    // No other folder can have the id of the one that is gone, or its notes would go there.
    let mut library = Library::new(one.clone(), vec![note(2, 7)]);
    let taken = library.create_folder(FolderId([7; 16]), "别的");
    assert_eq!(taken, Err(FolderError::IdTaken));
    assert_eq!(library.folder_of(&note(2, 7)), Some(id));
    assert!(read_folders(&write_folders(library.folders())) == Ok(one.clone()));

    // Nothing more happens when both have it.
    assert!(merge_folders(&one, &one, &one) == one);
    // The computer that did not know renamed the one that is gone, or has no common version any more.
    let mine = [folder(7, "办公")];
    let had = [folder(7, "工作")];
    let renamed = [(4, "办公", vec![7])];
    assert_eq!(names(&merge_folders(&had, &mine, &one)), renamed);
    assert_eq!(
        names(&merge_folders(&had, &one, &mine)),
        [(7, "办公", vec![4])]
    );
    assert_eq!(names(&merge_folders(&[], &had, &one)), names(&one));
    assert_eq!(names(&merge_folders(&[], &mine, &one)), names(&one));
}

#[test]
fn folders_that_are_one_stay_one_whichever_side_knows_it() {
    let with = |n, name: &str, also: &[u8]| Folder {
        also: also.iter().map(|n| FolderId([*n; 16])).collect(),
        ..folder(n, name)
    };
    let one = |local: &[Folder], site: &[Folder]| {
        let out = merge_folders(&[], local, site);
        let out: Vec<_> = names(&out)
            .into_iter()
            .map(|(n, name, also)| (n, name.to_owned(), also))
            .collect();
        out
    };
    // Only this computer knows that 7 is in 4.
    assert_eq!(
        one(&[with(4, "工作", &[7])], &[folder(7, "办公")]),
        [(7, "办公".to_owned(), vec![4])]
    );
    // 7 has a name here that is another folder's there, wherever that one stands.
    let (two, four) = (folder(2, "办公"), with(4, "工作", &[7]));
    let expected = [
        (2, "办公".to_owned(), vec![]),
        (4, "工作".to_owned(), vec![7]),
    ];
    let site = [two.clone(), four.clone()];
    assert_eq!(one(&[folder(7, "办公")], &site), expected);
    let mut turned = one(&[folder(7, "办公")], &[four, two]);
    turned.reverse();
    assert_eq!(turned, expected);
    // Each side made them one, but another one of them.
    let had = [folder(4, "工作"), folder(7, "办公")];
    let out = merge_folders(&had, &[with(4, "工作", &[7])], &[with(7, "办公", &[4])]);
    assert_eq!(names(&out), [(7, "办公", vec![4])]);
    // Made one here, and one of the two deleted there: the other one is still there, with the name that it was given here.
    let out = merge_folders(&had, &[with(4, "工作", &[7])], &[folder(7, "办公")]);
    assert_eq!(names(&out), [(7, "工作", vec![])]);
    // The folder that two were made parts of was deleted there: the two are still one, as they were called here.
    let had = [folder(4, "a"), folder(7, "b"), folder(8, "c")];
    let site = [folder(7, "b"), folder(8, "c")];
    let out = merge_folders(&had, &[with(4, "a", &[7, 8])], &site);
    assert_eq!(names(&out), [(7, "a", vec![8])]);
    let out = merge_folders(&had, &site, &[with(4, "a", &[7, 8])]);
    assert_eq!(names(&out), [(7, "a", vec![8])]);
    // That name is not another folder's, when what is left belongs to one that was there on both sides.
    let had = [folder(1, "甲"), folder(2, "乙"), folder(3, "丙")];
    let (local, site) = (
        [with(3, "丙", &[2]), folder(4, "甲")],
        [with(1, "甲", &[2]), folder(3, "丙")],
    );
    for (local, site) in [(&local, &site), (&site, &local)] {
        let out = merge_folders(&had, local, site);
        let mut out = names(&out);
        out.sort();
        assert_eq!(out, [(3, "丙", vec![2]), (4, "甲", vec![])]);
    }
    // Two that a third one makes one, when the first of them had taken another in before.
    let had: Vec<Folder> = [(1, "甲"), (2, "二"), (4, "丁"), (8, "x"), (9, "y")]
        .map(|(n, name)| folder(n, name))
        .to_vec();
    let local = [folder(2, "乙"), with(3, "丙", &[8]), with(5, "戊", &[1, 9])];
    let site = [with(1, "甲", &[8]), with(4, "丁", &[2, 9]), folder(6, "乙")];
    assert_eq!(
        names(&merge_folders(&had, &local, &site)),
        [(1, "戊", vec![2, 3, 5, 8, 9]), (6, "乙", vec![])]
    );
    // One that was moved here and made a part of another there: that one is moved.
    let had = [folder(7, "a"), folder(9, "b")];
    let out = merge_folders(
        &had,
        &[folder(9, "b"), folder(7, "a")],
        &[with(4, "a", &[7]), folder(9, "b")],
    );
    assert_eq!(names(&out), [(9, "b", vec![]), (4, "a", vec![7])]);
    // Renamed here, and made a part of another there: that one has the new name, and a new folder with the old name is another.
    let had = [folder(1, "工作")];
    let here = [folder(1, "专案"), folder(3, "工作")];
    let there = [with(2, "工作", &[1])];
    for (local, site, id) in [(&here[..], &there[..], 2), (&there[..], &here[..], 1)] {
        let out = merge_folders(&had, local, site);
        let mut out = names(&out);
        out.sort();
        let mut expected = [(id, "专案", vec![3 - id]), (3, "工作", vec![])];
        expected.sort();
        assert_eq!(out, expected);
    }
    // Made one here only, and another one has the old name by now.
    let had = [folder(2, "乙"), folder(1, "甲")];
    let here = [with(1, "甲", &[2]), folder(3, "乙")];
    let expected = [(1, "甲", vec![2]), (3, "乙", vec![])];
    assert_eq!(names(&merge_folders(&had, &here, &had)), expected);
    assert_eq!(names(&merge_folders(&had, &had, &here)), expected);
    // The same when the one that they became was deleted here: its new name is that of the other one now.
    let had = [folder(1, "甲"), folder(2, "乙")];
    let here = [folder(2, "乙")];
    let there = [with(1, "专案", &[2]), folder(3, "乙")];
    for (local, site) in [(&here[..], &there[..]), (&there[..], &here[..])] {
        let out = merge_folders(&had, local, site);
        let mut out = names(&out);
        out.sort();
        assert_eq!(out, [(2, "专案", vec![]), (3, "乙", vec![])]);
    }
    // A new folder of one name on both sides stands where the site has it.
    let had = [folder(1, "a")];
    let first = [folder(7, "x"), folder(1, "a")];
    let last = [folder(1, "a"), folder(8, "x")];
    assert_eq!(
        names(&merge_folders(&had, &first, &last)),
        [(1, "a", vec![]), (8, "x", vec![7])]
    );
    assert_eq!(
        names(&merge_folders(&had, &last, &first)),
        [(7, "x", vec![8]), (1, "a", vec![])]
    );
    // One that is gone for both, and a chain of three.
    assert_eq!(
        one(&[with(5, "b", &[9])], &[with(4, "a", &[9])]),
        [(4, "a".to_owned(), vec![5, 9])]
    );
    assert_eq!(
        one(&[with(5, "c", &[4, 6])], &[folder(4, "a"), folder(6, "b")]),
        [(4, "a".to_owned(), vec![5, 6])]
    );
}

/// Whatever two computers know of their folders: afterwards each id leads to one folder, those that were one on a side are
/// one, and the file can be read.
#[test]
fn random_folders() {
    for seed in 1..=20_000u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut side = || {
            let mut ids: Vec<u8> = (1..=7).collect();
            let mut names = vec!["a", "b", "c", "d", "A1"];
            let mut out = Vec::new();
            for _ in 0..rng.below(5) {
                let mut take = || ids.remove(rng.below(ids.len()));
                let id = take();
                let mut also = Vec::new();
                if ids.len() > 4 && rng.below(3) == 0 {
                    also.push(FolderId([ids.remove(rng.below(ids.len())); 16]));
                }
                let name = names.remove(rng.below(names.len()));
                out.push(Folder {
                    also,
                    ..folder(id, name)
                });
            }
            out
        };
        let (local, site, base) = (side(), side(), side());
        let holds = |folders: &[Folder], id: &FolderId| {
            folders
                .iter()
                .filter(|f| f.id == *id || f.also.contains(id))
                .count()
        };
        // With a version that both had: what both still have is there, and what one side deleted is not.
        let out = merge_folders(&base, &local, &site);
        assert!(
            read_folders(&write_folders(&out)) == Ok(out.clone()),
            "seed {seed}"
        );
        for id in (1..=7).map(|n| FolderId([n; 16])) {
            let (b, l, s) = (holds(&base, &id), holds(&local, &id), holds(&site, &id));
            match (b, l + s) {
                (_, 2) => assert_eq!(holds(&out, &id), 1, "seed {seed}: one that both have"),
                (_, 0) => assert_eq!(holds(&out, &id), 0, "seed {seed}"),
                (1, _) => assert_eq!(holds(&out, &id), 0, "seed {seed}: deleted"),
                _ => assert_eq!(holds(&out, &id), 1, "seed {seed}: new"),
            }
        }
        // One that is a folder of its own on the site stays one before any that is not.
        let own = |id: &FolderId| site.iter().any(|f| f.id == *id);
        for folder in out.iter().filter(|f| !own(&f.id)) {
            assert!(
                !folder.also.iter().any(own),
                "seed {seed}: the site's stays"
            );
        }
        // Those that a side made one are one, as far as they are still there.
        for folder in local.iter().chain(&site) {
            let ids = || folder.also.iter().chain([&folder.id]);
            let parts = |f: &&Folder| ids().any(|id| f.id == *id || f.also.contains(id));
            assert!(out.iter().filter(parts).count() <= 1, "seed {seed}");
        }
        let out = merge_folders(&[], &local, &site);
        assert!(
            read_folders(&write_folders(&out)) == Ok(out.clone()),
            "seed {seed}"
        );
        let all = |f: &Folder| f.also.iter().copied().chain([f.id]).collect::<Vec<_>>();
        for folder in local.iter().chain(&site) {
            let holds = |f: &&Folder| all(folder).iter().all(|id| all(f).contains(id));
            assert_eq!(out.iter().filter(holds).count(), 1, "seed {seed}");
        }
        let stays = |f: &Folder| {
            site.iter().any(|s| s.id == f.id) || !site.iter().any(|s| all(f).contains(&s.id))
        };
        assert!(out.iter().all(stays), "seed {seed}: the site's id stays");
        assert!(merge_folders(&site, &out, &site) == out, "seed {seed}");
        assert!(
            merge_folders(&[], &out, &out) == out,
            "seed {seed}: nothing more to do"
        );
    }
}

/// The rule said in another way: ids that a side has in one folder belong together, the site's folder stays before this
/// computer's and before what a deleted one left, and nothing else becomes one but what has one name.
#[test]
fn random_folders_by_the_rule() {
    let (mut renamed, mut only, mut unchanged) = (0, 0, 0);
    for seed in 1..=40_000u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut side = || {
            let mut ids: Vec<u8> = (1..=9).collect();
            let mut names = vec!["a", "b", "c", "d", "e", "f"];
            let mut out = Vec::new();
            while ids.len() > 3 && rng.below(6) > 0 {
                let id = ids.remove(rng.below(ids.len()));
                let also = (0..rng.below(3)).map(|_| ids.remove(rng.below(ids.len())));
                let also = also.map(|n| FolderId([n; 16])).collect();
                let name = names.remove(rng.below(names.len()));
                out.push(Folder {
                    also,
                    ..folder(id, name)
                });
                if names.is_empty() || ids.len() < 3 {
                    break;
                }
            }
            out
        };
        let (base, local, site) = (side(), side(), side());
        let holds = |f: &Folder, id: &FolderId| f.id == *id || f.also.contains(id);
        let has = |folders: &[Folder], id: &FolderId| folders.iter().any(|f| holds(f, id));
        let every = (1..=9).map(|n| FolderId([n; 16]));
        let left: Vec<FolderId> = every
            .filter(|id| match has(&base, id) {
                true => has(&local, id) && has(&site, id),
                false => has(&local, id) || has(&site, id),
            })
            .collect();
        // The groups, put together until none shares a folder with another.
        let mut groups: Vec<Vec<FolderId>> = left.iter().map(|id| vec![*id]).collect();
        for f in local.iter().chain(&site) {
            let (one, mut rest): (Vec<_>, Vec<_>) = groups
                .into_iter()
                .partition(|group| group.iter().any(|id| holds(f, id)));
            rest.push(one.concat());
            groups = rest;
        }
        groups.retain(|group| !group.is_empty());

        let own = |folders: &[Folder], id: &FolderId| folders.iter().any(|f| f.id == *id);
        let part = |id: &FolderId| local.iter().any(|f| f.also.contains(id));
        let rank = |id: &FolderId| match (own(&site, id), own(&local, id)) {
            (true, _) => u8::from(part(id)),
            (_, true) => 2,
            _ => 3,
        };
        // The names that the folder of a group can have: those its parts have on a side.
        let names = |group: &[FolderId]| -> HashSet<String> {
            let parts = site.iter().chain(&local);
            let parts = parts.filter(|f| group.iter().any(|id| holds(f, id)));
            parts.map(|f| f.name.clone()).collect()
        };
        // What only one side changed is as that side has it.
        let ids_of = |f: &Folder| [f.id].into_iter().chain(f.also.clone());
        let sets = |folders: &[Folder]| {
            let sets = folders.iter().map(|f| {
                let mut ids: Vec<FolderId> = f.also.iter().copied().chain([f.id]).collect();
                ids.sort_by_key(|id| id.0);
                (f.name.clone(), ids)
            });
            sets.collect::<Vec<_>>()
        };
        for side in [&local, &site] {
            // Folders that are one are never made two again.
            let split = |was: &Folder| {
                let part = |f: &&Folder| ids_of(was).any(|id| holds(f, &id));
                side.iter().filter(part).count() > 1
            };
            if base.iter().any(split) {
                continue;
            }
            unchanged += 1;
            let here = merge_folders(&base, side, &base);
            assert_eq!(sets(&here), sets(side), "seed {seed}: only here");
            let there = merge_folders(&base, &base, side);
            assert_eq!(sets(&there), sets(side), "seed {seed}: only there");
        }
        let out = merge_folders(&base, &local, &site);
        let mut count = 0;
        for f in &out {
            let parts: Vec<_> = groups.iter().filter(|g| holds(f, &g[0])).collect();
            count += parts.len();
            let ids: HashSet<FolderId> = parts.iter().flat_map(|g| g.iter().copied()).collect();
            let of_f: HashSet<FolderId> = f.also.iter().copied().chain([f.id]).collect();
            assert_eq!(ids.len(), of_f.len(), "seed {seed}");
            assert!(ids == of_f, "seed {seed}: whole groups only");
            let best = ids.iter().map(rank).min();
            assert_eq!(best, Some(rank(&f.id)), "seed {seed}: which one stays");
            // One folder on each side and before: it has the name that one side gave it, the site's when both did.
            let one = |folders: &[Folder]| {
                let of = folders.iter().filter(|x| ids.iter().any(|id| holds(x, id)));
                let of: Vec<Folder> = of.cloned().collect();
                (of.len() == 1).then(|| of[0].clone())
            };
            let same = |x: &Folder| ids.contains(&x.id);
            if let (1, Some(was), Some(here), Some(there)) =
                (parts.len(), one(&base), one(&local), one(&site))
            {
                // A new id, or one that was that folder's: not one that was another folder's.
                let known = |x: &Folder| holds(&was, &x.id) || !has(&base, &x.id);
                if same(&here) && same(&there) && known(&here) && known(&there) {
                    let name = match there.name == was.name {
                        true => &here.name,
                        false => &there.name,
                    };
                    assert_eq!(&f.name, name, "seed {seed}: the new name");
                    renamed += usize::from(there.name == was.name && f.name != was.name);
                }
            }
            // One side has one folder for it, which it renamed, and the other renamed none: the new name, whatever was deleted.
            let was = |x: &Folder| base.iter().find(|b| b.id == x.id).map(|b| &b.name);
            for (side, other) in [(&local, &site), (&site, &local)] {
                let mut there = other
                    .iter()
                    .filter(|x| ids.iter().any(|id| holds(x, id)))
                    .peekable();
                let Some(new) = one(side).filter(|x| was(x).is_some_and(|was| *was != x.name))
                else {
                    continue;
                };
                if parts.len() == 1
                    && there.peek().is_some()
                    && there.all(|x| was(x) == Some(&x.name))
                {
                    assert_eq!(f.name, new.name, "seed {seed}: the only new name");
                    only += 1;
                }
            }
            for part in parts {
                assert!(
                    names(part).contains(&f.name),
                    "seed {seed}: one by its name only"
                );
            }
        }
        // The order, as with the lines: by what stands for each folder there was.
        let stand = |folders: &[Folder]| -> Vec<FolderId> {
            let all = |f: &Folder| [f.id].into_iter().chain(f.also.clone()).collect::<Vec<_>>();
            let first = folders
                .iter()
                .filter_map(|f| all(f).into_iter().find(|id| left.contains(id)));
            let first: Vec<FolderId> = first.collect();
            // One that is a part of another now stands for that one, unless that one is there too.
            let mut out_ids = Vec::new();
            for id in &first {
                let whole = out.iter().find(|f| holds(f, id)).unwrap().id;
                if (whole == *id || !first.contains(&whole)) && !out_ids.contains(&whole) {
                    out_ids.push(whole);
                }
            }
            out_ids
        };
        let within = |ids: &[FolderId], of: &[FolderId]| -> Vec<FolderId> {
            ids.iter().filter(|id| of.contains(id)).copied().collect()
        };
        let [b, l, s, o] = [&base, &local, &site, &out].map(|folders| stand(folders));
        assert!(!askew(&o, [&l, &s]), "seed {seed}: askew");
        if within(&l, &s) == within(&s, &l) {
            for side in [&l, &s] {
                assert_eq!(within(&o, side), *side, "seed {seed}: the order of both");
            }
        }
        if within(&b, &l) == within(&l, &b) && within(&b, &s) == within(&s, &b) {
            for side in [&l, &s] {
                let new = side
                    .iter()
                    .all(|id| b.contains(id) || !(l.contains(id) && s.contains(id)));
                assert!(!new || within(&o, side) == *side, "seed {seed}: the order");
            }
        }
        assert_eq!(count, groups.len(), "seed {seed}: every group once");
    }
    assert!(renamed > 500, "{renamed} were renamed here only");
    assert!(
        unchanged > 5000,
        "{unchanged} were changed on one side only"
    );
    assert!(only > 500, "{only} were renamed on one side only");
}

// ---- The files ----

/// The format as version 2 of it will be on users' disks and in what is synchronised: this text must stay readable.
#[test]
fn the_format_of_version_2() {
    let simple = head();
    let text = concat!(
        r#"{"v":2,"data":{"id":"01010101010101010101010101010101","folder":null,"pinned":false,"created":1,"modified":1,"trashed":5,"with_folder":true,"lines":["#,
        r#"{"id":"00000000000000000000000000000001","style":"body","text":"甲","rival":"00000000000000000000000000000001"}]}}"#
    );
    let head = Head {
        trashed: Some(5),
        with_folder: true,
        ..head()
    };
    let mut lines = lines(&["甲"]);
    lines[0].rival = Some(lines[0].id);
    assert_eq!(write_note(&head, &lines), text);
    assert!(read_note(text) == Ok((head, lines)));
    // Only what needs it is of version 2, and nothing is taken that is not written so.
    for (from, to) in [
        (r#""v":2"#, r#""v":1"#),
        (r#","with_folder":true"#, r#","with_folder":null"#),
        (r#""trashed":5"#, r#""trashed":null"#),
    ] {
        assert!(read_note(&text.replacen(from, to, 1)).is_err(), "{to}");
    }
    for (from, to) in [
        (r#""trashed":null"#, r#""trashed":null,"with_folder":false"#),
        (r#""trashed":null"#, r#""trashed":5,"with_folder":true"#),
    ] {
        let plain = write_note(&simple, &common::lines(&["a"]));
        assert!(read_note(&plain.replacen(from, to, 1)).is_err(), "{to}");
    }
    let plain = write_note(&simple, &common::lines(&["a"]));
    assert!(plain.starts_with(r#"{"v":1,"#));
    assert!(read_note(&plain.replacen(r#""v":1"#, r#""v":2"#, 1)).is_err());

    let plain = write_folders(&[folder(1, "工作")]);
    assert!(read_folders(&plain).is_ok());
    assert!(read_folders(&plain.replacen('}', r#","also":[]}"#, 1)).is_err());
    let text = r#"{"v":2,"data":[{"id":"01010101010101010101010101010101","name":"工作","also":["02020202020202020202020202020202"]}]}"#;
    let one = Folder {
        also: vec![FolderId([2; 16])],
        ..folder(1, "工作")
    };
    assert_eq!(write_folders(std::slice::from_ref(&one)), text);
    assert!(read_folders(text) == Ok(vec![one]));
    assert!(read_folders(&text.replace(
        "02020202020202020202020202020202",
        "01010101010101010101010101010101"
    ))
    .is_err());
    assert!(read_folders(&text.replacen(r#""v":2"#, r#""v":1"#, 1)).is_err());
}

// ---- Many random edits ----

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// A few edits as a person makes them. `side` keeps the texts and the ids of two sides apart.
fn edited(lines: &[Line], rng: &mut Rng, side: u64, moves: bool) -> Vec<Line> {
    let mut e = Editor::open(lines.to_vec(), Box::new(ids(side * 1_000_000)));
    for n in 0..rng.below(6) {
        let at = rng.below(e.lines().len());
        let end = e.lines()[at].end();
        e.select(Selection::at(Pos::new(at, end)));
        match rng.below(if moves { 9 } else { 7 }) {
            0 | 1 => e.type_text(&format!("{side}.{n}")).unwrap(),
            2 => {
                e.enter().unwrap();
                e.type_text(&format!("新{side}.{n}")).unwrap();
            }
            3 => e.switch_style([Style::Heading, Style::Item, Style::Todo][rng.below(3)]),
            4 => e.tick_selected(),
            5 => {
                // The whole line, with its break.
                let to = match at + 1 < e.lines().len() {
                    true => Pos::new(at + 1, 0),
                    false => Pos::new(at, end),
                };
                e.select(Selection::new(Pos::new(at, 0), to));
                e.delete_selection();
            }
            6 => {
                let spot = e.spot();
                e.insert_pictures(spot, vec![picture(side as u8)]).unwrap();
            }
            7 => e.move_up(),
            _ => e.move_down(),
        }
    }
    e.into_lines()
}

/// Whether two lines that stand one after the other behind a third on a side are the other way round there, though the other
/// side does not have them so.
fn askew<I: PartialEq + Copy>(out: &[I], sides: [&[I]; 2]) -> bool {
    // What only one side has can stand between them.
    let without = |side: usize| -> Vec<I> {
        let only = |id: &I| sides[side].contains(id) && !sides[1 - side].contains(id);
        out.iter().filter(|id| !only(id)).copied().collect()
    };
    [out, &without(0), &without(1)]
        .into_iter()
        .any(|out| turned_in(out, sides))
}

fn turned_in<I: PartialEq + Copy>(out: &[I], sides: [&[I]; 2]) -> bool {
    // With a place before the first one.
    let threes = |ids: &[I]| -> Vec<(Option<I>, I, I)> {
        let mut before = None;
        let two = ids.windows(2).map(|two| {
            let three = (before, two[0], two[1]);
            before = Some(two[0]);
            three
        });
        two.collect()
    };
    let at = |side: &[I], id: &I| side.iter().position(|other| other == id);
    let out_threes = threes(out);
    let [a, b] = sides.map(|side| {
        let left = side.iter().filter(|id| out.contains(id)).copied();
        left.collect::<Vec<I>>()
    });
    for (side, other) in [(&a, &b), (&b, &a)] {
        for (before, x, y) in threes(side) {
            let so_there = at(other, &y).zip(at(other, &x)).is_some_and(|(y, x)| y < x);
            if !so_there && out_threes.contains(&(before, y, x)) {
                return true;
            }
        }
    }
    false
}

fn sound(lines: &[Line]) {
    assert!(!lines.is_empty());
    let every: HashSet<LineId> = lines.iter().map(|l| l.id).collect();
    assert_eq!(every.len(), lines.len(), "every id once");
    for (at, line) in lines.iter().enumerate().filter(|(_, l)| l.rival.is_some()) {
        let double = |l: &Line| l.rival == line.rival && l.body == line.body;
        assert!(!lines[at + 1..].iter().any(double), "a text twice");
    }
    for words in lines.iter().filter_map(Line::words) {
        assert!(!words.mark.done || words.mark.style == Style::Todo);
    }
}

fn check(base: &[Line], local: &[Line], site: &[Line], out: &[Line], moves: bool) {
    sound(out);
    let find = |lines: &[Line], id: LineId| lines.iter().find(|l| l.id == id).cloned();
    let of = |lines: &[Line], within: &[Line]| -> Vec<LineId> {
        let ids = lines.iter().map(|l| l.id);
        ids.filter(|id| find(within, *id).is_some()).collect()
    };
    // Of two texts to choose from that are both empty by now, one stays.
    let double = |l: &Line| {
        let empty = l.words().is_some_and(|w| w.text.is_empty());
        empty && l.rival.is_some() && find(out, l.id).is_none()
    };
    if !moves {
        assert_eq!(of(out, base), of(base, out), "the order there was");
    }
    let ids = |lines: &[Line]| lines.iter().map(|l| l.id).collect::<Vec<_>>();
    assert!(!askew(&ids(out), [&ids(local), &ids(site)]), "askew");
    for line in base {
        if find(local, line.id).is_none() && find(site, line.id).is_none() {
            assert!(find(out, line.id).is_none());
        }
    }
    // Where neither side moved a line that is left, each finds its own order again. What was dropped does not count.
    let left = |ids: Vec<LineId>| -> Vec<LineId> {
        let there = |id: &LineId| find(out, *id).is_some();
        ids.into_iter().filter(there).collect()
    };
    let as_before = |side| left(of(base, side)) == left(of(side, base));
    let agree = left(of(local, site)) == left(of(site, local));
    // The same when nobody moved a line at all.
    let keeps = !moves || agree || (!base.is_empty() && as_before(local) && as_before(site));
    for (side, other) in [(local, site), (site, local)] {
        for line in side {
            let old = find(base, line.id);
            let changed = old.as_ref().is_none_or(|b| b.body != line.body);
            if changed {
                // Whatever was written is there, word for word.
                let new_text = match (&line.body, old.as_ref().map(|b| &b.body)) {
                    (Body::Words(w), Some(Body::Words(b))) => {
                        w.text != b.text && !w.text.is_empty()
                    }
                    (Body::Words(w), _) => !w.text.is_empty(),
                    (Body::Picture(_), _) => true,
                };
                let there = out.iter().any(|l| match (&l.body, &line.body) {
                    (Body::Words(a), Body::Words(b)) => a.text == b.text,
                    (a, b) => a == b,
                });
                assert!(there || !new_text, "words were lost");
                assert!(
                    double(line) || find(out, line.id).is_some(),
                    "a line was lost"
                );
            } else if find(other, line.id).is_none() {
                assert!(find(out, line.id).is_none(), "a deleted line came back");
            }
        }
        if keeps {
            assert_eq!(of(out, side), of(side, out), "the order of a side");
        }
    }
}

#[test]
fn random_edits_on_two_computers_lose_nothing() {
    // Four threads, a quarter of the seeds each. A panic in one fails the test.
    std::thread::scope(|scope| {
        for part in 1..=4 {
            scope.spawn(move || (part..=24_000).step_by(4).for_each(random));
        }
    });
}

fn random(seed: u64) {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let moves = !seed.is_multiple_of(3);
    let entries = [
        "牛奶",
        "# 标题",
        "- 项目",
        "[ ] 待办",
        "[x] 做完",
        "",
        "<7>",
    ];
    let mut new = ids(0);
    let base: Vec<Line> = (0..1 + rng.below(6))
        .map(|_| line(LineId(new()), entries[rng.below(entries.len())]))
        .collect();
    let mut made = ids(9_000_000);
    let h = head();
    let mut both = |base: &[Line], local: &[Line], site: &[Line]| {
        let of = |lines| Version::new(&h, lines);
        merge_note(Some(of(base)), of(local), of(site), &[], &mut made).1
    };
    let (a, b) = (
        edited(&base, &mut rng, 1, moves),
        edited(&base, &mut rng, 2, moves),
    );
    assert!(
        both(&base, &a, &base) == a,
        "seed {seed}: only this computer"
    );
    assert!(both(&base, &base, &b) == b, "seed {seed}: only the other");
    let one = both(&base, &b, &a);
    check(&base, &b, &a, &one, moves);
    // The same without a version that both had: nothing is known to be deleted.
    let of = |lines| Version::new(&h, lines);
    let every = merge_note(None, of(&b), of(&a), &[], &mut ids(20_000_000)).1;
    check(&[], &b, &a, &every, moves);
    // Then a third computer comes, that has seen neither, and the first one goes on meanwhile.
    let c = edited(&base, &mut rng, 3, moves);
    let two = both(&base, &c, &one);
    check(&base, &c, &one, &two, moves);
    let on = edited(&one, &mut rng, 4, moves);
    let three = both(&one, &on, &two);
    check(&one, &on, &two, &three, moves);
    // It goes through the file as it is.
    assert!(
        read_note(&write_note(&h, &three)) == Ok((h, three)),
        "seed {seed}"
    );
}

/// Lines with several texts, chosen, changed and left alone at random: what was chosen somewhere is never dropped.
#[test]
fn random_choices_on_two_computers() {
    for seed in 1..=20_000u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let count = 2 + rng.below(3);
        let group = LineId(1u128.to_be_bytes());
        let mut base = note(&[(1, "一"), (2, "二"), (3, "三"), (4, "四")]);
        base.truncate(count);
        base.iter_mut().for_each(|l| l.rival = Some(group));
        base.extend(note(&[(9, "end")]));
        // What a side did: the lines, and those it chose, if it did.
        let mut side = |n: u128| {
            let mut lines = base.clone();
            let (mut chosen, mut pair) = (Vec::new(), None);
            if rng.below(3) > 0 {
                let mut of: Vec<usize> = (0..count).filter(|_| rng.below(2) == 0).collect();
                if of.is_empty() {
                    of.push(rng.below(count));
                }
                lines = of.iter().map(|at| base[*at].clone()).collect();
                lines.iter_mut().for_each(|l| l.rival = None);
                chosen = lines.iter().map(|l| l.id).collect();
                lines.push(base[count].clone());
            }
            if rng.below(3) == 0 {
                // Another conflict, or one more text of this one.
                let at = rng.below(lines.len() - 1);
                let rival = lines[at].rival.or(Some(lines[at].id));
                lines[at].rival = rival;
                let new = Line {
                    rival,
                    ..line(LineId((n * 100).to_be_bytes()), &format!("新{n}"))
                };
                pair = Some((lines[at].id, new.id));
                lines.insert(at + 1, new);
            }
            (lines, chosen, pair)
        };
        let ((local, here, one), (site, there, other)) = (side(1), side(2));
        let out = merged(&base, &local, &site);
        sound(&out);
        let find = |id: LineId| out.iter().find(|l| l.id == id);
        for id in here.iter().chain(&there) {
            assert!(find(*id).is_some(), "seed {seed}: a choice was dropped");
        }
        for (line, new) in [one, other].into_iter().flatten() {
            let mark = |id| find(id).map(|l: &Line| l.rival);
            let new = mark(new).expect("a new text is there");
            assert!(
                mark(line).is_none_or(|mark| mark.is_some() && mark == new),
                "seed {seed}"
            );
        }
        for new in [100u128, 200] {
            let was = |l: &Line| l.id == LineId(new.to_be_bytes());
            assert_eq!(
                out.iter().any(was),
                local.iter().chain(&site).any(was),
                "seed {seed}"
            );
        }
        if !here.is_empty() && !there.is_empty() && here != there {
            // Everything is to be chosen from once more, in one group.
            let marked = |id: &LineId| find(*id).unwrap().rival == Some(group);
            assert!(here.iter().chain(&there).all(marked), "seed {seed}");
        } else if here.is_empty() != there.is_empty() {
            // Only one side chose.
            let chosen = if here.is_empty() { &there } else { &here };
            for line in &base[..count] {
                assert_eq!(
                    find(line.id).is_some(),
                    chosen.contains(&line.id),
                    "seed {seed}"
                );
            }
        }
    }
}

/// Few texts, so that many are the same, and everything that can be done to lines that have rivals.
#[test]
fn random_rivals_are_the_same_from_both_sides() {
    // Each text with how many texts it is to be chosen from.
    fn seen(lines: &[Line]) -> Vec<(String, usize)> {
        let of = |line: &Line| {
            let with = |l: &&Line| line.rival.is_some() && l.rival == line.rival;
            let text = line.words().unwrap().text.clone();
            (text, lines.iter().filter(with).count().max(1))
        };
        let mut seen: Vec<_> = lines.iter().map(of).collect();
        seen.sort();
        seen
    }
    fn text(line: &Line) -> &str {
        &line.words().unwrap().text
    }
    fn unmarked(lines: &[Line]) -> Vec<Line> {
        let alone = |line: &Line| lines.iter().filter(|l| l.rival == line.rival).count() == 1;
        let mut out = lines.to_vec();
        for line in out.iter_mut().filter(|l| l.rival.is_some() && alone(l)) {
            line.rival = None;
        }
        out
    }
    let texts = ["甲", "乙", "丙", "丁", "戊"];
    let case = |seed: u64| {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut base = note(&[
            (1, "[ ] 甲"),
            (2, "[ ] 乙"),
            (3, "[ ] 丙"),
            (4, "[ ] 丁"),
            (9, "[ ] end"),
        ]);
        let first = 2 + rng.below(3);
        for line in &mut base[..first] {
            line.rival = Some(LineId(1u128.to_be_bytes()));
        }
        let mut side = |base: &[Line], n: u128| {
            let mut lines = base.to_vec();
            for step in 0..rng.below(5) as u128 {
                let at = rng.below(lines.len());
                match rng.below(6) {
                    0 | 1 => {
                        let rival = lines[at].rival;
                        let id = lines[at].id;
                        lines[at] = Line {
                            rival,
                            ..line(
                                id,
                                &format!("[{}] {}", [" ", "x"][rng.below(2)], texts[rng.below(5)]),
                            )
                        };
                    }
                    2 if lines.len() > 1 => drop(lines.remove(at)),
                    // The two are kept.
                    3 => {
                        let mark = lines[at].rival;
                        let of = lines.iter_mut().filter(|l| l.rival == mark);
                        of.for_each(|l| l.rival = None);
                    }
                    4 => {
                        let rival = lines[at].rival.or(Some(lines[at].id));
                        lines[at].rival = rival;
                        let id = LineId((n * 100 + step).to_be_bytes());
                        let new = Line {
                            rival,
                            ..line(
                                id,
                                &format!("[{}] {}", [" ", "x"][rng.below(2)], texts[rng.below(5)]),
                            )
                        };
                        lines.insert(at + 1, new);
                    }
                    _ => {
                        let to = rng.below(lines.len());
                        lines.swap(at, to);
                    }
                }
            }
            lines
        };
        for round in [0, 1] {
            let (a, b) = (side(&base, 10 * round + 1), side(&base, 10 * round + 2));
            let (one, other) = (merged(&base, &a, &b), merged(&base, &b, &a));
            sound(&other);
            assert_eq!(seen(&one), seen(&other), "seed {seed}");
            for out in [&one, &merged(&base, &base, &b), &merged(&base, &a, &base)] {
                sound(out);
                assert!(unmarked(out) == *out, "seed {seed}: a mark was left alone");
            }
            let plain = merged(&base, &unmarked(&a), &unmarked(&b));
            assert_eq!(seen(&one), seen(&plain), "seed {seed}: a mark alone");
            // Which id a mark is makes no difference.
            let renamed = |lines: &[Line]| {
                let mut lines = lines.to_vec();
                for line in &mut lines {
                    line.rival = line
                        .rival
                        .map(|mark| LineId(mark.0.map(|byte| byte ^ 0xA5)));
                }
                lines
            };
            let plain = merged(&renamed(&base), &renamed(&a), &renamed(&b));
            assert_eq!(seen(&one), seen(&plain), "seed {seed}: another mark");
            // Two of one group have one text only where a side had chosen to keep both.
            let (a, b) = (unmarked(&a), unmarked(&b));
            let find = |lines: &[Line], id| lines.iter().find(|l| l.id == id).cloned();
            for (at, x) in one.iter().enumerate() {
                for y in one[at + 1..].iter().filter(|y| text(y) == text(x)) {
                    let mark = |l: &Line| find(&base, l.id).and_then(|l| l.rival);
                    if mark(x).is_some() && mark(x) == mark(y) {
                        let left = |side: &[Line]| match (find(side, x.id), find(side, y.id)) {
                            (Some(x), Some(y)) => x.rival.is_none() || x.rival != y.rival,
                            _ => false,
                        };
                        assert!(left(&a) || left(&b), "seed {seed}: a text twice");
                    }
                }
            }
            let mark = |lines: &[Line], id| find(lines, id).and_then(|l| l.rival);
            // One that was chosen is only gone for another one that was, with the same text. It can have a new rival since.
            let chose = |side: &[Line], id: LineId| {
                let before = mark(&base, id);
                before.is_some() && find(side, id).is_some_and(|l| l.rival != before)
            };
            let chosen = |id: LineId| chose(&a, id) || chose(&b, id);
            for (side, other, is_site) in [(&a, &b, false), (&b, &a, true)] {
                for l in side.iter().filter(|l| chose(side, l.id)) {
                    let was = find(&base, l.id).unwrap();
                    // Changed there as well, or a tick or another text there that wins or is as good.
                    let there = find(other, l.id).filter(|o| o.body != was.body);
                    // Of two that were chosen, the one that has the text on the site.
                    let twin = |o: &Line| {
                        let there = find(&b, o.id).is_some_and(|o| text(&o) == text(l));
                        chosen(o.id) && (there || !is_site)
                    };
                    // A text that got a line of its own in this merge.
                    let parted = |o: &Line| find(&a, o.id).is_none() && find(&b, o.id).is_none();
                    let says = |o: &&Line| text(o) == text(l);
                    let kept = one.iter().any(|o| o.body == l.body)
                        || one.iter().filter(says).any(|o| twin(o) || parted(o))
                        || (there.is_some() && one.iter().any(|o| says(&o)))
                        || (text(l) == text(&was) && there.is_some());
                    assert!(kept, "seed {seed}: a chosen line");
                }
            }
            // What a side made two choices of stays two, unless the other one dropped a line or has a new text for them.
            for (side, other) in [(&a, &b), (&b, &a)] {
                let known = |l: &Line| l.rival.is_none() || mark(&base, l.id) == l.rival;
                let has = |lines: &[Line], l: &Line| find(lines, l.id).is_some();
                let all = base.iter().all(|l| has(side, l) && has(other, l));
                if !all || !other.iter().all(known) {
                    continue;
                }
                for (at, x) in one.iter().enumerate().filter(|(_, x)| x.rival.is_some()) {
                    for y in one[at + 1..].iter().filter(|y| y.rival == x.rival) {
                        if let (Some(x), Some(y)) = (find(side, x.id), find(side, y.id)) {
                            assert_eq!(x.rival, y.rival, "seed {seed}: two choices");
                        }
                    }
                }
            }
            // Where neither side moved a line that is left, each finds its own order again. And what one side deleted and
            // the other left as it was is gone, when one of the others was there on both.
            let order = |lines: &[Line], within: &[Line]| -> Vec<LineId> {
                let ids = lines.iter().map(|l| l.id);
                ids.filter(|id| find(within, *id).is_some() && find(&one, *id).is_some())
                    .collect()
            };
            let as_before = |side: &[Line]| order(side, &base) == order(&base, side);
            if order(&a, &b) == order(&b, &a) || (as_before(&a) && as_before(&b)) {
                for side in [&a, &b] {
                    assert_eq!(
                        order(side, side),
                        order(&one, side),
                        "seed {seed}: the order"
                    );
                }
            }
            // What only one side moved stands as it does there.
            for (still, side) in [(&a, &b), (&b, &a)] {
                if as_before(still) {
                    assert_eq!(order(side, side), order(&one, side), "seed {seed}: moved");
                }
            }
            let ids = |lines: &[Line]| lines.iter().map(|l| l.id).collect::<Vec<_>>();
            assert!(
                !askew(&ids(&one), [&ids(&a), &ids(&b)]),
                "seed {seed}: askew"
            );
            // What one side has between two lines is between them, unless the other side turned these.
            for (side, other) in [(&a, &b), (&b, &a)] {
                // `None` is before the first and after the last.
                let ends = |ids: Vec<LineId>| -> Vec<Option<LineId>> {
                    let ids = ids.into_iter().map(Some);
                    [None].into_iter().chain(ids).chain([None]).collect()
                };
                let every = ends(order(side, side));
                let at = |id: LineId| one.iter().position(|l| l.id == id);
                let is_new = |id: &Option<LineId>| id.is_some_and(|id| find(other, id).is_none());
                // Its place in the result, and those of the two that it is between.
                let mut placed: Vec<(usize, usize, usize)> = Vec::new();
                for (n, s) in every.iter().enumerate().filter(|(_, id)| is_new(id)) {
                    let x = *every[..n].iter().rfind(|id| !is_new(id)).unwrap();
                    let y = *every[n..].iter().find(|id| !is_new(id)).unwrap();
                    let of = |id: Option<LineId>, none| id.map_or(none, |id| at(id).unwrap() + 1);
                    placed.push((of(*s, 0), of(x, 0), of(y, usize::MAX)));
                    if x.zip(y).is_none_or(|(x, y)| at(x) < at(y)) {
                        let s = at(s.unwrap());
                        let between = x.is_none_or(|x| at(x) < s) && y.is_none_or(|y| s < at(y));
                        assert!(between, "seed {seed}: between");
                    }
                }
                // They keep their order as well, when no two have places that forbid it.
                let free = placed.iter().enumerate().all(|(n, (_, low, high))| {
                    low < high && placed[n..].iter().all(|(_, _, later)| low < later)
                });
                let sorted = placed.is_sorted_by_key(|(at, _, _)| *at);
                assert!(!free || sorted, "seed {seed}: the order of what is new");
            }
            // Two lines that only the site turned are turned, and two that only this computer turned are when that can be. Two
            // that stand the same way on both sides do so now.
            let both = order(&one, &a)
                .into_iter()
                .filter(|id| find(&b, *id).is_some());
            let both: Vec<LineId> = both.collect();
            let at = |lines: &[Line], id| lines.iter().position(|l| l.id == id);
            let before = |lines: &[Line], x, y| Some(at(lines, x)? < at(lines, y)?);
            let ways = |x, y| {
                let [was, here, there] = [&base, &a, &b].map(|side| before(side, x, y));
                (
                    was.unwrap_or(!there.unwrap()),
                    here.unwrap(),
                    there.unwrap(),
                )
            };
            // The order that has all that was turned on a side, if there is one, and no line was moved to two places.
            let wanted = |x: LineId, y: LineId| {
                let (was, here, there) = ways(x, y);
                if here == there {
                    here
                } else {
                    !was
                }
            };
            let count = |x: LineId| both.iter().filter(|y| **y != x && wanted(**y, x)).count();
            let mut places: Vec<usize> = both.iter().map(|x| count(*x)).collect();
            places.sort();
            let can_be = places.iter().enumerate().all(|(n, place)| n == *place);
            // How many lines can stay as they were on a side, without one of them.
            let stay = |base: &[Line], side: &[Line], without: Option<LineId>| {
                let ids = order(side, base).into_iter();
                let ids = ids.filter(|id| both.contains(id) && Some(*id) != without);
                let mut runs: Vec<(LineId, usize)> = Vec::new();
                for y in ids {
                    let before = runs
                        .iter()
                        .filter(|(x, _)| before(base, *x, y) == Some(true));
                    let run = before.map(|(_, run)| *run).max().unwrap_or(0) + 1;
                    runs.push((y, run));
                }
                runs.into_iter().map(|(_, run)| run).max().unwrap_or(0)
            };
            let moved = |base: &[Line], side: &[Line], id| {
                stay(base, side, Some(id)) == stay(base, side, None)
            };
            let twice = |x| moved(&base, &a, x) && moved(&base, &b, x) && moved(&b, &a, x);
            let once = !both.iter().any(|x| twice(*x));
            for (n, y) in both.iter().enumerate() {
                for x in &both[..n] {
                    let (was, here, there) = ways(*x, *y);
                    assert!(
                        there || (here && there == was),
                        "seed {seed}: the site's way"
                    );
                    if can_be && once {
                        assert!(wanted(*x, *y), "seed {seed}: both ways");
                    }
                }
            }
            let on_both = |group| {
                let of = base.iter().filter(|l| l.rival == Some(group));
                of.clone()
                    .any(|l| find(&a, l.id).is_some() && find(&b, l.id).is_some())
            };
            let open = |side: &[Line], group| {
                let of = base.iter().filter(|l| l.rival == Some(group));
                let left: Vec<_> = of.filter_map(|l| find(side, l.id)).collect();
                left.len() > 1 && left.iter().all(|l| l.rival == Some(group))
            };
            for l in &base {
                let Some(group) = l.rival else { continue };
                let (x, y) = (find(&a, l.id), find(&b, l.id));
                let left = x
                    .clone()
                    .or(y.clone())
                    .filter(|_| x.is_some() != y.is_some());
                if left.is_some_and(|left| left.body == l.body)
                    && open(&a, group)
                    && open(&b, group)
                    && on_both(group)
                {
                    assert!(find(&one, l.id).is_none(), "seed {seed}: came back");
                }
            }
            // One side chose, and the other changed what it dropped: that is to be chosen from with what was chosen.
            for (chose, side) in [(&a, &b), (&b, &a)] {
                for l in &base {
                    let Some(group) = l.rival else { continue };
                    let new = find(side, l.id).is_some_and(|new| new.body != l.body);
                    if !new
                        || find(chose, l.id).is_some()
                        || !open(side, group)
                        || open(chose, group)
                    {
                        continue;
                    }
                    let Some(new) = find(&one, l.id) else {
                        continue;
                    };
                    let kept = base.iter().filter(|k| k.rival == Some(group));
                    let kept = kept.filter(|k| find(chose, k.id).is_some());
                    for k in kept.filter_map(|k| find(&one, k.id)) {
                        assert!(new.rival.is_some(), "seed {seed}: not marked");
                        assert_eq!(new.rival, k.rival, "seed {seed}: marked apart");
                    }
                }
            }
            // What was written is there.
            for line in a.iter().chain(&b) {
                let old = base.iter().find(|l| l.id == line.id);
                if old.is_none_or(|old| text(old) != text(line)) {
                    assert!(
                        one.iter().any(|l| text(l) == text(line)),
                        "seed {seed}: lost"
                    );
                }
            }
            // Once more changes nothing, and neither does it without a common version.
            assert_eq!(seen(&merged(&one, &one, &one)), seen(&one), "seed {seed}");
            let head = head();
            let version = || Version::new(&head, &one);
            let mut new = || unreachable!("nothing is new");
            let again = merge_note(None, version(), version(), &[], &mut new).1;
            assert_eq!(seen(&again), seen(&one), "seed {seed}");
            // And on with what came out.
            base = one;
        }
    };
    // Four threads, a quarter of the seeds each. A panic in one fails the test.
    std::thread::scope(|scope| {
        for part in 1..=4 {
            scope.spawn(move || (part..=40_000).step_by(4).for_each(case));
        }
    });
}

/// The first of a note with a great many lines, all changed on both sides: seconds would be felt.
#[test]
fn a_long_note_is_merged_at_once() {
    let base: Vec<Line> = (0..20_000u128)
        .map(|n| Line::new(LineId(n.to_be_bytes()), Mark::BODY, "x"))
        .collect();
    let mut local = base.clone();
    local.reverse();
    let site: Vec<Line> = base
        .iter()
        .flat_map(|l| {
            let new = u128::from_be_bytes(l.id.0) + 1_000_000;
            [
                l.clone(),
                Line::new(LineId(new.to_be_bytes()), Mark::BODY, "y"),
            ]
        })
        .collect();
    let start = std::time::Instant::now();
    let out = merged(&base, &local, &site);
    assert_eq!(out.len(), 40_000);
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}
