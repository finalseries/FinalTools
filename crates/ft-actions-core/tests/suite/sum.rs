//! 计算 (spec 2.9: REQ-338 to REQ-346, SAFE-308, K-28 to K-36). The expected values were worked out from the spec with
//! exact fractions, never copied from what the code gives.

use ft_actions_core::action::Action;
use ft_actions_core::content::{Attached, Context, FileRef, FrontWindow, ItemKind, WindowKind};
use ft_actions_core::offer::{offer, ContentAction, Offer};
use ft_actions_core::registry::{ContentKind, CONTENT};
use ft_actions_core::settings::ActionSettings;
use ft_actions_core::sum::{reckon, Sum};
use ft_common::lang::{with, Lang};

/// What is typed, what is shown, and whether it was rounded. What is copied is what is shown without its commas.
type Row = (&'static str, &'static str, bool);

/// REQ-340: brackets, percent, powers from the right, signs, then `*` and `/`, then `+` and `-` from the left.
const ORDER: &[Row] = &[
    ("1+2*3", "7", false), ("(1+2)*3", "9", false), ("2*(3+4)*5", "70", false), ("100-20-30", "50", false),
    ("10-2-3", "5", false), ("100/2*5", "250", false), ("2/4/2", "0.25", false), ("6/4/2", "0.75", false),
    ("-2^2", "-4", false), ("(-2)^2", "4", false), ("(-2)^3", "-8", false), ("2^3^2", "512", false),
    ("(2^3)^2", "64", false), ("5-2^2", "1", false), ("2*3^2", "18", false), ("2*-2^2", "-8", false),
    ("2^-1", "0.5", false), ("-2^-2", "-0.25", false), ("2^-1^2", "0.5", false), ("2^0", "1", false),
    ("2^(4/2)", "4", false), ("200%^2", "4", false), ("2^200%", "4", false), ("2^(50%*4)", "4", false),
    ("((((1+1))))", "2", false),
];

/// REQ-339: groups of three, units and joined units, both signs, every spelling of an operator, full-width forms, spaces.
const WRITTEN: &[Row] = &[
    (".5+.5", "1", false), ("0.5*3", "1.5", false), ("0+1", "1", false), ("1,299.50*2", "2,599", false),
    ("1,000,000+1", "1,000,001", false), ("12,345-345", "12,000", false), ("5*3百", "1,500", false),
    ("2千+1", "2,001", false), ("1.5万+0", "15,000", false), ("1亿+1", "100,000,001", false),
    ("3千万+0", "30,000,000", false), ("2百万*1", "2,000,000", false), ("1万亿+1", "1,000,000,000,001", false),
    ("1,000万+1", "10,000,001", false), ("1.5萬+1", "15,001", false), ("2億-1", "199,999,999", false),
    ("3千萬+0", "30,000,000", false), (".5万*2", "10,000", false), ("7−2", "5", false), ("3×4", "12", false),
    ("12÷5", "2.4", false), ("2**3", "8", false), ("2**3**2", "512", false), ("-5+3", "-2", false),
    ("+5+3", "8", false), ("2--3", "5", false), ("2+-3", "-1", false), ("2*-3", "-6", false), ("2*+3", "6", false),
    ("-1万+1", "-9,999", false), ("−5−3", "-8", false), ("１２＋３", "15", false),
    ("１，２９９．５０＊２", "2,599", false), ("７－２", "5", false), ("８／５", "1.6", false),
    ("２＾３", "8", false), ("２＊＊３", "8", false), ("２００＋１５％", "230", false),
    ("（１＋２）＊３", "9", false), (" 1  +  2 ", "3", false), ("( 1 + 2 ) * 3", "9", false),
    ("200 + 15 %", "230", false), ("2 ^ 3", "8", false), ("2 ** 3", "8", false), ("2 * - 3", "-6", false),
];

/// REQ-341: a percentage added to or taken from what is on its left in the same brackets, and where it is a plain number.
const PERCENT: &[Row] = &[
    ("200+15%", "230", false), ("200-15%", "170", false), ("200*15%", "30", false), ("100+50*10%", "105", false),
    ("10%+5%", "0.15", false), ("200+(15%)", "200.15", false), ("50%*200", "100", false), ("200/50%", "400", false),
    ("200+15%*2", "200.3", false), ("200+2*15%", "200.3", false), ("200+15%/3", "200.05", false),
    ("200+15%^2", "200.0225", false), ("200+10%+10%", "242", false), ("200-10%-10%", "162", false),
    ("100-50%+50%", "75", false), ("200+15%+10", "240", false), ("1+2*3+10%", "7.7", false),
    ("(100+20)+10%", "132", false), ("100-20-10%", "72", false), ("(200+15%)*2", "460", false),
    ("100*(1+5%)", "105", false), ("1000+(20-10%)", "1,018", false), ("200+(10+5)%", "230", false),
    ("200+15.5%", "231", false), ("200+1,000%", "2,200", false), ("50%+1", "1.5", false),
    ("10%-5%+1%", "0.06", false), ("10%+5%+200", "200.15", false), ("10%+200+10%", "220.11", false),
    ("200+(15%)+10%", "220.165", false), ("2*10%+5%", "0.21", false),
];

/// REQ-342: a space or an `=` asks for the sum, and what is no day, month and year is one anyway.
const NODATE: &[Row] = &[
    ("2026-12-31=", "1,983", false), ("2026-12-31 =", "1,983", false), ("2026 - 12 - 31", "1,983", false),
    ("2026 -12-31", "1,983", false), ("12/31/2026=", "0.000191064547973124", true),
    ("12 / 31 / 2026", "0.000191064547973124", true), ("2026-13-31", "1,982", false), ("2026-12-32", "1,982", false),
    ("2026-0-31", "1,995", false), ("1899-12-31", "1,856", false), ("2100-12-31", "2,057", false),
    ("2026-31-12", "1,983", false), ("13/13/2026", "0.000493583415597236", true),
    ("32/12/2026", "0.00131622244159263", true), ("12-25-26", "-39", false),
    ("2026-12/31", "2,025.61290322581", true), ("2026/12-31", "137.833333333333", true),
    ("2026-12-31+1", "1,984", false), ("2026-12", "2,014", false), ("(2026-12-31)", "1,983", false),
    ("2026.5-12-31", "1,983.5", false),
];

/// REQ-343: exact until shown; at most 15 significant digits when there are decimals, and a whole part is never rounded.
const EXACT: &[Row] = &[
    ("128*1.13", "144.64", false), ("0.1+0.2", "0.3", false), ("1/3*3", "1", false),
    ("10/3", "3.33333333333333", true), ("1/3", "0.333333333333333", true), ("2/3", "0.666666666666667", true),
    ("-2/3", "-0.666666666666667", true), ("1/300", "0.00333333333333333", true),
    ("1000/3", "333.333333333333", true), ("1.50+1", "2.5", false), ("1/8", "0.125", false),
    ("1/1024", "0.0009765625", false), ("1.23456789012345+0", "1.23456789012345", false),
    ("1.234567890123454+0", "1.23456789012345", true), ("1.234567890123445+0", "1.23456789012345", true),
    ("-1.234567890123445-0", "-1.23456789012345", true), ("0.123456789012345+0", "0.123456789012345", false),
    ("0.1234567890123456+0", "0.123456789012346", true), ("0.00123456789012345+0", "0.00123456789012345", false),
    ("9.999999999999999+0", "10", true), ("1.000000000000001+0", "1", true),
    ("12345678901234.5+0", "12,345,678,901,234.5", false), ("12345678901234.56+0", "12,345,678,901,234.6", true),
    ("123456789012345+0.25", "123,456,789,012,345", true),
    ("123456789012345678+0.25", "123,456,789,012,345,678", true),
    ("99999999999999999999+1", "100,000,000,000,000,000,000", false),
    ("2^100", "1,267,650,600,228,229,401,496,703,205,376", false), ("10^20+1-10^20", "1", false),
    ("1/3+1/3+1/3", "1", false), ("2^0-1", "0", false), ("0*-5", "0", false), ("1-1", "0", false),
];

/// REQ-344: the largest and smallest results, and steps of 1,000 digits on the way to a small one.
const LIMITS: &[Row] = &[
    ("10^39", "1,000,000,000,000,000,000,000,000,000,000,000,000,000", false),
    ("10^40-1", "9,999,999,999,999,999,999,999,999,999,999,999,999,999", false),
    ("10^40-0.6-0.9", "9,999,999,999,999,999,999,999,999,999,999,999,999,999", true),
    ("1-10^40", "-9,999,999,999,999,999,999,999,999,999,999,999,999,999", false),
    ("10^-40", "0.0000000000000000000000000000000000000001", false),
    ("0-10^-40", "-0.0000000000000000000000000000000000000001", false), ("10^999/10^999", "1", false),
    ("10^-999*10^999", "1", false), ("2^3000/2^2999", "2", false),
    ("10^41/10^2", "1,000,000,000,000,000,000,000,000,000,000,000,000,000", false),
    ("10^-41*10^2", "0.000000000000000000000000000000000000001", false), ("10^50-10^50", "0", false),
];

fn sum(text: &str) -> Sum {
    reckon(text).unwrap_or_else(|| panic!("{text:?} is a sum"))
}

/// Every row that comes out wrong, so that one run tells them all.
fn check(rows: &[Row]) {
    let mut wrong = Vec::new();
    for &(typed, shown, rounded) in rows {
        let got = reckon(typed).map(|s| (s.shown(), s.plain().to_owned(), s.rounded()));
        let expected = (shown.to_owned(), shown.replace(',', ""), rounded);
        if got.as_ref() != Some(&expected) {
            wrong.push(format!("{typed:?}: expected {expected:?}, got {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

fn check_none<T: AsRef<str>>(texts: &[T]) {
    let wrong: Vec<String> = texts
        .iter()
        .filter_map(|t| reckon(t.as_ref()).map(|s| format!("{:?}: expected nothing, got {}", t.as_ref(), s.shown())))
        .collect();
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn req_340_the_order_of_a_sum() {
    check(ORDER);
}

#[test]
fn req_339_how_numbers_and_signs_are_written() {
    check(WRITTEN);
}

#[test]
fn req_341_k32_adding_a_percentage() {
    check(PERCENT);
}

#[test]
fn req_342_k31_a_sum_that_is_no_date() {
    check(NODATE);
}

#[test]
fn req_343_k28_k29_exact_until_it_is_shown() {
    check(EXACT);
}

#[test]
fn req_344_the_largest_and_smallest_results() {
    check(LIMITS);
}

/// REQ-338: a number alone, brackets that do not pair, an operator at the end, and any other text.
#[test]
fn req_338_k30_k34_what_is_no_sum() {
    check_none(&[
        // K-30, but for `1/0`, which has a test of its own.
        "2048", "7-zip", "100+", "(1+2", "-5", "50%", "192.168.1.1/24", "0571-8888",
        // K-34, and other text beside a sum.
        "(100+20)*3 usd", "1+1 kg", "$5+1", "¥5+1", "sum 1+1", "3x4", "1e5+1", "5!", "5²+1", "三+2", "[1+2]*3", "1+1;",
        "1+1?",
        // No operator, however it is dressed.
        "", " ", "=", "5=", "(5)", "(-5)", "50%=", "1,299.50", "1.5万", "3千万", "+5", "(50%)",
        // Half typed, or put together wrongly.
        "1+", "1 + ", "1+1+", "1/", "2*", "2**", "2^", "1-", "1+(", "1+(2", "1+2)", "(1+2))", "()", "1+()", ")1+2(",
        "(", "+", "-", "*2",
        "/2", "^2", "1+*2", "1*/2", "2***3", "2* *3", "1+%", "%", "%5+1", "1+=", "=1+1", "1+1==", "1=1", "1+1=2",
        // Two values with no operator between them.
        "1 2+3", "1+2 3", "2(3)", "(1)(2)", "(1+2)3", "7%3", "7 % 3", "50%%+1", "50%5+1",
        // More than one sign.
        "1---1", "--1+2", "+-1+2", "1+--2",
        // Several lines are no sum, and neither is one of them.
        "1+1\n2+2", "1+\n2", "1+\r\n1",
    ]);
}

/// REQ-339: a group of the wrong size, a leading zero, and a unit in the wrong place are no numbers, and what holds one is no
/// sum.
#[test]
fn req_339_what_is_no_number() {
    check_none(&[
        "12,34+1", "1,23+1", "1234,567+1", "1,2345+1", "1,234,56+1", "1,,000+1", ",123+1", "1,+1", "1,000,+1",
        "0,123+1", "1.234,567+1", "1, 299+1",
        "１２，３４＋１", "007+1", "1+007", "0571+1", "00+1", "00.5+1", "01-02", "-007+1", "００７＋１", "1.2.3+1",
        "1..2+1", ".+1", "1 .5+1", "万+1", "1+万",
        "3千5百+1", "１。５+1", "١+١",
    ]);
}

/// REQ-338, REQ-339: things people type into the box that are not meant as sums, and hold something no sum holds.
#[test]
fn text_that_only_looks_like_a_sum() {
    check_none(&[
        // Telephone numbers.
        "0571-88888888", "010-12345678", "138-0013-8000", "138 0013 8000", "+86 138 0013 8000", "+8613800138000",
        "(0571)88888888", "(010) 1234-5678",
        "+1 (555) 010-9999",
        // Versions and addresses.
        "1.2.3", "1.2.3-4", "1.2.3+4", "v1.2-3", "10.0.0.0/8", "192.168.1.1", "192.168.1.1-192.168.1.9",
        "127.0.0.1:8080", "::1/128",
        // Paths and file names.
        "/1/2", "1/2/", "1//2", r"D:\1-2", "D:/1/2", "./1/2", "~/1/2", r"\\1\2", "1-2.txt", "1+1.xlsx",
        "2026-12-31.log", "(1).txt", "report (1+1)",
        // Dates and times.
        "2026-01-05", "2026/01/05", "01/05/2026", "2026-12-31 10:30", "12:30-13:30", "12月31日", "2026-12-31T10:30",
        // Others.
        "C++", "c#", "a+b", "1+a", "-h", "--1", "https://1/2", "#1-2", "1&2", "1,2,3",
    ]);
}

/// REQ-342: year month day, month day year and day month year, with either separator, at both ends of each range.
#[test]
fn req_342_k31_a_date_is_no_sum() {
    check_none(&[
        "2026-12-31", "2026/12/31", "12/31/2026", "12-31-2026", "31/12/2026", "31-12-2026", "2026-1-5", "2026/1/5",
        "1/5/2026", "5-1-2026",
        "1900-1-1", "2099-12-31", "1/1/1900", "31/12/2099", "2026-2-31", " 2026-12-31 ", "２０２６－１２－３１",
        "１２／３１／２０２６",
    ]);
}

/// REQ-344: division by zero, an exponent that is no whole number, results out of range, and steps too large to work out.
#[test]
fn req_344_k30_a_sum_without_a_result() {
    check_none(&[
        "1/0", "0/0", "1/0.0", "1/(1-1)", "5/0%", "0*(1/0)", "0^-1", "1/(2-1-1)+5", "4^0.5", "2^1.5", "2^(1/2)",
        "2^50%", "4^-0.5", "1^0.5", "2^(1/3*2)",
        "10^40", "0-10^40", "-10^40", "10^40+0.5", "10^40-0.5", "0.5-10^40", "10^20*10^20", "10^39*10", "1万亿^4", "10^-41", "10^-40/2",
        "-10^-41", "1/10^41", "1/(3*10^40)",
        "9^9^9", "9^9^9^9", "2^-9^9^9", "2^99999999999999999999", "2^-99999999999999999999", "9^9^9-9^9^9",
    ]);
}

/// REQ-344: no text makes it fail or fall over, whatever it answers.
#[test]
fn req_344_hostile_text_only_ever_lacks_a_result() {
    let deep = |open: &str, close: &str, n: usize| format!("{}1+1{}", open.repeat(n), close.repeat(n));
    for (text, right) in [
        (deep("(", ")", 50_000), "2"),
        (format!("1{}", "+1".repeat(50_000)), "50001"),
        (format!("1{}", "^1".repeat(50_000)), "1"),
        (format!("1{}", "-1%".repeat(3_000)), ""),
        (format!("1{}", "/3".repeat(20_000)), ""),
        (format!("{}+1", "9".repeat(50_000)), ""),
        (format!("1+0.{}1", "0".repeat(50_000)), "1"),
        (format!("1+1{}", "千".repeat(20_000)), ""),
        ("1^99999999999999999999999".into(), "1"),
        ("(0-1)^99999999999999999999999".into(), "-1"),
        ("0^99999999999999999999999".into(), "0"),
    ] {
        if let Some(sum) = reckon(&text) {
            assert!(right.is_empty() || sum.plain() == right, "{} bytes: {}", text.len(), sum.plain());
        }
    }
    // Any depth, so that a limit on the length does not hide one that is too deep for the stack.
    for n in [99, 200, 500, 1_000, 2_000, 5_000, 10_000] {
        for (text, right) in [
            (deep("(", ")", n), "2"),
            (deep("1+(", ")", n), &*(n + 2).to_string()),
            (deep("-(", ")", n), if n % 2 == 0 { "2" } else { "-2" }),
            (format!("1{}", "^1".repeat(n)), "1"),
            (format!("1{}", "^-1".repeat(n)), "1"),
        ] {
            assert!(reckon(&text).is_none_or(|sum| sum.plain() == right), "{n}: {}", &text[..6]);
        }
    }
    check_none(&["(".repeat(100_000), "1+".repeat(50_000), format!("{}1", "-".repeat(100_000)), "%".repeat(100_000)]);
}

/// REQ-338: at least 200 characters, counted as characters and not as bytes.
#[test]
fn req_338_a_sum_of_200_characters() {
    let plus_ones = |ten: &str, one: &str| format!("{ten}{}", one.repeat(99));
    for (text, comes_to) in [
        (plus_ones("10", "+1"), "109"),
        (plus_ones("１０", "＋１"), "109"),
        (format!("{}1+10{}", "(".repeat(98), ")".repeat(98)), "11"),
        (format!("1{}+1", " ".repeat(197)), "2"),
        (format!("1.{}1+1", "0".repeat(195)), "2"),
    ] {
        assert_eq!(text.chars().count(), 200, "{text}");
        assert_eq!(sum(&text).plain(), comes_to, "{text}");
    }
}

/// REQ-310, REQ-338: the white space around a sum is taken off first, so it never makes the sum too long.
#[test]
fn req_310_white_space_around_a_sum_does_not_count() {
    for blank in [" ", "\u{3000}", "\r\n"].map(|blank| blank.repeat(100_000)) {
        for text in [format!("{blank}1+1"), format!("1+1{blank}"), format!("{blank}1+1={blank}")] {
            assert_eq!(sum(&text).line(), "1+1 =", "{} bytes", text.len());
        }
        check_none(&[&blank, &format!("{blank}2026-12-31{blank}")]);
    }
    assert_eq!(sum(&format!("1+1{}=", " ".repeat(100_000))).line(), "1+1 =");
}

/// REQ-338: every line break ends the one line, Unicode's included.
#[test]
fn req_338_a_sum_is_on_one_line() {
    for brk in ['\n', '\u{b}', '\u{c}', '\r', '\u{85}', '\u{2028}', '\u{2029}'] {
        check_none(&[format!("1+1{brk}2+2"), format!("1+{brk}1"), format!("1{brk}+1")]);
    }
}

/// REQ-338: the result follows the text as it is typed.
#[test]
fn req_338_the_result_follows_the_text() {
    let steps =
        [("1", None), ("12", None), ("12*", None), ("12*3", Some("36")), ("12*34", Some("408")), ("12*34+", None), ("12*34+(", None)];
    for (typed, comes_to) in steps {
        assert_eq!(reckon(typed).map(|s| s.plain().to_owned()).as_deref(), comes_to, "{typed:?}");
    }
}

/// REQ-343, REQ-345, REQ-346, K-28, K-29, K-31, K-33: what is shown, the line under it, and what is copied.
#[test]
fn req_345_req_346_what_is_shown_and_what_is_copied() {
    let rows = [
        ("128*1.13", "144.64", "128*1.13 =", "144.64"),
        ("0.1+0.2", "0.3", "0.1+0.2 =", "0.3"),
        ("1/3*3", "1", "1/3*3 =", "1"),
        ("10/3", "3.33333333333333", "10/3 ≈", "3.33333333333333"),
        ("10/3=", "3.33333333333333", "10/3 ≈", "3.33333333333333"),
        ("1000000/3", "333,333.333333333", "1000000/3 ≈", "333333.333333333"),
        ("2026-12-31=", "1,983", "2026-12-31 =", "1983"),
        ("（1.5万＋2,000）×３", "51,000", "（1.5万＋2,000）×３ =", "51000"),
        ("  1 +  1  =  ", "2", "1 +  1 =", "2"),
        ("1234567+0.5", "1,234,567.5", "1234567+0.5 =", "1234567.5"),
        ("-2^2", "-4", "-2^2 =", "-4"),
        ("0-123", "-123", "0-123 =", "-123"),
        ("0-1234.5678", "-1,234.5678", "0-1234.5678 =", "-1234.5678"),
        ("1000-1", "999", "1000-1 =", "999"),
        ("999+1", "1,000", "999+1 =", "1000"),
    ];
    for (typed, shown, line, plain) in rows {
        let sum = sum(typed);
        assert_eq!((sum.shown().as_str(), sum.line().as_str(), sum.plain()), (shown, line, plain), "{typed:?}");
        assert_eq!(line.rsplit_once(' ').map(|(text, _)| text), Some(sum.text()), "{typed:?}");
    }
}

/// SAFE-308: the number shown is the number copied, which is plain ASCII with no `-0` and no zeros at the end.
#[test]
fn safe_308_the_number_shown_is_the_number_copied() {
    for (typed, ..) in [ORDER, WRITTEN, PERCENT, NODATE, EXACT, LIMITS].concat() {
        let sum = sum(typed);
        let plain = sum.plain();
        assert_eq!(sum.shown().replace(',', ""), plain, "{typed:?}");
        assert!(plain.chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | '.')), "{typed:?}: {plain}");
        assert!(plain != "-0" && !plain.ends_with('.') && !(plain.contains('.') && plain.ends_with('0')), "{typed:?}: {plain}");
    }
}

/// SAFE-308: an action in a log line tells neither the sum nor the result.
#[test]
fn safe_308_debug_shows_neither_sum_nor_result() {
    let calculate = typed("128*1.13").1.remove(0);
    for text in [
        format!("{:?}", sum("128*1.13")),
        format!("{:#?}", sum("128*1.13")),
        format!("{calculate:?}"),
        format!("{:?}", Action::Content(calculate.clone())),
        format!("{:?}", offer(&Context { attached: None, typed: "128*1.13", window: None }, &calculate_only())),
    ] {
        for secret in ["128", "1.13", "144", "64", "*"] {
            assert!(!text.contains(secret), "{secret}: {text}");
        }
    }
}

fn calculate_only() -> ActionSettings {
    let disabled = CONTENT.iter().filter(|row| row.kind != ContentKind::Calculate).map(|row| row.kind.into()).collect();
    ActionSettings { disabled, ..ActionSettings::default() }
}

/// `searched` and `after` for typed text with nothing attached.
fn typed(text: &str) -> (Vec<ContentAction>, Vec<ContentAction>) {
    query(None, text, None, &ActionSettings::default())
}

fn query(
    attached: Option<&Attached>,
    typed: &str,
    window: Option<&FrontWindow>,
    settings: &ActionSettings,
) -> (Vec<ContentAction>, Vec<ContentAction>) {
    match offer(&Context { attached, typed, window }, settings) {
        Offer::Query { searched, after } => (searched, after),
        other => panic!("{other:?}"),
    }
}

fn kinds(list: &[ContentAction]) -> Vec<ContentKind> {
    list.iter().map(ContentAction::kind).collect()
}

const ON_A_SUM: [ContentKind; 3] = [ContentKind::Calculate, ContentKind::WebSearch, ContentKind::SaveAsNote];

/// REQ-301, REQ-338, K-28: the result comes first of what follows from the text; the web search and save as note stay.
#[test]
fn k28_the_result_is_first_and_the_rest_stays() {
    let (searched, after) = typed("  128*1.13 ");
    assert_eq!((searched.as_slice(), kinds(&after)), (&[][..], ON_A_SUM.to_vec()));
    assert_eq!(after[0].display(), "144.64");
    let ContentAction::Calculate(sum) = &after[0] else { panic!("{:?}", after[0]) };
    assert_eq!((sum.plain(), sum.line().as_str()), ("144.64", "128*1.13 ="));

    // A file manager in front adds its actions to the name search and changes nothing else.
    let window = FrontWindow { program: "explorer.exe".into(), kind: WindowKind::FileManager { folder: Ok(r"D:\x".into()) } };
    let (searched, after) = query(None, "128*1.13", Some(&window), &ActionSettings::default());
    assert_eq!(kinds(&searched), [ContentKind::CopyPath, ContentKind::OpenInTerminal]);
    assert_eq!(kinds(&after), ON_A_SUM);
}

/// REQ-344: without a result the other rows are what they are for any text.
#[test]
fn req_344_k30_k34_without_a_result_the_other_rows_stay() {
    for text in ["2048", "7-zip", "100+", "(1+2", "1/0", "-5", "50%", "0571-8888", "2026-12-31", "(100+20)*3 usd"] {
        assert_eq!(kinds(&typed(text).1), ON_A_SUM[1..], "{text:?}");
    }
    assert!(!kinds(&typed("192.168.1.1/24").1).contains(&ContentKind::Calculate));
}

/// REQ-309, K-36: attached text is the text, with the white space around it left out; it is shown first with an empty input
/// and joins the name search with a typed one.
#[test]
fn k36_attached_text_that_is_a_sum() {
    let settings = ActionSettings::default();
    for text in ["12*34", "\t12*34\r\n"] {
        let attached = Attached::Text(text.into());
        let Offer::Attached(list) = offer(&Context { attached: Some(&attached), typed: "", window: None }, &settings) else {
            panic!("attached")
        };
        assert_eq!(kinds(&list), ON_A_SUM, "{text:?}");
        assert_eq!(list[0].display(), "408");
        let (searched, after) = query(Some(&attached), "1+1", None, &settings);
        assert_eq!((searched, after), (list, vec![]), "the typed sum is not looked at");
    }
}

/// REQ-302, REQ-309: with something attached, a typed sum is a name to look for and nothing else.
#[test]
fn req_309_a_typed_sum_is_not_reckoned_beside_an_attachment() {
    let files = Attached::Files(vec![FileRef { path: r"D:\1+1".into(), kind: ItemKind::Folder }]);
    for attached in [Attached::Text("hello".into()), files] {
        let (searched, after) = query(Some(&attached), "1+1", None, &ActionSettings::default());
        assert!(!kinds(&searched).contains(&ContentKind::Calculate));
        assert_eq!(after, []);
    }
}

/// K-35: switched off it appears nowhere, and the other rows stay.
#[test]
fn k35_switched_off_it_appears_nowhere() {
    let mut settings = ActionSettings::default();
    settings.disabled.insert(ContentKind::Calculate.into());
    assert_eq!(kinds(&query(None, "1+1", None, &settings).1), ON_A_SUM[1..]);
    let attached = Attached::Text("1+1".into());
    let Offer::Attached(list) = offer(&Context { attached: Some(&attached), typed: "", window: None }, &settings) else {
        panic!("attached")
    };
    assert_eq!(kinds(&list), ON_A_SUM[1..]);
}

/// REQ-308, REQ-338: it shows what it comes to, and is found by its names whichever language is shown, never by the result.
#[test]
fn the_result_is_found_by_the_name_of_the_action() {
    let action = typed("999+1").1.remove(0);
    for lang in [Lang::Zh, Lang::En] {
        with(lang, || {
            assert_eq!(action.display(), "1,000", "{lang:?}");
            let names = action.names();
            assert!(names.iter().all(|n| !n.contains(|c: char| c.is_ascii_digit())), "{lang:?}: {names:?}");
            for name in ["计算", "計算", "Calculate"] {
                assert!(names.iter().any(|n| n == name), "{lang:?} {name}: {names:?}");
            }
        });
    }
}

/// REQ-342: a phone number is no sum, unless a space or an `=` asks for it; a number that starts with 0 never is one (REQ-339).
#[test]
fn req_342_a_phone_number_is_no_sum() {
    check_none(&["400-800-1234", "138-1234-5678", "400－800－1234", " 400-800-1234 ", "138-0123-4567="]);
    check(&[
        ("400-800-1234=", "-1,634", false), ("400 - 800 - 1234", "-1,634", false), ("400-800-123", "-523", false),
        ("5000-1200-1500", "2,300", false), ("400-80-1234", "-914", false), ("400-800-12345", "-12,745", false),
        ("400-800-1234-1", "-1,635", false), ("400+800-1234", "-34", false),
    ]);
}

/// REQ-343: with 15 whole digits or more every one of them stays, and the decimals are rounded to a whole number.
#[test]
fn req_343_k29_whole_digits_stay() {
    check(&[
        ("2^64", "18,446,744,073,709,551,616", false), ("1234567890123456+0.1", "1,234,567,890,123,456", true),
        ("1234567890123456+0.5", "1,234,567,890,123,457", true), ("123456789012345+0.5", "123,456,789,012,346", true),
        ("12345678901234+0.5", "12,345,678,901,234.5", false),
    ]);
}

/// REQ-341, REQ-339, REQ-340: signs before percentages and brackets, brackets on the left, and the power 0.
#[test]
fn req_341_signs_and_brackets() {
    check(&[
        ("200+-15%", "170", false), ("-10%+5%", "-0.05", false), ("(10%)+5%", "0.105", false), ("(10%+5%)+20%", "0.18", false),
        ("-(1+2)*3", "-9", false), ("0^0", "1", false), ("(1-1)^0", "1", false),
    ]);
}

/// The payment of a loan over 30 years: its powers have more than 1,000 digits.
#[test]
fn a_loan_is_reckoned() {
    check(&[("1000000*4.2%/12*(1+4.2%/12)^360/((1+4.2%/12)^360-1)", "4,890.17173713526", true)]);
}

/// REQ-345: a long sum is cut, its sign never.
#[test]
fn req_345_the_sign_after_a_long_sum_stays() {
    let long = format!("10/3{}", "+1.5".repeat(40));
    assert_eq!(sum(&long).line(), format!("{}… ≈", &long[..60]));
    assert_eq!(sum(&format!("1{}", "＋１".repeat(40))).line(), format!("1{}… =", "＋１".repeat(14) + "＋"));
    let fits = format!("10{}", "+1".repeat(29));
    assert_eq!((fits.len(), sum(&fits).line()), (60, format!("{fits} =")));
}

/// REQ-306, REQ-346: it opens no window, so the focus goes back to the window in front at summon.
#[test]
fn req_346_the_result_opens_no_window() {
    assert!(!Action::Content(typed("1+1").1.remove(0)).opens_window());
}
