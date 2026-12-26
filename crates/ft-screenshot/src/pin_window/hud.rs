use super::{surface::Dib, Notice, Window};
use ft_shot_core::{pin::DisplayLayout, region::DesktopRect};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::{
    core::{w, Owned, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::*,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
};

const CLASS: PCWSTR = w!("FinalTools.Screenshot.PinHud");
static IN_USE: AtomicBool = AtomicBool::new(false);

/// One lazily-created HUD shared by every pin on the UI thread.
pub struct Hud {
    window: Option<Window>,
    expires: Option<u64>,
}

impl Drop for Hud {
    fn drop(&mut self) {
        drop(self.window.take());
        IN_USE.store(false, Ordering::Release);
    }
}

impl Hud {
    pub fn acquire() -> Option<Self> {
        IN_USE
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()?;
        Some(Self {
            window: None,
            expires: None,
        })
    }

    pub fn show(
        &mut self,
        anchor: DesktopRect,
        layout: &DisplayLayout,
        percent: u16,
        now_ms: u64,
    ) -> Result<(), Notice> {
        if self.window.is_none() {
            static REGISTERED: super::Class = super::Class::new();
            REGISTERED.register(CLASS, Some(proc))?;
            self.window = Some(Window::new(CLASS, WS_EX_TOPMOST | WS_EX_TRANSPARENT)?);
        }
        let window = self.window.as_ref().unwrap();
        let monitor = layout
            .monitors()
            .iter()
            .max_by_key(|m| {
                m.monitor
                    .intersection(anchor)
                    .map_or(0, |r| i64::from(r.width()) * i64::from(r.height()))
            })
            .ok_or(Notice::CaptureFailed)?
            .monitor;
        let place = |width: i32, height: i32| POINT {
            x: anchor
                .left
                .midpoint(anchor.right)
                .saturating_sub(width / 2)
                .clamp(monitor.left, monitor.right - width),
            y: anchor
                .top
                .midpoint(anchor.bottom)
                .saturating_sub(height / 2)
                .clamp(monitor.top, monitor.bottom - height),
        };
        // Move the hidden window to the target monitor before reading its DPI.
        // https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getdpiforwindow
        let center = place(1, 1);
        let mut old = windows::Win32::Foundation::RECT::default();
        unsafe {
            GetWindowRect(window.0, &mut old).map_err(|_| Notice::OutOfMemory)?;
            if old.right == old.left
                || old.left < monitor.left
                || old.top < monitor.top
                || old.right > monitor.right
                || old.bottom > monitor.bottom
            {
                window.hide();
                SetWindowPos(
                    window.0,
                    None,
                    center.x,
                    center.y,
                    1,
                    1,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                )
                .map_err(|_| Notice::OutOfMemory)?;
            }
        }
        let dpi = unsafe { GetDpiForWindow(window.0) };
        if dpi == 0 {
            return Err(Notice::CaptureFailed);
        }
        let scale = |n: i32| (n * dpi as i32 + 48) / 96;
        let width = scale(96).min(monitor.width());
        let height = scale(38).min(monitor.height());
        let font = unsafe {
            CreateFontW(
                -scale(20),
                0,
                0,
                0,
                FW_BOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                0,
                w!("Segoe UI"),
            )
        };
        if font.is_invalid() {
            return Err(Notice::OutOfMemory);
        }
        let font = unsafe { Owned::new(font) };
        let mut dib = Dib::new(width, height)?;
        let label: Vec<_> = format!("{percent}%").encode_utf16().collect();
        dib.draw_label(*font, &label)?;
        dib.upload(window.0, place(width, height), 255)?;
        window.show(true)?;
        self.expires = Some(now_ms.saturating_add(900));
        Ok(())
    }

    pub fn hide_if_expired(&mut self, now_ms: u64) {
        if self.expires.is_some_and(|deadline| now_ms >= deadline) {
            self.window.as_ref().unwrap().hide();
            self.expires = None;
        }
    }

    #[cfg(test)]
    pub(super) fn hwnd(&self) -> HWND {
        self.window.as_ref().unwrap().0
    }
}

/// Of a window that takes no input and does nothing by itself.
pub(super) unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_DPICHANGED | WM_CLOSE => LRESULT(0),
        _ => unsafe { DefWindowProcW(h, m, w, l) },
    }
}
