//! The 输入窗 page: 01's settings (REQ-409) and 11's (REQ-439). How it opens, then what it shows; a number field says on
//! its row why a value was refused.

use ft_common::lang::Text;
use ft_common::{tr, trf};
use std::cell::RefCell;

use ft_launcher_core::settings::Settings;
use ft_prefs_core::fields::{position_index, position_label, retention_index, retention_label, Change, LauncherEdit, LauncherField, LimitField, POSITIONS};
use ft_prefs_core::groups::RETENTION;

use super::kit::{self, FieldText, Id, Item, Says as _, Set};

pub const ID_POSITION: Id = 110;
pub const ID_RETENTION: Id = 111;
pub const ID_SEARCH: Id = 112;
pub const ID_RECENTS: Id = 113;
pub const ID_PINNED: Id = 114;
pub const ID_RECENTS_LIMIT: Id = 115;
pub const ID_NOTES: Id = 116;

/// What a field's reason line does when the field shows the value in effect (4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason<'a> {
    /// Says why a value was refused.
    Say(&'a str),
    /// Cleared: a commit of the field, or a change of it from outside.
    Clear,
    /// Left as it is: Esc puts back only the typed text (Q6).
    Keep,
}

#[derive(Default)]
struct State {
    pinned: FieldText,
    recents: FieldText,
    /// Why each number field's value was refused, 固定区 then 最近区.
    reasons: [String; 2],
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// What number field `f` takes.
fn range_text(f: LimitField) -> String {
    let (least, most) = (*f.range().start(), *f.range().end());
    trf!("可以填 {least}～{most}。", "Enter a number from {least} to {most}.")
}

fn side(f: LimitField) -> usize {
    match f {
        LimitField::Pinned => 0,
        LimitField::Recents => 1,
    }
}

fn limit_of(f: LauncherField) -> Option<LimitField> {
    match f {
        LauncherField::PinnedLimit => Some(LimitField::Pinned),
        LauncherField::RecentsLimit => Some(LimitField::Recents),
        _ => None,
    }
}

/// The number field `id` is, if it is one.
pub fn number_field(id: Id) -> Option<LimitField> {
    match id {
        ID_PINNED => Some(LimitField::Pinned),
        ID_RECENTS_LIMIT => Some(LimitField::Recents),
        _ => None,
    }
}

/// The page is entered: both fields show `now`, no reason shows.
pub fn enter(now: &Settings) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.pinned.show(&LimitField::Pinned.shown(now));
        s.recents.show(&LimitField::Recents.shown(now));
        s.reasons = Default::default();
    });
}

/// The person changed number field `f`'s text.
pub fn typed(f: LimitField, text: String) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        match f {
            LimitField::Pinned => s.pinned.typed(text),
            LimitField::Recents => s.recents.typed(text),
        }
    });
}

/// The fields whose values differ between `before` and `now`, and that `keep` does not protect, show `now`. A field
/// whose value changed loses its reason (4.3), protected or not: a protected field keeps only its text.
pub fn refresh(before: &Settings, now: &Settings, keep: impl Fn(LauncherField) -> bool) {
    for f in ALL {
        if !differs(f, before, now) {
            continue;
        }
        if keep(f) {
            clear_reason(f);
        } else {
            show(f, now, Reason::Clear);
        }
    }
}

/// Field `f` shows the value in effect, and its reason line does as `reason` says. The choices and the switches are
/// drawn from the values in effect, so only a number field has something to put back.
pub fn show(f: LauncherField, now: &Settings, reason: Reason) {
    let Some(limit) = limit_of(f) else { return };
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let value = limit.shown(now);
        match limit {
            LimitField::Pinned => s.pinned.show(&value),
            LimitField::Recents => s.recents.show(&value),
        }
        match reason {
            Reason::Say(text) => s.reasons[side(limit)] = text.to_string(),
            Reason::Clear => s.reasons[side(limit)].clear(),
            Reason::Keep => {}
        }
    });
}

fn clear_reason(f: LauncherField) {
    if let Some(limit) = limit_of(f) {
        STATE.with(|s| s.borrow_mut().reasons[side(limit)].clear());
    }
}

/// What was said is in the language from before: it goes.
pub fn language_changed() {
    STATE.with(|s| s.borrow_mut().reasons.iter_mut().for_each(String::clear));
}

/// Whether a refusal of field `f` shows now.
pub fn shows_reason(f: LauncherField) -> bool {
    limit_of(f).is_some_and(|limit| STATE.with(|s| !s.borrow().reasons[side(limit)].is_empty()))
}

/// What a click on a switch or a choice asks for, against the values the page shows.
pub fn picked(id: Id, option: Option<usize>, now: &Settings) -> Option<Change> {
    let edit = match (id, option) {
        (ID_POSITION, Some(i)) => LauncherEdit::Position(*POSITIONS.get(i)?),
        (ID_RETENTION, Some(i)) => LauncherEdit::Retention(*RETENTION.get(i)?),
        (ID_SEARCH, None) => LauncherEdit::SearchApps(!now.search_local_apps),
        (ID_RECENTS, None) => LauncherEdit::ShowRecents(!now.show_recents),
        (ID_NOTES, None) => LauncherEdit::ShowNotes(!now.show_notes),
        _ => return None,
    };
    Some(Change::Edit(edit))
}

/// The names of the page's settings, in its order.
pub const LABELS: [Text; 7] = [
    Text::new("呼出位置", "Show the launcher on"),
    Text::new("输入保留时间", "Keep typed text for"),
    Text::new("搜索本机应用", "Search apps on this PC"),
    Text::new("显示最近区", "Show Recent"),
    Text::new("最近区显示数量", "Number of recent items shown"),
    Text::new("固定区显示数量", "Number of pinned items shown"),
    Text::new("在输入窗显示笔记", "Show notes in the launcher"),
];

/// 04's REQ-439: said where the notes' setting is.
const NOTES_ARE_FILES: Text = Text::new("笔记以普通文件保存在本机的数据目录，没有另外加密：能以这个 Windows 用户身份读取文件的程序，包括已安装的扩展，都能读到。", "Notes are stored as regular files in the data folder on this PC and aren’t encrypted separately. Any app that can read files as this Windows user, including installed extensions, can read them.");

pub fn items(now: &Settings, out: &mut Vec<Item>) {
    let positions: Vec<&str> = POSITIONS.iter().map(|p| position_label(*p)).collect();
    let retentions: Vec<&str> = RETENTION.iter().map(|r| retention_label(*r)).collect();
    let opens = [
        kit::row(ID_POSITION, LABELS[0].s(), kit::pick(&positions, Some(position_index(now.summon_position)))).detail(tr!("拖动输入窗后，会自动改成「上次拖放的位置」。", "Dragging the launcher changes this to “Last position”.")),
        kit::row(ID_RETENTION, LABELS[1].s(), kit::pick(&retentions, retention_index(now.input_retention))).detail(tr!("在这段时间内再次呼出，上次输入的文字还在。", "Open the launcher again within this time and your text is still there.")),
    ];
    out.push(Item::Group(kit::group(tr!("呼出", "Opening"), opens)));
    STATE.with(|s| {
        let s = s.borrow();
        let number = |f: LimitField, id: Id, label: Text, text: &FieldText| kit::row(id, label.s(), kit::number(text.item(id, ""))).detail(&range_text(f)).warns(&s.reasons[side(f)]);
        let recents = number(LimitField::Recents, ID_RECENTS_LIMIT, LABELS[4], &s.recents);
        let recents = if now.show_recents { recents } else { recents.enabled(false).detail(tr!("打开「显示最近区」后可以修改。", "Turn on “Show Recent” to change this.")) };
        let shows = [
            kit::row(ID_SEARCH, LABELS[2].s(), Set::Switch(now.search_local_apps)).detail(tr!("在结果里列出这台电脑上安装的应用。", "Includes the apps installed on this PC in the results.")),
            kit::row(ID_RECENTS, LABELS[3].s(), Set::Switch(now.show_recents)).detail(tr!("还没有输入文字时，列出最近打开过的项目。", "Lists what you opened recently while the launcher is empty.")),
            recents,
            number(LimitField::Pinned, ID_PINNED, LABELS[5], &s.pinned),
            kit::row(ID_NOTES, LABELS[6].s(), Set::Switch(now.show_notes)).detail(tr!("搜索时，在结果里列出内容相符的笔记。", "Includes matching notes in the results.")),
        ];
        out.push(Item::Group(kit::noted(kit::group(tr!("显示内容", "What to show"), shows), NOTES_ARE_FILES.s())));
    });
}

/// The reason lines' texts, 固定区 then 最近区.
#[cfg(test)]
pub fn reasons() -> [String; 2] {
    STATE.with(|s| s.borrow().reasons.clone())
}

/// Every field, in the page's order.
pub const ALL: [LauncherField; 7] = [
    LauncherField::Position,
    LauncherField::Retention,
    LauncherField::SearchApps,
    LauncherField::ShowRecents,
    LauncherField::RecentsLimit,
    LauncherField::PinnedLimit,
    LauncherField::ShowNotes,
];

fn differs(f: LauncherField, a: &Settings, b: &Settings) -> bool {
    match f {
        LauncherField::Position => a.summon_position != b.summon_position,
        LauncherField::Retention => a.input_retention != b.input_retention,
        LauncherField::SearchApps => a.search_local_apps != b.search_local_apps,
        LauncherField::ShowRecents => a.show_recents != b.show_recents,
        LauncherField::ShowNotes => a.show_notes != b.show_notes,
        LauncherField::PinnedLimit => a.pinned_limit != b.pinned_limit,
        LauncherField::RecentsLimit => a.recents_limit != b.recents_limit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_has_a_difference() {
        let a = Settings::default();
        for f in ALL {
            assert!(!differs(f, &a, &a));
        }
        let b = Settings { pinned_limit: a.pinned_limit + 1, ..a.clone() };
        assert_eq!(ALL.iter().filter(|f| differs(**f, &a, &b)).count(), 1);
    }

    #[test]
    fn details_name_the_store_ranges() {
        assert_eq!(range_text(LimitField::Pinned), "可以填 1～50。");
        assert_eq!(range_text(LimitField::Recents), "可以填 1～50。");
    }

    #[test]
    fn a_refused_number_shows_its_reason_until_the_value_changes() {
        let now = Settings::default();
        enter(&now);
        typed(LimitField::Pinned, "0".into());
        show(LauncherField::PinnedLimit, &now, Reason::Say("refused"));
        assert!(shows_reason(LauncherField::PinnedLimit) && !shows_reason(LauncherField::RecentsLimit));
        assert_eq!(reasons(), ["refused".to_string(), String::new()]);
        let next = Settings { pinned_limit: now.pinned_limit + 1, ..now.clone() };
        refresh(&now, &next, |_| false);
        assert!(!shows_reason(LauncherField::PinnedLimit));
    }

    #[test]
    fn the_card_of_the_notes_switch_says_that_notes_are_ordinary_files() {
        let groups = groups(&Settings::default());
        let card = groups.iter().find(|g| g.rows.iter().any(|r| r.id == ID_NOTES)).unwrap();
        assert_eq!(card.note, NOTES_ARE_FILES);
    }

    fn groups(now: &Settings) -> Vec<kit::Group> {
        let mut out = Vec::new();
        items(now, &mut out);
        out.into_iter().map(|i| if let Item::Group(g) = i { g } else { panic!("{i:?}") }).collect()
    }

    /// REQ-405: the reason stands on the row of its field, with the range; how many recent items show is set while they do.
    #[test]
    fn a_number_says_its_range_and_its_reason_on_its_row() {
        let now = Settings::default();
        enter(&now);
        show(LauncherField::RecentsLimit, &now, Reason::Say("refused"));
        let rows = |now: &Settings| {
            let all: Vec<_> = groups(now).into_iter().flat_map(|g| g.rows).collect();
            assert_eq!(all.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), LABELS.map(Text::s), "the search brings each into sight by its name");
            [ID_RECENTS_LIMIT, ID_PINNED].map(|id| all.iter().find(|r| r.id == id).cloned().unwrap())
        };
        let [recents, pinned] = rows(&now);
        assert_eq!([recents.detail, pinned.detail], [LimitField::Recents, LimitField::Pinned].map(range_text));
        assert_eq!((recents.warns.as_str(), pinned.warns.as_str(), recents.off), ("refused", "", false));
        let [recents, pinned] = rows(&Settings { show_recents: false, ..now });
        assert!(recents.off && !pinned.off && matches!(recents.set, Set::Field { .. }));
    }

    #[test]
    fn a_switch_asks_for_the_other_state() {
        let now = Settings::default();
        assert_eq!(picked(ID_SEARCH, None, &now), Some(Change::Edit(LauncherEdit::SearchApps(!now.search_local_apps))));
        assert_eq!(picked(ID_NOTES, None, &now), Some(Change::Edit(LauncherEdit::ShowNotes(!now.show_notes))));
        assert_eq!(picked(ID_POSITION, Some(0), &now), Some(Change::Edit(LauncherEdit::Position(POSITIONS[0]))));
        assert_eq!(picked(ID_POSITION, Some(99), &now), None);
    }
}
