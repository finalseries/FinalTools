use super::{dimensions, DesktopRect, Notice};
use std::{mem::size_of, ptr::NonNull};
use windows::{
    core::{Owned, BOOL},
    Win32::{
        Foundation::{HANDLE, LPARAM, RECT},
        Graphics::{Dwm::DwmFlush, Gdi::*},
        System::StationsAndDesktops::*,
    },
};

// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-openinputdesktop
// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getuserobjectinformationw
pub fn input_desktop() -> bool {
    // SAFETY: read access only, never switch desktops. Owned closes our
    // non-inherited handle. UOI_NAME receives the buffer size in bytes.
    unsafe {
        let Ok(handle) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS)
        else {
            return false;
        };
        let desktop = Owned::new(handle);
        let mut name = [0u16; 32];
        if GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            size_of_val(&name) as u32,
            None,
        )
        .is_err()
        {
            return false;
        }
        terminated(&name)
            .iter()
            .copied()
            .eq("Default".encode_utf16())
    }
}

fn terminated(name: &[u16]) -> &[u16] {
    name.split(|&c| c == 0).next().unwrap_or_default()
}

// https://learn.microsoft.com/windows/win32/api/dwmapi/nf-dwmapi-dwmflush
pub(super) fn flush() -> Result<(), Notice> {
    // SAFETY: no caller-owned buffers. One wait before the entire capture.
    unsafe { DwmFlush() }.map_err(|_| Notice::CaptureFailed)
}

// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-enumdisplaydevicesw
fn visible(name: &[u16]) -> Result<bool, Notice> {
    for index in 0..u32::MAX {
        let mut device = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        // SAFETY: null device enumerates adapters into one initialized record.
        if !unsafe { EnumDisplayDevicesW(None, index, &mut device, 0) }.as_bool() {
            break;
        }
        if terminated(&device.DeviceName) == name {
            return Ok(device
                .StateFlags
                .contains(DISPLAY_DEVICE_ATTACHED_TO_DESKTOP)
                && !device.StateFlags.contains(DISPLAY_DEVICE_MIRRORING_DRIVER));
        }
    }
    // An unmatched monitor might have just disappeared. Never silently
    // replace a real display with a black gap.
    Err(Notice::CaptureFailed)
}

struct Enumeration {
    rects: Vec<DesktopRect>,
    error: Option<Notice>,
}

impl Enumeration {
    fn add(&mut self, monitor: HMONITOR) -> Result<(), Notice> {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: MONITORINFO is the leading field of the extended structure.
        if !unsafe { GetMonitorInfoW(monitor, std::ptr::addr_of_mut!(info).cast()) }.as_bool() {
            return Err(Notice::CaptureFailed);
        }
        if visible(terminated(&info.szDevice))? {
            let RECT {
                left,
                top,
                right,
                bottom,
            } = info.monitorInfo.rcMonitor;
            self.rects.try_reserve(1).map_err(|_| Notice::OutOfMemory)?;
            self.rects.push(DesktopRect {
                left,
                top,
                right,
                bottom,
            });
        }
        Ok(())
    }
}

unsafe extern "system" fn visit(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    // SAFETY: synchronous enumeration on the caller thread. The stack
    // record outlives all callbacks and is not otherwise accessed here.
    let state = unsafe { &mut *(data.0 as *mut Enumeration) };
    state.error = state.add(monitor).err();
    state.error.is_none().into()
}

// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-enumdisplaymonitors
pub fn monitors() -> Result<Vec<DesktopRect>, Notice> {
    let mut state = Enumeration {
        rects: Vec::new(),
        error: None,
    };
    let data = LPARAM(std::ptr::addr_of_mut!(state) as isize);
    // SAFETY: visit borrows only state for the duration of this call.
    let ok = unsafe { EnumDisplayMonitors(None, None, Some(visit), data) };
    if let Some(error) = state.error {
        return Err(error);
    }
    if !ok.as_bool() || state.rects.is_empty() {
        return Err(Notice::CaptureFailed);
    }
    state.rects.sort_unstable();
    Ok(state.rects)
}

struct ScreenDc(HDC);
impl Drop for ScreenDc {
    fn drop(&mut self) {
        // SAFETY: acquired by GetDC(None) in read on this thread.
        unsafe { ReleaseDC(None, self.0) };
    }
}

struct MemoryDc(HDC);
impl Drop for MemoryDc {
    fn drop(&mut self) {
        // SAFETY: a private compatible DC, never a screen DC.
        let _ = unsafe { DeleteDC(self.0) };
    }
}

/// The bitmap is never reselected after capture. Its allocation backs the
/// read-only slice through the last borrow, without a second desktop copy.
pub struct Dib {
    _bitmap: Owned<HBITMAP>,
    bits: NonNull<u8>,
    len: usize,
}

impl AsRef<[u8]> for Dib {
    fn as_ref(&self) -> &[u8] {
        // SAFETY: read validates length, initializes and flushes before
        // construction. The only owner is retained for this entire borrow.
        unsafe { std::slice::from_raw_parts(self.bits.as_ptr(), self.len) }
    }
}

pub(super) fn read(rect: DesktopRect) -> Result<Dib, Notice> {
    // SAFETY: a null HWND requests the virtual desktop DC. ScreenDc
    // releases it on this thread, including on failure.
    let dc = unsafe { GetDC(None) };
    if dc.is_invalid() {
        return Err(Notice::CaptureFailed);
    }
    let screen = ScreenDc(dc);
    blit(screen.0, rect)
}

// https://learn.microsoft.com/windows/win32/api/wingdi/nf-wingdi-createdibsection
// https://learn.microsoft.com/windows/win32/api/wingdi/nf-wingdi-bitblt
fn blit(source: HDC, rect: DesktopRect) -> Result<Dib, Notice> {
    let (width, height, len) = dimensions(rect)?;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: len.try_into().map_err(|_| Notice::OutOfMemory)?,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: the 32-bit top-down DIB has exactly width*4 bytes per row.
    // All resources stay on this thread. The compatible DC is destroyed
    // before the bitmap on every error path, including failed deselection.
    unsafe {
        let mut bits = std::ptr::null_mut();
        let bitmap = Owned::new(
            CreateDIBSection(Some(source), &info, DIB_RGB_COLORS, &mut bits, None, 0)
                .map_err(|_| Notice::OutOfMemory)?,
        );
        let bits = NonNull::new(bits.cast::<u8>()).ok_or(Notice::OutOfMemory)?;
        bits.as_ptr().write_bytes(0, len);
        let memory = CreateCompatibleDC(Some(source));
        if memory.is_invalid() {
            return Err(Notice::OutOfMemory);
        }
        let memory = MemoryDc(memory);
        let previous = SelectObject(memory.0, (*bitmap).into());
        if previous.is_invalid() {
            return Err(Notice::CaptureFailed);
        }
        let copied = BitBlt(
            memory.0,
            0,
            0,
            width,
            height,
            Some(source),
            rect.left,
            rect.top,
            SRCCOPY | CAPTUREBLT,
        );
        let flushed = GdiFlush();
        let restored = SelectObject(memory.0, previous);
        if copied.is_err() || !flushed.as_bool() || restored.is_invalid() {
            return Err(Notice::CaptureFailed);
        }
        drop(memory);
        for pixel in std::slice::from_raw_parts_mut(bits.as_ptr(), len)
            .as_chunks_mut::<4>()
            .0
        {
            pixel[3] = 255;
        }
        Ok(Dib {
            _bitmap: bitmap,
            bits,
            len,
        })
    }
}

#[cfg(test)]
#[test]
fn gdi_reads_an_offset_subrectangle_from_memory_top_down() {
    use windows::Win32::Foundation::COLORREF;
    // SAFETY: a private memory DC with a synthetic bitmap. No desktop DC,
    // screen reads or visible window. Drop the DC before the bitmap.
    unsafe {
        let bitmap = Owned::new(CreateBitmap(5, 4, 1, 32, None));
        assert!(!bitmap.is_invalid());
        let source = MemoryDc(CreateCompatibleDC(None));
        assert!(!source.0.is_invalid());
        let previous = SelectObject(source.0, (*bitmap).into());
        assert!(!previous.is_invalid());
        for y in 0..4 {
            for x in 0..5 {
                let rgb = COLORREF(0x470000 | (y as u32) << 8 | x as u32);
                assert!(SetPixelV(source.0, x, y, rgb).as_bool());
            }
        }
        let rect = DesktopRect {
            left: 1,
            top: 2,
            right: 4,
            bottom: 4,
        };
        let image = blit(source.0, rect).unwrap();
        assert!(!SelectObject(source.0, previous).is_invalid());
        let pixels = image.as_ref().as_chunks::<4>().0;
        assert_eq!(pixels.len(), 6);
        for (i, pixel) in pixels.iter().enumerate() {
            assert!(*pixel == [0x47, 2 + (i / 3) as u8, 1 + (i % 3) as u8, 255]);
        }
    }
}
