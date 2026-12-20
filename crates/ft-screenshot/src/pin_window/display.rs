use super::Notice;
use crate::capture::{self, Shot};
use ft_screenshot::pin::PinImage;
use ft_shot_core::{
    pin::{DisplayLayout, DisplayMonitor, PinPlacement},
    region::DesktopRect,
};
use windows::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::*,
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::{GetCursorPos, MONITORINFOF_PRIMARY},
    },
};

pub fn pin_from_shot(shot: Shot) -> Result<(PinImage, PinPlacement), Notice> {
    let r = shot.rect;
    let width = r.right.checked_sub(r.left).ok_or(Notice::OutOfMemory)?;
    let height = r.bottom.checked_sub(r.top).ok_or(Notice::OutOfMemory)?;
    let image = PinImage::from_vec(width as u32, height as u32, shot.bgra)?;
    Ok((
        image,
        PinPlacement::AtDesktop {
            left: r.left,
            top: r.top,
        },
    ))
}

fn rect(r: RECT) -> DesktopRect {
    DesktopRect {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getmonitorinfow
fn info(m: HMONITOR) -> Result<MONITORINFO, Notice> {
    let mut i = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(m, &mut i) }.as_bool() {
        return Err(Notice::CaptureFailed);
    }
    Ok(i)
}

pub fn enumerate_displays() -> Result<DisplayLayout, Notice> {
    // Reuse capture's attached/non-mirroring adapter filter. Reject a
    // topology change between enumeration and looking up work areas.
    let screens = capture::monitors()?;
    let mut monitors = Vec::new();
    monitors
        .try_reserve_exact(screens.len())
        .map_err(|_| Notice::OutOfMemory)?;
    for monitor in screens {
        let pt = POINT {
            x: monitor.left,
            y: monitor.top,
        };
        let m = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONULL) };
        let i = info(m)?;
        if rect(i.rcMonitor) != monitor {
            return Err(Notice::CaptureFailed);
        }
        let (mut dpi, mut y) = (0, 0);
        unsafe { GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dpi, &mut y) }
            .map_err(|_| Notice::CaptureFailed)?;
        monitors.push(DisplayMonitor {
            monitor,
            work: rect(i.rcWork),
            dpi,
            primary: i.dwFlags & MONITORINFOF_PRIMARY != 0,
        });
    }
    DisplayLayout::new(monitors).ok_or(Notice::CaptureFailed)
}

pub fn monitor_work_at_cursor() -> Result<DesktopRect, Notice> {
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt) }.map_err(|_| Notice::CaptureFailed)?;
    let m = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    Ok(rect(info(m)?.rcWork))
}
