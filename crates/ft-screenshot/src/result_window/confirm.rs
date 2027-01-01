//! A question that locks its own result window and nothing else.
use super::{window::work_area, Notice};
use crate::{
    ask::{Ask, Part, Question, Top},
    pin_window::Class,
};
use ft_common::tr;
use ft_screenshot::glass::Icon;
use ft_shot_core::watch::Choice;
use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST},
        UI::{Input::KeyboardAndMouse::EnableWindow, WindowsAndMessaging::*},
    },
};

pub(super) struct Confirm {
    question: Question,
    owner: HWND,
}

pub(super) fn says(part: Part) -> String {
    match part {
        Part::Name => tr!("文字识别结果", "Recognized Text"),
        Part::Title => tr!(
            "舍弃未复制的修改？",
            "Discard the changes you haven’t copied?"
        ),
        Part::Detail => tr!(
            "窗口会关闭，修改不能恢复",
            "The window will close. This can’t be undone."
        ),
        Part::Yes => tr!("舍弃", "Discard"),
    }
    .to_owned()
}

impl Confirm {
    pub fn open(owner: HWND, visible: bool) -> Result<Self, Notice> {
        static REGISTERED: Class = Class::new();
        let oom = |_| Notice::OutOfMemory;
        let mut over = RECT::default();
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-monitorfromwindow
        let work = unsafe {
            GetWindowRect(owner, &mut over).map_err(oom)?;
            work_area(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST))
        };
        let question = Ask {
            class: (&REGISTERED, w!("FinalTools.Screenshot.OcrConfirm")),
            owner: Some(owner),
            topmost: false,
            over,
            work: work.ok_or(Notice::OutOfMemory)?,
            top: Top::Icon(Icon::Trash),
            says,
            visible,
        }
        .open()?;
        let _ = unsafe { EnableWindow(owner, false) };
        Ok(Self { question, owner })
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

impl Drop for Confirm {
    fn drop(&mut self) {
        unsafe {
            // Usable again before the question goes, or Windows activates
            // some other window.
            let _ = EnableWindow(self.owner, true);
            if GetForegroundWindow() == self.hwnd() {
                let _ = SetForegroundWindow(self.owner);
            }
        }
    }
}
