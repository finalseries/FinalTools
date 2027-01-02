//! Physical pixels stay in the helper. Neither the frozen desktop nor a
//! selection implements Debug or serialization.
pub mod controls;
mod native;
#[cfg(test)]
mod tests;
pub mod windows;

use ft_shot_core::{
    notice::Notice,
    region::{DesktopRect, Point},
};

pub use native::{input_desktop, monitors, Dib};

const BLACK: [u8; 4] = [0, 0, 0, 255];

/// Tightly packed, top-down BGRA8, in the same grid as the source desktop.
pub struct Shot {
    pub rect: DesktopRect,
    pub bgra: Vec<u8>,
}

pub struct Frozen<P = Dib> {
    bounds: DesktopRect,
    screens: Vec<(DesktopRect, P)>,
}

fn dimensions(rect: DesktopRect) -> Result<(i32, i32, usize), Notice> {
    if rect.left >= rect.right || rect.top >= rect.bottom {
        return Err(Notice::CaptureFailed);
    }
    let width = rect
        .right
        .checked_sub(rect.left)
        .ok_or(Notice::OutOfMemory)?;
    let height = rect
        .bottom
        .checked_sub(rect.top)
        .ok_or(Notice::OutOfMemory)?;
    let len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .filter(|&n| n <= isize::MAX as usize)
        .ok_or(Notice::OutOfMemory)?;
    Ok((width, height, len))
}

/// None means skip this trigger silently. Never queue a retry on unlock.
pub fn freeze() -> Result<Option<Frozen>, Notice> {
    freeze_after(|| Ok(()))
}

/// `before_read` sees the desktop as close to the pixels as possible, once
/// everything hidden for this capture has left the screen.
pub fn freeze_after(
    before_read: impl FnOnce() -> Result<(), Notice>,
) -> Result<Option<Frozen>, Notice> {
    let flush = || native::flush().and_then(|()| before_read());
    acquire(input_desktop, flush, monitors, native::read)
}

/// The pixels of an area as they are now. None as for `freeze`.
pub fn read(rect: DesktopRect) -> Result<Option<Dib>, Notice> {
    if !input_desktop() {
        return Ok(None);
    }
    let pixels = native::read(rect);
    if input_desktop() {
        pixels.map(Some)
    } else {
        Ok(None)
    }
}

fn acquire<P: AsRef<[u8]>>(
    allowed: impl Fn() -> bool,
    flush: impl FnOnce() -> Result<(), Notice>,
    enumerate: impl FnOnce() -> Result<Vec<DesktopRect>, Notice>,
    mut read: impl FnMut(DesktopRect) -> Result<P, Notice>,
) -> Result<Option<Frozen<P>>, Notice> {
    if !allowed() {
        return Ok(None);
    }
    let result = (|| {
        flush()?;
        let rects = enumerate()?;
        let mut bounds = *rects.first().ok_or(Notice::CaptureFailed)?;
        let mut screens = Vec::new();
        screens
            .try_reserve_exact(rects.len())
            .map_err(|_| Notice::OutOfMemory)?;
        for rect in rects {
            let (_, _, len) = dimensions(rect)?;
            if !allowed() {
                return Ok(None);
            }
            let pixels = read(rect)?;
            if pixels.as_ref().len() != len {
                return Err(Notice::CaptureFailed);
            }
            screens.push((rect, pixels));
            bounds.left = bounds.left.min(rect.left);
            bounds.top = bounds.top.min(rect.top);
            bounds.right = bounds.right.max(rect.right);
            bounds.bottom = bounds.bottom.max(rect.bottom);
        }
        dimensions(bounds)?;
        Ok(Some(Frozen { bounds, screens }))
    })();
    // A desktop switch can also cause a GDI failure. Discard partial work
    // without turning it into a failure notification on the secure desktop.
    if allowed() {
        result
    } else {
        Ok(None)
    }
}

// Only called for points in a rectangle already validated by dimensions.
fn offset(rect: DesktopRect, x: i32, y: i32) -> usize {
    ((y - rect.top) as usize * rect.width() as usize + (x - rect.left) as usize) * 4
}

impl<P: AsRef<[u8]>> Frozen<P> {
    pub fn bounds(&self) -> DesktopRect {
        self.bounds
    }

    pub fn screens(&self) -> impl Iterator<Item = (DesktopRect, &[u8])> {
        self.screens.iter().map(|(r, p)| (*r, p.as_ref()))
    }

    /// Desktop gaps are opaque black. Outside the desktop there is no pixel.
    pub fn pixel(&self, point: Point) -> Option<[u8; 4]> {
        if !self.bounds.contains(point) {
            return None;
        }
        for (rect, pixels) in self.screens() {
            if rect.contains(point) {
                let at = offset(rect, point.x, point.y);
                return Some([pixels[at], pixels[at + 1], pixels[at + 2], 255]);
            }
        }
        Some(BLACK)
    }

    /// Never clip a bad selection or read the desktop again. Later layers
    /// may edit the returned pixels without changing the frozen source.
    pub fn copy_rect(&self, rect: DesktopRect) -> Result<Shot, Notice> {
        if rect.intersection(self.bounds) != Some(rect) {
            return Err(Notice::CaptureFailed);
        }
        let (_, _, len) = dimensions(rect)?;
        let mut bgra = Vec::new();
        bgra.try_reserve_exact(len)
            .map_err(|_| Notice::OutOfMemory)?;
        bgra.resize(len, 0);
        // Same precedence as pixel() even for coincident monitor rectangles.
        for (screen, pixels) in self.screens.iter().rev() {
            let Some(part) = rect.intersection(*screen) else {
                continue;
            };
            let bytes = part.width() as usize * 4;
            for y in part.top..part.bottom {
                let src = offset(*screen, part.left, y);
                let dst = offset(rect, part.left, y);
                bgra[dst..dst + bytes].copy_from_slice(&pixels.as_ref()[src..src + bytes]);
            }
        }
        // BI_RGB's fourth byte is reserved. This also makes gaps opaque.
        for pixel in bgra.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        Ok(Shot { rect, bgra })
    }
}
