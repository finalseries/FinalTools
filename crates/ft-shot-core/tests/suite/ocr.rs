use ft_shot_core::{
    ocr::{choose, Change, Choice, Copy, Document, JobId, Jobs, Source, Text, TIMEOUT},
    pin::PinId,
};

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}
fn string(text: &[u16]) -> String {
    String::from_utf16(text).unwrap()
}

// Language

const INSTALLED: &[&str] = &["en-US", "ja", "zh-Hans-CN"];

#[test]
fn a_stored_language_is_used_only_while_its_exact_tag_is_installed() {
    let preferred = [Some(1), Some(0)];
    let used = |stored| choose(stored, INSTALLED, &preferred);
    assert_eq!(
        used(Some("zh-hans-cn")),
        Choice {
            language: Some(2),
            invalid: false
        }
    );
    // en-GB resolves to en-US in the system, but it is not what was chosen.
    for removed in ["en-GB", "zh-Hans", "fr-FR", ""] {
        assert_eq!(
            used(Some(removed)),
            Choice {
                language: Some(1),
                invalid: true
            }
        );
    }
}

/// 04's REQ-442, on a Windows that is in neither language of the interface.
#[test]
fn a_recognition_language_has_a_name_in_both_languages() {
    use ft_common::lang::{with, Lang};
    let chinese = |tag| ft_shot_core::ocr::chinese_name(tag);
    assert_eq!(chinese("en-US").unwrap(), "英语(美国)");
    assert_eq!(chinese("ja").unwrap(), "日语");
    assert_eq!(chinese("en-AU").unwrap(), "英语(en-AU)");
    assert_eq!(chinese("ZH-hans-CN").unwrap(), "简体中文(ZH-hans-CN)");
    assert_eq!(chinese("jam"), None);
    assert_eq!(chinese("e"), None);
    let german = ft_shot_core::ocr::Language {
        tag: "de".into(),
        name: chinese("de").unwrap(),
        english: "German".into(),
    };
    assert_eq!(german.shown(), "德语");
    assert_eq!(with(Lang::En, || german.shown().to_owned()), "German");
}

#[test]
fn same_as_system_takes_the_first_preferred_language_that_resolves() {
    let used = |preferred: &[Option<usize>]| choose(None, INSTALLED, preferred);
    assert_eq!(used(&[None, Some(2), Some(0)]).language, Some(2));
    assert_eq!(used(&[Some(0), Some(2)]).language, Some(0));
    // No other installed language stands in.
    for none in [&[][..], &[None, None]] {
        assert_eq!(
            used(none),
            Choice {
                language: None,
                invalid: false
            }
        );
    }
    assert_eq!(
        choose(Some("en-US"), &[], &[None]),
        Choice {
            language: None,
            invalid: true
        }
    );
}

// Text

fn arrange(lines: &[&[&str]]) -> String {
    let mut text = Text::default();
    for line in lines {
        for word in *line {
            text.word(&units(word)).unwrap();
        }
        text.end_line();
    }
    string(&text.finish())
}
fn line(words: &[&str]) -> String {
    arrange(&[words])
}

#[test]
fn the_acceptance_picture_has_no_spaces_between_chinese_characters() {
    assert_eq!(
        arrange(&[
            &["Clean", "Room", "2026"],
            &["離", "線", "辨", "識", "測", "試"],
            &["你", "好", "，", "世", "界"],
        ]),
        "Clean Room 2026\r\n離線辨識測試\r\n你好，世界"
    );
}

#[test]
fn only_wide_neighbours_lose_the_space() {
    for (words, expected) in [
        (
            &["混", "排", "English", "单", "词", "123", "个"][..],
            "混排 English 单词 123 个",
        ),
        (&["こ", "れ", "は", "ｶ", "ﾅ", "カ", "ナ"], "これはｶﾅカナ"),
        (&["ㄅ", "ㄆ", "注"], "ㄅㄆ注"),
        // Extension B, extension G and a compatibility ideograph.
        (&["𠀀", "𰀀", "豈", "字"], "𠀀𰀀豈字"),
        // An ideographic variation sequence still ends in its ideograph.
        (&["葛\u{E0100}", "城"], "葛\u{E0100}城"),
        (
            &["（", "測", "試", "）", "。", "「", "好", "」"],
            "（測試）。「好」",
        ),
        // Half-width punctuation is an ordinary word.
        (&["測", "試", ")", ",", "OK"], "測試 ) , OK"),
        // Full-width letters and digits are neither ideographs nor punctuation.
        (&["第", "１", "Ａ", "章"], "第 １ Ａ 章"),
        (&["end", "。", "next"], "end 。 next"),
    ] {
        assert_eq!(line(words), expected);
    }
}

#[test]
fn korean_words_keep_their_spaces() {
    assert_eq!(line(&["한국어", "문장입니다"]), "한국어 문장입니다");
    assert_eq!(line(&["한국어", "，", "漢字", "는"]), "한국어，漢字는");
    assert_eq!(line(&["한국어", "2026", "년"]), "한국어 2026 년");
}

#[test]
fn shared_punctuation_follows_its_chinese_neighbour() {
    assert_eq!(
        line(&["他", "说", "“", "你", "好", "”", "。"]),
        "他说“你好”。"
    );
    assert_eq!(line(&["等", "等", "…", "…", "好"]), "等等……好");
    assert_eq!(line(&["he", "said", "“", "hi", "”"]), "he said “ hi ”");
    assert_eq!(line(&["말", "—", "말"]), "말 — 말");
}

#[test]
fn the_split_into_words_does_not_change_wide_text() {
    for text in [
        "等……好“你”。",
        "……好",
        "“你好”—「か\u{3099}く」",
        "葛\u{E0100}城…",
    ] {
        assert_eq!(line(&[text]), text);
        let apart: Vec<String> = text.chars().map(String::from).collect();
        assert_eq!(
            line(&apart.iter().map(String::as_str).collect::<Vec<_>>()),
            text
        );
    }
    assert_eq!(line(&["等…", "…", "好"]), "等……好");
    assert_eq!(line(&["…", "…好"]), "……好");
    // Only the run next to the wide character closes up.
    assert_eq!(line(&["a", "b", "…", "…", "好"]), "a b ……好");
    assert_eq!(line(&["…", "…", "a"]), "… … a");
}

#[test]
fn a_long_text_with_many_quotes_is_joined_without_rereading_it() {
    // Used to read everything before each quote again.
    let mut text = Text::default();
    for _ in 0..100_000 {
        for word in ["a", "“", "好"] {
            text.word(&units(word)).unwrap();
        }
    }
    let text = string(&text.finish());
    assert!(text == vec!["a “好"; 100_000].join(" "));
}

#[test]
fn a_mark_reported_alone_stays_with_its_character() {
    assert_eq!(line(&["か", "\u{3099}", "く"]), "か\u{3099}く");
    assert_eq!(line(&["e", "\u{0301}", "a"]), "e\u{0301} a");
    assert_eq!(line(&["e", "\u{0301}a"]), "e\u{0301} a");
    assert_eq!(arrange(&[&["a"], &["\u{0301}", "b"]]), "a\r\n\u{0301} b");
}

#[test]
fn lines_without_characters_and_outer_spaces_disappear() {
    assert_eq!(
        arrange(&[
            &[],
            &[" ", ""],
            &["  a ", "b\u{3000}"],
            &["\u{3000}"],
            &["c"],
            &[]
        ]),
        "a b\r\nc"
    );
    assert_eq!(arrange(&[]), "");
    assert_eq!(arrange(&[&[" "], &[]]), "");
}

#[test]
fn control_characters_never_reach_the_text() {
    assert_eq!(line(&["a\0b", "c\r\nd", "離\t線"]), "a b c d 離線");
}

#[test]
fn an_unpaired_surrogate_is_kept_as_reported() {
    let mut text = Text::default();
    text.word(&[0xD800]).unwrap();
    text.word(&units("a")).unwrap();
    assert_eq!(text.finish(), [0xD800, 0x20, 0x61]);
}

// Jobs

const A: Source = Source::Pin(PinId(1));
const B: Source = Source::Pin(PinId(2));

fn start(jobs: &mut Jobs, source: Source, now: u64) -> Option<JobId> {
    jobs.start(source, now).unwrap()
}

#[test]
fn one_job_per_source_and_different_sources_side_by_side() {
    let mut jobs = Jobs::default();
    assert!(!jobs.active());
    let a = start(&mut jobs, A, 0).unwrap();
    assert_eq!(start(&mut jobs, A, 5), None);
    let b = start(&mut jobs, B, 5).unwrap();
    let capture = start(&mut jobs, Source::Capture, 5).unwrap();
    assert_eq!(jobs.finish(b), Some(B));
    assert_eq!(jobs.finish(a), Some(A));
    assert!(jobs.active());
    assert_eq!(jobs.finish(capture), Some(Source::Capture));
    assert!(!jobs.active());
}

#[test]
fn a_late_result_never_counts_as_the_next_job() {
    let mut jobs = Jobs::default();
    let old = start(&mut jobs, A, 0).unwrap();
    assert_eq!(jobs.cancel(A), Some(old));
    assert_eq!(jobs.cancel(A), None);
    let new = start(&mut jobs, A, 1).unwrap();
    assert_eq!(jobs.finish(old), None);
    assert!(jobs.active());
    assert_eq!(jobs.finish(new), Some(A));
    assert_eq!(jobs.finish(new), None);
}

#[test]
fn a_job_expires_twenty_seconds_after_its_own_start() {
    let mut jobs = Jobs::default();
    let a = start(&mut jobs, A, 1_000).unwrap();
    let b = start(&mut jobs, B, 1_001).unwrap();
    assert_eq!(jobs.expire(1_000 + TIMEOUT - 1), None);
    assert_eq!(jobs.expire(1_000 + TIMEOUT), Some((a, A)));
    assert_eq!(jobs.expire(1_000 + TIMEOUT), None);
    assert_eq!(jobs.finish(a), None);
    // A result that arrived in time wins over the deadline.
    assert_eq!(jobs.finish(b), Some(B));
    assert_eq!(jobs.expire(u64::MAX), None);
}

// Document

fn document(text: &str) -> Document {
    Document::new(units(text)).unwrap()
}
/// Applies a change the way the window does, then reports the control's text.
fn follow(control: &mut Vec<u16>, change: Change<'_>) {
    control.splice(change.range, change.text.iter().copied());
}
fn copy(doc: &Document, range: std::ops::Range<usize>) -> Copy {
    doc.copy(range).unwrap().unwrap()
}

#[test]
fn only_an_edit_that_would_be_lost_counts() {
    let mut doc = document("Clean Room\r\n離線");
    assert!(!doc.dirty());
    doc.edited(&units("Clean Room\r\n離線X")).unwrap();
    assert!(doc.dirty());
    // Back to the opening text by hand.
    doc.edited(&units("Clean Room\r\n離線")).unwrap();
    assert!(!doc.dirty());
    doc.edited(&[]).unwrap();
    assert!(doc.dirty());
}

#[test]
fn only_a_successful_copy_of_the_whole_text_clears_the_edit() {
    let mut doc = document("Clean Room");
    doc.edited(&units("Clean RoomX")).unwrap();
    let word = copy(&doc, 6..10);
    assert_eq!(string(word.text()), "Room");
    doc.copied(word);
    assert!(doc.dirty());
    // A failed copy is dropped without a call.
    drop(copy(&doc, 0..11));
    assert!(doc.dirty());
    doc.copied(copy(&doc, 0..11));
    assert!(!doc.dirty());
    // The opening text is no longer what the clipboard last received.
    doc.edited(&units("Clean Room")).unwrap();
    assert!(doc.dirty());
}

#[test]
fn an_edit_made_while_the_copy_waits_still_needs_copying() {
    let mut doc = document("a");
    doc.edited(&units("ab")).unwrap();
    let waiting = copy(&doc, 0..2);
    doc.edited(&units("abc")).unwrap();
    assert_eq!(string(waiting.text()), "ab");
    doc.copied(waiting);
    assert!(doc.dirty());
    doc.edited(&units("ab")).unwrap();
    assert!(!doc.dirty());
}

#[test]
fn nothing_selected_or_no_text_copies_nothing() {
    let doc = document("abc");
    assert!(doc.copy(1..1).unwrap().is_none());
    assert!(doc.copy(3..9).unwrap().is_none());
    assert_eq!(string(copy(&doc, 1..9).text()), "bc");
    let mut empty = document("abc");
    empty.edited(&[]).unwrap();
    assert!(empty.copy(0..0).unwrap().is_none());
}

#[test]
fn every_line_break_is_copied_as_cr_lf() {
    let mut doc = document("a");
    doc.edited(&units("\na\r\nb\nc\rd\r\r\ne\r")).unwrap();
    let whole = copy(&doc, 0..99);
    assert_eq!(string(whole.text()), "\r\na\r\nb\r\nc\r\nd\r\n\r\ne\r\n");
    doc.copied(whole);
    assert!(!doc.dirty());
}

#[test]
fn a_cut_deletes_only_what_was_selected_when_it_was_asked_for() {
    let mut doc = document("one two");
    let cut = copy(&doc, 0..4);
    assert_eq!(doc.cut(&cut), Some(0..4));
    doc.edited(&units("Xone two")).unwrap();
    assert_eq!(doc.cut(&cut), None);
    // The same text again is still a different moment.
    doc.edited(&units("one two")).unwrap();
    assert_eq!(doc.cut(&cut), None);
}

#[test]
fn an_untouched_text_offers_no_undo() {
    let mut doc = document("a");
    assert!(!doc.can_undo());
    doc.edited(&units("ab")).unwrap();
    assert!(doc.can_undo());
    doc.undo().unwrap();
    assert!(!doc.can_undo());
}

#[test]
fn typing_is_undone_word_by_word_and_can_be_redone() {
    let mut doc = document("");
    let mut control = Vec::new();
    for c in "ab cd".encode_utf16() {
        control.push(c);
        doc.edited(&control).unwrap();
    }
    for expected in ["ab ", "ab", ""] {
        follow(&mut control, doc.undo().unwrap().unwrap());
        assert_eq!(string(&control), expected);
        assert_eq!(doc.text(), control);
        // The control reports the change it was just given.
        doc.edited(&control).unwrap();
    }
    assert!(doc.undo().unwrap().is_none());
    assert!(!doc.dirty());
    for expected in ["ab", "ab ", "ab cd"] {
        follow(&mut control, doc.redo().unwrap().unwrap());
        assert_eq!(string(&control), expected);
        doc.edited(&control).unwrap();
    }
    assert!(doc.redo().unwrap().is_none());
}

#[test]
fn a_new_edit_ends_the_redo_steps() {
    let mut doc = document("a");
    doc.edited(&units("ab")).unwrap();
    doc.undo().unwrap().unwrap();
    doc.edited(&units("ac")).unwrap();
    assert!(doc.redo().unwrap().is_none());
}

#[test]
fn undo_never_selects_half_a_character_or_half_a_line_break() {
    // Both pairs start with the same surrogate, then end with the same one.
    for (from, to) in [
        ("x😀y", "x😁y"),
        ("x𐀀y", "x𐐀y"),
        ("a\r\nb", "a\rb"),
        ("a\r\nb", "a\nb"),
        ("a\r\n\r\nb", "a\r\nb"),
        ("aaaa", "aa"),
    ] {
        let mut doc = document(from);
        let mut control = units(to);
        doc.edited(&control).unwrap();
        let change = doc.undo().unwrap().unwrap();
        for at in [change.range.start, change.range.end] {
            let split = at > 0
                && at < control.len()
                && ((control[at] & 0xFC00) == 0xDC00 || control[at - 1..=at] == [13, 10]);
            assert!(!split, "{from:?} to {to:?} at {at}");
        }
        follow(&mut control, change);
        assert_eq!(string(&control), from);
    }
}

#[test]
fn the_history_is_bounded_but_keeps_the_newest_step() {
    let big = vec![b'x' as u16; 3 << 20];
    let mut doc = document("");
    doc.edited(&big).unwrap();
    doc.edited(&[]).unwrap();
    doc.edited(&big).unwrap();
    let mut undone = 0;
    while doc.undo().unwrap().is_some() {
        undone += 1;
    }
    assert_eq!(undone, 1);
    assert!(doc.text().is_empty());
}

/// Ambiguous, and so a compile error, for any type that implements Debug.
trait Silent<A> {
    fn check() {}
}
impl<T: ?Sized> Silent<()> for T {}
struct Loud;
impl<T: ?Sized + std::fmt::Debug> Silent<Loud> for T {}

#[test]
fn types_holding_text_cannot_be_printed() {
    <Text as Silent<_>>::check();
    <Document as Silent<_>>::check();
    <Copy as Silent<_>>::check();
    <Change<'static> as Silent<_>>::check();
}
