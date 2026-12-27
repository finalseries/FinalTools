//! The loupe is painted inside the capture window under the cursor. It has no
//! window of its own, so it cannot take input or appear in a result.
use super::{
    frame::{local, px},
    *,
};
use ft_screenshot::loupe::draw;
use ft_shot_core::{
    loupe::{block_side, coordinates, place, ColorCode, Conditions, COLUMNS, ROWS},
    region::Placement,
    settings::ColorFormat,
};
use std::ptr::NonNull;
use windows::{
    core::Owned,
    Win32::Foundation::{COLORREF, SIZE},
};

const PANEL: u32 = 0x30221b;
// Virtual screen coordinates are 16-bit. Hex digits are no wider than these.
// https://learn.microsoft.com/windows/win32/gdi/the-virtual-screen
const LONGEST: [&str; 2] = ["-32768, -32768", "rgb(255, 255, 255)"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct View {
    pub target: Point,
    pub at: Placement,
}

/// Exists only when the setting was on at the start of this capture, with the
/// colour format of that moment (SC-REQ-616).
pub(super) struct Loupe {
    format: ColorFormat,
    pub target: Cell<Option<Point>>,
    pub shown: Cell<Option<View>>,
    surfaces: Vec<Surface>,
}

impl Loupe {
    /// Allocate every size before the capture appears, never while moving.
    pub fn new(settings: &Settings, layout: &Layout) -> Result<Option<Self>, Notice> {
        if !settings.loupe {
            return Ok(None);
        }
        let mut surfaces: Vec<Surface> = Vec::new();
        for monitor in layout.monitors() {
            if surfaces.iter().all(|s| s.dpi != monitor.dpi) {
                surfaces.try_reserve(1).map_err(|_| Notice::OutOfMemory)?;
                surfaces.push(Surface::new(monitor.dpi)?);
            }
        }
        Ok(Some(Self {
            format: settings.color_format,
            target: Cell::default(),
            shown: Cell::default(),
            surfaces,
        }))
    }

    fn surface(&self, dpi: u32) -> Option<&Surface> {
        self.surfaces.iter().find(|s| s.dpi == dpi)
    }

    fn view(&self, layout: &Layout, target: Point) -> Option<View> {
        place(layout, target, |dpi| {
            self.surface(dpi).map_or((0, 0), |s| (s.width, s.height))
        })
        .map(|at| View { target, at })
    }

    pub fn color(&self, pixel: [u8; 4]) -> ColorCode {
        ColorCode::from_bgra(pixel, self.format)
    }

    pub fn lines(&self, target: Point, pixel: [u8; 4]) -> [String; 2] {
        [coordinates(target), self.color(pixel).text()]
    }
}

struct MemoryDc(HDC);
impl Drop for MemoryDc {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.0);
        }
    }
}

struct Surface {
    // The DC must release its selected objects before their owners drop.
    dc: MemoryDc,
    _bitmap: Owned<HBITMAP>,
    _font: Owned<HFONT>,
    bits: NonNull<u8>,
    len: usize,
    dpi: u32,
    width: i32,
    height: i32,
    line: i32,
}

fn extent(dc: HDC, text: &str) -> Option<SIZE> {
    let text: Vec<_> = text.encode_utf16().collect();
    let mut size = SIZE::default();
    unsafe { GetTextExtentPoint32W(dc, &text, &mut size) }
        .as_bool()
        .then_some(size)
}

impl Surface {
    // https://learn.microsoft.com/windows/win32/api/wingdi/nf-wingdi-createdibsection
    fn new(dpi: u32) -> Result<Self, Notice> {
        // SAFETY: private objects. The DIB is top-down with width * 4 bytes
        // per row, and nothing else keeps a reference to its bits.
        unsafe {
            let font = CreateFontW(
                -px(dpi, 15),
                0,
                0,
                0,
                FW_SEMIBOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                0,
                w!("Segoe UI"),
            );
            if font.is_invalid() {
                return Err(Notice::OutOfMemory);
            }
            let font = Owned::new(font);
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return Err(Notice::OutOfMemory);
            }
            let dc = MemoryDc(dc);
            if SelectObject(dc.0, (*font).into()).is_invalid()
                || SetBkMode(dc.0, TRANSPARENT) == 0
                || SetTextColor(dc.0, COLORREF(0xffffff)).0 == u32::MAX
            {
                return Err(Notice::OutOfMemory);
            }
            let (mut width, mut line) = (COLUMNS * block_side(dpi), 0);
            let pad = px(dpi, 6);
            for text in LONGEST {
                let size = extent(dc.0, text).ok_or(Notice::OutOfMemory)?;
                width = width.max(size.cx + 2 * pad);
                line = line.max(size.cy);
            }
            let height = ROWS * block_side(dpi) + 2 * line + 2 * pad;
            let len = width as usize * height as usize * 4;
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
            let mut ptr = std::ptr::null_mut();
            let bitmap = Owned::new(
                CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut ptr, None, 0)
                    .map_err(|_| Notice::OutOfMemory)?,
            );
            let bits = NonNull::new(ptr.cast::<u8>()).ok_or(Notice::OutOfMemory)?;
            if SelectObject(dc.0, (*bitmap).into()).is_invalid() {
                return Err(Notice::OutOfMemory);
            }
            bits.as_ptr().write_bytes(0, len);
            Ok(Self {
                dc,
                _bitmap: bitmap,
                _font: font,
                bits,
                len,
                dpi,
                width,
                height,
                line,
            })
        }
    }

    fn render(
        &self,
        target: Point,
        lines: [String; 2],
        pixel: impl Fn(Point) -> Option<[u8; 4]>,
    ) -> Result<(), Notice> {
        let side = block_side(self.dpi);
        let pad = px(self.dpi, 6);
        let mut ok = true;
        unsafe {
            let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
            let all = windows::Win32::Foundation::RECT {
                right: self.width,
                bottom: self.height,
                ..Default::default()
            };
            ok &= SetDCBrushColor(self.dc.0, COLORREF(PANEL)).0 != u32::MAX
                && FillRect(self.dc.0, &all, brush) != 0;
            let mut y = ROWS * side + pad;
            for text in lines {
                let text: Vec<_> = text.encode_utf16().collect();
                ok &= TextOutW(self.dc.0, pad, y, &text).as_bool();
                y += self.line;
            }
            // SAFETY: finish GDI's batched writes before the only CPU borrow,
            // which ends before the next GDI call on this DC.
            if !ok || !GdiFlush().as_bool() {
                return Err(Notice::CaptureFailed);
            }
            draw(
                std::slice::from_raw_parts_mut(self.bits.as_ptr(), self.len),
                self.width as usize,
                side as usize,
                target,
                pixel,
            );
        }
        Ok(())
    }
}

impl<F: Background> Overlay<F> {
    pub fn allows_loupe(&self) -> bool {
        Conditions {
            enabled: self.loupe.is_some(),
            aiming: self.region.borrow().aiming(self.annotate.borrow().marks()),
            dialog_open: self.dialog_open(),
        }
        .visible()
    }

    pub(super) fn point_at(&self, target: Option<Point>) {
        if let Some(loupe) = &self.loupe {
            loupe.target.set(target);
        }
    }

    /// Compare what should be visible with what is, after any message. Every
    /// way in or out of the aiming phase takes this one path (SC-REQ-602).
    pub(super) fn update_loupe(&self) -> Result<(), Notice> {
        let Some(loupe) = &self.loupe else {
            return Ok(());
        };
        let target = loupe.target.get().filter(|_| self.allows_loupe());
        let new = target.and_then(|p| loupe.view(self.region.borrow().layout(), p));
        let old = loupe.shown.get();
        if old == new {
            return Ok(());
        }
        if let Some(view) = new {
            let pixel = |p| self.frozen.pixel(p);
            // `place` only accepts targets on a monitor.
            let color = pixel(view.target).ok_or(Notice::CaptureFailed)?;
            loupe
                .surface(view.at.monitor.dpi)
                .ok_or(Notice::CaptureFailed)?
                .render(view.target, loupe.lines(view.target, color), pixel)?;
        }
        loupe.shown.set(new);
        for view in [old, new].into_iter().flatten() {
            self.repaint(view.at.monitor, view.at.rect);
        }
        Ok(())
    }

    /// Paint first, then keep the background and the toolbar off that area,
    /// so that no intermediate state reaches the screen.
    // https://learn.microsoft.com/windows/win32/api/wingdi/nf-wingdi-excludecliprect
    pub(super) fn paint_loupe(&self, dc: HDC, monitor: Monitor) -> bool {
        let Some((loupe, view)) = self
            .loupe
            .as_ref()
            .and_then(|l| Some((l, l.shown.get()?)))
            .filter(|(_, view)| view.at.monitor == monitor)
        else {
            return true;
        };
        let Some(surface) = loupe.surface(monitor.dpi) else {
            return false;
        };
        let r = local(view.at.rect, monitor.rect);
        unsafe {
            BitBlt(
                dc,
                r.left,
                r.top,
                surface.width,
                surface.height,
                Some(surface.dc.0),
                0,
                0,
                SRCCOPY,
            )
            .is_ok()
                && ExcludeClipRect(dc, r.left, r.top, r.right, r.bottom) != RGN_ERROR
        }
    }
}
