//! Finding notes (REQ-1130, REQ-1131).

mod common;

use common::lines;
use ft_common::matcher::Matcher;
use ft_notes_core::search::{marks, Index, Query};

/// The marked parts, `line:text`; `None` when the note does not match. The two ways of asking must agree.
fn found(entries: &[&str], query: &str) -> Option<Vec<String>> {
    let (lines, mut m) = (lines(entries), Matcher::new());
    let q = Query::parse(query).expect("something to look for");
    let marks = marks(&lines, &q, &mut m);
    assert_eq!(
        Index::new(&lines).matches(&q, &mut m),
        !marks.is_empty(),
        "{entries:?} {query}"
    );
    let text = |f: &ft_notes_core::search::Found| {
        format!(
            "{}:{}",
            f.line,
            &lines[f.line].words().unwrap().text[f.range.clone()]
        )
    };
    (!marks.is_empty()).then(|| marks.iter().map(text).collect())
}

fn some(marks: &[&str]) -> Option<Vec<String>> {
    Some(marks.iter().map(|m| (*m).to_owned()).collect())
}

#[test]
fn names_match_as_names_do() {
    let note = &["", "- 买牛奶", "再说"];
    assert_eq!(found(note, "牛奶"), some(&["1:牛奶"]));
    assert_eq!(found(note, "mainiu"), some(&["1:买牛"]));
    assert_eq!(found(note, "mnn"), some(&["1:买牛奶"]));
    assert_eq!(
        found(note, "zaishuo"),
        None,
        "readings are for the name only"
    );
    assert_eq!(found(&["  Buy Milk", "x"], "bm"), some(&["0:B", "0:M"]));
    assert_eq!(
        found(&["  Buy Milk", "x"], "buymilk"),
        some(&["0:Buy Milk"]),
        "white space left out, as in names"
    );
    assert_eq!(
        found(&["x", "buy milk"], "buymilk"),
        None,
        "but not in the content"
    );
}

#[test]
fn content_matches_whatever_its_case_and_width() {
    let note = &[
        "标题",
        "Ｈｅｌｌｏ，　World！ hello, world!",
        "[ ] İstanbul",
    ];
    let both = some(&["1:Ｈｅｌｌｏ，　World！", "1:hello, world!"]);
    assert_eq!(found(note, " HELLO, world! "), both);
    assert_eq!(found(note, "ｈｅｌｌｏ，　ｗｏｒｌｄ！"), both);
    assert_eq!(found(note, "stan"), some(&["2:stan"]));
    assert_eq!(
        found(note, "i"),
        some(&["2:İ"]),
        "one letter that folds to two"
    );
    assert_eq!(
        found(note, "标题 Hello"),
        None,
        "a match does not cross lines"
    );
    assert_eq!(found(note, "a\nb"), None);
}

#[test]
fn every_place_is_marked_in_order() {
    assert_eq!(
        found(&["mm", "ab", "- xabab", "<7>", "b"], "ab"),
        some(&["1:ab", "2:ab", "2:ab"])
    );
    assert_eq!(
        found(&["", "买牛奶", "m 和 M"], "m"),
        some(&["1:买", "2:m", "2:M"]),
        "the name's own match is in its place"
    );
}

#[test]
fn pictures_and_empty_notes_match_nothing() {
    assert_eq!(found(&["<7>", ""], "7"), None);
    assert!(Query::parse(" \u{3000}\n").is_none());
}

#[test]
fn a_name_is_marked_where_it_matches_first() {
    assert_eq!(
        found(&["Buy Milk buymilk"], "buymilk"),
        some(&["0:Buy Milk", "0:buymilk"])
    );
    assert_eq!(
        found(&["  a aa"], "aa"),
        some(&["0:a aa"]),
        "two that overlap are one"
    );
    assert_eq!(found(&["牛奶 牛奶"], "牛奶"), some(&["0:牛奶", "0:牛奶"]));
}

#[test]
fn letters_with_more_than_two_forms() {
    let note = &["x", "ΟΣ οσ ος"];
    for query in ["ΟΣ", "οσ", "ος"] {
        assert_eq!(found(note, query), some(&["1:ΟΣ", "1:οσ", "1:ος"]));
    }
    for query in ["Straße", "STRAẞE", "STRASSE"] {
        let all = some(&["1:Straße", "1:STRAẞE", "1:STRASSE"]);
        assert_eq!(found(&["x", "Straße STRAẞE STRASSE"], query), all);
    }
}

/// Names longer than the part that is indexed for readings.
#[test]
fn long_names() {
    let long = format!("买{}牛奶", "，".repeat(300));
    assert_eq!(
        found(&[&long], "mnn"),
        some(&["0:买", "0:牛奶"]),
        "the part that is indexed has too little in it"
    );
    assert_eq!(found(&[&long], "mnx"), None);
    let words = "牛奶".repeat(300);
    assert_eq!(found(&[&words], "nnnn"), some(&["0:牛奶牛奶"]));
    assert_eq!(
        found(&[&words], &"n".repeat(200)).map(|m| m[0].chars().count()),
        Some(202)
    );
    assert_eq!(found(&[&words], &"n".repeat(601)), None);
    // One very long word is one initial.
    let word = format!("B{} Milk", "u".repeat(127));
    assert_eq!(found(&[&word], "bm"), some(&["0:B", "0:M"]));
    // Han and Latin together match only whole (01, REQ-46): the beginning of a long name is not the whole of it.
    let mixed = format!("牛奶a{}", "b".repeat(200));
    assert_eq!(found(&[&mixed], &format!("nna{}", "b".repeat(125))), None);
    assert!(found(&[&mixed], &format!("nna{}", "b".repeat(200))).is_some());
}
