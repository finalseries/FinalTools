//! The settings window's fields for 01's settings (REQ-409, REQ-404, REQ-405, REQ-406), with no operating-system
//! call: what each field can be set to, how a number field's text is read and refused, how one change resolves over
//! the values in effect, and the changes that wait for the hub.
//!
//! A change is one field at a time. Each waits in [`Pending`] in the order the user made it and is resolved only when
//! its turn comes, over whatever values are in effect then, so a hand edit applied meanwhile is kept for every other
//! field. While a field has typed text or a waiting change, a refresh from outside leaves it alone.

use std::collections::VecDeque;
use std::ops::RangeInclusive;

use ft_common::lang::Text;
use ft_common::{tr, trf};
use ft_common::summon::SummonPosition;
use ft_launcher_core::settings::{InputRetention, Settings};

use crate::groups::{self, Group, Refused, Value, PINNED_LIMIT, RECENTS_LIMIT, RETENTION};

/// 呼出位置's four choices in the order the list shows them (01's REQ-10).
pub const POSITIONS: [SummonPosition; 4] =
    [SummonPosition::PointerMonitor, SummonPosition::PrimaryMonitor, SummonPosition::ForegroundWindowMonitor, SummonPosition::Remembered];

/// What the store's own check refused, which the fields' checks make unreachable (5.1 step 3).
pub const NOT_SAVED: Text = Text::new("没能保存：这个值不合要求", "Not saved: this value is not allowed");

/// One of 01's settings on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LauncherField {
    Position,
    Retention,
    SearchApps,
    ShowRecents,
    ShowNotes,
    PinnedLimit,
    RecentsLimit,
}

/// One field set to one value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LauncherEdit {
    Position(SummonPosition),
    Retention(InputRetention),
    SearchApps(bool),
    ShowRecents(bool),
    /// 11's REQ-1138.
    ShowNotes(bool),
    PinnedLimit(u16),
    RecentsLimit(u16),
}

impl LauncherEdit {
    /// `s` with this one field changed and every other field as it is.
    pub fn apply(self, s: &Settings) -> Settings {
        let mut next = s.clone();
        match self {
            LauncherEdit::Position(p) => next.summon_position = p,
            LauncherEdit::Retention(r) => next.input_retention = r,
            LauncherEdit::SearchApps(on) => next.search_local_apps = on,
            LauncherEdit::ShowRecents(on) => next.show_recents = on,
            LauncherEdit::ShowNotes(on) => next.show_notes = on,
            LauncherEdit::PinnedLimit(n) => next.pinned_limit = n,
            LauncherEdit::RecentsLimit(n) => next.recents_limit = n,
        }
        next
    }

    pub fn field(self) -> LauncherField {
        match self {
            LauncherEdit::Position(_) => LauncherField::Position,
            LauncherEdit::Retention(_) => LauncherField::Retention,
            LauncherEdit::SearchApps(_) => LauncherField::SearchApps,
            LauncherEdit::ShowRecents(_) => LauncherField::ShowRecents,
            LauncherEdit::ShowNotes(_) => LauncherField::ShowNotes,
            LauncherEdit::PinnedLimit(_) => LauncherField::PinnedLimit,
            LauncherEdit::RecentsLimit(_) => LauncherField::RecentsLimit,
        }
    }
}

/// The row of `p` in 呼出位置's list.
pub fn position_index(p: SummonPosition) -> usize {
    POSITIONS.iter().position(|q| *q == p).expect("POSITIONS holds every position")
}

/// The row of `r` in 输入保留时间's list; `None` for a retention outside REQ-409's six, which the store never loads.
pub fn retention_index(r: InputRetention) -> Option<usize> {
    RETENTION.iter().position(|q| *q == r)
}

/// 输入保留时间's rows, in the store's order.
pub fn retention_label(r: InputRetention) -> &'static str {
    match r {
        InputRetention::Immediately => tr!("立即清空", "Clear right away"),
        InputRetention::After { seconds: 30 } => tr!("30 秒", "30 seconds"),
        InputRetention::After { seconds: 60 } => tr!("1 分钟", "1 minute"),
        InputRetention::After { seconds: 300 } => tr!("5 分钟", "5 minutes"),
        InputRetention::After { seconds: 600 } => tr!("10 分钟", "10 minutes"),
        InputRetention::After { .. } => tr!("其他", "Other"),
        InputRetention::Never => tr!("从不清空", "Never clear"),
    }
}

/// 呼出位置's rows (01's REQ-10).
pub fn position_label(p: SummonPosition) -> &'static str {
    match p {
        SummonPosition::PointerMonitor => tr!("鼠标指针所在屏幕", "Screen with the mouse pointer"),
        SummonPosition::PrimaryMonitor => tr!("主屏幕", "Primary screen"),
        SummonPosition::ForegroundWindowMonitor => tr!("呼出前前台窗口所在屏幕", "Screen of the window in front"),
        SummonPosition::Remembered => tr!("上次拖放的位置", "Where it was last dragged"),
    }
}

/// A number field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitField {
    Pinned,
    Recents,
}

impl LimitField {
    /// The range the store's decoder enforces: the one copy of it.
    pub fn range(self) -> RangeInclusive<u16> {
        match self {
            LimitField::Pinned => PINNED_LIMIT,
            LimitField::Recents => RECENTS_LIMIT,
        }
    }

    pub fn field(self) -> LauncherField {
        match self {
            LimitField::Pinned => LauncherField::PinnedLimit,
            LimitField::Recents => LauncherField::RecentsLimit,
        }
    }

    fn edit(self, n: u16) -> LauncherEdit {
        match self {
            LimitField::Pinned => LauncherEdit::PinnedLimit(n),
            LimitField::Recents => LauncherEdit::RecentsLimit(n),
        }
    }

    fn value(self, s: &Settings) -> u16 {
        match self {
            LimitField::Pinned => s.pinned_limit,
            LimitField::Recents => s.recents_limit,
        }
    }

    /// The value in effect, as the field shows it.
    pub fn shown(self, s: &Settings) -> String {
        self.value(s).to_string()
    }
}

/// Why a number field's text was refused (REQ-405).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadLimit {
    Empty,
    NotInteger,
    OutOfRange,
}

/// Full-width digits and signs as ASCII (Q5: `１２` is 12).
fn half_width(c: char) -> char {
    match c {
        '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
        '＋' => '+',
        '－' => '-',
        other => other,
    }
}

/// The number in a number field's text (4.3). White space at both ends is trimmed (U+00A0 and U+3000 included);
/// full-width digits and signs read as ASCII; `[+-]?` then digits is an integer and anything else is not; a minus
/// sign with digits is out of range; leading zeros are dropped, and more than five significant digits is out of
/// range, so no length overflows.
pub fn parse_limit(text: &str, range: RangeInclusive<u16>) -> Result<u16, BadLimit> {
    let t: String = text.trim().chars().map(half_width).collect();
    if t.is_empty() {
        return Err(BadLimit::Empty);
    }
    let (negative, digits) = match t.as_bytes()[0] {
        b'+' => (false, &t[1..]),
        b'-' => (true, &t[1..]),
        _ => (false, &t[..]),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(BadLimit::NotInteger);
    }
    if negative {
        return Err(BadLimit::OutOfRange);
    }
    let significant = digits.trim_start_matches('0');
    if significant.len() > 5 {
        return Err(BadLimit::OutOfRange);
    }
    let n: u32 = if significant.is_empty() { 0 } else { significant.parse().map_err(|_| BadLimit::NotInteger)? };
    u16::try_from(n).ok().filter(|n| range.contains(n)).ok_or(BadLimit::OutOfRange)
}

/// The text in 「」: the trimmed input, cut past 10 characters with an ellipsis.
pub(crate) fn quoted(text: &str) -> String {
    let t = text.trim();
    match t.char_indices().nth(10) {
        Some((at, _)) => format!("{}…", &t[..at]),
        None => t.to_string(),
    }
}

/// The text beside the field after a refusal (Q5).
pub fn refusal_text(text: &str, why: BadLimit, range: &RangeInclusive<u16>) -> String {
    let allowed = trf!("请填 {}～{} 的整数", "enter a whole number from {} to {}", range.start(), range.end());
    match why {
        BadLimit::Empty => trf!("不能为空，{allowed}", "This can't be empty; {allowed}"),
        BadLimit::NotInteger => trf!("「{}」不是整数，{allowed}", "“{}” is not a whole number; {allowed}", quoted(text)),
        BadLimit::OutOfRange => trf!("「{}」超出范围，{allowed}", "“{}” is out of range; {allowed}", quoted(text)),
    }
}

/// What the user left in a number field: the whole text, and whether the control cut an insertion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typed {
    pub field: LimitField,
    pub text: String,
    pub cut: bool,
}

/// One change a field asks for, as it waits for the hub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Typed(Typed),
    Edit(LauncherEdit),
}

impl Change {
    pub fn field(&self) -> LauncherField {
        match self {
            Change::Typed(t) => t.field.field(),
            Change::Edit(e) => e.field(),
        }
    }
}

/// A change over the values in effect now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved {
    /// The value equals the one in effect: nothing is saved.
    Unchanged,
    Edit(LauncherEdit),
    Refused { field: LimitField, text: String },
}

/// Resolves `c` over `now`. A typed text is parsed only here, so a hand edit applied before its turn is under it. A
/// text the control cut stands for a longer number: one that reads as an integer is out of range.
pub fn resolve(c: &Change, now: &Settings) -> Resolved {
    let edit = match c {
        Change::Edit(e) => *e,
        Change::Typed(t) => {
            let range = t.field.range();
            let parsed = match parse_limit(&t.text, range.clone()) {
                Ok(_) if t.cut => Err(BadLimit::OutOfRange),
                other => other,
            };
            match parsed {
                Ok(n) => t.field.edit(n),
                Err(why) => return Resolved::Refused { field: t.field, text: refusal_text(&t.text, why, &range) },
            }
        }
    };
    if edit.apply(now) == *now {
        Resolved::Unchanged
    } else {
        Resolved::Edit(edit)
    }
}

/// The save boundary's own check, the two calls the store makes before it queues a save: the group's encoder, then
/// its decoder.
pub fn boundary(next: &Settings) -> Result<(), Refused> {
    groups::decode(Group::Launcher, &Value::Launcher(next.clone()).encode()).map(|_| ())
}

/// What the hub did with the front change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Done {
    Applied,
    Unchanged,
    Refused { field: LauncherField, text: String },
}

/// One turn of the hub (5.1): `c` resolved over `now`, then the store's check. `Some(next)` is the value to apply,
/// which the session saves once.
pub fn decide(c: &Change, now: &Settings) -> (Done, Option<Settings>) {
    match resolve(c, now) {
        Resolved::Unchanged => (Done::Unchanged, None),
        Resolved::Refused { field, text } => (Done::Refused { field: field.field(), text }, None),
        Resolved::Edit(e) => {
            let next = e.apply(now);
            match boundary(&next) {
                Ok(()) => (Done::Applied, Some(next)),
                Err(_) => (Done::Refused { field: e.field(), text: NOT_SAVED.into() }, None),
            }
        }
    }
}

/// The window's side of the waiting changes: the field being typed, and the changes in the order the user made them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pending {
    pub typed: Option<Typed>,
    pub queue: VecDeque<Change>,
    /// A cut reported for a field before its text changed: the control sends `EN_MAXTEXT` before the `EN_CHANGE` of
    /// the same insertion, so the mark waits for that field's next text.
    cut_next: Option<LimitField>,
}

impl Pending {
    /// The user changed a number field's text. Another field's typed text joins the queue first. The same field keeps
    /// its `cut` mark until the text is left or reverted; a cut reported for this field just before marks it too.
    pub fn user_text(&mut self, field: LimitField, text: &str) {
        let cut_before = self.cut_next.take() == Some(field);
        match &mut self.typed {
            Some(t) if t.field == field => {
                t.text = text.to_string();
                t.cut |= cut_before;
            }
            _ => {
                self.left();
                self.typed = Some(Typed { field, text: text.to_string(), cut: cut_before });
            }
        }
    }

    /// The control cut an insertion into `field`'s text. With no text typed in `field` yet, the mark waits for the
    /// text the insertion brings, whichever of the two notifications comes first.
    pub fn cut(&mut self, field: LimitField) {
        match self.typed.as_mut().filter(|t| t.field == field) {
            Some(t) => t.cut = true,
            None => self.cut_next = Some(field),
        }
    }

    /// The typed text joins the queue. True if there was one.
    pub fn left(&mut self) -> bool {
        self.cut_next = None;
        match self.typed.take() {
            Some(t) => {
                self.queue.push_back(Change::Typed(t));
                true
            }
            None => false,
        }
    }

    /// A choice or a check box.
    pub fn push(&mut self, c: Change) {
        self.queue.push_back(c);
    }

    /// Esc: the typed text goes. The field it was typed in, if any.
    pub fn revert(&mut self) -> Option<LimitField> {
        self.cut_next = None;
        self.typed.take().map(|t| t.field)
    }

    /// Whether `field` has typed text or any waiting change: a refresh then leaves it alone.
    pub fn protects(&self, field: LauncherField) -> bool {
        self.typed.as_ref().is_some_and(|t| t.field.field() == field) || self.queue.iter().any(|c| c.field() == field)
    }

    /// The front change, which stays queued (and its field protected) until [`Pending::pop_front`].
    pub fn front(&self) -> Option<&Change> {
        self.queue.front()
    }

    /// Pops the front change. `Some(true)` if its field may now be written: nothing typed since and no later change
    /// of it waits.
    pub fn pop_front(&mut self) -> Option<bool> {
        let c = self.queue.pop_front()?;
        Some(!self.protects(c.field()))
    }

    pub fn is_empty(&self) -> bool {
        self.typed.is_none() && self.queue.is_empty()
    }

    /// The fields that hold something not yet committed, for the log line at close.
    pub fn fields(&self) -> Vec<LauncherField> {
        let mut out: Vec<LauncherField> = self.queue.iter().map(Change::field).collect();
        out.extend(self.typed.iter().map(|t| t.field.field()));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pinned() -> RangeInclusive<u16> {
        LimitField::Pinned.range()
    }

    #[test]
    fn parse_limit_table() {
        use BadLimit::*;
        let table: &[(&str, Result<u16, BadLimit>)] = &[
            ("", Err(Empty)),
            ("   ", Err(Empty)),
            ("\u{3000}\u{a0}", Err(Empty)),
            ("abc", Err(NotInteger)),
            ("1.5", Err(NotInteger)),
            ("1e3", Err(NotInteger)),
            ("0x10", Err(NotInteger)),
            ("1 2", Err(NotInteger)),
            ("+", Err(NotInteger)),
            ("-", Err(NotInteger)),
            ("--3", Err(NotInteger)),
            ("-3", Err(OutOfRange)),
            ("-0", Err(OutOfRange)),
            ("0", Err(OutOfRange)),
            ("1", Ok(1)),
            ("50", Ok(50)),
            ("51", Err(OutOfRange)),
            ("99999999999", Err(OutOfRange)),
            ("00000000000000123", Err(OutOfRange)),
            ("000000000000000012", Ok(12)),
            (" 12 ", Ok(12)),
            ("012", Ok(12)),
            ("+12", Ok(12)),
            ("１２", Ok(12)),
            ("＋１２", Ok(12)),
            ("－３", Err(OutOfRange)),
            ("\u{a0}12\u{a0}", Ok(12)),
            ("\u{3000}12\u{3000}", Ok(12)),
            ("65536", Err(OutOfRange)),
            ("99999", Err(OutOfRange)),
        ];
        for (text, want) in table {
            assert_eq!(parse_limit(text, pinned()), *want, "{text:?}");
        }
    }

    #[test]
    fn refusal_texts_exactly() {
        let r = pinned();
        assert_eq!(refusal_text("  ", BadLimit::Empty, &r), "不能为空，请填 1～50 的整数");
        assert_eq!(refusal_text("abc", BadLimit::NotInteger, &r), "「abc」不是整数，请填 1～50 的整数");
        assert_eq!(refusal_text(" 51 ", BadLimit::OutOfRange, &r), "「51」超出范围，请填 1～50 的整数");
        assert_eq!(refusal_text("00000000000000123", BadLimit::OutOfRange, &r), "「0000000000…」超出范围，请填 1～50 的整数");
        assert_eq!(refusal_text("0123456789", BadLimit::OutOfRange, &r), "「0123456789」超出范围，请填 1～50 的整数", "ten characters stay whole");
        assert_eq!(refusal_text("长长长长长长长长长长长", BadLimit::NotInteger, &r), "「长长长长长长长长长长…」不是整数，请填 1～50 的整数");
    }

    fn typed(field: LimitField, text: &str, cut: bool) -> Change {
        Change::Typed(Typed { field, text: text.into(), cut })
    }

    #[test]
    fn resolve_typed_and_edits() {
        let now = Settings::default();
        assert_eq!(resolve(&typed(LimitField::Pinned, "20", false), &now), Resolved::Edit(LauncherEdit::PinnedLimit(20)));
        assert_eq!(resolve(&typed(LimitField::Recents, " 7 ", false), &now), Resolved::Edit(LauncherEdit::RecentsLimit(7)));
        assert_eq!(resolve(&typed(LimitField::Pinned, "10", false), &now), Resolved::Unchanged, "the value in effect, retyped");
        assert_eq!(resolve(&typed(LimitField::Pinned, "010", false), &now), Resolved::Unchanged);
        assert_eq!(
            resolve(&typed(LimitField::Pinned, "51", false), &now),
            Resolved::Refused { field: LimitField::Pinned, text: "「51」超出范围，请填 1～50 的整数".into() }
        );
        assert_eq!(
            resolve(&typed(LimitField::Pinned, "12", true), &now),
            Resolved::Refused { field: LimitField::Pinned, text: "「12」超出范围，请填 1～50 的整数".into() },
            "a cut integer stands for a longer number"
        );
        assert_eq!(
            resolve(&typed(LimitField::Pinned, "ab", true), &now),
            Resolved::Refused { field: LimitField::Pinned, text: "「ab」不是整数，请填 1～50 的整数".into() }
        );
        assert_eq!(resolve(&Change::Edit(LauncherEdit::ShowRecents(true)), &now), Resolved::Unchanged);
        assert_eq!(resolve(&Change::Edit(LauncherEdit::ShowRecents(false)), &now), Resolved::Edit(LauncherEdit::ShowRecents(false)));
    }

    #[test]
    fn an_edit_changes_one_field_only() {
        let now = Settings::default();
        let edits = [
            LauncherEdit::Position(SummonPosition::Remembered),
            LauncherEdit::Retention(InputRetention::Never),
            LauncherEdit::SearchApps(false),
            LauncherEdit::ShowRecents(false),
            LauncherEdit::ShowNotes(false),
            LauncherEdit::PinnedLimit(3),
            LauncherEdit::RecentsLimit(4),
        ];
        for e in edits {
            let next = e.apply(&now);
            let differing = [
                next.summon_position != now.summon_position,
                next.input_retention != now.input_retention,
                next.search_local_apps != now.search_local_apps,
                next.show_recents != now.show_recents,
                next.show_notes != now.show_notes,
                next.pinned_limit != now.pinned_limit,
                next.recents_limit != now.recents_limit,
                next.hotkey != now.hotkey,
            ];
            assert_eq!(differing.iter().filter(|d| **d).count(), 1, "{e:?}");
            assert_eq!(e.apply(&next), next, "{e:?} twice");
        }
    }

    #[test]
    fn index_round_trips() {
        for (i, p) in POSITIONS.iter().enumerate() {
            assert_eq!(position_index(*p), i);
        }
        for (i, r) in RETENTION.iter().enumerate() {
            assert_eq!(retention_index(*r), Some(i));
        }
        assert_eq!(retention_index(InputRetention::After { seconds: 120 }), None);
        let labels: Vec<&str> = RETENTION.iter().map(|r| retention_label(*r)).collect();
        assert_eq!(labels, ["立即清空", "30 秒", "1 分钟", "5 分钟", "10 分钟", "从不清空"]);
        let labels: Vec<&str> = POSITIONS.iter().map(|p| position_label(*p)).collect();
        assert_eq!(labels, ["鼠标指针所在屏幕", "主屏幕", "呼出前前台窗口所在屏幕", "上次拖放的位置"]);
    }

    #[test]
    fn decide_applies_refuses_or_leaves() {
        let now = Settings::default();
        let (done, next) = decide(&typed(LimitField::Pinned, "3", false), &now);
        assert_eq!(done, Done::Applied);
        assert_eq!(next.map(|s| s.pinned_limit), Some(3));
        assert_eq!(decide(&typed(LimitField::Pinned, "10", false), &now), (Done::Unchanged, None));
        let (done, next) = decide(&typed(LimitField::Recents, "", false), &now);
        assert_eq!(done, Done::Refused { field: LauncherField::RecentsLimit, text: "不能为空，请填 1～50 的整数".into() });
        assert_eq!(next, None);
        // Out of the store's range by another way than typing: the boundary refuses it before anything changes.
        assert!(boundary(&LauncherEdit::PinnedLimit(0).apply(&now)).is_err());
        assert!(boundary(&LauncherEdit::Retention(InputRetention::After { seconds: 7 }).apply(&now)).is_err());
        let (done, next) = decide(&Change::Edit(LauncherEdit::Retention(InputRetention::After { seconds: 7 })), &now);
        assert_eq!(done, Done::Refused { field: LauncherField::Retention, text: NOT_SAVED.into() });
        assert_eq!(next, None);
        assert!(boundary(&now).is_ok());
    }

    #[test]
    fn another_fields_text_queues_first() {
        let mut p = Pending::default();
        p.user_text(LimitField::Pinned, "2");
        p.user_text(LimitField::Pinned, "20");
        p.user_text(LimitField::Recents, "7");
        assert_eq!(p.queue, [typed(LimitField::Pinned, "20", false)]);
        assert_eq!(p.typed, Some(Typed { field: LimitField::Recents, text: "7".into(), cut: false }));
    }

    #[test]
    fn left_without_typed_text_queues_nothing() {
        let mut p = Pending::default();
        assert!(!p.left());
        assert!(p.is_empty());
        p.user_text(LimitField::Pinned, "5");
        assert!(p.left());
        assert!(!p.left(), "once");
        assert_eq!(p.queue.len(), 1);
    }

    #[test]
    fn a_cut_mark_stays_until_the_text_is_left() {
        let mut p = Pending::default();
        p.user_text(LimitField::Pinned, "12");
        assert!(p.typed.as_ref().is_some_and(|t| !t.cut));
        p.cut(LimitField::Pinned);
        p.user_text(LimitField::Pinned, "123");
        assert!(p.typed.as_ref().is_some_and(|t| t.cut && t.text == "123"));
        p.cut(LimitField::Recents);
        assert!(p.typed.as_ref().is_some_and(|t| t.field == LimitField::Pinned));
        p.left();
        p.user_text(LimitField::Pinned, "4");
        assert!(p.typed.as_ref().is_some_and(|t| !t.cut), "a new text starts unmarked");
    }

    /// Review finding (codex 14, gemini 4): the edit sends `EN_MAXTEXT` before the `EN_CHANGE` of the same insertion,
    /// so the cut arrives while the field has no typed text yet, or while another field has. The text that follows
    /// is marked, and its commit is refused as out of range, never saved as the kept prefix.
    #[test]
    fn a_cut_before_the_first_change_marks_the_text_it_brings() {
        let now = Settings::default();
        let mut p = Pending::default();
        p.cut(LimitField::Pinned);
        assert!(p.typed.is_none(), "nothing typed yet");
        p.user_text(LimitField::Pinned, "12");
        assert!(p.typed.as_ref().is_some_and(|t| t.cut && t.text == "12"), "{:?}", p.typed);
        p.left();
        let (done, next) = decide(p.front().unwrap(), &now);
        assert_eq!(done, Done::Refused { field: LauncherField::PinnedLimit, text: "「12」超出范围，请填 1～50 的整数".into() });
        assert!(next.is_none(), "nothing is applied");
        p.pop_front();

        // Another field typed first: its text joins the queue unmarked, the new field's text is marked.
        p.user_text(LimitField::Recents, "5");
        p.cut(LimitField::Pinned);
        p.user_text(LimitField::Pinned, "12");
        p.left();
        let marks: Vec<(LimitField, bool)> =
            p.queue.iter().map(|c| match c { Change::Typed(t) => (t.field, t.cut), Change::Edit(_) => unreachable!() }).collect();
        assert_eq!(marks, [(LimitField::Recents, false), (LimitField::Pinned, true)]);

        // A cut for one field never marks the next text of another, nor survives a revert or a leave.
        let mut p = Pending::default();
        p.cut(LimitField::Recents);
        p.user_text(LimitField::Pinned, "12");
        assert!(p.typed.as_ref().is_some_and(|t| !t.cut));
        p.cut(LimitField::Recents);
        p.revert();
        p.user_text(LimitField::Recents, "3");
        assert!(p.typed.as_ref().is_some_and(|t| !t.cut), "a revert drops the waiting mark");
    }

    #[test]
    fn protects_typed_text_and_waiting_changes() {
        let mut p = Pending::default();
        assert!(!p.protects(LauncherField::PinnedLimit));
        p.user_text(LimitField::Pinned, "20");
        assert!(p.protects(LauncherField::PinnedLimit));
        assert!(!p.protects(LauncherField::RecentsLimit));
        p.left();
        assert!(p.protects(LauncherField::PinnedLimit), "a waiting change");
        p.push(Change::Edit(LauncherEdit::ShowRecents(false)));
        assert!(p.protects(LauncherField::ShowRecents));
        assert!(!p.protects(LauncherField::SearchApps));
        assert_eq!(p.fields(), [LauncherField::PinnedLimit, LauncherField::ShowRecents]);
    }

    #[test]
    fn revert_drops_the_typed_text_only() {
        let mut p = Pending::default();
        assert_eq!(p.revert(), None);
        p.push(Change::Edit(LauncherEdit::SearchApps(false)));
        p.user_text(LimitField::Recents, "9");
        assert_eq!(p.revert(), Some(LimitField::Recents));
        assert!(p.typed.is_none());
        assert_eq!(p.queue.len(), 1, "a waiting change stays");
    }

    /// A refresh model over the pure parts: only unprotected fields take the values from outside.
    #[test]
    fn a_refresh_leaves_protected_text_alone() {
        let mut p = Pending::default();
        let mut shown = Settings::default();
        p.user_text(LimitField::Pinned, "20");
        let hand_edit = Settings { show_recents: false, pinned_limit: 33, ..Settings::default() };
        if !p.protects(LauncherField::ShowRecents) {
            shown.show_recents = hand_edit.show_recents;
        }
        if !p.protects(LauncherField::PinnedLimit) {
            shown.pinned_limit = hand_edit.pinned_limit;
        }
        assert!(!shown.show_recents, "the check box follows the hand edit");
        assert_eq!(shown.pinned_limit, 10, "the typed field keeps its text");
        p.left();
        let (done, next) = decide(p.front().unwrap(), &hand_edit);
        assert_eq!(done, Done::Applied);
        let next = next.unwrap();
        assert_eq!((next.pinned_limit, next.show_recents), (20, false), "20 over the hand edit, which stays for the other field");
    }

    /// The hub's order: typed and picked changes run front first, in the order the user made them.
    #[test]
    fn fifo_across_typed_and_picked_changes() {
        let mut p = Pending::default();
        p.user_text(LimitField::Pinned, "20");
        p.left();
        p.push(Change::Edit(LauncherEdit::ShowRecents(false)));
        p.user_text(LimitField::Recents, "5");
        p.left();
        let mut now = Settings::default();
        let mut order = Vec::new();
        while let Some(c) = p.front().cloned() {
            order.push(c.field());
            if let (Done::Applied, Some(next)) = decide(&c, &now) {
                now = next;
            }
            p.pop_front();
        }
        assert_eq!(order, [LauncherField::PinnedLimit, LauncherField::ShowRecents, LauncherField::RecentsLimit]);
        assert_eq!((now.pinned_limit, now.show_recents, now.recents_limit), (20, false, 5));
    }

    /// Confirmation review: `20` left, `37` typed in the same field before the commit runs. Popping the `20` change
    /// says the field may not be written, for an applied and for a refused result, and the typed slot still holds
    /// `37`, which a later Enter resolves.
    #[test]
    fn a_finished_change_never_overwrites_newer_text() {
        for first in ["20", "51"] {
            let mut p = Pending::default();
            p.user_text(LimitField::Pinned, first);
            p.left();
            p.user_text(LimitField::Pinned, "37");
            let now = Settings::default();
            let (done, next) = decide(p.front().unwrap(), &now);
            assert_eq!(matches!(done, Done::Applied), first == "20", "{first}");
            let now = next.unwrap_or(now);
            assert_eq!(p.pop_front(), Some(false), "{first}: the field is still protected");
            assert_eq!(p.typed, Some(Typed { field: LimitField::Pinned, text: "37".into(), cut: false }), "{first}");
            p.left();
            assert_eq!(decide(p.front().unwrap(), &now).0, Done::Applied);
            assert_eq!(p.pop_front(), Some(true), "{first}: nothing newer: the field may be written");
        }
    }
}
