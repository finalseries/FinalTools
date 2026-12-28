//! The small bar beside the region: how it goes, and the two ways to end it.
//! Everything is in physical pixels, and the buttons are in those of the bar.
use crate::annotate_win::gdi_text;
use ft_common::{
    lang::{self, Lang},
    tr,
};
use ft_screenshot::glass::{Canvas, Rect, ACCENT, WHITE};
use ft_shot_core::{
    notice::Notice,
    region::{DesktopRect, Layout, Monitor, Point},
};

// Logical pixels.
const HEIGHT: i32 = 48;
const BUTTON: i32 = 32;
const PAD: i32 = 8;
/// From the region to the bar, with the border between them.
const GAP: i32 = 10;
const BORDER: i32 = 3;

/// How wide the bar and each of its buttons are, for the texts of the language.
fn widths() -> (i32, i32) {
    match lang::current() {
        Lang::Zh => (364, 76),
        Lang::En => (440, 88),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Finish,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub rect: DesktopRect,
    pub dpi: u32,
    /// Of one button, in logical pixels.
    button: i32,
    /// There is no room beside the region.
    pub inside: bool,
}

pub fn px(dpi: u32, n: i32) -> i32 {
    (dpi as i32 * n + 48) / 96
}

/// The picture being made can have taken nearly all the memory.
pub fn filled(pixel: [u8; 4], count: usize) -> Result<Vec<u8>, Notice> {
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(count * 4)
        .map_err(|_| Notice::OutOfMemory)?;
    pixels.extend(std::iter::repeat_n(pixel, count).flatten());
    Ok(pixels)
}

pub fn sized(left: i32, top: i32, (w, h): (i32, i32)) -> DesktopRect {
    DesktopRect {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

/// Cuts the corners off. The shape comes from the same edge that an outline
/// with this radius follows.
pub fn rounded(pixels: &mut [u8], (w, h): (usize, usize), radius: f32) -> Result<(), Notice> {
    let mut shape = filled([0; 4], w * h)?;
    let mut canvas = Canvas::new(w, h, &mut shape).ok_or(Notice::CaptureFailed)?;
    canvas.fill(Rect::new(0., 0., w as f32, h as f32), radius, WHITE, 1.);
    let cover = shape.as_chunks::<4>().0;
    for (pixel, cover) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(cover) {
        let a = u16::from(cover[0]);
        *pixel = pixel.map(|c| ((u16::from(c) * a + 127) / 255) as u8);
    }
    Ok(())
}

/// The monitor that shows most of the region.
pub fn monitor(layout: &Layout, region: DesktopRect) -> Option<Monitor> {
    let shown = layout.monitors().iter().filter_map(|m| {
        let seen = m.rect.intersection(region)?;
        Some((*m, seen))
    });
    shown
        .max_by_key(|(_, r)| i64::from(r.width()) * i64::from(r.height()))
        .map(|(m, _)| m)
}

/// On the monitor that shows most of the region: below it, above it or at a
/// side, and in it only if none of these is free. None if it fits nowhere.
pub fn place(layout: &Layout, region: DesktopRect) -> Option<Place> {
    let monitor = monitor(layout, region)?;
    let dpi = monitor.dpi;
    let (width, button) = widths();
    let (rect, inside) = beside(monitor, region, (px(dpi, width), px(dpi, HEIGHT)))?;
    Some(Place {
        rect,
        dpi,
        button,
        inside,
    })
}

/// The same for a bar of this size in physical pixels, and whether it is in
/// the region.
pub fn beside(
    monitor: Monitor,
    region: DesktopRect,
    size: (i32, i32),
) -> Option<(DesktopRect, bool)> {
    let (screen, dpi) = (monitor.rect, monitor.dpi);
    let seen = screen.intersection(region)?;
    if size.0 > screen.width() || size.1 > screen.height() {
        return None;
    }
    let gap = px(dpi, GAP);
    let x = (seen.left.midpoint(seen.right) - size.0 / 2).clamp(screen.left, screen.right - size.0);
    let y = (seen.bottom - size.1).clamp(screen.top, screen.bottom - size.1);
    let beside = [
        (x, seen.bottom + gap),
        (x, seen.top - gap - size.1),
        (seen.right + gap, y),
        (seen.left - gap - size.0, y),
    ]
    .map(|(x, y)| sized(x, y, size))
    .into_iter()
    .find(|r| r.intersection(screen) == Some(*r) && r.intersection(region).is_none());
    let within = (seen.bottom - gap - size.1).max(screen.top);
    let rect = beside.unwrap_or(sized(x, within, size));
    Some((rect, beside.is_none()))
}

/// Four strips around the region, none of them over it.
pub fn border(region: DesktopRect, dpi: u32) -> [DesktopRect; 4] {
    let by = px(dpi, BORDER).max(1);
    let r = region;
    let (left, right) = (r.left - by, r.right + by);
    let rect = |left, top, right, bottom| DesktopRect {
        left,
        top,
        right,
        bottom,
    };
    [
        rect(left, r.top - by, right, r.top),
        rect(left, r.bottom, right, r.bottom + by),
        rect(left, r.top, r.left, r.bottom),
        rect(r.right, r.top, right, r.bottom),
    ]
}

impl Place {
    fn buttons(self) -> [(Button, DesktopRect); 2] {
        let (w, h) = (px(self.dpi, self.button), px(self.dpi, BUTTON));
        let pad = px(self.dpi, PAD);
        let top = (self.rect.height() - h) / 2;
        let last = self.rect.width() - pad - w;
        [
            (Button::Finish, sized(last - pad - w, top, (w, h))),
            (Button::Cancel, sized(last, top, (w, h))),
        ]
    }

    pub fn hit(self, at: Point) -> Option<Button> {
        let mut buttons = self.buttons().into_iter();
        buttons.find(|(_, r)| r.contains(at)).map(|(b, _)| b)
    }

    /// The whole bar as premultiplied BGRA. `escape`: the key cancels too.
    pub fn paint(self, text: &str, escape: bool) -> Result<Vec<u8>, Notice> {
        let (w, h) = (self.rect.width() as usize, self.rect.height() as usize);
        let scale = self.dpi as f32 / 96.;
        let whole = Rect::new(0., 0., w as f32, h as f32);
        let radius = 14. * scale;
        let of = |r: DesktopRect| {
            let (w, h) = (r.width() as f32, r.height() as f32);
            Rect::new(r.left as f32, r.top as f32, w, h)
        };
        let mut pixels = filled([38, 27, 22, 255], w * h)?;
        let mut canvas = Canvas::new(w, h, &mut pixels).ok_or(Notice::CaptureFailed)?;
        canvas.outline(whole, radius, 1.2 * scale, WHITE, 0.3);
        let size = (14. * scale + 0.5) as u32;
        let write = |canvas: &mut Canvas, r: Rect, text: &str, bold| {
            let mask = gdi_text::label(text, size, bold)?;
            let (x, y) = r.center();
            let x = (x - mask.width as f32 / 2.).round() as i32;
            let y = (y - mask.height as f32 / 2.).round() as i32;
            canvas.text(x, y, &mask, WHITE, 1.);
            Ok::<_, Notice>(())
        };
        let buttons = self.buttons();
        for (button, r) in buttons {
            let (r, corner) = (of(r), 9. * scale);
            let name = match button {
                Button::Finish => {
                    canvas.button(r, corner, ACCENT, scale);
                    tr!("完成", "Done")
                }
                Button::Cancel => {
                    canvas.fill(r, corner, WHITE, 0.14);
                    if escape {
                        tr!("取消 Esc", "Cancel Esc")
                    } else {
                        tr!("取消", "Cancel")
                    }
                }
            };
            write(&mut canvas, r, name, button == Button::Finish)?;
        }
        let rest = Rect::new(0., 0., buttons[0].1.left as f32, h as f32);
        write(&mut canvas, rest, text, false)?;
        rounded(&mut pixels, (w, h), radius)?;
        Ok(pixels)
    }
}
