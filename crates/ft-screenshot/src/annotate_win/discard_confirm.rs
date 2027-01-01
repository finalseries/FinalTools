//! A modeless prompt. The window procedure records a choice only. The
//! overlay consumes it after dispatch, before the next queued message.
use super::{gdi_text, Class, Notice, Window};
use crate::labels::keep;
use ft_common::tr;
use ft_shot_core::{region::DesktopRect, watch::Choice};
use windows::{
    core::{w, Owned, HSTRING, PCWSTR},
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow},
            Input::KeyboardAndMouse::SetFocus,
            WindowsAndMessaging::*,
        },
    },
};

const CLASS: PCWSTR = w!("FinalTools.Screenshot.DiscardConfirm");
const CANCEL: usize = 2; // IDCANCEL, also sent for Escape
pub(super) const DISCARD: usize = 101;

/// What it asks.
#[derive(Clone, Copy)]
pub struct Words {
    pub title: fn() -> String,
    pub body: fn() -> String,
    pub discard: fn() -> String,
}

const MARKS: Words = Words {
    title: || tr!("放弃标注", "Discard Annotations").to_owned(),
    body: || {
        tr!(
            "当前有未输出的标注，确定要放弃并关闭截图吗？",
            "Some annotations haven’t been exported. Discard them and close the screenshot?"
        )
        .to_owned()
    },
    discard: || tr!("放弃", "Discard").to_owned(),
};

pub struct DiscardConfirm {
    // Destroy the controls before freeing the font they borrow.
    window: Window,
    _font: Owned<HFONT>,
    /// In front again when this goes.
    back: HWND,
}

impl DiscardConfirm {
    pub fn open(owner: HWND, work: DesktopRect) -> Result<Self, Notice> {
        Self::ask(owner, owner, work, MARKS)
    }

    pub fn ask(owner: HWND, back: HWND, work: DesktopRect, words: Words) -> Result<Self, Notice> {
        static REGISTERED: Class = Class(std::sync::Mutex::new(false));
        REGISTERED.register(CLASS, Some(proc))?;

        let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
        let ex = WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        let cx = work.left.midpoint(work.right);
        let cy = work.top.midpoint(work.bottom);
        let oom = |_| Notice::OutOfMemory;
        unsafe {
            let instance = GetModuleHandleW(None).map_err(oom)?.into();
            let h = CreateWindowExW(
                ex,
                CLASS,
                &HSTRING::from((words.title)()),
                style,
                cx,
                cy,
                1,
                1,
                Some(owner),
                None,
                Some(instance),
                None,
            )
            .map_err(oom)?;
            let font;
            let window = Window(h);
            keep(h, words.title);
            // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getdpiforwindow
            // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-adjustwindowrectexfordpi
            let dpi = GetDpiForWindow(h);
            if dpi == 0 {
                return Err(Notice::OutOfMemory);
            }
            let px = |n: i32| (n * dpi as i32 + 48) / 96;
            let mut r = RECT {
                right: px(440),
                bottom: px(120),
                ..Default::default()
            };
            AdjustWindowRectExForDpi(&mut r, style, false, ex, dpi).map_err(oom)?;
            let (width, height) = (r.right - r.left, r.bottom - r.top);
            SetWindowPos(
                h,
                None,
                cx - width / 2,
                cy - height / 2,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .map_err(oom)?;

            font = gdi_text::font(px(16) as u32)?;
            let child = |id: usize,
                         class: PCWSTR,
                         label: fn() -> String,
                         style: WINDOW_STYLE,
                         [x, y, w, hgt]: [i32; 4]| {
                let control = CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    class,
                    &HSTRING::from(label()),
                    WS_VISIBLE | WS_CHILD | style,
                    px(x),
                    px(y),
                    // So that the right side is where it is asked for.
                    px(x + w) - px(x),
                    px(y + hgt) - px(y),
                    Some(h),
                    Some(HMENU(id as *mut _)),
                    Some(instance),
                    None,
                )
                .map_err(oom)?;
                keep(control, label);
                SendMessageW(control, WM_SETFONT, Some(WPARAM(font.0 as usize)), None);
                Ok::<_, Notice>(control)
            };
            child(
                100,
                w!("STATIC"),
                words.body,
                WINDOW_STYLE::default(),
                [18, 20, 404, 42],
            )?;
            // Its text can be longer than a word.
            let (text, _) = gdi_text::extent(&(words.discard)(), px(16) as u32);
            let wide = (text as i32 * 96 / dpi as i32 + 32).clamp(100, 294);
            child(
                DISCARD,
                w!("BUTTON"),
                words.discard,
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                [312 - wide, 70, wide, 34],
            )?;
            let cancel = child(
                CANCEL,
                w!("BUTTON"),
                || tr!("取消", "Cancel").to_owned(),
                WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
                [324, 70, 100, 34],
            )?;
            let dialog = Self {
                window,
                _font: font,
                back,
            };
            let _ = ShowWindow(h, SW_SHOW);
            dialog.raise();
            let _ = SetFocus(Some(cancel));
            Ok(dialog)
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.window.0
    }

    pub fn raise(&self) {
        unsafe {
            let _ = SetForegroundWindow(self.hwnd());
        }
    }

    pub fn choice(&self) -> Option<Choice> {
        match unsafe { GetWindowLongPtrW(self.hwnd(), GWLP_USERDATA) } as usize {
            DISCARD => Some(Choice::Confirm),
            CANCEL => Some(Choice::Cancel),
            _ => None,
        }
    }
}

impl Drop for DiscardConfirm {
    fn drop(&mut self) {
        if unsafe { GetForegroundWindow() } == self.hwnd() {
            unsafe {
                if IsWindow(Some(self.back)).as_bool() {
                    let _ = SetForegroundWindow(self.back);
                }
            }
        }
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        // https://learn.microsoft.com/en-us/windows/win32/dlgbox/dm-getdefid
        DM_GETDEFID => return LRESULT(((DC_HASDEFID as isize) << 16) | CANCEL as isize),
        WM_CLOSE | WM_COMMAND => {
            let id = if m == WM_CLOSE { CANCEL } else { w.0 };
            if matches!(id, CANCEL | DISCARD) && GetWindowLongPtrW(h, GWLP_USERDATA) == 0 {
                SetWindowLongPtrW(h, GWLP_USERDATA, id as isize);
            }
        }
        WM_ERASEBKGND => {
            let mut rect = RECT::default();
            let _ = GetClientRect(h, &mut rect);
            FillRect(HDC(w.0 as *mut _), &rect, GetSysColorBrush(COLOR_BTNFACE));
            return LRESULT(1);
        }
        WM_CTLCOLORSTATIC => {
            let dc = HDC(w.0 as *mut _);
            SetTextColor(dc, COLORREF(GetSysColor(COLOR_BTNTEXT)));
            SetBkColor(dc, COLORREF(GetSysColor(COLOR_BTNFACE)));
            return LRESULT(GetSysColorBrush(COLOR_BTNFACE).0 as isize);
        }
        _ => return crate::session_message(h, m, w, l),
    }
    LRESULT(0)
}
