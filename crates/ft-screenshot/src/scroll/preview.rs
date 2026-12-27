//! The picture so far, small, beside the region: its end, for that is where
//! something is added, and where the user has to go back to when it is lost.
use super::bar::{filled, px, rounded, sized};
use crate::annotate_win::gdi_text;
use ft_common::tr;
use ft_screenshot::glass::{Canvas, Rect, Rgb, WHITE};
use ft_shot_core::{
    notice::Notice,
    region::{DesktopRect, Layout},
};

// Logical pixels.
const WIDTH: i32 = 200;
const HIGH: (i32, i32) = (160, 480);
const GAP: i32 = 10;
const PAD: i32 = 6;
const LOST: Rgb = [255, 122, 69];
/// In each direction, of the pixels that become one.
const SAMPLES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub rect: DesktopRect,
    pub dpi: u32,
    /// It is over the region, and has to be left out of what is read.
    pub inside: bool,
}

/// The picture so far: packed BGRA with this many pixels in a row.
#[derive(Clone, Copy)]
pub struct Picture<'a> {
    pub width: usize,
    pub bgra: &'a [u8],
}

/// Beside the region and clear of the `bar`. Over a wide region if there is no
/// room beside it, and None if the region is narrow as well.
pub fn place(layout: &Layout, region: DesktopRect, bar: DesktopRect) -> Option<Place> {
    let shown = layout.monitors().iter().filter_map(|m| {
        let seen = m.rect.intersection(region)?;
        Some((*m, seen))
    });
    let (monitor, seen) =
        shown.max_by_key(|(_, r)| i64::from(r.width()) * i64::from(r.height()))?;
    let (screen, dpi) = (monitor.rect, monitor.dpi);
    let (w, gap) = (px(dpi, WIDTH), px(dpi, GAP));
    let least = px(dpi, HIGH.0);
    let h = seen.height().clamp(least, px(dpi, HIGH.1));
    let beside = [seen.right + gap, seen.left - gap - w];
    let over = seen.right - gap - w;
    let over = (seen.width() >= 3 * w).then_some((over, true));
    let columns = beside.map(|x| (x, false)).into_iter().chain(over);
    columns
        .flat_map(|(x, inside)| {
            let low = seen.bottom - if inside { gap } else { 0 };
            let up = [low, bar.top - gap].map(|bottom| {
                let bottom = bottom.min(screen.bottom);
                // Lower than wanted is better than none.
                let h = h.min(bottom - screen.top - if inside { gap } else { 0 });
                (x, bottom - h, h, inside)
            });
            // Beside a low region at the top of the screen there is room only
            // further down.
            let down = [seen.top, bar.bottom + gap].map(|top| {
                let h = h.min(screen.bottom - top);
                (x, top, h, inside)
            });
            up.into_iter().chain(down)
        })
        .find_map(|(x, top, h, inside)| {
            let rect = sized(x, top, (w, h));
            let free = h >= least
                && rect.intersection(screen) == Some(rect)
                && rect.intersection(bar).is_none()
                && rect.intersection(region).is_some() == inside;
            free.then_some(Place { rect, dpi, inside })
        })
}

/// The end of the picture in `w` × `h` pixels at most, with its own size.
fn shrunk(of: Picture, w: usize, h: usize) -> Result<(usize, usize, Vec<u8>), Notice> {
    let (width, height) = (of.width, of.bgra.len() / (of.width * 4));
    // Never larger than it is.
    let w = w.min(width);
    let rows = (height * w / width).clamp(1, h);
    // Of the picture, which begins further up than what is shown.
    let shown = (rows * width / w).min(height);
    let top = height - shown;
    let mut small = filled([0, 0, 0, 255], w * rows)?;
    for (i, pixel) in small.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (i % w, i / w);
        let at = |i: usize, n: usize, of: usize, k: usize| {
            ((2 * SAMPLES * i + 2 * k + 1) * of / (2 * SAMPLES * n)).min(of - 1)
        };
        let mut sum = [0u32; 3];
        for down in 0..SAMPLES {
            let row = (top + at(y, rows, shown, down)) * width;
            for across in 0..SAMPLES {
                let from = (row + at(x, w, width, across)) * 4;
                for (sum, &c) in sum.iter_mut().zip(&of.bgra[from..from + 3]) {
                    *sum += u32::from(c);
                }
            }
        }
        for (c, sum) in pixel.iter_mut().zip(sum) {
            *c = (sum / (SAMPLES * SAMPLES) as u32) as u8;
        }
    }
    Ok((w, rows, small))
}

impl Place {
    /// All of it as premultiplied BGRA. `lost`: the user has to come back to
    /// the end of the picture.
    pub fn paint(self, picture: Picture, lost: bool) -> Result<Vec<u8>, Notice> {
        let (w, h) = (self.rect.width() as usize, self.rect.height() as usize);
        let scale = self.dpi as f32 / 96.;
        let whole = Rect::new(0., 0., w as f32, h as f32);
        let radius = 10. * scale;
        let pad = px(self.dpi, PAD) as usize;
        let mut pixels = filled([38, 27, 22, 255], w * h)?;
        let mut canvas = Canvas::new(w, h, &mut pixels).ok_or(Notice::CaptureFailed)?;
        let (across, rows, small) = shrunk(picture, w - 2 * pad, h - 2 * pad)?;
        canvas.picture(((w - across) / 2) as i32, pad as i32, across, &small, 1.);
        let color = if lost { LOST } else { WHITE };
        let edge = if lost { (2.4, 1.) } else { (1.2, 0.3) };
        canvas.outline(whole, radius, edge.0 * scale, color, edge.1);
        if lost {
            let mask = gdi_text::label(
                tr!("滚回这里", "Scroll back to here"),
                (13. * scale + 0.5) as u32,
                true,
            )?;
            let end = (pad + rows) as f32;
            let line = 3. * scale;
            canvas.fill(
                Rect::new(pad as f32, end - line, (w - 2 * pad) as f32, line),
                0.,
                LOST,
                1.,
            );
            let (tw, th) = (mask.width as f32 + 16. * scale, 24. * scale);
            // Above the line, or below it if there are only a few rows so far.
            let y = if end - line >= th {
                end - line - th
            } else {
                end
            };
            let tag = Rect::new((w as f32 - tw) / 2., y, tw, th);
            canvas.fill(tag, 6. * scale, LOST, 1.);
            let (x, y) = tag.center();
            let x = (x - mask.width as f32 / 2.).round() as i32;
            let y = (y - mask.height as f32 / 2.).round() as i32;
            canvas.text(x, y, &mask, WHITE, 1.);
        }
        rounded(&mut pixels, (w, h), radius)?;
        Ok(pixels)
    }
}
