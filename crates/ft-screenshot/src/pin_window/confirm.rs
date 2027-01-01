//! The question before every pin is closed, with the pictures that would go.
use super::{manager::shrink, monitor_work_at_cursor, Class, Notice};
use crate::{
    ask::{Ask, Part, Question, Top},
    result_window::work_area,
};
use ft_common::{tr, trf};
use ft_screenshot::pin::PinImage;
use ft_shot_core::watch::Choice;
use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST},
        UI::WindowsAndMessaging::*,
    },
};

pub(super) struct Confirm {
    question: Question,
    trigger: u64,
}

pub(super) fn restore(trigger: u64) {
    let target = HWND(trigger as *mut _);
    unsafe {
        if trigger != 0 && GetForegroundWindow() != target && IsWindow(Some(target)).as_bool() {
            let _ = SetForegroundWindow(target);
        }
    }
}

fn says(count: usize, part: Part) -> String {
    match (part, count) {
        (Part::Name, _) => tr!("关闭所有贴图", "Close All Pins"),
        (Part::Title, 1) => tr!("关闭这张贴图？", "Close this pin?"),
        (Part::Title, _) => return trf!("关闭全部 {count} 张贴图？", "Close all {count} pins?"),
        (Part::Detail, _) => tr!(
            "关闭后不能恢复，没有保存的修改会丢失",
            "This can’t be undone. Unsaved changes are lost."
        ),
        (Part::Yes, 1) => tr!("关闭", "Close"),
        (Part::Yes, _) => tr!("全部关闭", "Close All"),
    }
    .to_owned()
}

impl Confirm {
    /// `images` are those of the pins, the first shown first. In the middle of
    /// the window `over`, or of the screen the pointer is on.
    pub fn open<'a>(
        count: u32,
        images: impl Iterator<Item = &'a PinImage> + Clone,
        over: Option<HWND>,
        trigger: u64,
    ) -> Result<Self, Notice> {
        static REGISTERED: Class = Class::new();
        let mut at = RECT::default();
        let place = over.and_then(|h| unsafe {
            if IsIconic(h).as_bool() || GetWindowRect(h, &mut at).is_err() {
                return None;
            }
            work_area(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST))
        });
        let work = match place {
            Some(work) => work,
            None => {
                let work = monitor_work_at_cursor()?;
                at = RECT {
                    left: work.left,
                    top: work.top,
                    right: work.right,
                    bottom: work.bottom,
                };
                work
            }
        };
        let count = count as usize;
        let question = Ask {
            class: (&REGISTERED, w!("FinalTools.Screenshot.PinConfirm")),
            owner: None,
            topmost: true,
            over: at,
            work,
            top: Top::Pictures(count, &|most, (width, height)| {
                let shown = images.clone().take(most);
                shown.map(|i| shrink(i, width, height)).collect()
            }),
            says: move |part| says(count, part),
            visible: true,
        }
        .open()?;
        Ok(Self { question, trigger })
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
        if unsafe { GetForegroundWindow() } == self.hwnd() {
            restore(self.trigger);
        }
    }
}
