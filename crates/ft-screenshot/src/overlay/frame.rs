//! Each monitor has a private back buffer. The frozen BGRA slices are
//! read-only, including during drag, repaint and display cancellation.
use ft_common::lang::Text;
use ft_screenshot::glass::{self, Canvas, EDGE, WHITE};
use ft_shot_core::{
    notice::Notice,
    region::{DesktopRect as Rect, Item, Layout, Monitor, Placement, Point},
};
use std::ptr::NonNull;
use windows::{
    core::{w, Owned},
    Win32::{
        Foundation::{COLORREF, RECT, SIZE},
        Graphics::Gdi::*,
    },
};

pub(crate) fn px(dpi: u32, n: i32) -> i32 {
    ((dpi as i32 * n + 48) / 96).max(1)
}

pub(super) fn dimensions(layout: &Layout, r: Rect) -> Option<Placement> {
    let digits = r.width().ilog10() + r.height().ilog10() + 2;
    layout.place(r, Item::Dimensions, |dpi| {
        (px(dpi, 42 + 10 * digits as i32), px(dpi, 28))
    })
}

const HINT: Text = Text::new("正在识别… 按 Esc 取消", "Recognizing… Press Esc to cancel");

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

/// How far a handle reaches past the point it is on, with its edge.
const REACH: i32 = 7;

fn damage(layout: &Layout, screen: Monitor, r: Rect) -> Option<Rect> {
    let pad = px(screen.dpi, REACH);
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

/// The corners and the middle of each edge.
fn corners(r: Rect) -> impl Iterator<Item = Point> {
    let xs = [r.left, r.left.midpoint(r.right), r.right];
    let ys = [r.top, r.top.midpoint(r.bottom), r.bottom];
    (0..9).filter(|i| *i != 4).map(move |i| Point {
        x: xs[i % 3],
        y: ys[i / 3],
    })
}

/// The layer at hand: a border while a mark is drawn or changed, and what a
/// press can take hold of. Only on screen, never in a result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Focus {
    /// None for lines, which are their own border.
    pub bounds: Option<Rect>,
    pub handles: Vec<Point>,
}

/// The parts of the frame that need more than whole pixels.
struct Paint<'a> {
    canvas: Canvas<'a>,
    screen: Rect,
    scale: f32,
}

impl Paint<'_> {
    fn rect(&self, r: Rect) -> glass::Rect {
        glass::Rect::new(
            (r.left - self.screen.left) as f32,
            (r.top - self.screen.top) as f32,
            r.width() as f32,
            r.height() as f32,
        )
    }

    fn handle(&mut self, p: Point) {
        let at = (
            (p.x - self.screen.left) as f32,
            (p.y - self.screen.top) as f32,
        );
        self.canvas.knob(at, 4.5 * self.scale, None, self.scale);
    }

    /// A dark line around a bright one, for any picture below them. Nothing
    /// leaves the selection, where the next frame would not clean it up.
    fn focus(&mut self, focus: &Focus, selection: Rect) {
        let line = (1.5 * self.scale).round().max(1.) as i32;
        if let Some(r) = focus.bounds {
            for (out, color, alpha) in [(line, [0; 3], 0.45), (0, EDGE, 1.)] {
                let outer = Rect {
                    left: r.left - out,
                    top: r.top - out,
                    right: r.right + out,
                    bottom: r.bottom + out,
                };
                let (x, y) = (line.min(outer.width()), line.min(outer.height()));
                let edges = [
                    Rect {
                        bottom: outer.top + y,
                        ..outer
                    },
                    Rect {
                        top: outer.bottom - y,
                        ..outer
                    },
                    Rect {
                        top: outer.top + y,
                        bottom: outer.bottom - y,
                        right: outer.left + x,
                        ..outer
                    },
                    Rect {
                        top: outer.top + y,
                        bottom: outer.bottom - y,
                        left: outer.right - x,
                        ..outer
                    },
                ];
                for edge in edges.iter().filter_map(|e| e.intersection(selection)) {
                    let edge = self.rect(edge);
                    self.canvas.fill(edge, 0., color, alpha);
                }
            }
        }
        for &p in &focus.handles {
            let inside = (selection.left..=selection.right).contains(&p.x)
                && (selection.top..=selection.bottom).contains(&p.y);
            if inside {
                self.handle(p);
            }
        }
    }

    /// A small plate of dark glass for a line of text.
    fn plate(&mut self, r: Rect) {
        let r = self.rect(r).inset(self.scale);
        let radius = 7. * self.scale;
        self.canvas.fill(r, radius, [22, 27, 38], 0.86);
        self.canvas.outline(r, radius, self.scale, WHITE, 0.22);
    }
}

impl Focus {
    /// Everything it touches.
    pub fn area(&self, dpi: u32) -> Option<Rect> {
        let pad = px(dpi, REACH);
        let points = self.handles.iter().map(|p| Rect {
            left: p.x,
            top: p.y,
            right: p.x + 1,
            bottom: p.y + 1,
        });
        let all = points.chain(self.bounds).reduce(union)?;
        Some(Rect {
            left: all.left - pad,
            top: all.top - pad,
            right: all.right + pad,
            bottom: all.bottom + pad,
        })
    }

    /// On an opaque picture of this area.
    pub fn paint(&self, bgra: &mut [u8], area: Rect, selection: Rect, dpi: u32) -> Option<()> {
        let (w, h) = (area.width() as usize, area.height() as usize);
        let mut paint = Paint {
            canvas: Canvas::new(w, h, bgra)?,
            screen: area,
            scale: dpi as f32 / 96.,
        };
        paint.focus(self, selection);
        Some(())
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
    hint_font: Owned<HFONT>,
    bits: NonNull<u8>,
    len: usize,
    monitor: Monitor,
    /// Where the hint is, until something else is drawn.
    hint: Option<Rect>,
    /// Drawn with the next frame, over the selection.
    pub(super) focus: Option<Focus>,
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
            let hint_font = CreateFontW(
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
                w!("Microsoft YaHei UI"),
            );
            if hint_font.is_invalid() {
                return Err(Notice::OutOfMemory);
            }
            let hint_font = Owned::new(hint_font);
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
                hint_font,
                bits,
                len,
                monitor,
                hint: None,
                focus: None,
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
            let label = dimensions(layout, r).filter(|p| p.monitor == self.monitor);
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
            let thick = |dpi| match outline {
                Outline::Candidate => px(dpi, 3),
                _ => 1,
            };
            border(layout, r, thick, |rect| ok &= fill(rect, 0xf0c828));
            // SAFETY: as above. The canvas is gone before the next GDI call.
            let bytes = unsafe {
                ok &= GdiFlush().as_bool();
                std::slice::from_raw_parts_mut(self.bits.as_ptr(), self.len)
            };
            let (w, h) = (screen.width() as usize, screen.height() as usize);
            let mut paint = Paint {
                canvas: Canvas::new(w, h, bytes).ok_or(Notice::CaptureFailed)?,
                screen,
                scale: self.monitor.dpi as f32 / 96.,
            };
            if let Some(focus) = &self.focus {
                paint.focus(focus, r);
            }
            if outline == Outline::Selection {
                corners(r).for_each(|p| paint.handle(p));
            }
            // Last, so that the border does not cross them.
            let plates = label.iter().map(|p| p.rect).chain(hint);
            plates.for_each(|r| paint.plate(r));
            if let Some(label) = label {
                ok &= write(label.rect, &r.dimensions());
            }
            if let Some(hint) = hint {
                // The other font has no Chinese characters of its own.
                let font = unsafe { SelectObject(dc, (*self.hint_font).into()) };
                ok &= !font.is_invalid() && write(hint, HINT.s());
                unsafe { SelectObject(dc, font) };
            }
            if !ok {
                return Err(Notice::CaptureFailed);
            }
        }
        Ok(Some(local(area, screen)))
    }

    /// Adds the pixels of an area of this monitor as they are on screen.
    pub fn copy(&self, area: Rect, out: &mut Vec<u8>) -> Result<(), Notice> {
        let screen = self.monitor.rect;
        if area.intersection(screen) != Some(area) {
            return Err(Notice::CaptureFailed);
        }
        let len = area.width() as usize * area.height() as usize * 4;
        out.try_reserve_exact(len)
            .map_err(|_| Notice::OutOfMemory)?;
        // SAFETY: GDI has finished its writes, and none starts in between.
        let bits = unsafe {
            if !GdiFlush().as_bool() {
                return Err(Notice::CaptureFailed);
            }
            std::slice::from_raw_parts(self.bits.as_ptr(), self.len)
        };
        for y in area.top..area.bottom {
            let row = (y - screen.top) as usize * screen.width() as usize;
            let from = (row + (area.left - screen.left) as usize) * 4;
            out.extend_from_slice(&bits[from..from + area.width() as usize * 4]);
        }
        Ok(())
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
