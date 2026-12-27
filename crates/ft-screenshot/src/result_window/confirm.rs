//! A modeless prompt that locks its own result window and nothing else. The
//! window procedure records a choice only, and the result reads it after dispatch.
use super::{window::work_area, Class, Notice, Window};
use crate::labels::keep;
use ft_common::{tr, wtr};
use ft_shot_core::{region::DesktopRect, watch::Choice};
use windows::{
    core::{w, Owned, HSTRING, PCWSTR},
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow},
            Input::KeyboardAndMouse::{EnableWindow, SetFocus},
            WindowsAndMessaging::*,
        },
    },
};

const CLASS: PCWSTR = w!("FinalTools.Screenshot.OcrConfirm");
const CANCEL: usize = 2; // IDCANCEL, also sent for Escape
pub(super) const DISCARD: usize = 101;

pub(super) struct Confirm {
    // Destroy the controls before freeing the font they borrow.
    window: Option<Window>,
    _font: Owned<HFONT>,
    owner: HWND,
}

/// Centred on the owner, but completely on its screen. The owner may have been
/// dragged almost out of sight, and it is locked while the prompt is open.
pub(super) fn beside(work: DesktopRect, owner: RECT, width: i32, height: i32) -> (i32, i32) {
    let x = owner.left.midpoint(owner.right) - width / 2;
    let y = owner.top.midpoint(owner.bottom) - height / 2;
    (
        x.min(work.right - width).max(work.left),
        y.min(work.bottom - height).max(work.top),
    )
}

impl Confirm {
    pub fn open(owner: HWND, visible: bool) -> Result<Self, Notice> {
        static REGISTERED: Class = Class::new();
        REGISTERED.register(CLASS, Some(proc))?;
        let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
        let oom = |_| Notice::OutOfMemory;
        unsafe {
            let instance = GetModuleHandleW(None).map_err(oom)?.into();
            let mut at = RECT::default();
            GetWindowRect(owner, &mut at).map_err(oom)?;
            // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-monitorfromwindow
            let work = work_area(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST))
                .ok_or(Notice::OutOfMemory)?;
            // Created on that screen, so it starts with the right scale.
            let (x, y) = beside(work, at, 1, 1);
            let ex = WINDOW_EX_STYLE::default();
            let h = CreateWindowExW(
                ex,
                CLASS,
                wtr!("文字识别结果", "Recognized text"),
                style,
                x,
                y,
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
            keep(h, || tr!("文字识别结果", "Recognized text").to_owned());
            let dpi = GetDpiForWindow(h);
            if dpi == 0 {
                return Err(Notice::OutOfMemory);
            }
            let px = |n: i32| (n * dpi as i32 + 48) / 96;
            let mut r = RECT {
                right: px(320),
                bottom: px(116),
                ..Default::default()
            };
            AdjustWindowRectExForDpi(&mut r, style, false, ex, dpi).map_err(oom)?;
            let (width, height) = (r.right - r.left, r.bottom - r.top);
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            let (x, y) = beside(work, at, width, height);
            SetWindowPos(h, None, x, y, width, height, flags).map_err(oom)?;
            font = super::window::message_font(dpi)?;
            let child = |id: usize,
                         class,
                         label: fn() -> String,
                         style: WINDOW_STYLE,
                         [x, y, w, h_]: [i32; 4]| {
                let control = CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    class,
                    &HSTRING::from(label()),
                    WS_VISIBLE | WS_CHILD | style,
                    px(x),
                    px(y),
                    px(w),
                    px(h_),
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
            let button = |style: i32| WS_TABSTOP | WINDOW_STYLE(style as u32);
            child(
                100,
                w!("STATIC"),
                || {
                    tr!(
                        "舍弃未复制的修改？",
                        "Discard the changes you have not copied?"
                    )
                    .to_owned()
                },
                WINDOW_STYLE::default(),
                [18, 20, 284, 36],
            )?;
            child(
                DISCARD,
                w!("BUTTON"),
                || tr!("舍弃", "Discard").to_owned(),
                button(BS_PUSHBUTTON),
                [106, 68, 92, 32],
            )?;
            let cancel = child(
                CANCEL,
                w!("BUTTON"),
                || tr!("取消", "Cancel").to_owned(),
                button(BS_DEFPUSHBUTTON),
                [210, 68, 92, 32],
            )?;
            let _ = EnableWindow(owner, false);
            if visible {
                let _ = ShowWindow(h, SW_SHOW);
                let _ = SetForegroundWindow(h);
            }
            let _ = SetFocus(Some(cancel));
            Ok(Self {
                window: Some(window),
                _font: font,
                owner,
            })
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.window.as_ref().map_or(HWND::default(), |w| w.0)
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

impl Drop for Confirm {
    fn drop(&mut self) {
        unsafe {
            // Usable again before the prompt goes, or Windows activates
            // some other window.
            let _ = EnableWindow(self.owner, true);
            if GetForegroundWindow() == self.hwnd() {
                let _ = SetForegroundWindow(self.owner);
            }
        }
        self.window = None;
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
