//! One read-only look at the top-level windows, right before the pixels are
//! read. Raw facts stay in this file. Only rectangles leave it, and handles for
//! `controls`. No titles, class names or child windows, and no messages.
use super::{DesktopRect, Notice};
use ft_shot_core::region::{detectable, Kind, Layout, TopLevel, Traits};
use std::{ffi::c_void, mem::size_of};
use windows::Win32::{
    Foundation::{SetLastError, HWND, RECT, WIN32_ERROR},
    Graphics::Dwm::*,
    System::Threading::GetCurrentProcessId,
    UI::WindowsAndMessaging::*,
};

#[cfg(test)]
mod tests;

const LIMIT: usize = 65_536;
const TRIES: usize = 4;

pub struct Snapshot {
    pub list: Vec<TopLevel>,
    /// One for each of them.
    pub handles: Vec<HWND>,
}

/// Front to back. None if the order could not be read, for example because
/// windows kept coming and going: this capture then works without detection.
/// `pins` holds the picture area of each visible pin.
pub fn snapshot(layout: &Layout, pins: &[(HWND, DesktopRect)]) -> Result<Option<Snapshot>, Notice> {
    let Some(mut handles) = settle(|| walk(|above| below(None, above)))? else {
        return Ok(None);
    };
    let desktop = Desktop::new(layout, pins);
    let mut list = Vec::new();
    list.try_reserve_exact(handles.len())
        .map_err(|_| Notice::OutOfMemory)?;
    handles.retain(|&h| {
        let found = desktop.look(h);
        list.extend(found);
        found.is_some()
    });
    Ok(Some(Snapshot { list, handles }))
}

/// The next window behind `above`, or the front window of `parent`.
// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-gettopwindow
// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getwindow
fn below(parent: Option<HWND>, above: Option<HWND>) -> Result<Option<HWND>, ()> {
    // SAFETY: plain queries. A stale handle only makes them fail.
    let found = unsafe {
        SetLastError(WIN32_ERROR(0));
        match above {
            Some(h) => GetWindow(h, GW_HWNDNEXT),
            None => GetTopWindow(parent),
        }
    };
    // Both the end of the list and a failure return null.
    found.map(Some).or_else(|e| match e.code().is_ok() {
        true => Ok(None),
        false => Err(()),
    })
}

/// The documentation warns that windows destroyed or moved meanwhile can end
/// or loop such a walk. None then, never a partial or endless list.
fn walk(
    mut next: impl FnMut(Option<HWND>) -> Result<Option<HWND>, ()>,
) -> Result<Option<Vec<HWND>>, Notice> {
    let mut list = Vec::new();
    loop {
        match next(list.last().copied()) {
            Ok(Some(_)) if list.len() == LIMIT => return Ok(None),
            Ok(Some(h)) => {
                list.try_reserve(1).map_err(|_| Notice::OutOfMemory)?;
                list.push(h);
            }
            Ok(None) => break,
            Err(()) => return Ok(None),
        }
    }
    let mut sorted = Vec::new();
    sorted
        .try_reserve_exact(list.len())
        .map_err(|_| Notice::OutOfMemory)?;
    sorted.extend(list.iter().map(|h| h.0 as usize));
    sorted.sort_unstable();
    let repeated = sorted.windows(2).any(|pair| pair[0] == pair[1]);
    Ok((!repeated).then_some(list))
}

/// Two equal lists in a row, or else the last complete one.
fn settle(
    mut walk: impl FnMut() -> Result<Option<Vec<HWND>>, Notice>,
) -> Result<Option<Vec<HWND>>, Notice> {
    let mut last = None;
    let mut in_a_row = false;
    for _ in 0..TRIES {
        let list = walk()?;
        let complete = list.is_some();
        if complete {
            if in_a_row && list == last {
                break;
            }
            last = list;
        }
        in_a_row = complete;
    }
    Ok(last)
}

// https://learn.microsoft.com/windows/win32/api/dwmapi/nf-dwmapi-dwmgetwindowattribute
fn dwm(h: HWND, attribute: DWMWINDOWATTRIBUTE, value: *mut c_void, size: usize) -> Option<()> {
    // SAFETY: both callers pass one initialized record and its exact size.
    unsafe { DwmGetWindowAttribute(h, attribute, value, size as u32) }.ok()
}

/// The visible frame in physical pixels, without the shadow.
pub(super) fn frame(h: HWND) -> Option<DesktopRect> {
    let mut r = RECT::default();
    let value = std::ptr::addr_of_mut!(r).cast();
    dwm(h, DWMWA_EXTENDED_FRAME_BOUNDS, value, size_of::<RECT>())?;
    Some(DesktopRect {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    })
}

// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getwindowlongptrw
// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getlayeredwindowattributes
fn traits(h: HWND) -> Option<Traits> {
    let mut cloaked = 0u32;
    let value = std::ptr::addr_of_mut!(cloaked).cast();
    dwm(h, DWMWA_CLOAKED, value, size_of::<u32>())?;
    // SAFETY: plain queries. The out pointers live for each call only.
    unsafe {
        SetLastError(WIN32_ERROR(0));
        let style = GetWindowLongPtrW(h, GWL_EXSTYLE);
        if style == 0 && windows::core::Error::from_thread().code().is_err() {
            return None;
        }
        let style = WINDOW_EX_STYLE(style as u32);
        let layered = style.contains(WS_EX_LAYERED);
        let (mut alpha, mut flags) = (0, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
        // This fails for windows drawn by UpdateLayeredWindow, whose
        // transparency is only known pixel by pixel. They count as opaque.
        let known = layered
            && GetLayeredWindowAttributes(h, None, Some(&mut alpha), Some(&mut flags)).is_ok()
            && flags.contains(LWA_ALPHA);
        Some(Traits {
            visible: IsWindowVisible(h).as_bool(),
            minimized: IsIconic(h).as_bool(),
            cloaked: cloaked != 0,
            layered,
            transparent: style.contains(WS_EX_TRANSPARENT),
            alpha: known.then_some(alpha),
        })
    }
}

struct Desktop<'a> {
    layout: &'a Layout,
    pins: &'a [(HWND, DesktopRect)],
    process: u32,
    shell: HWND,
    shell_thread: u32,
}

impl<'a> Desktop<'a> {
    // https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getshellwindow
    fn new(layout: &'a Layout, pins: &'a [(HWND, DesktopRect)]) -> Self {
        // SAFETY: plain queries. Without a shell both values are null.
        unsafe {
            let shell = GetShellWindow();
            Self {
                layout,
                pins,
                process: GetCurrentProcessId(),
                shell,
                shell_thread: GetWindowThreadProcessId(shell, None),
            }
        }
    }

    /// None for a window that takes no part. Any failed query means that the
    /// window is gone or cannot be judged.
    fn look(&self, h: HWND) -> Option<TopLevel> {
        let mut process = 0;
        // SAFETY: the out pointer lives for this call only.
        let thread = unsafe { GetWindowThreadProcessId(h, Some(&mut process)) };
        if thread == 0 {
            return None;
        }
        let frame = if process == self.process {
            self.pins.iter().find(|(pin, _)| *pin == h)?.1
        } else {
            frame(h)?
        };
        if !detectable(traits(h)?, frame) {
            return None;
        }
        // Older systems keep the wallpaper in another window of the same
        // thread. The size tells it from a menu on the desktop.
        let backdrop = h == self.shell
            || (thread == self.shell_thread
                && self
                    .layout
                    .monitors()
                    .iter()
                    .any(|m| m.rect.intersection(frame) == Some(m.rect)));
        Some(TopLevel {
            frame,
            kind: if backdrop {
                Kind::Backdrop
            } else {
                Kind::Window {
                    // SAFETY: a plain query.
                    maximized: unsafe { IsZoomed(h) }.as_bool(),
                }
            },
        })
    }
}
