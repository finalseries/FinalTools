//! Flatten selection-local marks in paint order, including redactions.
use ft_shot_core::{
    annotate::{Color, LocalPoint, LocalRect, Mark, Thickness},
    notice::Notice,
};
use std::fmt;

mod glyph;
pub mod live;
mod mask;
mod shapes;
#[cfg(test)]
mod tests;

/// Row-major coverage, one byte per pixel (0 transparent, 255 opaque).
pub struct GlyphMask {
    pub width: u32,
    pub height: u32,
    pub alpha: Vec<u8>,
}

impl fmt::Debug for GlyphMask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GlyphMask")
    }
}

pub trait TextRasterizer {
    /// Preserve explicit line breaks without wrapping. May omit clipped pixels.
    fn rasterize(
        &self,
        text: &str,
        font_px: u32,
        max_width: u32,
        max_height: u32,
    ) -> Result<GlyphMask, Notice>;
}

type Pixel = [u8; 4];
type Reserve = fn(&mut Vec<u8>, usize) -> Result<(), Notice>;

fn reserve(buf: &mut Vec<u8>, len: usize) -> Result<(), Notice> {
    buf.try_reserve_exact(len).map_err(|_| Notice::OutOfMemory)
}

fn validate(width: u32, height: u32, len: usize) -> Result<(), Notice> {
    let count = (width as usize).checked_mul(height as usize);
    if len == 0 || count.and_then(|n| n.checked_mul(4)) != Some(len) {
        return Err(Notice::CaptureFailed);
    }
    Ok(())
}

/// Return a new opaque BGRA8 image. The draft, if any, is painted last.
pub fn compose(
    width: u32,
    height: u32,
    base_bgra: &[u8],
    marks: &[Mark],
    draft: Option<&Mark>,
    text: &dyn TextRasterizer,
) -> Result<Vec<u8>, Notice> {
    render(width, height, base_bgra, marks, draft, text, reserve)
}

fn render(
    width: u32,
    height: u32,
    base: &[u8],
    marks: &[Mark],
    draft: Option<&Mark>,
    text: &dyn TextRasterizer,
    allocate: Reserve,
) -> Result<Vec<u8>, Notice> {
    validate(width, height, base.len())?;
    let mut out = Vec::new();
    allocate(&mut out, base.len())?;
    out.extend_from_slice(base);
    let mut canvas = Canvas::new(width, height, &mut out);
    for p in &mut *canvas.pixels {
        p[3] = 255;
    }
    for mark in marks.iter().chain(draft) {
        canvas.paint(mark, text, allocate)?;
    }
    Ok(out)
}

/// Update an opaque, tightly packed BGRA8 canvas without replaying history.
/// All fallible work for the mark precedes the first write.
pub fn apply_mark(
    width: u32,
    height: u32,
    canvas: &mut [u8],
    mark: &Mark,
    text: &dyn TextRasterizer,
) -> Result<(), Notice> {
    validate(width, height, canvas.len())?;
    Canvas::new(width, height, canvas).paint(mark, text, reserve)
}

struct Canvas<'a> {
    width: u32,
    height: u32,
    pixels: &'a mut [Pixel],
}

impl<'a> Canvas<'a> {
    fn new(width: u32, height: u32, bytes: &'a mut [u8]) -> Self {
        Self {
            width,
            height,
            pixels: bytes.as_chunks_mut().0,
        }
    }

    fn paint(
        &mut self,
        mark: &Mark,
        raster: &dyn TextRasterizer,
        allocate: Reserve,
    ) -> Result<(), Notice> {
        match *mark {
            Mark::Rect {
                bounds,
                color,
                stroke,
            } => self.rectangle(bounds, color, stroke),
            Mark::Ellipse {
                bounds,
                color,
                stroke,
            } => self.ellipse(bounds, color, stroke),
            Mark::Line {
                start,
                end,
                color,
                stroke,
            } => self.line(start, end, color, stroke),
            Mark::Arrow {
                start,
                end,
                color,
                stroke,
            } => self.arrow(start, end, color, stroke),
            Mark::Freehand {
                ref points,
                color,
                stroke,
            } => self.freehand(points, color, stroke),
            Mark::Text {
                origin,
                ref text,
                color,
                font_px,
            } => self.text(origin, text, color, font_px, raster)?,
            Mark::Number {
                center,
                value,
                color,
                thickness,
            } => self.number(center, value, color, thickness, raster)?,
            Mark::Mosaic { bounds, size } => self.mosaic(bounds, size.mosaic_px()),
            Mark::Blur { bounds, size } => self.blur(bounds, size, allocate)?,
        }
        Ok(())
    }

    // Clamp in widened coordinates before indexing, even for extreme drag endpoints.
    fn span(&mut self, y: i64, left: i64, right: i64) -> &mut [Pixel] {
        let start = y as usize * self.width as usize;
        let clip = |x: i64| start + x.clamp(0, i64::from(self.width)) as usize;
        &mut self.pixels[clip(left)..clip(right.max(left))]
    }
}

fn opaque(c: Color) -> Pixel {
    [c.b, c.g, c.r, 255]
}

fn blend(pixel: &mut Pixel, color: Color, alpha: u8) {
    let a = u16::from(alpha);
    for (dst, src) in pixel[..3].iter_mut().zip([color.b, color.g, color.r]) {
        *dst = ((u16::from(src) * a + u16::from(*dst) * (255 - a) + 127) / 255) as u8;
    }
    pixel[3] = 255;
}

fn coverage(distance: f64) -> u8 {
    ((0.5 - distance) * 255.).round() as u8
}
