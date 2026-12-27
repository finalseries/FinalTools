//! Markdown files (REQ-1137, K-1113).

mod common;

use common::{lines, picture};
use ft_notes_core::export::{file_name, free_name, markdown};

fn md(entries: &[&str]) -> String {
    markdown(&lines(entries), "图").text
}

#[test]
fn k_1113_headings_lists_and_pictures() {
    let note = markdown(
        &lines(&[
            "# 周末",
            "买菜",
            "带伞",
            "- 牛奶",
            "[ ] 鸡蛋",
            "[x] 面包",
            "完",
            "<7>",
            "<8>",
            "<7>",
            "",
            "尾",
        ]),
        "周末 #1",
    );
    let text = "# 周末\n买菜  \n带伞\n- 牛奶\n- [ ] 鸡蛋\n- [x] 面包\n\n完\n\n![](<周末 %231/1.png>)\n\n![](<周末 %231/2.png>)\n\n![](<周末 %231/1.png>)\n\n尾\n";
    assert_eq!(note.text, text);
    assert_eq!(
        note.pictures,
        [
            (picture(7), "1.png".to_owned()),
            (picture(8), "2.png".to_owned())
        ]
    );
}

#[test]
fn what_markdown_would_read_as_something_else_is_escaped() {
    for (words, text) in [
        ("# a", r"\# a"),
        ("- a", r"\- a"),
        ("+ a", r"\+ a"),
        ("* a", r"\* a"),
        ("> a", r"\> a"),
        ("12. a", r"12\. a"),
        ("1) a", r"1\) a"),
        ("---", r"\---"),
        ("===", r"\==="),
        ("~~~", r"\~\~\~"),
        ("|a|", r"\|a|"),
        ("    a", "a"),
        ("<script>x</script>", r"\<script>x\</script>"),
        ("![](http://x.y/z)", r"!\[](http://x.y/z)"),
        ("a `b` *c* _d_", r"a \`b\` \*c\* \_d\_"),
        ("&lt; &#60; AT&T; R&D", r"\&lt; \&#60; AT\&T; R&D"),
        (r"\* \", r"\\\* \\"),
    ] {
        let mut note = lines(&[""]);
        note[0] =
            ft_notes_core::note::Line::new(note[0].id, ft_notes_core::note::Mark::BODY, words);
        assert_eq!(markdown(&note, "图").text, format!("{text}\n"), "{words}");
    }
    assert_eq!(md(&["# C #", "- # a"]), "# C \\#\n- \\# a\n");
}

#[test]
fn ordinary_text_stays_readable() {
    for text in [
        "a_b_c 3 * 4 = 12",
        r"C:\folder\file.txt",
        "a - b + c # d",
        "1.5 kg",
        "他说：“好”（真的）",
        "R&D 50%",
        "https://a.b/c_d?e=f&g=h",
    ] {
        assert_eq!(md(&[text]), format!("{text}\n"));
    }
    assert_eq!(md(&["- ", "[ ] ", "# "]), "-\n- [ ]\n#\n");
}

/// `-` right under a paragraph would make the paragraph a heading.
#[test]
fn an_empty_item_after_text() {
    assert_eq!(md(&["正文", "- ", "- "]), "正文\n\n-\n-\n");
    assert_eq!(md(&["<7>", "- "]), "![](<图/1.png>)\n\n-\n");
    assert_eq!(md(&["正文", "- a", "- ", "[ ] "]), "正文\n- a\n-\n- [ ]\n");
}

#[test]
fn file_names_windows_takes() {
    for (name, file) in [
        ("买菜", "买菜"),
        (r#"a/b\c:d*e?f"g<h>i|j"#, "a b c d e f g h i j"),
        (" ..a.. ", "a"),
        ("a\tb", "a b"),
        ("con", "_con"),
        ("COM1.txt", "_COM1.txt"),
        ("lpt²", "_lpt²"),
        ("COM10", "COM10"),
        ("console", "console"),
        ("???", "笔记"),
        ("", "笔记"),
    ] {
        assert_eq!(file_name(name, "笔记"), file, "{name}");
    }
    assert_eq!(file_name(&"长".repeat(500), "笔记").chars().count(), 80);
    assert_eq!(
        file_name(&format!("{} b", "a".repeat(79)), "笔记"),
        "a".repeat(79),
        "no space at the end"
    );
}

#[test]
fn req_1137_no_file_is_replaced() {
    let taken = ["a", "a (2)"];
    assert_eq!(free_name("a", |n| taken.contains(&n)), "a (3)");
    assert_eq!(free_name("b", |n| taken.contains(&n)), "b");
}
