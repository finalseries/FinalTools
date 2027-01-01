//! Editing (specs/11-notes.md, 2.2 and 2.3).

mod common;

use common::{editor, ids, lines, numbers, picture, show};
use ft_notes_core::edit::{Editor, Pos, Selection, TooLong};
use ft_notes_core::fragment::Fragment;
use ft_notes_core::note::{preview, title, Style, Title, TEXT_LIMIT};

/// Runs an edit, looks at the result, and checks that one undo and one redo give the two notes back exactly.
fn check(before: &[&str], edit: impl FnOnce(&mut Editor), after: &[&str]) {
    let mut e = editor(before);
    let old = e.lines().to_vec();
    edit(&mut e);
    assert_eq!(show(&e), after);
    let new = e.lines().to_vec();
    if new != old {
        assert!(e.undo());
        assert_eq!(show(&e), before, "undone");
        assert!(e.lines() == old, "the ids came back too");
        assert!(!e.undo(), "it was one step");
        assert!(e.redo());
        assert_eq!(show(&e), after, "done again");
        assert!(e.lines() == new);
    } else {
        assert!(!e.can_undo(), "nothing changed, so there is no step");
    }
}

fn typed(text: &str) -> impl FnOnce(&mut Editor) + '_ {
    move |e| e.type_text(text).unwrap()
}

fn enter(e: &mut Editor) {
    e.enter().unwrap();
}

/// Backspace and Delete over one `char`.
fn back(e: &mut Editor) {
    let Pos { line, at } = e.selection().caret;
    let before = e.lines()[line]
        .words()
        .and_then(|w| w.text[..at].chars().next_back());
    e.backspace(at - before.map_or(0, char::len_utf8));
}

fn forward(e: &mut Editor) {
    let Pos { line, at } = e.selection().caret;
    let after = e.lines()[line]
        .words()
        .and_then(|w| w.text[at..].chars().next());
    e.delete_forward(at + after.map_or(0, char::len_utf8));
}

#[test]
fn typing_goes_in_at_the_caret_and_over_the_selection() {
    check(&["买|奶"], typed("牛"), &["买牛|奶"]);
    check(&["- a^bc|d"], typed("x"), &["- ax|d"]);
    check(&["ab^c", "- de", "[x] f|g"], typed("x"), &["abx|g"]);
    check(&["ab^c", "<7>", "[x] f|g"], typed("x"), &["abx|g"]);
    check(&["<7>|", "a"], typed("x"), &["<7>", "x|", "a"]);
    check(&["|<7>"], typed("x"), &["x|", "<7>"]);
    check(&["^<7>|", "a"], typed("x"), &["x|", "a"]);
}

#[test]
fn req_1109_marks_typed_at_the_beginning_of_a_line() {
    for (mark, after) in [("# ", "# |买菜"), ("- ", "- |买菜"), ("[] ", "[ ] |买菜")] {
        let mut e = editor(&["|买菜"]);
        for c in mark.chars() {
            e.type_text(&c.to_string()).unwrap();
        }
        assert_eq!(show(&e), [after]);
        assert!(e.undo());
        let style = e.lines()[0].words().unwrap().mark.style;
        assert_eq!(
            (style, &*e.lines()[0].words().unwrap().text),
            (Style::Body, &*format!("{mark}买菜")),
            "one undo gives the characters back"
        );
        // Typing on does not make the line a list again.
        e.type_text("x").unwrap();
        assert_eq!(e.lines()[0].words().unwrap().mark.style, Style::Body);
    }
    // One kind becomes another.
    check_styles("- |a", "[] ", "[ ] |a");
}

fn check_styles(before: &str, text: &str, after: &str) {
    let mut e = editor(&[before]);
    e.type_text(text).unwrap();
    assert_eq!(show(&e), [after]);
}

#[test]
fn req_1109_only_marks_that_are_typed_there_count() {
    check(&["a|"], typed("- "), &["a- |"]);
    check(&["|"], typed("-"), &["-|"]);
    check(&["|"], typed("#x "), &["#x |"]);
    // In a line that is one already they are characters.
    check(&["- |"], typed("- "), &["- - |"]);
    let mut e = editor(&["|"]);
    e.paste(Fragment::from_text("- ")).unwrap();
    assert_eq!(
        e.lines()[0].words().unwrap().mark.style,
        Style::Body,
        "pasted text stays as it is"
    );
}

#[test]
fn req_1109_the_toolbar_switches_every_selected_line() {
    let todo = |e: &mut Editor| e.switch_style(Style::Todo);
    check(
        &["a^", "- b", "<7>", "c|"],
        todo,
        &["[ ] a^", "[ ] b", "<7>", "[ ] c|"],
    );
    check(&["[ ] ^a", "[x] b|"], todo, &["^a", "b|"]);
    check(&["[x] |a"], |e| e.switch_style(Style::Item), &["- |a"]);
    check(&["^a", "|b"], todo, &["[ ] ^a", "|b"]);
    check(&["|<7>"], todo, &["|<7>"]);
}

#[test]
fn req_1110_enter_goes_on_with_a_list_and_leaves_it() {
    check(&["- a|"], enter, &["- a", "- |"]);
    check(&["[x] a|"], enter, &["[x] a", "[ ] |"]);
    check(&["- a", "- |"], enter, &["- a", "|"]);
    check(&["[ ] |", "b"], enter, &["|", "b"]);
    check(&["# a|"], enter, &["# a", "|"]);
    check(&["a|b"], enter, &["a", "|b"]);
    check(&["[x] a|b"], enter, &["[x] a", "[ ] |b"]);
    check(&["|"], enter, &["", "|"]);
    check(&["- ^a|"], enter, &["- ", "- |"]);
    check(&["<7>|"], enter, &["<7>", "|"]);
    check(&["|<7>"], enter, &["|", "<7>"]);
}

#[test]
fn enter_at_the_beginning_leaves_the_words_their_line() {
    let mut e = editor(&["[x] |a", "b"]);
    enter(&mut e);
    assert_eq!(show(&e), ["[ ] ", "[x] |a", "b"]);
    assert_eq!(numbers(&e), [1001, 1, 2]);
    let mut e = editor(&["a|b"]);
    enter(&mut e);
    assert_eq!(numbers(&e), [1, 1001]);
}

#[test]
fn backspace_leaves_a_list_then_joins_the_lines() {
    check(&["买牛|奶"], back, &["买|奶"]);
    check(&["a", "- |b"], back, &["a", "|b"]);
    check(&["[x] a", "|b"], back, &["[x] a|b"]);
    check(&["|a"], back, &["|a"]);
    check(&["a^b", "c|d"], back, &["a|d"]);
    // A break beside an empty line: the words keep their line.
    let mut e = editor(&["- ", "|b"]);
    back(&mut e);
    assert_eq!((show(&e), numbers(&e)), (vec!["|b".to_owned()], vec![2]));
}

#[test]
fn an_empty_line_goes_and_the_line_after_it_stays_as_it_is() {
    check(&["|", "[x] "], forward, &["[x] |"]);
    check(&["- ", "|"], back, &["|"]);
    let mut e = editor(&["|", "[x] ", "c"]);
    forward(&mut e);
    assert_eq!(numbers(&e), [2, 3]);
}

#[test]
fn delete_takes_what_follows() {
    check(&["买|牛奶"], forward, &["买|奶"]);
    check(&["[x] a|", "- b"], forward, &["[x] a|b"]);
    check(&["|", "[x] b"], forward, &["[x] |b"]);
    check(&["a|"], forward, &["a|"]);
}

#[test]
fn a_picture_is_selected_before_it_is_deleted() {
    check(&["<7>", "|b"], back, &["^<7>|", "b"]);
    check(&["<7>", "|"], back, &["<7>|"]);
    check(&["a", "<7>|", "b"], back, &["a", "|b"]);
    check(&["a", "|<7>"], back, &["a|", "<7>"]);
    check(&["", "|<7>"], back, &["|<7>"]);
    check(&["<6>", "|<7>"], back, &["^<6>|", "<7>"]);
    check(&["a|", "<7>"], forward, &["a", "^<7>|"]);
    check(&["|", "<7>"], forward, &["|<7>"]);
    check(&["|<7>", "a"], forward, &["|a"]);
    check(&["<7>|", "a"], forward, &["<7>", "|a"]);
    check(&["<7>|", ""], forward, &["<7>|"]);
}

#[test]
fn deleting_across_lines_keeps_what_was_not_selected() {
    let cut = |e: &mut Editor| e.delete_selection();
    check(&["^a", "b", "[x] |c"], cut, &["[x] |c"]);
    check(&["- ^a", "b|"], cut, &["- |"]);
    check(&["^<6>", "a", "<7>|"], cut, &["|"]);
    check(&["a^b", "<7>", "|<8>"], cut, &["a|", "<8>"]);
    check(&["<7>^", "a", "b|c"], cut, &["<7>|", "c"]);
    check(&["^ab", "<7>|", "c"], cut, &["|c"]);
    check(&["x", "^ab", "<7>|"], cut, &["x|"]);
    check(&["^ab", "|<7>"], cut, &["|<7>"]);
    check(&["<7>^", "|a"], cut, &["<7>|", "a"]);
}

#[test]
fn req_1111_ticking() {
    check(&["[ ] a", "|b"], |e| e.tick(0), &["[x] a", "|b"]);
    check(&["[x] a|"], |e| e.tick(0), &["[ ] a|"]);
    check(
        &["- a|", "<7>"],
        |e| (0..9).for_each(|i| e.tick(i)),
        &["- a|", "<7>"],
    );
    check(
        &["[x] ^a", "b", "[ ] c|"],
        Editor::tick_selected,
        &["[x] ^a", "b", "[x] c|"],
    );
    check(
        &["[x] ^a", "[x] c|"],
        Editor::tick_selected,
        &["[ ] ^a", "[ ] c|"],
    );
}

#[test]
fn req_1112_moving_lines() {
    check(&["a", "b|", "c"], Editor::move_up, &["b|", "a", "c"]);
    check(&["a|", "b"], Editor::move_up, &["a|", "b"]);
    check(
        &["a", "^b", "<7>", "c|", "d"],
        Editor::move_down,
        &["a", "d", "^b", "<7>", "c|"],
    );
    check(
        &["a", "^b", "c", "|d"],
        Editor::move_up,
        &["^b", "c", "|a", "d"],
    );
    check(&["^a", "|b"], Editor::move_down, &["b", "^a|"]);
    check(&["a", "b|"], Editor::move_down, &["a", "b|"]);
    let mut e = editor(&["a", "b|"]);
    e.move_up();
    assert_eq!(numbers(&e), [2, 1], "a line keeps its id");
}

#[test]
fn req_1112_moving_identical_lines_keeps_their_order_and_backward_selection() {
    let mut e = editor(&["a", "|a", "a^", "a", "a"]);
    e.move_down();
    assert_eq!(numbers(&e), [1, 4, 2, 3, 5]);
    assert_eq!(show(&e), ["a", "a", "|a", "a^", "a"]);
    assert!(e.undo());
    assert_eq!(numbers(&e), [1, 2, 3, 4, 5]);
    assert_eq!(show(&e), ["a", "|a", "a^", "a", "a"]);
    assert!(e.redo());
    assert_eq!(numbers(&e), [1, 4, 2, 3, 5]);
    assert_eq!(show(&e), ["a", "a", "|a", "a^", "a"]);
}

#[test]
fn k_1103_undo_goes_back_one_edit_at_a_time() {
    let mut e = Editor::blank(Box::new(ids(0)));
    e.type_text("[] ").unwrap();
    for item in ["一", "二", "三"] {
        e.type_text(item).unwrap();
        enter(&mut e);
    }
    enter(&mut e);
    e.tick(1);
    e.select(Selection::at(Pos::new(1, 0)));
    e.move_up();
    assert_eq!(show(&e), ["[x] |二", "[ ] 一", "[ ] 三", ""]);
    e.undo();
    assert_eq!(show(&e), ["[ ] 一", "[x] |二", "[ ] 三", ""]);
    e.undo();
    assert_eq!(show(&e), ["[ ] 一", "[ ] 二", "[ ] 三", "|"]);
    e.undo();
    assert_eq!(show(&e), ["[ ] 一", "[ ] 二", "[ ] 三", "[ ] |"]);
    while e.undo() {}
    assert_eq!(show(&e), ["|"]);
    while e.redo() {}
    assert_eq!(show(&e), ["[x] |二", "[ ] 一", "[ ] 三", ""]);
}

#[test]
fn a_run_of_typing_or_deleting_is_one_step() {
    let mut e = editor(&["|"]);
    for c in ["a", "b", "c"] {
        e.type_text(c).unwrap();
    }
    back(&mut e);
    back(&mut e);
    e.type_text("x").unwrap();
    e.select(Selection::at(Pos::new(0, 0)));
    e.type_text("y").unwrap();
    forward(&mut e);
    forward(&mut e);
    assert_eq!(show(&e), ["y|"]);
    for before in ["y|ax", "|ax", "a|", "abc|", "|"] {
        assert!(e.undo());
        assert_eq!(show(&e), [before]);
    }
    assert!(!e.undo());
    // A new edit leaves nothing to redo.
    e.redo();
    assert!(e.can_redo());
    e.type_text("z").unwrap();
    assert!(!e.can_redo());
    assert_eq!(show(&e), ["abcz|"]);
}

#[test]
fn req_1113_copies_as_plain_text() {
    let copied = |entries: &[&str]| editor(entries).copy().text();
    assert_eq!(
        copied(&["# ^标题", "- 一", "[ ] 二", "[x] 三", "<7>", "正文|"]),
        "标题\n- 一\n- [ ] 二\n- [x] 三\n正文"
    );
    assert_eq!(copied(&["- a^b|c"]), "b", "a part of a line has no mark");
    assert_eq!(copied(&["- ^ab|"]), "- ab");
    assert_eq!(copied(&["- ^a", "- |b"]), "- a\n");
    assert_eq!(copied(&["a|"]), "");
}

#[test]
fn req_1113_pastes_a_part_of_a_note_with_its_styles() {
    let part = || editor(&["# ^标题", "[x] 三", "<7>", "- 尾|"]).copy();
    let paste = |e: &mut Editor| e.paste(part()).unwrap();
    check(&["|"], paste, &["# 标题", "[x] 三", "<7>", "- 尾|"]);
    check(&["ab|cd"], paste, &["ab标题", "[x] 三", "<7>", "- 尾|cd"]);
    check(&["|cd"], paste, &["# 标题", "[x] 三", "<7>", "尾|cd"]);
    check(
        &["<8>|"],
        paste,
        &["<8>", "# 标题", "[x] 三", "<7>", "- 尾|"],
    );
    let picture = |e: &mut Editor| e.paste(editor(&["^<7>|"]).copy()).unwrap();
    check(&["ab|cd"], picture, &["ab", "<7>|", "cd"]);
    check(&["|cd"], picture, &["<7>|", "cd"]);
    check(&["|"], picture, &["<7>|"]);
    check(&["ab|"], picture, &["ab", "<7>|"]);
}

#[test]
fn pasted_text_goes_on_with_the_list_it_lands_in() {
    let paste = |e: &mut Editor| e.paste(Fragment::from_text("一\r\n二\r三\n")).unwrap();
    check(&["|"], paste, &["一", "二", "三", "|"]);
    check(
        &["[x] a|"],
        paste,
        &["[x] a一", "[ ] 二", "[ ] 三", "[ ] |"],
    );
    check(&["# a|b"], paste, &["# a一", "二", "三", "|b"]);
    check(
        &["[x] |b"],
        paste,
        &["[ ] 一", "[ ] 二", "[ ] 三", "[x] |b"],
    );
    let mut e = editor(&["[x] |b"]);
    paste(&mut e);
    assert_eq!(
        numbers(&e),
        [1001, 1002, 1003, 1],
        "the words that were there keep their line"
    );
    check(
        &["a|"],
        |e| e.paste(Fragment::from_text("")).unwrap(),
        &["a|"],
    );
}

#[test]
fn req_1115_an_edit_past_the_limit_changes_nothing() {
    let mut e = Editor::blank(Box::new(ids(0)));
    e.paste(Fragment::from_text(&"a".repeat(TEXT_LIMIT - 4)))
        .unwrap();
    e.type_text("牛").unwrap();
    assert_eq!(e.size(), TEXT_LIMIT - 1);
    let (old, place) = (e.lines().to_vec(), e.selection());
    assert_eq!(e.type_text("牛"), Err(TooLong));
    assert_eq!(e.paste(Fragment::from_text("b\n")), Err(TooLong));
    assert_eq!(
        e.paste(Fragment::from_text(&"b".repeat(TEXT_LIMIT + 1))),
        Err(TooLong)
    );
    assert!(e.lines() == old && e.selection() == place);
    enter(&mut e);
    assert_eq!(e.size(), TEXT_LIMIT, "exactly the limit is fine");
    assert_eq!(e.enter(), Err(TooLong));
    e.undo();
    assert!(e.lines() == old, "a refused edit is no step");
    // Over a selection it is the result that counts, and a refused edit leaves the selection as it was.
    e.select(Selection::new(Pos::new(0, 0), Pos::new(0, 3)));
    let selected = e.selection();
    assert_eq!(e.paste(Fragment::from_text("12345")), Err(TooLong));
    assert_eq!(e.selection(), selected);
    assert!(e.lines() == old);
    e.paste(Fragment::from_text("1234")).unwrap();
    assert_eq!(e.size(), TEXT_LIMIT);
}

#[test]
fn a_note_that_is_too_long_already_can_be_made_shorter() {
    let long = "a".repeat(TEXT_LIMIT);
    let mut e = Editor::open(lines(&[&long, "bcd"]), Box::new(ids(100)));
    assert_eq!(e.size(), TEXT_LIMIT + 4);
    e.select(Selection::at(Pos::new(1, 3)));
    back(&mut e);
    assert_eq!(e.size(), TEXT_LIMIT + 3);
    assert_eq!(e.type_text("x"), Err(TooLong));
}

#[test]
fn req_1116_pictures_stand_on_lines_after_the_caret() {
    let two = |e: &mut Editor| {
        let spot = e.spot();
        e.insert_pictures(spot, vec![picture(7), picture(8)])
            .map(drop)
            .unwrap()
    };
    check(&["a|b", "c"], two, &["ab", "<7>", "<8>|", "c"]);
    check(&["|"], two, &["", "<7>", "<8>|"]);
    check(&["<6>|"], two, &["<6>", "<7>", "<8>|"]);
    check(&["^a|"], two, &["a", "<7>", "<8>|"]);
}

/// Reading a picture takes a moment. What the user does meanwhile is not disturbed.
#[test]
fn req_1116_pictures_come_after_the_line_they_were_meant_for() {
    let two = || vec![picture(7), picture(8)];
    // What is shown before, what the user does then, what is shown after, and which lines are new.
    type Case<'a> = (
        &'a [&'a str],
        fn(&mut Editor),
        &'a [&'a str],
        std::ops::Range<usize>,
    );
    let cases: [Case<'_>; 7] = [
        (&["a|", "b"], |_| (), &["a", "<7>", "<8>|", "b"], 1..3),
        (
            &["a|", "b"],
            |e| e.type_text("x").unwrap(),
            &["ax|", "<7>", "<8>", "b"],
            1..3,
        ),
        // Another caret, below: it goes down with its line.
        (
            &["a|", "b"],
            |e| e.select(Selection::at(Pos::new(1, 0))),
            &["a", "<7>", "<8>", "|b"],
            1..3,
        ),
        // Selected lines are not parted, or typing would take the pictures away.
        (
            &["a|", "b", "c"],
            |e| e.select(Selection::new(Pos::new(0, 0), Pos::new(1, 1))),
            &["^a", "b|", "<7>", "<8>", "c"],
            2..4,
        ),
        // The line moved.
        (
            &["a|", "b"],
            |e| {
                e.move_down();
                e.select(Selection::at(Pos::new(0, 0)));
            },
            &["|b", "a", "<7>", "<8>"],
            2..4,
        ),
        // The line is gone: where it was.
        (
            &["b", "c", "a|"],
            |e| {
                e.select(Selection::new(Pos::new(1, 1), Pos::new(2, 1)));
                e.delete_selection();
                e.select(Selection::at(Pos::new(0, 0)));
            },
            &["|b", "c", "<7>", "<8>"],
            2..4,
        ),
        // Changed and turned back is another version, and the caret stays.
        (
            &["a|"],
            |e| {
                e.type_text("x").unwrap();
                e.undo();
            },
            &["a|", "<7>", "<8>"],
            1..3,
        ),
    ];
    for (before, act, after, range) in cases {
        let mut e = editor(before);
        let spot = e.spot();
        act(&mut e);
        let left = show(&e);
        assert_eq!(e.insert_pictures(spot, two()), Ok(range));
        assert_eq!(show(&e), after);
        e.undo();
        assert_eq!(show(&e), left, "one step");
        e.redo();
        assert_eq!(show(&e), after);
    }
    let mut e = editor(&["a|", "b"]);
    let spot = e.spot_after(9).without_caret();
    assert_eq!(e.insert_pictures(spot, vec![picture(7)]), Ok(2..3));
    assert_eq!(show(&e), ["a|", "b", "<7>"]);
    assert_eq!(e.insert_pictures(spot, vec![]), Ok(2..2));
    assert_eq!(show(&e), ["a|", "b", "<7>"]);
}

/// Two are asked for before the first has come. They stand in the order they were asked for, however long each took.
#[test]
fn req_1116_pictures_for_one_place_keep_their_order() {
    type Act = fn(&mut Editor);
    let cases: [(Act, &[&str]); 7] = [
        (|_| (), &["a", "<1>", "<2>", "<3>", "<4>|", "b"]),
        (
            |e| e.select(Selection::at(Pos::new(0, 0))),
            &["|a", "<1>", "<2>", "<3>", "<4>", "b"],
        ),
        (
            |e| e.select(Selection::new(Pos::new(0, 0), Pos::new(3, 1))),
            &["^a", "<1>", "<2>", "b|", "<3>", "<4>"],
        ),
        // From one of them to the line below.
        (
            |e| e.select(Selection::new(Pos::new(1, 0), Pos::new(3, 1))),
            &["a", "^<1>", "<2>", "b|", "<3>", "<4>"],
        ),
        // A new line is between.
        (
            |e| {
                e.select(Selection::at(Pos::new(0, 1)));
                enter(e);
            },
            &["a", "|", "<1>", "<2>", "<3>", "<4>", "b"],
        ),
        // The first ones are elsewhere now, or gone.
        (
            |e| {
                e.select(Selection::new(Pos::new(1, 0), Pos::new(2, 1)));
                e.move_down();
                e.select(Selection::at(Pos::new(0, 0)));
            },
            &["|a", "b", "<1>", "<2>", "<3>", "<4>"],
        ),
        (|e| assert!(e.undo()), &["a|", "<3>", "<4>", "b"]),
    ];
    for (act, after) in cases {
        let mut e = editor(&["a|", "b"]);
        let spots = [e.spot(), e.spot(), e.spot()];
        e.insert_pictures(spots[0], vec![picture(1), picture(2)])
            .unwrap();
        act(&mut e);
        e.insert_pictures(spots[1], vec![picture(3)]).unwrap();
        e.insert_pictures(spots[2], vec![picture(4)]).unwrap();
        assert_eq!(show(&e), after);
    }
    // The first had to go below what was selected, and nothing is selected any more.
    let mut e = editor(&["a|", "b"]);
    let two = [e.spot(), e.spot()];
    e.select(Selection::new(Pos::new(0, 0), Pos::new(1, 1)));
    e.insert_pictures(two[0], vec![picture(1)]).unwrap();
    e.select(Selection::at(Pos::new(0, 0)));
    e.insert_pictures(two[1], vec![picture(2)]).unwrap();
    assert_eq!(show(&e), ["|a", "b", "<1>", "<2>"]);
    // The caret is put back in front of the first: the third goes there.
    let mut e = editor(&["a|", "b"]);
    let two = [e.spot(), e.spot()];
    e.insert_pictures(two[0], vec![picture(1)]).unwrap();
    e.select(Selection::at(Pos::new(0, 1)));
    let third = e.spot();
    e.insert_pictures(two[1], vec![picture(2)]).unwrap();
    e.insert_pictures(third, vec![picture(3)]).unwrap();
    assert_eq!(show(&e), ["a", "<3>|", "<1>", "<2>", "b"]);
    // The caret goes away from a picture and back between the two, and the first had to go below what was selected.
    let mut e = editor(&["a|", "b"]);
    let spot = e.spot();
    e.insert_pictures(spot, vec![picture(1)]).unwrap();
    let second = e.spot();
    e.select(Selection::at(Pos::new(0, 0)));
    e.select(Selection::at(Pos::new(1, 1)));
    let third = e.spot();
    e.select(Selection::new(Pos::new(1, 0), Pos::new(2, 1)));
    e.insert_pictures(second, vec![picture(2)]).unwrap();
    e.select(Selection::at(Pos::new(0, 0)));
    e.insert_pictures(third, vec![picture(3)]).unwrap();
    assert_eq!(show(&e), ["|a", "<1>", "b", "<2>", "<3>"]);
    // The first is taken back before the third is asked for.
    let mut e = editor(&["a|", "b"]);
    let two = [e.spot(), e.spot()];
    e.insert_pictures(two[0], vec![picture(1)]).unwrap();
    e.undo();
    let third = e.spot();
    e.select(Selection::new(Pos::new(0, 0), Pos::new(1, 1)));
    e.insert_pictures(two[1], vec![picture(2)]).unwrap();
    e.select(Selection::at(Pos::new(0, 0)));
    e.insert_pictures(third, vec![picture(3)]).unwrap();
    assert_eq!(show(&e), ["|a", "b", "<2>", "<3>"]);
    // It is taken back and done again, with the third asked for in between.
    let mut e = editor(&["a|", "b"]);
    let two = [e.spot(), e.spot()];
    e.insert_pictures(two[0], vec![picture(1)]).unwrap();
    e.undo();
    let third = e.spot();
    e.redo();
    e.insert_pictures(two[1], vec![picture(2)]).unwrap();
    e.insert_pictures(third, vec![picture(3)]).unwrap();
    assert_eq!(show(&e), ["a", "<1>|", "<2>", "<3>", "b"]);
    // One is asked for above a picture, and that is taken back and done again.
    let mut e = editor(&["a|", "b"]);
    let spot = e.spot();
    e.insert_pictures(spot, vec![picture(1)]).unwrap();
    let above = e.spot_after(0);
    e.undo();
    e.redo();
    e.insert_pictures(above, vec![picture(2)]).unwrap();
    assert_eq!(show(&e), ["a", "<2>", "<1>|", "b"]);
    // The picture it is to go after is deleted, with the ones below or without them.
    for (last, after) in [
        (2, ["a", "<1>", "<4>", "<3>", "b"].as_slice()),
        (3, &["a", "<1>", "<4>", "b"]),
    ] {
        let mut e = editor(&["a|", "b"]);
        let three = (1..4).map(picture).collect();
        let spot = e.spot();
        e.insert_pictures(spot, three).unwrap();
        let spot = e.spot_after(2);
        e.select(Selection::new(Pos::new(2, 0), Pos::new(last, 1)));
        back(&mut e);
        e.select(Selection::at(Pos::new(0, 0)));
        e.insert_pictures(spot, vec![picture(4)]).unwrap();
        let shown = show(&e).into_iter().map(|l| l.replace('|', ""));
        let shown: Vec<_> = shown.filter(|l| !l.is_empty()).collect();
        assert_eq!(shown, after);
    }
    // It changes places with the one below, and is deleted then.
    let mut e = editor(&["a|", "b"]);
    let spot = e.spot();
    e.insert_pictures(spot, vec![picture(1), picture(2)])
        .unwrap();
    e.select(Selection::at(Pos::new(1, 0)));
    e.move_down();
    let spot = e.spot();
    e.select(Selection::new(Pos::new(2, 0), Pos::new(2, 1)));
    back(&mut e);
    e.insert_pictures(spot, vec![picture(3)]).unwrap();
    let shown = show(&e).concat().replace('|', "");
    assert_eq!(shown, "a<2><3>b");
    // One is asked for above a picture, and one of two that came below that is moved up over it.
    let mut e = editor(&["a|", "b"]);
    let two = [e.spot(), e.spot()];
    e.insert_pictures(two[0], vec![picture(1)]).unwrap();
    let above = e.spot_after(0);
    e.insert_pictures(two[1], vec![picture(2), picture(3)])
        .unwrap();
    e.select(Selection::at(Pos::new(2, 0)));
    e.move_up();
    e.insert_pictures(above, vec![picture(4)]).unwrap();
    assert_eq!(show(&e), ["a", "<4>", "|<2>", "<1>", "<3>", "b"]);
    // Two are asked for above a picture that is gone when they are there, and one was asked for before it came.
    let mut e = editor(&["a|", "b"]);
    let two = [e.spot(), e.spot()];
    e.insert_pictures(two[0], vec![picture(1)]).unwrap();
    let above = [e.spot_after(0), e.spot_after(0)];
    e.insert_pictures(two[1], vec![picture(2)]).unwrap();
    e.select(Selection::new(Pos::new(0, 0), Pos::new(3, 1)));
    e.insert_pictures(above[0], vec![picture(3)]).unwrap();
    e.select(Selection::new(Pos::new(1, 0), Pos::new(1, 1)));
    back(&mut e);
    e.insert_pictures(above[1], vec![picture(4)]).unwrap();
    let shown = show(&e).concat().replace('|', "");
    assert_eq!(shown, "a<2>b<3><4>");
    // One asked for earlier is moved up over the picture that these two are to go above.
    let mut e = editor(&["a|", "b"]);
    let two = [e.spot(), e.spot()];
    e.insert_pictures(two[0], vec![picture(1)]).unwrap();
    let above = [e.spot_after(0), e.spot_after(0)];
    e.insert_pictures(two[1], vec![picture(2)]).unwrap();
    e.select(Selection::at(Pos::new(2, 0)));
    e.move_up();
    e.select(Selection::new(Pos::new(0, 0), Pos::new(3, 1)));
    e.insert_pictures(above[0], vec![picture(3)]).unwrap();
    e.select(Selection::at(Pos::new(0, 0)));
    e.insert_pictures(above[1], vec![picture(4)]).unwrap();
    assert_eq!(show(&e), ["|a", "<2>", "<1>", "b", "<3>", "<4>"]);
    // A spot of another editor: after the line, and the caret stays.
    let mut other = editor(&["a|", "b"]);
    let spot = other.spot();
    let mut e = Editor::open(other.into_lines(), Box::new(ids(5000)));
    e.insert_pictures(spot, vec![picture(1)]).unwrap();
    assert_eq!(show(&e), ["|a", "<1>", "b"]);
    // The window is closed between the two.
    let mut e = editor(&["a|", "b"]);
    let two = [e.spot(), e.spot()];
    e.insert_pictures(two[0], vec![picture(1)]).unwrap();
    assert!(e.waits());
    e.forget_steps();
    assert!(!e.can_undo());
    e.insert_pictures(two[1], vec![picture(2)]).unwrap();
    assert!(!e.waits());
    assert_eq!(show(&e), ["|a", "<1>", "<2>", "b"]);
    // The second had none to put in, and the first is moved about: the third was asked for above it.
    let mut e = editor(&["a|", "b"]);
    let two = [e.spot(), e.spot()];
    e.insert_pictures(two[0], vec![picture(1)]).unwrap();
    e.insert_pictures(two[1], vec![]).unwrap();
    assert!(!e.waits());
    e.move_up();
    let third = e.spot_after(1);
    e.move_down();
    e.move_down();
    e.insert_pictures(third, vec![picture(3)]).unwrap();
    assert_eq!(show(&e), ["a", "<3>", "b", "<1>|"]);
    // Two after a picture that has another one below it.
    let mut e = editor(&["a|", "b"]);
    let spot = e.spot();
    e.insert_pictures(spot, vec![picture(1), picture(2)])
        .unwrap();
    e.select(Selection::at(Pos::new(1, 1)));
    let two = [e.spot(), e.spot()];
    e.insert_pictures(two[0], vec![picture(3)]).unwrap();
    e.select(Selection::at(Pos::new(1, 1)));
    enter(&mut e);
    e.insert_pictures(two[1], vec![picture(4)]).unwrap();
    assert_eq!(show(&e), ["a", "<1>", "|", "<3>", "<4>", "<2>", "b"]);
    // The third is asked for when only the first has come, and the caret is beside that.
    let mut e = editor(&["a|", "b"]);
    let two = [e.spot(), e.spot()];
    e.insert_pictures(two[0], vec![picture(1)]).unwrap();
    let third = e.spot();
    e.insert_pictures(two[1], vec![picture(2)]).unwrap();
    e.insert_pictures(third, vec![picture(3)]).unwrap();
    assert_eq!(show(&e), ["a", "<1>", "<2>", "<3>|", "b"]);
    // The user types after asking for the first, and does nothing after asking for the second.
    let mut e = editor(&["a|", "b"]);
    let first = e.spot();
    e.type_text("x").unwrap();
    let second = e.spot();
    e.insert_pictures(first, vec![picture(1)]).unwrap();
    assert_eq!(show(&e), ["ax|", "<1>", "b"]);
    e.insert_pictures(second, vec![picture(2)]).unwrap();
    assert_eq!(show(&e), ["ax", "<1>", "<2>|", "b"]);
    // One that is asked for afterwards goes where it says.
    let mut e = editor(&["a|", "b"]);
    let spot = e.spot();
    e.insert_pictures(spot, vec![picture(1)]).unwrap();
    let spot = e.spot_after(0);
    e.insert_pictures(spot, vec![picture(2)]).unwrap();
    assert_eq!(show(&e), ["a", "<2>|", "<1>", "b"]);
}

/// Numbers below `n`, by chance, but the same ones for the same seed.
fn dice(seed: u64) -> impl FnMut(usize) -> usize {
    let mut state = seed;
    move |n| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize % n
    }
}

/// Something the user does. Of all there is, the first seven do not move lines.
fn any_act(e: &mut Editor, of: usize, roll: &mut impl FnMut(usize) -> usize) -> usize {
    let mut place = || Pos::new(roll(e.lines().len()), roll(2));
    let (one, other) = (place(), place());
    let act = roll(of);
    match act {
        0 | 1 => e.select(Selection::new(one, other)),
        2 => e.select(Selection::at(one)),
        3 => e.type_text("x").unwrap(),
        4 => enter(e),
        5 => assert!(e.undo() || !e.can_undo()),
        6 => assert!(e.redo() || !e.can_redo()),
        7 => e.move_up(),
        _ => e.move_down(),
    }
    act
}

fn lines_selected(e: &Editor) -> usize {
    let (from, to) = e.selection().ends();
    to.line - from.line
}

fn line_of(e: &Editor, number: u8) -> Option<usize> {
    let mut lines = e.lines().iter();
    lines.position(|l| l.picture() == Some(&picture(number)))
}

/// Pairs are asked for at any line, and come one after the other while more are asked for.
#[test]
fn req_1116_waiting_pictures_keep_their_order_and_leave_the_selection_whole() {
    for seed in 0..5000_u64 {
        let mut roll = dice(seed);
        let mut e = editor(&["a|", "b", "c"]);
        let mut asked = std::collections::VecDeque::new();
        let mut done = vec![];
        for number in 1..=12 {
            for _ in 0..roll(4) {
                done.push(any_act(&mut e, 7, &mut roll));
            }
            if number % 2 == 1 {
                let line = match roll(2) {
                    0 => e.selection().caret.line,
                    _ => roll(e.lines().len()),
                };
                asked.push_back((number, e.spot_after(line)));
                e.select(Selection::at(Pos::new(roll(3), 0)));
                asked.push_back((number + 1, e.spot_after(line)));
                done.extend([10, line]);
            }
            while asked.len() > roll(6) || number == 12 {
                let Some((number, spot)) = asked.pop_front() else {
                    break;
                };
                let selected = lines_selected(&e);
                e.insert_pictures(spot, vec![picture(number), picture(number + 100)])
                    .unwrap();
                assert!(
                    [0, selected].contains(&lines_selected(&e)),
                    "{seed} {done:?}"
                );
                done.push(20);
                for _ in 0..roll(3) {
                    done.push(any_act(&mut e, 7, &mut roll));
                }
                let shown = show(&e);
                for one in (1..12).step_by(2) {
                    let of = |n| [line_of(&e, n), line_of(&e, n + 100)].into_iter().flatten();
                    let (above, below) = (of(one).max(), of(one + 1).min());
                    let kept = above.zip(below).is_none_or(|(above, below)| above < below);
                    assert!(kept, "{seed} {one} {done:?} {shown:?}");
                }
            }
        }
    }
}

/// One is asked for between a line and a picture that is there.
#[test]
fn req_1116_a_picture_asked_for_above_another_goes_there() {
    for seed in 0..5000_u64 {
        let mut roll = dice(seed);
        let mut e = editor(&["a|", "b", "c"]);
        let (spot, behind) = (e.spot(), e.spot());
        e.insert_pictures(spot, vec![picture(1)]).unwrap();
        let first = e.lines()[0].id;
        let (spot, next) = (e.spot_after(0), e.spot_after(0));
        // Only half of the time are lines moved.
        let of = [7, 9][roll(2)];
        let done: Vec<_> = (0..roll(7))
            .map(|_| any_act(&mut e, of, &mut roll))
            .collect();
        let others = match roll(2) {
            0 => vec![picture(2), picture(4)],
            // None of them was good.
            _ => vec![],
        };
        e.insert_pictures(behind, others).unwrap();
        let more: Vec<_> = (0..roll(3))
            .map(|_| any_act(&mut e, of, &mut roll))
            .collect();
        let apart = lines_selected(&e) == 0;
        let new = e.insert_pictures(spot, vec![picture(3)]).unwrap().start;
        let place = |is: &dyn Fn(&ft_notes_core::note::Line) -> bool| e.lines().iter().position(is);
        let there = place(&|l| l.picture() == Some(&picture(1)));
        if let (true, Some(line), Some(there)) = (apart, place(&|l| l.id == first), there) {
            let shown = show(&e);
            assert!(
                // Unless the line itself is below it by now.
                there < line || line < new && new < there,
                "{seed} {done:?} {more:?} {shown:?}"
            );
        }
        // The next one for the same place goes behind it.
        let last: Vec<_> = (0..roll(4))
            .map(|_| any_act(&mut e, of, &mut roll))
            .collect();
        e.insert_pictures(next, vec![picture(5)]).unwrap();
        if let (7, Some(one), Some(two)) = (of, line_of(&e, 3), line_of(&e, 5)) {
            let shown = show(&e);
            assert!(one < two, "{seed} {done:?} {more:?} {last:?} {shown:?}");
        }
    }
}

#[test]
fn a_copied_part_without_the_pictures_that_are_gone() {
    let part = editor(&["^a", "<7>", "<8>", "b|"]).copy();
    assert_eq!(part.only_picture(), None);
    assert_eq!(editor(&["^<7>|"]).copy().only_picture(), Some(picture(7)));
    let mut all = part.clone();
    assert!(all.keep_pictures(|_| true));
    let mut some = part;
    assert!(!some.keep_pictures(|p| *p == picture(8)));
    check(
        &["|"],
        |e| e.paste(all).unwrap(),
        &["a", "<7>", "<8>", "b|"],
    );
    check(&["|"], |e| e.paste(some).unwrap(), &["a", "<8>", "b|"]);
}

#[test]
fn req_1123_a_picture_is_in_use_while_an_undo_step_has_it() {
    let used = |e: &Editor| e.pictures().any(|p| *p == picture(7));
    let mut e = editor(&["a|"]);
    assert!(!used(&e));
    let spot = e.spot();
    e.insert_pictures(spot, vec![picture(7)]).unwrap();
    assert!(used(&e));
    back(&mut e);
    assert_eq!(show(&e), ["a|"]);
    assert!(used(&e), "undo can bring it back");
    e.undo();
    e.undo();
    assert!(used(&e), "redo can bring it back");
    e.type_text("b").unwrap();
    assert!(!used(&e));
    assert!(editor(&["^<7>|"]).copy().pictures().eq([&picture(7)]));
}

#[test]
fn req_1106_a_note_that_never_held_anything() {
    let blank = || Editor::blank(Box::new(ids(0)));
    let mut e = blank();
    enter(&mut e);
    e.switch_style(Style::Todo);
    e.paste(Fragment::from_text("\n")).unwrap();
    assert!(!e.written());
    e.type_text("a").unwrap();
    e.undo();
    assert!(e.written(), "it held something once");
    let mut e = blank();
    let spot = e.spot();
    e.insert_pictures(spot, vec![picture(7)]).unwrap();
    assert!(e.written());
    let mut e = blank();
    e.paste(Fragment::from_text("a")).unwrap();
    assert!(e.written());
    assert!(editor(&["|"]).written(), "a note that was kept");
}

#[test]
fn req_1107_names() {
    let named = |entries: &[&str]| match title(&lines(entries)) {
        Title::Words(text) => text.to_owned(),
        Title::Picture => "图片".to_owned(),
        Title::Empty => "-".to_owned(),
    };
    assert_eq!(named(&["", "<7>", "- \u{3000}", "[ ]  买菜 ", "b"]), "买菜");
    assert_eq!(named(&["", "<7>"]), "图片");
    assert_eq!(named(&["", " "]), "-");
    assert_eq!(preview(&lines(&["a", "", "<7>", " b ", "c"])), Some("b"));
    assert_eq!(preview(&lines(&["a", "<7>"])), None);
}

#[test]
fn a_place_that_does_not_exist_becomes_one_that_does() {
    let mut e = editor(&["牛|", "<7>"]);
    e.select(Selection::new(Pos::new(0, 2), Pos::new(1, 9)));
    assert_eq!(
        e.selection(),
        Selection::new(Pos::new(0, 0), Pos::new(1, 1))
    );
    e.select(Selection::at(Pos::new(9, 0)));
    assert_eq!(e.selection().caret, Pos::new(1, 1));
    e.select_all();
    assert_eq!(
        e.selection(),
        Selection::new(Pos::new(0, 0), Pos::new(1, 1))
    );
}

#[test]
fn safe_1105_debug_output_has_no_words() {
    let shown = format!("{:?}", lines(&["- 秘密"]));
    assert!(
        !shown.contains("秘密") && shown.contains("6 bytes"),
        "{shown}"
    );
}
