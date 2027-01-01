//! The questions of the screen that is annotated and of a recording.
use super::Notice;
use crate::{
    ask::{Ask, Part, Question, Top},
    pin_window::Class,
};
use ft_common::tr;
use ft_screenshot::glass::Icon;
use ft_shot_core::{region::DesktopRect, watch::Choice};
use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, RECT},
        UI::WindowsAndMessaging::*,
    },
};

/// What it asks.
#[derive(Clone, Copy)]
pub struct Words {
    pub icon: Icon,
    pub says: fn(Part) -> &'static str,
}

pub const MARKS: Words = Words {
    icon: Icon::Trash,
    says: |part| match part {
        Part::Name => tr!("放弃标注", "Discard Annotations"),
        Part::Title => tr!("放弃标注并关闭截图？", "Discard annotations and close?"),
        Part::Detail => tr!(
            "标注还没有输出，放弃后不能恢复",
            "They haven’t been exported. This can’t be undone."
        ),
        Part::Yes => tr!("放弃", "Discard"),
    },
};

pub struct DiscardConfirm {
    question: Question,
    /// In front again when this goes.
    back: HWND,
}

impl DiscardConfirm {
    pub fn open(owner: HWND, work: DesktopRect) -> Result<Self, Notice> {
        Self::ask(owner, owner, work, MARKS)
    }

    pub fn ask(owner: HWND, back: HWND, work: DesktopRect, words: Words) -> Result<Self, Notice> {
        static REGISTERED: Class = Class::new();
        let question = Ask {
            class: (&REGISTERED, w!("FinalTools.Screenshot.DiscardConfirm")),
            owner: Some(owner),
            topmost: true,
            over: RECT {
                left: work.left,
                top: work.top,
                right: work.right,
                bottom: work.bottom,
            },
            work,
            top: Top::Icon(words.icon),
            says: move |part| (words.says)(part).to_owned(),
            visible: true,
        }
        .open()?;
        Ok(Self { question, back })
    }

    pub fn hwnd(&self) -> HWND {
        self.question.hwnd()
    }

    pub fn raise(&self) {
        self.question.raise();
    }

    pub fn choice(&self) -> Option<Choice> {
        self.question.choice()
    }
}

impl Drop for DiscardConfirm {
    fn drop(&mut self) {
        unsafe {
            if GetForegroundWindow() == self.hwnd() && IsWindow(Some(self.back)).as_bool() {
                let _ = SetForegroundWindow(self.back);
            }
        }
    }
}
