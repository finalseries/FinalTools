//! PR 6 (shape): the 免打扰 page (04-preferences' REQ-420 to REQ-422). It has a switch, 全屏免打扰; the
//! 不呼出名单 list with 移除; an edit for a program file name with 加入; and 从当前有窗口的程序中选择…. Like the
//! 常规 page, the page holds no value of its own. What it shows comes from the app through [`QuietHooks`], and each
//! edit goes back through them and is answered with the values as they stand after it.
//!
//! The page's controls follow `general.rs`'s pattern. The 程序文件名 box is the argument of 加入, not a setting's value
//! (Q11 a): Enter in it, or 加入 by a click, Space or Enter, adds once; leaving it adds nothing and keeps the text while
//! the page shows; Esc clears it; a page change, a close or 退出 discards it.

use std::cell::RefCell;

use ft_prefs_core::prefs::{NameError, NoSummonList, ProgramName};

use super::kit::{self, Event, FieldText, Id, Item, Row};

pub const ID_FULLSCREEN: Id = 180;
pub const ID_LIST: Id = 184;
pub const ID_REMOVE: Id = 185;
pub const ID_NAME: Id = 187;
pub const ID_ADD: Id = 188;
pub const ID_PICK: Id = 189;

/// What the page shows: the two settings as the preferences hold them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuietNow {
    pub fullscreen_dnd: bool,
    pub list: NoSummonList,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuietEdit {
    /// The 全屏免打扰 switch.
    Fullscreen(bool),
    /// 加入: a name typed or picked from the menu.
    Add(ProgramName),
    /// 移除: the selected row.
    Remove(ProgramName),
}

/// How the app answered an edit (the same three answers as the 常规 page's).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuietDone {
    Applied(QuietNow),
    /// The name was already on the list: nothing was written, and the page says so.
    Already(QuietNow),
    /// The edit was made on values that had changed meanwhile: nothing was written, and the page shows the values as
    /// they stand.
    Stale(QuietNow),
    Refused { reason: String, now: QuietNow },
}

#[derive(Clone, Copy)]
pub struct QuietHooks {
    /// The values the page shows now; `None` if the app state is in use.
    pub current: fn() -> Option<QuietNow>,
    /// The hub for the page: applies one edit against the values the page showed. Every applied edit is followed by
    /// one evaluation of the guard in the same message.
    pub apply: fn(QuietEdit, &QuietNow) -> QuietDone,
    /// The programs that have a top-level window now, for the menu: each file name once, ours and listed left out.
    pub candidates: fn() -> Vec<String>,
}

/// The page's texts, in full (the sketch's section 8).
pub mod text {
    use ft_common::lang::Text;
    use ft_common::trf;

    pub const TITLE: Text = Text::new("免打扰", "Do not disturb");
    pub const FULLSCREEN: Text = Text::new("全屏免打扰", "Do not disturb in full screen");
    pub const FULLSCREEN_NOTE: Text = Text::new("开启后，前台是全屏程序时，全局快捷键不生效，按键交给那个程序。刚切换窗口或刚离开全屏时可能例外。", "When on, global shortcuts don't work while a full-screen program is in front; the keys go to that program. There can be exceptions right after switching windows or leaving full screen.");
    pub const LIST: Text = Text::new("不呼出名单", "Do-not-summon list");
    pub const LIST_NOTE: Text = Text::new("前台是名单里的程序时，呼出快捷键和剪贴板历史快捷键不生效，按键交给那个程序。刚切换窗口时可能例外。按程序文件名判断，不区分大小写。", "While a program in this list is in front, the summon shortcut and the clipboard history shortcut don't work; the keys go to that program. There can be exceptions right after switching windows. Programs are told apart by file name, ignoring case.");
    pub const EMPTY: Text = Text::new("名单是空的。", "The list is empty.");
    pub const REMOVE: Text = Text::new("移除", "Remove");
    pub const NAME_LABEL: Text = Text::new("程序文件名", "Program file name");
    pub const NAME_CUE: Text = Text::new("例如 game.exe", "For example game.exe");
    pub const ADD: Text = Text::new("加入", "Add");
    pub const PICK: Text = Text::new("从当前有窗口的程序中选择…", "Choose from programs with open windows…");
    pub const PICK_NONE: Text = Text::new("没有可加入的程序。", "There are no programs to add.");
    pub const EMPTY_NAME: Text = Text::new("请输入程序文件名。", "Enter a program's file name.");
    pub const NOT_A_FILE_NAME: Text = Text::new("只能输入文件名，不能含路径或 \\ / : * ? \" < > | 这些字符。", "Enter only a file name, without a path or any of these characters: \\ / : * ? \" < > |");
    pub const DOTS: Text = Text::new("「.」和「..」不是文件名。", "“.” and “..” are not file names.");
    pub const CONTROL: Text = Text::new("文件名不能含控制字符。", "A file name can't contain control characters.");
    pub const TOO_LONG: Text = Text::new("文件名不能超过 255 个 UTF-16 代码单元。", "A file name can't be longer than 255 UTF-16 code units.");
    pub const OURS: Text = Text::new("不能把 FinalTools 加入不呼出名单。", "FinalTools itself can't be added to the do-not-summon list.");
    pub const NOT_SAVED: Text = Text::new("设置未保存。", "The setting was not saved.");
    pub const FILE_CHANGED: Text = Text::new("设置已被文件更改，请重试。", "The settings were changed by a file. Try again.");
    /// `已加入 X。`
    pub fn added(name: &str) -> String {
        trf!("已加入 {name}。", "Added {name}.")
    }
    /// `X 已在名单中。`
    pub fn already(name: &str) -> String {
        trf!("{name} 已在名单中。", "{name} is already in the list.")
    }
    /// `已移除 X。`
    pub fn removed(name: &str) -> String {
        trf!("已移除 {name}。", "Removed {name}.")
    }
}

/// 加入's check of a typed name: `ProgramName`'s own rule (PR 1), each refusal said in the page's words with its own
/// reason (B12). `NotAFileName` covers four cases of `ProgramName::new`; the page tells them apart on the trimmed
/// name in this order: length, the two dot names, a control character, a reserved character.
pub fn typed(name: &str) -> Result<ProgramName, &'static str> {
    ProgramName::new(name).map_err(|e| match e {
        NameError::Empty => text::EMPTY_NAME.s(),
        NameError::NotAFileName => {
            let n = name.trim();
            if n.encode_utf16().count() > 255 {
                text::TOO_LONG.s()
            } else if n == "." || n == ".." {
                text::DOTS.s()
            } else if n.chars().any(char::is_control) {
                text::CONTROL.s()
            } else {
                text::NOT_A_FILE_NAME.s()
            }
        }
        NameError::Ours => text::OURS.s(),
    })
}

/// The menu's labels: each entry's short form, except that entries whose short forms are equal are shown in full
/// (finding 17 of review round 2).
pub fn labels(entries: &[ProgramName]) -> Vec<String> {
    ft_prefs_core::prefs::short_labels(entries)
}

/// The menu's entries: each program once by `ProgramName`'s own equality (the stored list's `PathKey`, so É.exe and
/// é.EXE are one entry, B11), the first spelling kept, in `ProgramName`'s order, with FinalTools and the names already
/// listed left out.
pub fn menu(names: impl IntoIterator<Item = String>, list: &NoSummonList) -> Vec<ProgramName> {
    let mut out = std::collections::BTreeSet::new();
    for n in names {
        let Ok(p) = ProgramName::new(&n) else { continue };
        if list.contains(p.as_str()) {
            continue;
        }
        // An equal name already in the set stays, with its spelling.
        out.insert(p);
    }
    out.into_iter().collect()
}

/// What the person did on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuietSaid {
    Nothing,
    /// The switch clicked: the other state is asked for.
    Fullscreen(bool),
    /// 加入: the name in the box.
    Add,
    Remove,
    Pick,
}

#[derive(Default)]
struct State {
    name: FieldText,
    /// The list's selected name: 移除 acts on it.
    selected: Option<ProgramName>,
    line: String,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// The page is entered: an empty box, no row selected, no result line (Q11 a: the box's text went with the page).
pub fn enter() {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.name.show("");
        s.selected = None;
        s.line.clear();
    });
}

/// What `event` means on values `now`. Text typed in the box, a row selected and Esc in the box are the page's own.
pub fn said(event: &Event, now: &QuietNow) -> QuietSaid {
    match event {
        Event::Click(ID_FULLSCREEN) => QuietSaid::Fullscreen(!now.fullscreen_dnd),
        Event::Click(ID_ADD) | Event::Enter(ID_NAME) => QuietSaid::Add,
        Event::Click(ID_REMOVE) => QuietSaid::Remove,
        Event::Click(ID_PICK) => QuietSaid::Pick,
        Event::Typed(ID_NAME, text) => {
            STATE.with(|s| s.borrow_mut().name.typed(text.clone()));
            QuietSaid::Nothing
        }
        Event::Escape(ID_NAME) => {
            set_typed("");
            QuietSaid::Nothing
        }
        Event::Select(ID_LIST, row) => {
            let name = now.list.iter().nth(*row).cloned();
            STATE.with(|s| s.borrow_mut().selected = name);
            QuietSaid::Nothing
        }
        _ => QuietSaid::Nothing,
    }
}

/// The page shows `now`: the selected name stays selected if it is still listed.
pub fn refresh(now: &QuietNow) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.selected.as_ref().is_some_and(|k| !now.list.iter().any(|n| n == k)) {
            s.selected = None;
        }
    });
}

/// What was said is in the language from before: it goes.
pub fn language_changed() {
    say("");
}

/// The name of the selected row.
pub fn selected() -> Option<ProgramName> {
    STATE.with(|s| s.borrow().selected.clone())
}

/// Selects the row of `name`, as a click on it would; `false` if it is not listed.
pub fn select(now: &QuietNow, name: &str) -> bool {
    let Ok(n) = ProgramName::new(name) else { return false };
    if !now.list.iter().any(|m| *m == n) {
        return false;
    }
    STATE.with(|s| s.borrow_mut().selected = Some(n));
    true
}

/// The text in the 程序文件名 box.
pub fn typed_name() -> String {
    STATE.with(|s| s.borrow().name.text().to_string())
}

pub fn set_typed(text: &str) {
    STATE.with(|s| s.borrow_mut().name.show(text));
}

pub fn say(text: &str) {
    STATE.with(|s| s.borrow_mut().line = text.to_string());
}

pub fn line_text() -> String {
    STATE.with(|s| s.borrow().line.clone())
}

pub fn items(now: &QuietNow, out: &mut Vec<Item>) {
    out.push(kit::switch(ID_FULLSCREEN, text::FULLSCREEN.s(), now.fullscreen_dnd));
    out.push(kit::note(text::FULLSCREEN_NOTE.s()));
    out.push(Item::Gap);
    out.push(kit::heading(text::LIST.s()));
    out.push(kit::note(text::LIST_NOTE.s()));
    STATE.with(|s| {
        let s = s.borrow();
        let row = s.selected.as_ref().and_then(|k| now.list.iter().position(|n| n == k));
        out.push(kit::list(ID_LIST, now.list.iter().map(|n| Row::plain(n.as_str())).collect(), row, 6, text::EMPTY.s()));
        out.push(kit::buttons([kit::button_if(ID_REMOVE, text::REMOVE.s(), row.is_some())]));
        out.push(s.name.wide(ID_NAME, text::NAME_LABEL.s(), text::NAME_CUE.s()));
        out.push(kit::buttons([kit::button(ID_ADD, text::ADD.s()), kit::button(ID_PICK, text::PICK.s())]));
        out.push(kit::warn(&s.line));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Finding 18 of review round 2: the six reasons `typed` gives, in its order. Not saved and the outside edit come
    /// from the hub, not from `typed`.
    #[test]
    fn typed_says_why_a_name_is_refused() {
        let long = format!("{}.exe", "a".repeat(252));
        for (name, why) in [
            ("   ", text::EMPTY_NAME),
            (long.as_str(), text::TOO_LONG),
            ("..", text::DOTS),
            ("a\u{7}.exe", text::CONTROL),
            ("C:\\game.exe", text::NOT_A_FILE_NAME),
            ("FinalTools.EXE", text::OURS),
        ] {
            assert_eq!(typed(name).err(), Some(why.s()), "{name:?}");
        }
        assert!(typed(" game.exe ").is_ok());
    }

    #[test]
    fn the_menu_lists_each_program_once_by_program_name_equality() {
        let list = NoSummonList::new([ProgramName::new("listed.exe").unwrap()]);
        let names = ["\u{c9}.exe", "\u{e9}.EXE", "LISTED.exe", "finaltools.exe", "tool.exe"].map(String::from);
        let shown: Vec<String> = menu(names, &list).iter().map(|n| n.as_str().to_string()).collect();
        assert_eq!(shown.len(), 2, "{shown:?}");
        assert!(shown.contains(&"\u{c9}.exe".to_string()) && shown.contains(&"tool.exe".to_string()), "the first spelling kept: {shown:?}");
    }

    #[test]
    fn two_entries_that_shorten_alike_are_labelled_in_full() {
        let entries = menu(["abcdefghijklmnAA12345.exe", "abcdefghijklmnBB12345.exe"].map(String::from), &NoSummonList::default());
        assert_eq!(labels(&entries), ["abcdefghijklmnAA12345.exe", "abcdefghijklmnBB12345.exe"]);
    }
}
