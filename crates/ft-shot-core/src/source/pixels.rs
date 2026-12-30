use super::{Error, Orientation};
use std::fmt;

/// The longest side a pin can have.
pub const MAX_SIDE: u32 = i32::MAX as u32 / 16;

/// Top-down BGRA with straight alpha.
#[derive(Clone, PartialEq, Eq)]
pub struct Pixels {
    width: u32,
    height: u32,
    bgra: Vec<u8>,
    reduced: bool,
}

impl fmt::Debug for Pixels {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Pixels({}x{})", self.width, self.height)
    }
}

/// An empty buffer with room for the whole picture.
pub(super) fn room(width: u32, height: u32) -> Result<Vec<u8>, Error> {
    let len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .filter(|_| width.max(height) <= MAX_SIDE)
        .ok_or(Error::OutOfMemory)?;
    let mut bgra = Vec::new();
    bgra.try_reserve_exact(len)?;
    Ok(bgra)
}

/// SC-REQ-915. A 16-bit channel as the nearest of 256 values.
pub fn eight_bits(value: u16) -> u8 {
    ((u32::from(value) * 255 + 32767) / 65535) as u8
}

impl Pixels {
    /// `reduced`: the source had more than 8 bits per channel.
    pub fn new(width: u32, height: u32, bgra: Vec<u8>, reduced: bool) -> Result<Self, Error> {
        if width.max(height) > MAX_SIDE {
            return Err(Error::OutOfMemory);
        }
        let len = u64::from(width) * u64::from(height) * 4;
        if len == 0 || bgra.len() as u64 != len {
            return Err(Error::Damaged);
        }
        Ok(Self {
            width,
            height,
            bgra,
            reduced,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn bgra(&self) -> &[u8] {
        &self.bgra
    }

    /// SC-REQ-915. Report it once the pin exists.
    pub fn reduced(&self) -> bool {
        self.reduced
    }

    pub fn into_bgra(self) -> Vec<u8> {
        self.bgra
    }

    /// SC-EDGE-901. For what was on the clipboard only: a transparent file stays
    /// so.
    pub fn show_if_invisible(&mut self) {
        let (pixels, _) = self.bgra.as_chunks_mut::<4>();
        if pixels.iter().all(|p| p[3] == 0) {
            for p in pixels {
                p[3] = 0xff;
            }
        }
    }

    /// SC-REQ-914. Needs a second buffer only if the sides are exchanged.
    pub fn upright(mut self, orientation: Orientation) -> Result<Self, Error> {
        let (w, h) = (self.width as usize, self.height as usize);
        if !orientation.swaps_sides() {
            let (pixels, _) = self.bgra.as_chunks_mut::<4>();
            match orientation.value() {
                2 => pixels.chunks_exact_mut(w).for_each(<[_]>::reverse),
                3 => pixels.reverse(),
                4 => {
                    let (top, bottom) = pixels.split_at_mut(h / 2 * w);
                    let bottom = bottom.chunks_exact_mut(w).rev();
                    for (a, b) in top.chunks_exact_mut(w).zip(bottom) {
                        a.swap_with_slice(b);
                    }
                }
                _ => {}
            }
            return Ok(self);
        }
        let mut turned = room(self.height, self.width)?;
        let (pixels, _) = self.bgra.as_chunks::<4>();
        let (from_right, from_bottom) = match orientation.value() {
            6 => (false, true),
            7 => (true, true),
            8 => (true, false),
            _ => (false, false),
        };
        // Each stored column becomes a row.
        for column in 0..w {
            let x = if from_right { w - 1 - column } else { column };
            for row in 0..h {
                let y = if from_bottom { h - 1 - row } else { row };
                turned.extend_from_slice(&pixels[y * w + x]);
            }
        }
        Self::new(self.height, self.width, turned, self.reduced)
    }
}
