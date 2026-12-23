//! How the words of one picture become text, and what the menus of a result
//! window do to it.
use ft_shot_core::ocr::{Area, Document, Find, Layout, Page, Tidy};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Each line: its top, then words with their left edge. Ten pixels for a
/// Latin letter, twenty for a Chinese character, twenty high.
fn page(lines: &[(f32, &[(f32, &str)])]) -> Page {
    let mut page = Page::default();
    for (top, words) in lines {
        for (left, word) in *words {
            let width: f32 = word.chars().map(|c| if c.is_ascii() { 10. } else { 20. }).sum();
            page.word(
                &wide(word),
                Area {
                    left: *left,
                    top: *top,
                    right: left + width,
                    bottom: top + 20.,
                },
            )
            .unwrap();
        }
        page.end_line();
    }
    page
}

fn text(page: &Page, layout: Layout) -> String {
    String::from_utf16(&page.text(layout).unwrap()).unwrap()
}

#[test]
fn lines_keep_the_breaks_of_the_picture() {
    let page = page(&[
        (0., &[(0., "Hello"), (60., "world")]),
        (30., &[(0., "你"), (20., "好")]),
    ]);
    assert_eq!(text(&page, Layout::Lines), "Hello world\r\n你好");
    assert_eq!(text(&page, Layout::OneLine), "Hello world 你好");
    assert_eq!(page.areas().count(), 4);
}

#[test]
fn a_page_without_a_visible_character_is_empty() {
    let mut page = Page::default();
    page.word(&wide(" \t"), Area::default()).unwrap();
    page.end_line();
    assert!(page.is_empty());
    for layout in Layout::ALL {
        assert_eq!(text(&page, layout), "");
    }
}

#[test]
fn paragraphs_join_full_lines_only() {
    let page = page(&[
        (0., &[(0., "这是第一段的第一行文字")]),
        (30., &[(0., "接着是它的第二行。")]),
        // Farther below than the lines of one paragraph.
        (100., &[(0., "第二段从这里开始一直到")]),
        (130., &[(0., "这里")]),
        // The line above has room for more, so this is a new one.
        (160., &[(0., "第三段")]),
        (190., &[(0., "1."), (30., "第一项")]),
        (220., &[(0., "2."), (30., "第二项")]),
    ]);
    assert_eq!(
        text(&page, Layout::Paragraphs),
        "这是第一段的第一行文字接着是它的第二行。\r\n第二段从这里开始一直到这里\r\n第三段\r\n1. 第一项\r\n2. 第二项"
    );
}

#[test]
fn an_indent_starts_a_paragraph() {
    let page = page(&[
        (0., &[(0., "one two three four")]),
        (30., &[(40., "five six seven")]),
        (60., &[(0., "eight")]),
    ]);
    assert_eq!(
        text(&page, Layout::Paragraphs),
        "one two three four\r\nfive six seven eight"
    );
}

#[test]
fn a_table_keeps_its_columns_even_with_an_empty_cell() {
    // The second column was reported as lines of its own.
    let page = page(&[
        (0., &[(0., "Name"), (300., "Total"), (360., "sum")]),
        (30., &[(0., "Apple"), (60., "pie")]),
        (60., &[(0., "Pear"), (300., "7")]),
        (1., &[(150., "Count")]),
        (31., &[(150., "12")]),
    ]);
    assert_eq!(
        text(&page, Layout::Table),
        "Name\tCount\tTotal sum\r\nApple pie\t12\r\nPear\t\t7"
    );
}

#[test]
fn a_piece_between_two_rows_does_not_make_them_one() {
    let page = page(&[
        (0., &[(0., "a")]),
        (20., &[(0., "b")]),
        (10., &[(200., "both")]),
    ]);
    assert_eq!(text(&page, Layout::Table), "a\tboth\r\nb");
}

#[test]
fn a_heading_over_the_table_makes_no_column() {
    let page = page(&[
        (0., &[(0., "A"), (20., "heading"), (100., "over"), (150., "everything")]),
        (30., &[(0., "a"), (100., "b"), (200., "c")]),
        (60., &[(0., "d"), (200., "f")]),
    ]);
    assert_eq!(
        text(&page, Layout::Table),
        "A heading over everything\r\na\tb\tc\r\nd\t\tf"
    );
}

#[test]
fn spaces_keep_the_indents_of_code() {
    let page = page(&[
        (0., &[(100., "if"), (130., "x")]),
        (25., &[(140., "return"), (210., "1")]),
        (90., &[(100., "end"), (200., "note")]),
    ]);
    assert_eq!(
        text(&page, Layout::Spaces),
        "if x\r\n    return 1\r\n\r\nend       note"
    );
}

#[test]
fn places_the_system_got_wrong_do_no_harm() {
    let mut page = Page::default();
    for at in [
        Area {
            left: f32::NAN,
            top: 0.,
            right: f32::INFINITY,
            bottom: 0.,
        },
        Area {
            left: 1e30,
            top: -1e30,
            right: -1e30,
            bottom: 1e30,
        },
        Area::default(),
    ] {
        page.word(&wide("字"), at).unwrap();
        page.end_line();
    }
    for layout in Layout::ALL {
        let text = text(&page, layout);
        assert_eq!(text.matches('字').count(), 3);
        assert!(text.len() < 2000);
    }
}

fn tidy(how: Tidy, text: &str) -> String {
    how.apply(&wide(text)).map_or_else(|| "same".into(), |t| String::from_utf16(&t).unwrap())
}

#[test]
fn tidying_changes_only_what_it_says() {
    assert_eq!(tidy(Tidy::BlankLines, "a\r\n\r\n \r\nb\r\n"), "a\r\nb\r\n");
    assert_eq!(tidy(Tidy::BlankLines, "a\r\nb"), "same");
    assert_eq!(tidy(Tidy::Spaces, "  a   b \r\n你 好\tc  "), "a b\r\n你好\tc");
    assert_eq!(tidy(Tidy::HalfWidth, "ＡＢｃ１２　３，"), "ABc12 3，");
    assert_eq!(tidy(Tidy::Upper, "aß中"), "ASS中");
    assert_eq!(tidy(Tidy::Lower, "ABC"), "abc");
    assert_eq!(Tidy::Upper.apply(&[0xD800, b'a' as u16]), None);
}

#[test]
fn chinese_marks_leave_numbers_and_addresses_alone() {
    assert_eq!(
        tidy(Tidy::ChineseMarks, "你好,世界(test)!版本 1.2.3, see https://a.cn/b,c 完.\r\n对吗?"),
        "你好，世界（test)!版本 1.2.3, see https://a.cn/b,c 完。\r\n对吗？".replace("test)!", "test）!")
    );
    assert_eq!(tidy(Tidy::ChineseMarks, "f(x), y.z"), "same");
    for whole in ["https://example.com/中文?x=1", "http://a.cn/甲,乙:丙(丁)", "WWW.a.cn/甲!乙"] {
        assert_eq!(tidy(Tidy::ChineseMarks, whole), "same");
    }
    assert_eq!(
        tidy(Tidy::ChineseMarks, "看(https://a.cn/中文?x=1)吗?去https://a.cn/中文?"),
        "看（https://a.cn/中文?x=1）吗？去https://a.cn/中文？"
    );
    // Without a path the sentence goes on right behind the server.
    assert_eq!(
        tidy(Tidy::ChineseMarks, "请看 https://a.cn:8443,这样对吗?请确认。去www.b.cn看看,好吗?https://例子.中国/路径?x=1"),
        "请看 https://a.cn:8443,这样对吗？请确认。去www.b.cn看看，好吗？https://例子.中国/路径?x=1"
    );
    for whole in [
        "https://a.cn?问=甲!乙",
        "https://a.cn/📄/甲?乙=1",
        "https://shop.my例子.中国?问=甲!乙",
        "https://shop.my例子.中国#甲!乙",
        &format!("https://例.{0}.{0}.com/甲?乙=1", "a".repeat(50)),
        "https://a.cn/阿尔伯特·爱因斯坦?乙=1",
        "https://a.cn/ｱ･ｲ?甲=乙!丙",
        "https://user:p$w@例子.中国?问=甲!乙",
        "https://例子.中国?问=甲!乙",
        "https://例子.中国#甲!乙",
        "www.例子.中国?问=甲!乙",
        "https://a例子.中国:8443?问=甲!乙",
        "https://例子.cn?问=甲!乙",
        "https://[::1]/甲?乙=1",
        "https://[2001:db8::1]:8443?甲=乙!丙",
        "http://127.0.0.1:80/甲?乙=1",
        "http://localhost:8080/甲?乙=1",
        "http://名:12@例子.中国/甲?乙=1",
        "http://a.b:12.3@example.com/甲?乙=1",
        "http://a.bc:12@例子.中国?甲=乙!丙",
        "http://a:b@[fe80::1%25eth0]:80/甲?乙=1",
        &format!("http://{}@example.com/甲?乙=1", "a".repeat(1001)),
    ] {
        assert_eq!(tidy(Tidy::ChineseMarks, whole), "same");
    }
    assert_eq!(
        tidy(Tidy::ChineseMarks, "http://127.0.0.1看看,好吗?https://[::1]看看,好吗?https://[甲?乙"),
        "http://127.0.0.1看看，好吗？https://[::1]看看，好吗？https://[甲？乙"
    );
    assert_eq!(
        tidy(Tidy::ChineseMarks, "http://localhost:8080看看?请确认http://localhost看看?请 http://例子.中国:80看看?请"),
        "http://localhost:8080看看？请确认http://localhost看看？请 http://例子.中国:80看看？请"
    );
}

fn found(what: Find, text: &str) -> Vec<String> {
    let text = wide(text);
    let ranges = what.all(&text);
    ranges.into_iter().map(|r| String::from_utf16(&text[r]).unwrap()).collect()
}

#[test]
fn links_end_where_the_sentence_goes_on() {
    assert_eq!(
        found(Find::Link, "见https://a.cn/x?q=1&b=(2)。(http://b.com/) WWW.c.org, xhttp://no www."),
        ["https://a.cn/x?q=1&b=(2)", "http://b.com/", "WWW.c.org"]
    );
    assert_eq!(found(Find::Link, "https://a.cn/(x)).] https://b.cn/[1](2)]"), ["https://a.cn/(x)", "https://b.cn/[1](2)"]);
}

#[test]
fn links_are_whole_in_any_script() {
    let text = "😀https://a.cn/中文?x=1。见https://例子.中国/路径 或（https://例子.中国?问=甲!乙）https://a.cn/📄/甲，https://u:p$w@b.cn/";
    assert_eq!(
        found(Find::Link, text),
        ["https://a.cn/中文?x=1", "https://例子.中国/路径", "https://例子.中国?问=甲!乙", "https://a.cn/📄/甲", "https://u:p$w@b.cn/"]
    );
    assert_eq!(found(Find::Link, "https://a.cn看看"), ["https://a.cn"]);
    // A quotation mark or a bracket of any kind is around it.
    for (open, close) in ["«»", "‹›", "„“", "‘’", "《》", "【】", "＂＂", "｢｣", "［］"].map(|p| (p.chars().next().unwrap(), p.chars().last().unwrap())) {
        assert_eq!(found(Find::Link, &format!("{open}https://a.cn/page{close}")), ["https://a.cn/page"]);
    }
    // Half of a pair ends one, and is one unit.
    let mut text = wide("https://a.cn/甲");
    text.push(0xD83D);
    text.extend(wide("www.b.cn"));
    assert_eq!(Find::Link.all(&text), [0..14, 15..23]);
}

#[test]
fn links_side_by_side_stay_apart() {
    assert_eq!(found(Find::Link, "(https://a.cn/)(https://b.cn/)"), ["https://a.cn/", "https://b.cn/"]);
    assert_eq!(found(Find::Link, "[https://a.cn/x[1]](www.b.cn)"), ["https://a.cn/x[1]", "www.b.cn"]);
}

/// Counted anew for each bracket, this would take minutes.
#[test]
fn a_long_text_full_of_links_takes_no_time() {
    let text = format!("https://a.cn/{}", ")".repeat(400_000));
    let start = std::time::Instant::now();
    assert_eq!(found(Find::Link, &text), ["https://a.cn/"]);
    assert_eq!(tidy(Tidy::ChineseMarks, &text), "same");
    for part in ["www.a.cn看", "www.a:1看", "www.a:1.", "www.看", "http://[", "www.a&"] {
        assert_eq!(tidy(Tidy::ChineseMarks, &part.repeat(3_000)), "same");
        found(Find::Link, &part.repeat(3_000));
    }
    assert!(start.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn mails_need_a_domain() {
    assert_eq!(
        found(Find::Mail, "写给 a.b+c@mail.example.com. 或x@y @z.com q@w.c 😀me@d.io"),
        ["a.b+c@mail.example.com", "me@d.io"]
    );
    assert_eq!(
        found(Find::Mail, "+sales@a.cn -x@a.cn %y@a.cn _z@a.cn ..q@a.cn"),
        ["+sales@a.cn", "-x@a.cn", "%y@a.cn", "_z@a.cn", "q@a.cn"]
    );
}

#[test]
fn a_part_of_a_mail_address_is_none() {
    assert_eq!(
        found(Find::Mail, "o'neil@example.org 'me@d.io' **a&b@c.cn** MAIL=me@d.io 写给me@d.io看"),
        ["o'neil@example.org", "me@d.io", "a&b@c.cn", "me@d.io", "me@d.io"]
    );
    assert_eq!(found(Find::Mail, "me@d.org×2 2×me@d.org"), ["me@d.org", "me@d.org"]);
    assert_eq!(found(Find::Mail, "a@d.org&b@d.org a&b@d.org"), ["a@d.org", "b@d.org", "a&b@d.org"]);
    assert!(found(Find::Mail, "joséa@example.org me@a.exämple.org me@a.examplé me@a.example\u{301} jose\u{301}a@example.org").is_empty());
}

#[test]
fn a_date_or_an_amount_is_no_phone_number() {
    assert!(found(Find::Phone, "13812345678.90 010-12345678.5 +86 13812345678.90").is_empty());
    assert_eq!(found(Find::Phone, "请打13812345678. 或010-12345678."), ["13812345678", "010-12345678"]);
    assert_eq!(
        found(
            Find::Phone,
            "13812345678 138-1234-5678 010-12345678 +1 415 555 0100, 2026-12-23 12345678901234 1,381.23 A13812345678 95588 5 0571-8765 4321 1"
        ),
        ["13812345678", "138-1234-5678", "010-12345678", "+1 415 555 0100", "0571-8765 4321"]
    );
    assert_eq!(
        found(Find::Phone, "+1 202 555 0123 010-12345678 +852 2123 4567 138 1234 5678 +86 138 1234 5678 +44 20 7946 0958"),
        ["+1 202 555 0123", "010-12345678", "+852 2123 4567", "138 1234 5678", "+86 138 1234 5678", "+44 20 7946 0958"]
    );
    // The middle of two numbers can look like one of its own.
    assert_eq!(found(Find::Phone, "+86 138 1234 0100 138 1234 5678"), ["+86 138 1234 0100", "138 1234 5678"]);
    assert_eq!(
        found(Find::Phone, "+86 138 1234 0100 138 1234 5678 010 1234 5678 7"),
        ["+86 138 1234 0100", "138 1234 5678", "010 1234 5678"]
    );
    assert_eq!(found(Find::Phone, "+1 202 555 0123 95588"), ["+1 202 555 0123"]);
}

#[test]
fn a_new_layout_is_no_edit_of_the_user() {
    let mut doc = Document::new(wide("a\r\nb")).unwrap();
    doc.edited(&wide("a b")).unwrap();
    assert!(doc.dirty());
    doc.keep().unwrap();
    assert!(!doc.dirty() && doc.can_undo());
}

/// Undo steps of one letter each become one as they are typed.
#[test]
fn a_step_that_was_ended_takes_no_more_letters() {
    let mut doc = Document::new(wide("")).unwrap();
    doc.edited(&wide("A")).unwrap();
    doc.end_step();
    doc.edited(&wide("AB")).unwrap();
    doc.end_step();
    doc.edited(&wide("ABC")).unwrap();
    doc.edited(&wide("ABCD")).unwrap();
    for left in ["AB", "A", ""] {
        doc.undo().unwrap();
        assert!(doc.text() == wide(left));
    }
}
