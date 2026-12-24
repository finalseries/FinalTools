use super::Notice;
use ft_screenshot::pin::RenderedSurface;
use std::ptr::NonNull;
use windows::{
    core::Owned,
    Win32::{
        Foundation::{COLORREF, HWND, POINT, SIZE},
        Graphics::Gdi::*,
        UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA},
    },
};

struct MemoryDc(HDC);
impl Drop for MemoryDc {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.0);
        }
    }
}

pub(super) struct Dib {
    dc: MemoryDc,
    // The DC drops first even on failed deselection.
    _bitmap: Owned<HBITMAP>,
    previous: HGDIOBJ,
    bits: NonNull<u8>,
    len: usize,
    size: SIZE,
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc.0, self.previous);
        }
    }
}

impl Dib {
    // https://learn.microsoft.com/windows/win32/api/wingdi/nf-wingdi-createdibsection
    pub fn new(width: i32, height: i32) -> Result<Self, Notice> {
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .filter(|&n| width > 0 && height > 0 && n <= isize::MAX as usize)
            .ok_or(Notice::OutOfMemory)?;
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
        // SAFETY: a top-down 32-bit row needs no extra padding. The DC
        // selects this bitmap only for the lifetime of this upload.
        unsafe {
            let mut bits = std::ptr::null_mut();
            let bitmap = Owned::new(
                CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)
                    .map_err(|_| Notice::OutOfMemory)?,
            );
            let bits = NonNull::new(bits.cast::<u8>()).ok_or(Notice::OutOfMemory)?;
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return Err(Notice::OutOfMemory);
            }
            let dc = MemoryDc(dc);
            let previous = SelectObject(dc.0, (*bitmap).into());
            if previous.is_invalid() {
                return Err(Notice::OutOfMemory);
            }
            Ok(Self {
                dc,
                _bitmap: bitmap,
                previous,
                bits,
                len,
                size: SIZE {
                    cx: width,
                    cy: height,
                },
            })
        }
    }

    pub fn draw_label(&mut self, font: HFONT, label: &[u16]) -> Result<(), Notice> {
        // SAFETY: initialize all pixels, then flush GDI before accessing
        // DIB memory again. GDI text does not maintain the alpha byte.
        unsafe {
            self.bits.as_ptr().write_bytes(32, self.len);
            let dc = self.dc.0;
            let old = SelectObject(dc, font.into());
            if old.is_invalid() {
                return Err(Notice::OutOfMemory);
            }
            let mut extent = SIZE::default();
            let drawn = SetBkMode(dc, TRANSPARENT) != 0
                && SetTextColor(dc, COLORREF(0xffffff)).0 != u32::MAX
                && GetTextExtentPoint32W(dc, label, &mut extent).as_bool()
                && TextOutW(
                    dc,
                    (self.size.cx - extent.cx) / 2,
                    (self.size.cy - extent.cy) / 2,
                    label,
                )
                .as_bool();
            let flushed = GdiFlush();
            if SelectObject(dc, old).is_invalid() || !drawn || !flushed.as_bool() {
                return Err(Notice::OutOfMemory);
            }
            for p in std::slice::from_raw_parts_mut(self.bits.as_ptr(), self.len)
                .as_chunks_mut::<4>()
                .0
            {
                p[3] = 255
            }
        }
        Ok(())
    }

    // https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-updatelayeredwindow
    // https://learn.microsoft.com/windows/win32/api/wingdi/ns-wingdi-blendfunction
    pub fn upload(&self, hwnd: HWND, origin: POINT, alpha: u8) -> Result<(), Notice> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&origin),
                Some(&self.size),
                Some(self.dc.0),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
        .map_err(|_| Notice::OutOfMemory)
    }
}

pub(super) fn present(
    hwnd: HWND,
    surface: &RenderedSurface,
    origin: POINT,
    alpha: u8,
) -> Result<(), Notice> {
    let size = (surface.width(), surface.height());
    upload(hwnd, size, surface.bgra(), origin, alpha)
}

/// Premultiplied pixels for a layered window, with its place and size.
pub(crate) fn upload(
    hwnd: HWND,
    (width, height): (i32, i32),
    bgra: &[u8],
    origin: POINT,
    alpha: u8,
) -> Result<(), Notice> {
    let dib = Dib::new(width, height)?;
    // SAFETY: Dib has width * height * 4 bytes, and so have the pixels.
    assert_eq!(dib.len, bgra.len());
    unsafe {
        dib.bits
            .as_ptr()
            .copy_from_nonoverlapping(bgra.as_ptr(), dib.len);
    }
    dib.upload(hwnd, origin, alpha)
}
