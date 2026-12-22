//! Each monitor has a private back buffer. The frozen BGRA slices are
//! read-only, including during drag, repaint and display cancellation.
use ft_shot_core::{
    notice::Notice,
    region::{DesktopRect as Rect, Item, Layout, Monitor, Placement},
};
use std::ptr::NonNull;
use windows::{
    core::{w, Owned},
    Win32::{
        Foundation::{COLORREF, RECT, SIZE},
        Graphics::Gdi::*,
    },
};

pub(super) fn px(dpi: u32, n: i32) -> i32 {
    ((dpi as i32 * n + 48) / 96).max(1)
}

pub(super) fn dimensions(layout: &Layout, r: Rect) -> Option<Placement> {
    let digits = r.width().ilog10() + r.height().ilog10() + 2;
    layout.place(r, Item::Dimensions, |dpi| {
        (px(dpi, 42 + 10 * digits as i32), px(dpi, 28))
    })
}

const HINT: &str = "正在识别… 按 Esc 取消";

/// Below the selection. At the bottom of the screen it goes into the corner
/// of the selection, or above the dimensions if the selection is too flat.
pub(super) fn hint(layout: &Layout, r: Rect) -> Option<Placement> {
    let label = dimensions(layout, r)?;
    let Monitor { rect: screen, dpi } = label.monitor;
    let (w, h) = (px(dpi, 196), label.rect.height());
    // The dimensions can reach below a flat selection at the top.
    let below = r.bottom.max(label.rect.bottom);
    let bottom = r.bottom.min(screen.bottom);
    let top = if below + h <= screen.bottom {
        below
    } else if bottom - h >= r.top.max(label.rect.bottom) {
        bottom - h
    } else {
        label.rect.top - h
    };
    let left = r.left.min(screen.right - w).max(screen.left);
    let rect = Rect {
        left,
        top,
        right: left + w,
        bottom: top + h,
    };
    // Never cut off. Without room for it there is none.
    let fits = rect.intersection(screen) == Some(rect);
    fits.then_some(Placement {
        monitor: label.monitor,
        rect,
    })
}

fn union(a: Rect, b: Rect) -> Rect {
    Rect {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

fn damage(layout: &Layout, screen: Monitor, r: Rect) -> Option<Rect> {
    let pad = px(screen.dpi, 4);
    let area = Rect {
        left: r.left - pad,
        top: r.top - pad,
        right: r.right + pad,
        bottom: r.bottom + pad,
    };
    let label = dimensions(layout, r).filter(|p| p.monitor == screen);
    label
        .map_or(area, |p| union(area, p.rect))
        .intersection(screen.rect)
}

pub(super) fn local(rect: Rect, screen: Rect) -> RECT {
    RECT {
        left: rect.left - screen.left,
        top: rect.top - screen.top,
        right: rect.right - screen.left,
        bottom: rect.bottom - screen.top,
    }
}

fn darken(dest: &mut [u8], src: &[u8]) {
    for (dst, p) in dest
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(src.as_chunks::<4>().0)
    {
        *dst = [p[0] >> 1, p[1] >> 1, p[2] >> 1, 255];
    }
}

// Restore only the damaged rows. No desktop-sized allocation per mouse move.
fn compose(
    dst: &mut [u8],
    src: &[u8],
    screen: Rect,
    area: Rect,
    selection: Option<Rect>,
    image: Option<&[u8]>,
) {
    let bright = selection.and_then(|r| r.intersection(area));
    let offset = |x: i32, y: i32| {
        ((y - screen.top) as usize * screen.width() as usize + (x - screen.left) as usize) * 4
    };
    for y in area.top..area.bottom {
        let l = offset(area.left, y);
        let r = offset(area.right, y);
        if let Some(b) = bright.filter(|b| (b.top..b.bottom).contains(&y)) {
            let (x1, x2) = (offset(b.left, y), offset(b.right, y));
            darken(&mut dst[l..x1], &src[l..x1]);
            if let (Some(selection), Some(pixels)) = (selection, image) {
                let start = ((y - selection.top) as usize * selection.width() as usize
                    + (b.left - selection.left) as usize)
                    * 4;
                dst[x1..x2].copy_from_slice(&pixels[start..start + x2 - x1]);
            } else {
                dst[x1..x2].copy_from_slice(&src[x1..x2]);
            }
            darken(&mut dst[x2..r], &src[x2..r]);
        } else {
            darken(&mut dst[l..r], &src[l..r]);
        }
    }
}

/// What the bright area is. All look the same except for the edges.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Outline {
    Selection,
    /// Marks keep the selection in place, so it has no handles.
    Locked,
    /// As locked, with a hint beside it (SC-REQ-806).
    Recognizing,
    /// Not a selection yet: a thicker border and no handles.
    Candidate,
}

// Form the edges before clipping. A monitor seam is never a selection edge.
// The monitor that shows a stretch of an edge sets its thickness, also where
// it reaches into the next monitor. Every monitor draws the same rectangles.
fn border(layout: &Layout, r: Rect, thick: impl Fn(u32) -> i32, mut fill: impl FnMut(Rect)) {
    for m in layout.monitors() {
        let thick = thick(m.dpi);
        let (x, y) = (thick.min(r.width()), thick.min(r.height()));
        let line = |edge: Rect| edge.intersection(m.rect);
        let left = line(Rect {
            right: r.left + 1,
            ..r
        });
        let right = line(Rect {
            left: r.right - 1,
            ..r
        });
        let top = line(Rect {
            bottom: r.top + 1,
            ..r
        });
        let bottom = line(Rect {
            top: r.bottom - 1,
            ..r
        });
        let edges = [
            left.map(|e| Rect {
                right: r.left + x,
                ..e
            }),
            right.map(|e| Rect {
                left: r.right - x,
                ..e
            }),
            top.map(|e| Rect {
                bottom: r.top + y,
                ..e
            }),
            bottom.map(|e| Rect {
                top: r.bottom - y,
                ..e
            }),
        ];
        edges.into_iter().flatten().for_each(&mut fill);
    }
}

fn handles(r: Rect, dpi: u32, mut fill: impl FnMut(Rect)) {
    let Rect {
        left,
        top,
        right,
        bottom,
    } = r;
    let s = px(dpi, 4);
    let mid_x = left.midpoint(right);
    let mid_y = top.midpoint(bottom);
    for x in [left - s, right] {
        for y in [top - s, bottom] {
            fill(Rect {
                left: x,
                top: y,
                right: x + s,
                bottom: y + s,
            });
        }
        fill(Rect {
            left: x,
            top: mid_y - s,
            right: x + s,
            bottom: mid_y + s,
        });
    }
    for y in [top - s, bottom] {
        fill(Rect {
            left: mid_x - s,
            top: y,
            right: mid_x + s,
            bottom: y + s,
        });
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

pub(super) struct Frame {
    // The DC must release its selected objects before their owners drop.
    dc: MemoryDc,
    _bitmap: Owned<HBITMAP>,
    _font: Owned<HFONT>,
    pub(super) toolbar_font: Owned<HFONT>,
    bits: NonNull<u8>,
    len: usize,
    monitor: Monitor,
    /// Where the hint is, until something else is drawn.
    hint: Option<Rect>,
}

impl Frame {
    // https://learn.microsoft.com/windows/win32/api/wingdi/nf-wingdi-createdibsection
    pub fn new(monitor: Monitor, src: &[u8]) -> Result<Self, Notice> {
        let rect = monitor.rect;
        let (width, height) = (rect.width(), rect.height());
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .filter(|n| *n == src.len())
            .ok_or(Notice::CaptureFailed)?;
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
        // SAFETY: private top-down DIB, checked byte length, no aliases.
        unsafe {
            let mut ptr = std::ptr::null_mut();
            let bitmap = Owned::new(
                CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut ptr, None, 0)
                    .map_err(|_| Notice::OutOfMemory)?,
            );
            let bits = NonNull::new(ptr.cast::<u8>()).ok_or(Notice::OutOfMemory)?;
            let font = CreateFontW(
                -px(monitor.dpi, 15),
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
            // The full toolbar also fits on portrait displays at high scaling.
            // Keep the dimension label at the monitor's normal UI font size.
            let toolbar_px = px(monitor.dpi, 15).min((width / 42).max(1));
            let toolbar_font = CreateFontW(
                -toolbar_px,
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
                w!("Microsoft YaHei UI"),
            );
            if toolbar_font.is_invalid() {
                return Err(Notice::OutOfMemory);
            }
            let toolbar_font = Owned::new(toolbar_font);
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return Err(Notice::OutOfMemory);
            }
            let dc = MemoryDc(dc);
            if SelectObject(dc.0, (*bitmap).into()).is_invalid()
                || SelectObject(dc.0, (*font).into()).is_invalid()
            {
                return Err(Notice::OutOfMemory);
            }
            bits.as_ptr().write_bytes(0, len);
            darken(std::slice::from_raw_parts_mut(bits.as_ptr(), len), src);
            Ok(Self {
                dc,
                _bitmap: bitmap,
                _font: font,
                toolbar_font,
                bits,
                len,
                monitor,
                hint: None,
            })
        }
    }

    #[cfg(test)]
    pub fn update(
        &mut self,
        src: &[u8],
        layout: &Layout,
        old: Option<Rect>,
        new: Option<Rect>,
    ) -> Result<Option<RECT>, Notice> {
        self.render(src, layout, old, new, None, Outline::Selection)
    }

    pub fn render(
        &mut self,
        src: &[u8],
        layout: &Layout,
        old: Option<Rect>,
        new: Option<Rect>,
        image: Option<&[u8]>,
        outline: Outline,
    ) -> Result<Option<RECT>, Notice> {
        let screen = self.monitor.rect;
        let hint = new
            .filter(|_| outline == Outline::Recognizing)
            .and_then(|r| hint(layout, r))
            .filter(|p| p.monitor == self.monitor)
            .map(|p| p.rect);
        let hints = [std::mem::replace(&mut self.hint, hint), hint];
        let Some(area) = [old, new]
            .into_iter()
            .flatten()
            .filter_map(|r| damage(layout, self.monitor, r))
            .chain(hints.into_iter().flatten())
            .reduce(union)
        else {
            return Ok(None);
        };
        // SAFETY: flush queued GDI reads/writes before taking exclusive CPU
        // access. Compose ends the borrow before GDI touches the DIB again.
        unsafe {
            if !GdiFlush().as_bool() {
                return Err(Notice::CaptureFailed);
            }
            compose(
                std::slice::from_raw_parts_mut(self.bits.as_ptr(), self.len),
                src,
                screen,
                area,
                new,
                image,
            );
        }
        if let Some(r) = new {
            let dc = self.dc.0;
            let mut ok = true;
            let fill = |rect: Rect, color| {
                if let Some(part) = rect.intersection(screen) {
                    unsafe {
                        let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
                        return SetDCBrushColor(dc, COLORREF(color)).0 != u32::MAX
                            && FillRect(dc, &local(part, screen), brush) != 0;
                    }
                }
                true
            };
            let write = |label: Rect, text: &str| {
                let text: Vec<_> = text.encode_utf16().collect();
                let rect = local(label, screen);
                let mut size = SIZE::default();
                unsafe {
                    SetBkMode(dc, TRANSPARENT) != 0
                        && SetTextColor(dc, COLORREF(0xffffff)).0 != u32::MAX
                        && GetTextExtentPoint32W(dc, &text, &mut size).as_bool()
                        && TextOutW(
                            dc,
                            rect.left + (label.width() - size.cx) / 2,
                            rect.top + (label.height() - size.cy) / 2,
                            &text,
                        )
                        .as_bool()
                }
            };
            if let Some(label) = dimensions(layout, r).filter(|p| p.monitor == self.monitor) {
                ok &= fill(label.rect, 0x30221b) && write(label.rect, &r.dimensions());
            }
            let thick = |dpi| match outline {
                Outline::Candidate => px(dpi, 3),
                _ => 1,
            };
            border(layout, r, thick, |rect| ok &= fill(rect, 0xf0c828));
            if outline == Outline::Selection {
                handles(r, self.monitor.dpi, |rect| ok &= fill(rect, 0xffffff));
            }
            // Last, so that the border does not cross it.
            if let Some(hint) = hint {
                // The other font has no Chinese characters of its own.
                let font = unsafe { SelectObject(dc, (*self.toolbar_font).into()) };
                ok &= !font.is_invalid() && fill(hint, 0x30221b) && write(hint, HINT);
                unsafe { SelectObject(dc, font) };
            }
            if !ok {
                return Err(Notice::CaptureFailed);
            }
        }
        Ok(Some(local(area, screen)))
    }

    pub fn present(&self, dc: HDC, r: RECT) -> bool {
        r.left >= r.right
            || r.top >= r.bottom
            || unsafe {
                BitBlt(
                    dc,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    Some(self.dc.0),
                    r.left,
                    r.top,
                    SRCCOPY,
                )
            }
            .is_ok()
    }
}
