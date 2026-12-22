use super::Notice;
use ft_screenshot::annotate::{GlyphMask, TextRasterizer};
use windows::{
    core::{w, Owned, PCWSTR},
    Win32::{
        Foundation::{COLORREF, SIZE},
        Graphics::Gdi::*,
    },
};

pub struct GdiTextRasterizer;

// Negative height selects character height in physical pixels in MM_TEXT.
// https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-createfontw
pub(super) fn font(px: u32) -> Result<Owned<HFONT>, Notice> {
    weighted(px, FW_NORMAL)
}

fn weighted(px: u32, weight: FONT_WEIGHT) -> Result<Owned<HFONT>, Notice> {
    let height = i32::try_from(px).map_err(|_| Notice::CaptureFailed)?;
    unsafe {
        let font = CreateFontW(
            -height,
            0,
            0,
            0,
            weight.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            w!("Microsoft YaHei UI"),
        );
        if font.is_invalid() {
            return Err(Notice::OutOfMemory);
        }
        Ok(Owned::new(font))
    }
}

// The private DC is deleted before its bitmap and the caller's font on all exits.
struct Dc {
    h: HDC,
    bitmap: Option<Owned<HBITMAP>>,
    line_height: i32,
}

impl Drop for Dc {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.h);
        }
    }
}

fn lines(text: &[u16]) -> impl Iterator<Item = &[u16]> {
    text.split(|&c| c == 10)
        .map(|s| s.strip_suffix(&[13]).unwrap_or(s))
}

// https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-exttextoutw
// Respect the 8192-unit limit without splitting a UTF-16 surrogate pair.
fn runs(mut line: &[u16]) -> impl Iterator<Item = &[u16]> {
    std::iter::from_fn(move || {
        if line.is_empty() {
            return None;
        }
        let mut n = line.len().min(8192);
        if n < line.len() && (0xd800..=0xdbff).contains(&line[n - 1]) {
            n -= 1;
        }
        let (run, rest) = line.split_at(n);
        line = rest;
        Some(run)
    })
}

impl Dc {
    fn new(font: HFONT) -> Result<Self, Notice> {
        unsafe {
            let h = CreateCompatibleDC(None);
            if h.is_invalid() {
                return Err(Notice::OutOfMemory);
            }
            let mut dc = Self {
                h,
                bitmap: None,
                line_height: 0,
            };
            let mut metrics = TEXTMETRICW::default();
            if SelectObject(h, font.into()).is_invalid()
                || !GetTextMetricsW(h, &mut metrics).as_bool()
                || metrics.tmHeight <= 0
            {
                return Err(Notice::OutOfMemory);
            }
            dc.line_height = metrics.tmHeight;
            Ok(dc)
        }
    }

    // https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-gettextextentpoint32w
    fn advance(&self, run: &[u16]) -> Result<i32, Notice> {
        let mut size = SIZE::default();
        if !unsafe { GetTextExtentPoint32W(self.h, run, &mut size) }.as_bool() {
            return Err(Notice::OutOfMemory);
        }
        Ok(size.cx)
    }

    fn measure(&self, text: &[u16], limit: SIZE) -> Result<SIZE, Notice> {
        let mut size = SIZE::default();
        for line in lines(text) {
            let mut x = 0i32;
            for run in runs(line) {
                x = x.saturating_add(self.advance(run)?);
                if x >= limit.cx {
                    break;
                }
            }
            size.cx = size.cx.max(x.min(limit.cx));
            size.cy = size.cy.saturating_add(self.line_height).min(limit.cy);
            if size.cy == limit.cy {
                break;
            }
        }
        Ok(size)
    }

    // https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-createdibsection
    // https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-gdiflush
    fn draw(mut self, text: &[u16], size: SIZE) -> Result<GlyphMask, Notice> {
        let (width, height) = (size.cx as u32, size.cy as u32);
        let bytes = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(4))
            .filter(|&n| n as usize <= isize::MAX as usize)
            .ok_or(Notice::OutOfMemory)?;
        let mut alpha = Vec::new();
        alpha
            .try_reserve_exact(bytes as usize / 4)
            .map_err(|_| Notice::OutOfMemory)?;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.cx,
                biHeight: -size.cy,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: bytes,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: the bitmap owns exactly 'bytes' of packed BGRA. No Rust
        // slice exists during drawing. Flush before inspecting the green channel.
        unsafe {
            let mut bits = std::ptr::null_mut();
            let bitmap = Owned::new(
                CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)
                    .map_err(|_| Notice::OutOfMemory)?,
            );
            if bits.is_null() || SelectObject(self.h, (*bitmap).into()).is_invalid() {
                return Err(Notice::OutOfMemory);
            }
            self.bitmap = Some(bitmap);
            bits.cast::<u8>().write_bytes(0, bytes as usize);
            if SetBkColor(self.h, COLORREF(0)) == COLORREF(CLR_INVALID)
                || SetTextColor(self.h, COLORREF(0xffffff)) == COLORREF(CLR_INVALID)
            {
                return Err(Notice::OutOfMemory);
            }
            for (y, line) in (0..size.cy)
                .step_by(self.line_height as usize)
                .zip(lines(text))
            {
                let mut x = 0;
                for run in runs(line) {
                    if !ExtTextOutW(
                        self.h,
                        x,
                        y,
                        ETO_OPTIONS::default(),
                        None,
                        PCWSTR(run.as_ptr()),
                        run.len() as u32,
                        None,
                    )
                    .as_bool()
                    {
                        return Err(Notice::OutOfMemory);
                    }

                    x = x.saturating_add(self.advance(run)?);
                    if x >= size.cx {
                        break;
                    }
                }
            }
            if !GdiFlush().as_bool() {
                return Err(Notice::OutOfMemory);
            }
            let pixels = std::slice::from_raw_parts(bits.cast::<[u8; 4]>(), bytes as usize / 4);
            alpha.extend(pixels.iter().map(|p| p[1]));
        }
        Ok(GlyphMask {
            width,
            height,
            alpha,
        })
    }
}

pub(super) fn measure(font: HFONT, text: &[u16], limit: SIZE) -> Result<SIZE, Notice> {
    Dc::new(font)?.measure(text, limit)
}

/// How much room a text takes. Nothing if it cannot be told.
pub fn extent(text: &str, px: u32) -> (u32, u32) {
    let text: Vec<_> = text.encode_utf16().collect();
    let limit = SIZE {
        cx: i32::MAX,
        cy: i32::MAX,
    };
    let size = font(px).and_then(|font| measure(*font, &text, limit));
    size.map_or((0, 0), |s| (s.cx as u32, s.cy as u32))
}

/// One short line of the interface.
pub fn label(text: &str, px: u32, bold: bool) -> Result<GlyphMask, Notice> {
    let text: Vec<_> = text.encode_utf16().collect();
    let font = weighted(px, if bold { FW_SEMIBOLD } else { FW_NORMAL })?;
    let dc = Dc::new(*font)?;
    let limit = SIZE { cx: 4096, cy: 4096 };
    let size = dc.measure(&text, limit)?;
    dc.draw(&text, size)
}

impl TextRasterizer for GdiTextRasterizer {
    fn rasterize(
        &self,
        text: &str,
        font_px: u32,
        max_width: u32,
        max_height: u32,
    ) -> Result<GlyphMask, Notice> {
        let empty = GlyphMask {
            width: 0,
            height: 0,
            alpha: Vec::new(),
        };
        if text.is_empty() || max_width == 0 || max_height == 0 {
            return Ok(empty);
        }
        let mut wide = Vec::new();
        wide.try_reserve_exact(text.len())
            .map_err(|_| Notice::OutOfMemory)?;
        wide.extend(text.encode_utf16());
        let font = font(font_px)?;
        let dc = Dc::new(*font)?;
        let limit = SIZE {
            cx: max_width.min(i32::MAX as u32) as i32,
            cy: max_height.min(i32::MAX as u32) as i32,
        };
        let size = dc.measure(&wide, limit)?;
        if size.cx == 0 {
            return Ok(empty);
        }
        dc.draw(&wide, size)
    }
}
