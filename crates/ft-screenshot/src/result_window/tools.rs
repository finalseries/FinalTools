//! The bar over the text: another language or layout for the same picture,
//! tidying, what was found in the text, and the settings of results.
use super::{
    copy::Writing,
    window::{terminated, Event, State},
    Notice,
};
use ft_common::{tr, trf};
use ft_shot_core::ocr::{Copy, Find, Layout, Page, TextSize, Tidy};
use std::ops::Range;
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{HWND, RECT},
        Globalization::{LCMapStringEx, LCMAP_SIMPLIFIED_CHINESE, LCMAP_TRADITIONAL_CHINESE},
        UI::{Controls::*, WindowsAndMessaging::*},
    },
};

/// How many finds of each kind the menu lists.
const LISTED: usize = 12;
/// How much of a find the menu shows, in characters.
const SHOWN: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tool {
    Language,
    Layout,
    Tidy,
    Find,
    Settings,
}

impl Tool {
    pub const ALL: [Self; 5] = [
        Self::Language,
        Self::Layout,
        Self::Tidy,
        Self::Find,
        Self::Settings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Language => tr!("语言 ▾", "Language ▾"),
            Self::Layout => tr!("版面 ▾", "Layout ▾"),
            Self::Tidy => tr!("整理 ▾", "Tidy ▾"),
            Self::Find => tr!("提取 ▾", "Extract ▾"),
            Self::Settings => tr!("设置 ▾", "Settings ▾"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Act {
    /// None for the language of the system.
    Language(Option<String>),
    Layout(Layout),
    Tidy(Tidy),
    /// Into traditional characters, or into simplified ones.
    Script(bool),
    Undo,
    /// Select this and copy it.
    Take(Range<usize>),
    /// Copy every one, each on its own line.
    TakeAll(Find),
    AutoCopy,
    Picture,
    Marks,
    Size(TextSize),
    KeepLayout,
    KeepLanguage,
}

/// One line of a menu.
pub(super) enum Entry {
    Line,
    /// Nothing to choose, only to read.
    Note(String),
    Item {
        label: String,
        act: Act,
        checked: bool,
        enabled: bool,
    },
    Sub(String, Vec<Entry>),
}

fn item(label: impl Into<String>, act: Act) -> Entry {
    marked(label, act, false)
}

fn marked(label: impl Into<String>, act: Act, checked: bool) -> Entry {
    Entry::Item {
        label: label.into(),
        act,
        checked,
        enabled: true,
    }
}

/// Recognised text in a menu: an ampersand is no mnemonic, and a tab no key.
fn literal(text: &[u16]) -> String {
    let text = String::from_utf16_lossy(text);
    let mut short: String = text.chars().take(SHOWN).collect();
    if short.len() < text.len() {
        short.push('…');
    }
    short.replace('&', "&&").replace('\t', " ")
}

/// Character by character, so the text keeps its length and its meaning may
/// need another look. None if nothing changes.
// https://learn.microsoft.com/en-us/windows/win32/api/winnls/nf-winnls-lcmapstringex
fn script(text: &[u16], traditional: bool) -> Option<Vec<u16>> {
    let flags = if traditional {
        LCMAP_TRADITIONAL_CHINESE
    } else {
        LCMAP_SIMPLIFIED_CHINESE
    };
    let map = |out: Option<&mut [u16]>| unsafe {
        let locale = windows::core::w!("zh-CN");
        LCMapStringEx(locale, flags, text, out, None, None, Default::default())
    };
    // Zero for an empty text and for a failure.
    let len = usize::try_from(map(None)).ok().filter(|n| *n > 0)?;
    let mut out = Vec::new();
    out.try_reserve_exact(len).ok()?;
    out.resize(len, 0);
    (map(Some(&mut out)) as usize == len && out != text).then_some(out)
}

struct Popup(HMENU);

impl Drop for Popup {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

/// The commands count from one, in the order of `acts`.
fn build(entries: Vec<Entry>, acts: &mut Vec<Act>) -> Result<Popup, Notice> {
    let oom = |_| Notice::OutOfMemory;
    let menu = Popup(unsafe { CreatePopupMenu() }.map_err(oom)?);
    let add = |flags, id, label: &str| {
        let label: Vec<u16> = label.encode_utf16().chain([0]).collect();
        unsafe { AppendMenuW(menu.0, flags, id, PCWSTR(label.as_ptr())) }.map_err(oom)
    };
    for entry in entries {
        match entry {
            Entry::Line => add(MF_SEPARATOR, 0, "")?,
            Entry::Note(label) => add(MF_STRING | MF_GRAYED, 0, &label)?,
            Entry::Item {
                label,
                act,
                checked,
                enabled,
            } => {
                acts.push(act);
                let mut flags = MF_STRING;
                if checked {
                    flags |= MF_CHECKED;
                }
                if !enabled {
                    flags |= MF_GRAYED;
                }
                add(flags, acts.len(), &label)?;
            }
            Entry::Sub(label, entries) => {
                let sub = build(entries, acts)?;
                add(MF_POPUP, sub.0 .0 as usize, &label)?;
                // It goes with the menu that it hangs on.
                std::mem::forget(sub);
            }
        }
    }
    Ok(menu)
}

impl State {
    pub(super) fn entries(&self, tool: Tool) -> Vec<Entry> {
        match tool {
            Tool::Language => {
                let (wanted, used) = (self.wanted.borrow(), self.used.borrow());
                let mut out = vec![marked(
                    tr!("同系统语言", "Same as Windows"),
                    Act::Language(None),
                    wanted.is_none(),
                )];
                out.extend(self.installed.borrow().iter().map(|l| {
                    let chosen = wanted.is_some() && l.tag.eq_ignore_ascii_case(&used);
                    let act = Act::Language(Some(l.tag.clone()));
                    marked(l.shown().replace('&', "&&"), act, chosen)
                }));
                out.push(Entry::Line);
                out.push(Entry::Note(
                    tr!(
                        "选择后会重新识别这张图",
                        "Changing this recognizes the text in this image again"
                    )
                    .into(),
                ));
                out
            }
            Tool::Layout => {
                let used = self.layout_used.get();
                let entry = |l: Layout| marked(l.label(), Act::Layout(l), l == used);
                Layout::ALL.map(entry).into()
            }
            Tool::Tidy => {
                let part = !self.selection().is_empty();
                let undo = self.document.borrow().can_undo();
                let tidy = |t: Tidy| item(t.label(), Act::Tidy(t));
                vec![
                    Entry::Note(
                        if part {
                            tr!("整理选中的文字", "Tidy Selected Text")
                        } else {
                            tr!("整理全部文字", "Tidy All Text")
                        }
                        .into(),
                    ),
                    Entry::Line,
                    tidy(Tidy::BlankLines),
                    tidy(Tidy::Spaces),
                    Entry::Line,
                    tidy(Tidy::ChineseMarks),
                    tidy(Tidy::HalfWidth),
                    item(
                        tr!("繁体转简体", "Convert Traditional Chinese to Simplified"),
                        Act::Script(false),
                    ),
                    item(
                        tr!("简体转繁体", "Convert Simplified Chinese to Traditional"),
                        Act::Script(true),
                    ),
                    tidy(Tidy::Upper),
                    tidy(Tidy::Lower),
                    Entry::Line,
                    Entry::Item {
                        label: tr!("撤销\tCtrl+Z", "Undo\tCtrl+Z").into(),
                        act: Act::Undo,
                        checked: false,
                        enabled: undo,
                    },
                ]
            }
            Tool::Find => self.finds(),
            Tool::Settings => {
                let prefs = self.prefs.borrow();
                let used = self.size.get();
                let size = |s: TextSize| marked(s.label(), Act::Size(s), s == used);
                let (layout, wanted) = (self.layout_used.get(), self.wanted.borrow());
                let language = match &*wanted {
                    None => tr!("同系统语言", "Same as Windows").to_owned(),
                    Some(_) => self.language_name().replace('&', "&&"),
                };
                vec![
                    marked(
                        tr!("识别后自动复制", "Copy Automatically After Recognition"),
                        Act::AutoCopy,
                        prefs.copy,
                    ),
                    marked(
                        tr!("显示原图", "Show Original Image"),
                        Act::Picture,
                        self.pictured.get(),
                    ),
                    marked(
                        tr!("在原图上标出文字", "Highlight Text on Image"),
                        Act::Marks,
                        self.marks(),
                    ),
                    Entry::Sub(
                        tr!("文字大小", "Text Size").into(),
                        TextSize::ALL.map(size).into(),
                    ),
                    Entry::Line,
                    Entry::Item {
                        label: trf!(
                            "以后都用这个版面：{}",
                            "Always Use This Layout: {}",
                            layout.label()
                        ),
                        act: Act::KeepLayout,
                        checked: layout == prefs.layout,
                        enabled: layout != prefs.layout,
                    },
                    Entry::Item {
                        label: trf!(
                            "以后都用这个语言：{language}",
                            "Always Use This Language: {language}"
                        ),
                        act: Act::KeepLanguage,
                        checked: *wanted == prefs.language,
                        enabled: *wanted != prefs.language,
                    },
                ]
            }
        }
    }

    fn finds(&self) -> Vec<Entry> {
        let document = self.document.borrow();
        let text = document.text();
        let mut out = Vec::new();
        for kind in Find::ALL {
            let all = distinct(text, kind);
            if all.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push(Entry::Line);
            }
            let (count, name) = (all.len(), kind.label());
            out.push(Entry::Note(trf!(
                "{name}（{count}），点一下就复制",
                "{name} ({count}). Click to copy"
            )));
            for range in all.into_iter().take(LISTED) {
                out.push(item(literal(&text[range.clone()]), Act::Take(range)));
            }
            if count > 1 {
                out.push(item(
                    trf!("复制全部{name}", "Copy All: {name}"),
                    Act::TakeAll(kind),
                ));
            }
        }
        if out.is_empty() {
            out.push(Entry::Note(
                tr!(
                    "没有找到网址、邮箱或电话",
                    "No web addresses, email addresses, or phone numbers found"
                )
                .into(),
            ));
        }
        out
    }

    /// Shows the menu of a tool below its button and does what was chosen.
    // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-trackpopupmenuex
    pub(super) fn open_menu(&self, tool: Tool, button: HWND) -> Result<(), Notice> {
        // What is listed has to be in the text.
        if tool == Tool::Find && !self.settled() {
            return Ok(());
        }
        self.settle();
        let before = self.document.borrow().revision();
        let mut acts = Vec::new();
        let menu = build(self.entries(tool), &mut acts)?;
        let mut r = RECT::default();
        let chosen = unsafe {
            GetWindowRect(button, &mut r).map_err(|_| Notice::OutOfMemory)?;
            let flags = (TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN).0;
            TrackPopupMenuEx(menu.0, flags, r.left, r.bottom, self.frame, None).0
        };
        let chosen = usize::try_from(chosen).ok().and_then(|n| n.checked_sub(1));
        if let Some(act) = chosen.and_then(|n| acts.into_iter().nth(n)) {
            self.settle();
            // The picture may have been read again while the menu was open.
            let moved = self.document.borrow().revision() != before;
            if !(moved && matches!(act, Act::Take(_))) {
                self.act(act);
            }
        }
        Ok(())
    }

    pub(super) fn act(&self, act: Act) {
        match act {
            Act::Language(tag) => {
                if !self.reading.replace(true) {
                    self.event(Event::Language(tag));
                    self.tell();
                }
            }
            Act::Layout(layout) => {
                if self.show_text(&self.page.borrow(), layout) {
                    self.layout_used.set(layout);
                }
            }
            Act::Tidy(tidy) => self.change(|text| tidy.apply(text)),
            Act::Script(traditional) => self.change(|text| script(text, traditional)),
            Act::Undo => self.step(true),
            Act::Take(range) => self.take(range),
            Act::TakeAll(kind) => self.take_all(kind),
            Act::AutoCopy => self.prefer(|p| p.copy = !p.copy),
            // By what this window shows: another one may have changed the
            // settings since.
            Act::Picture => {
                let on = !self.pictured.get();
                self.prefer(|p| p.picture = on);
                self.show_picture(on);
            }
            Act::Marks => {
                let on = !self.marks();
                self.prefer(|p| p.marks = on);
                self.picture.mark(self.pane.get(), on);
                // Nothing would be seen of them otherwise.
                if on && !self.pictured.get() {
                    self.act(Act::Picture);
                }
            }
            Act::Size(size) => {
                self.prefer(|p| p.size = size);
                self.size.set(size);
                self.renew_font();
            }
            Act::KeepLayout => self.prefer(|p| p.layout = self.layout_used.get()),
            Act::KeepLanguage => {
                let wanted = self.wanted.borrow().clone();
                self.prefer(|p| p.language = wanted);
            }
        }
    }

    /// Whether marks can be seen in this window.
    fn marks(&self) -> bool {
        self.pictured.get() && self.picture.marked()
    }

    /// The event loop sees the difference and passes it on.
    fn prefer(&self, change: impl FnOnce(&mut ft_shot_core::ocr::Recognition)) {
        change(&mut self.prefs.borrow_mut());
    }

    /// The text of the control is the one of the document from here on.
    fn settled(&self) -> bool {
        self.settle();
        let known = !self.touched.get();
        if !known {
            self.event(Event::Notice(Notice::OutOfMemory));
        }
        known
    }

    /// One undo takes back this and nothing else.
    fn put(&self, range: Range<usize>, text: &[u16]) {
        self.document.borrow_mut().end_step();
        self.replace(range, text);
        self.document.borrow_mut().end_step();
    }

    /// The words of a page instead of the text. Edits go, but one undo brings
    /// them back. Without any, there is nothing to lose with the new text
    /// either. False, after a notice, if the text is still the old one.
    pub(super) fn show_text(&self, page: &Page, layout: Layout) -> bool {
        if !self.settled() {
            return false;
        }
        let Ok(text) = page.text(layout).and_then(|t| terminated(&t)) else {
            self.event(Event::Notice(Notice::OutOfMemory));
            return false;
        };
        let fresh = !self.document.borrow().dirty();
        let len = self.document.borrow().text().len();
        self.put(0..len, &text);
        let shown = !self.touched.get() && self.document.borrow().text() == &text[..text.len() - 1];
        self.send(EM_SETSEL, 0, 0);
        self.send(EM_SCROLLCARET, 0, 0);
        if fresh && shown {
            let kept = self.document.borrow_mut().keep();
            if kept.is_err() {
                self.event(Event::Notice(Notice::OutOfMemory));
            }
        }
        self.judge();
        shown
    }

    /// The selection, or everything if there is none.
    fn change(&self, f: impl FnOnce(&[u16]) -> Option<Vec<u16>>) {
        if !self.settled() {
            return;
        }
        let part = self.selection();
        let (range, new) = {
            let document = self.document.borrow();
            let text = document.text();
            let range = if part.is_empty() {
                0..text.len()
            } else {
                part.clone()
            };
            (range.clone(), f(&text[range]))
        };
        let Some(new) = new else { return };
        let Ok(new) = terminated(&new) else {
            return self.event(Event::Notice(Notice::OutOfMemory));
        };
        let start = range.start;
        self.put(range, &new);
        let end = if part.is_empty() {
            start
        } else {
            start + new.len() - 1
        };
        self.send(EM_SETSEL, start, end as isize);
        self.send(EM_SCROLLCARET, 0, 0);
    }

    fn take(&self, range: Range<usize>) {
        if !self.settled() {
            return;
        }
        self.send(EM_SETSEL, range.start, range.end as isize);
        self.send(EM_SCROLLCARET, 0, 0);
        self.copy_selection();
    }

    fn take_all(&self, kind: Find) {
        if self.copying.get() || !self.settled() {
            return;
        }
        let mut out: Vec<u16> = Vec::new();
        {
            let document = self.document.borrow();
            let text = document.text();
            for range in distinct(text, kind) {
                if !out.is_empty() {
                    out.extend([u16::from(b'\r'), u16::from(b'\n')]);
                }
                out.extend_from_slice(&text[range]);
            }
        }
        if !out.is_empty() {
            self.copying.set(true);
            self.event(Event::Copy(Writing::new(Copy::apart(out), false)));
        }
    }
}

/// Each text once, where it comes first.
fn distinct(text: &[u16], kind: Find) -> Vec<Range<usize>> {
    let mut seen = std::collections::HashSet::new();
    let mut all = kind.all(text);
    all.retain(|r| seen.insert(&text[r.clone()]));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn characters_change_between_the_two_scripts() {
        assert_eq!(
            script(&wide("识别文字 ABC"), true),
            Some(wide("識別文字 ABC"))
        );
        assert_eq!(script(&wide("識別文字"), false), Some(wide("识别文字")));
        assert_eq!(script(&wide("ABC"), true), None);
        assert_eq!(script(&[], true), None);
    }

    #[test]
    fn text_from_a_picture_is_no_command_of_the_menu() {
        assert_eq!(literal(&wide("a&b\tc")), "a&&b c");
        let long = "长".repeat(60);
        assert_eq!(literal(&wide(&long)).chars().count(), SHOWN + 1);
    }

    #[test]
    fn a_text_that_was_found_twice_is_listed_once() {
        let text = wide("a@b.cn x@y.cn a@b.cn");
        assert_eq!(distinct(&text, Find::Mail), [0..6, 7..13]);
    }
}
