//! A modeless prompt. The window procedure records a choice only. The
//! board consumes it after dispatch, before the next queued message.
use super::{monitor_work_at_cursor, Class, Notice, Window};
use crate::labels::keep;
use ft_common::{tr, trf, wtr};
use ft_shot_core::watch::Choice;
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

const CLASS: PCWSTR = w!("FinalTools.Screenshot.PinConfirm");
const CANCEL: usize = 2; // IDCANCEL, also sent for Escape
pub(super) const CLOSE_ALL: usize = 101;

pub(super) struct Confirm {
    // Destroy the controls before freeing the font they borrow.
    window: Window,
    _font: Owned<HFONT>,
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

impl Confirm {
    pub fn open(count: u32, trigger: u64) -> Result<Self, Notice> {
        static REGISTERED: Class = Class::new();
        REGISTERED.register(CLASS, Some(proc))?;
        let work = monitor_work_at_cursor()?;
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
                wtr!("关闭所有贴图", "Close all pins"),
                style,
                cx,
                cy,
                1,
                1,
                None,
                None,
                Some(instance),
                None,
            )
            .map_err(oom)?;
            let window = Window(h);
            keep(h, || tr!("关闭所有贴图", "Close all pins").to_owned());
            let dpi = GetDpiForWindow(h);
            if dpi == 0 {
                return Err(Notice::OutOfMemory);
            }
            let px = |n: i32| (n * dpi as i32 + 48) / 96;
            let mut r = RECT {
                right: px(360),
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
            let font = CreateFontW(
                -px(16),
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                DEFAULT_QUALITY,
                0,
                w!("Segoe UI"),
            );
            if font.is_invalid() {
                return Err(Notice::OutOfMemory);
            }
            let font = Owned::new(font);
            let child = |id: usize,
                         class: PCWSTR,
                         label: Box<dyn Fn() -> String>,
                         style: WINDOW_STYLE,
                         [x, y, w, hgt]: [i32; 4]| {
                let control = CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    class,
                    &HSTRING::from(label()),
                    WS_VISIBLE | WS_CHILD | style,
                    px(x),
                    px(y),
                    px(w),
                    px(hgt),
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
                Box::new(
                    move || trf!(zh: ("确定要关闭全部 {count} 张贴图吗？"), en: ("Close {}?", ft_common::lang::count(count, "pin", "pins"))),
                ),
                WINDOW_STYLE::default(),
                [18, 20, 324, 42],
            )?;
            child(
                CLOSE_ALL,
                w!("BUTTON"),
                Box::new(|| tr!("关闭全部", "Close all").to_owned()),
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                [132, 70, 100, 34],
            )?;
            let cancel = child(
                CANCEL,
                w!("BUTTON"),
                Box::new(|| tr!("取消", "Cancel").to_owned()),
                WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
                [244, 70, 100, 34],
            )?;
            let dialog = Self {
                window,
                _font: font,
                trigger,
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
            CLOSE_ALL => Some(Choice::Confirm),
            CANCEL => Some(Choice::Cancel),
            _ => None,
        }
    }
}

impl Drop for Confirm {
    fn drop(&mut self) {
        if unsafe { GetForegroundWindow() } == self.hwnd() {
            restore(self.trigger);
        }
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        DM_GETDEFID => return LRESULT(((DC_HASDEFID as isize) << 16) | CANCEL as isize),
        WM_CLOSE | WM_COMMAND => {
            let id = if m == WM_CLOSE { CANCEL } else { w.0 };
            if matches!(id, CANCEL | CLOSE_ALL) && GetWindowLongPtrW(h, GWLP_USERDATA) == 0 {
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
