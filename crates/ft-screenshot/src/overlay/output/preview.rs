//! Acceptance-only 1:1 result. A native caption sits outside the client pixels.
use super::*;
use crate::capture::Shot;
use ft_common::{tr, trf};
use windows::Win32::{Foundation::RECT, UI::HiDpi::AdjustWindowRectExForDpi};

const CLASS: PCWSTR = w!("FinalTools.Screenshot.Result");
thread_local! {
    static CURRENT: RefCell<Weak<Preview>> = const { RefCell::new(Weak::new()) };
}

pub(super) struct Preview {
    window: Window,
    shot: Shot,
    errors: isize,
    action: Selection,
    pub closed: Cell<bool>,
    pub shown: Cell<bool>,
}

impl Preview {
    pub fn prepare(action: Selection, shot: Shot, errors: isize) -> Result<Rc<Self>, Notice> {
        static REGISTERED: OnceLock<()> = OnceLock::new();
        if REGISTERED.get().is_none() {
            crate::register(CLASS, Some(proc)).map_err(|_| Notice::CaptureFailed)?;
            let _ = REGISTERED.set(());
        }
        let rect = shot.rect;
        let check = if errors == 0 {
            tr!("坐标校验：通过", "Coordinate check: passed").to_owned()
        } else {
            trf!(
                "坐标校验：不符 {errors} 个像素",
                "Coordinate check: {errors} pixels differ"
            )
        };
        let title: Vec<_> = trf!(
            "测试结果 · {} · {check}\0",
            "Test result · {} · {check}\0",
            rect.dimensions()
        )
        .encode_utf16()
        .collect();
        let style = WS_POPUP | WS_CAPTION;
        let ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
        // Build hidden. The outer loop drops the overlay and restores focus
        // and pins before showing this window without activation.
        let window = unsafe {
            let h = Window(
                CreateWindowExW(
                    ex,
                    CLASS,
                    PCWSTR(title.as_ptr()),
                    style,
                    rect.left,
                    rect.top,
                    rect.width(),
                    rect.height(),
                    None,
                    None,
                    Some(
                        GetModuleHandleW(None)
                            .map_err(|_| Notice::CaptureFailed)?
                            .into(),
                    ),
                    None,
                )
                .map_err(|_| Notice::OutOfMemory)?,
            );
            let mut r = RECT {
                left: rect.left,
                top: rect.top,
                right: rect.right,
                bottom: rect.bottom,
            };
            AdjustWindowRectExForDpi(&mut r, style, false, ex, GetDpiForWindow(h.0))
                .map_err(|_| Notice::CaptureFailed)?;
            SetWindowPos(
                h.0,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
            .map_err(|_| Notice::CaptureFailed)?;
            h
        };
        let result = Rc::new(Self {
            window,
            shot,
            errors,
            action,
            closed: Cell::new(false),
            shown: Cell::new(false),
        });
        CURRENT.with_borrow_mut(|slot| *slot = Rc::downgrade(&result));
        Ok(result)
    }

    pub fn show(&self) {
        unsafe {
            let _ = ShowWindow(self.window.0, SW_SHOWNA);
            let _ = UpdateWindow(self.window.0);
        }
    }

    fn query(&self, index: usize) -> isize {
        match index {
            0 => self.shot.rect.width() as isize,
            1 => self.shot.rect.height() as isize,
            2 => self.errors,
            3 => match self.action {
                Selection::Copy => 1,
                Selection::Save => 2,
                Selection::Pin => 3,
                Selection::Toolbar => 0,
            },
            _ => -1,
        }
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(p) = CURRENT
        .with_borrow(Weak::upgrade)
        .filter(|p| p.window.0 == h)
    else {
        return crate::session_message(h, m, w, l);
    };
    match m {
        probe::QUERY => return LRESULT(p.query(w.0)),
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_CLOSE | WM_LBUTTONUP | WM_NCLBUTTONUP => {
            p.closed.set(true);
            let _ = PostMessageW(Some(h), WM_NULL, WPARAM(0), LPARAM(0));
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            let (width, height) = (p.shot.rect.width(), p.shot.rect.height());
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            SetDIBitsToDevice(
                dc,
                0,
                0,
                width as u32,
                height as u32,
                0,
                0,
                0,
                height as u32,
                p.shot.bgra.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
            );
            let _ = EndPaint(h, &ps);
        }
        _ => return crate::session_message(h, m, w, l),
    }
    LRESULT(0)
}
