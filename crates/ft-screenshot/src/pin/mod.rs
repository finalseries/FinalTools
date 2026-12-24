//! Immutable originals stay inside the screenshot helper.
use crate::output::Image;
use ft_shot_core::notice::Notice;
use std::{fmt, sync::Arc};

mod render;
pub use render::{render_viewport, RenderedSurface, BORDER_PX};
#[cfg(test)]
mod tests;

#[derive(Clone)]
pub struct PinImage {
    width: u32,
    height: u32,
    bgra: Arc<[u8]>,
}

impl fmt::Debug for PinImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PinImage({}x{})", self.width, self.height)
    }
}

fn validate(width: u32, height: u32, len: usize) -> Result<(), Notice> {
    let size = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4));
    if width == 0 || height == 0 || width.max(height) > i32::MAX as u32 / 16 || size != Some(len) {
        return Err(Notice::OutOfMemory);
    }
    Ok(())
}

impl PinImage {
    pub fn from_vec(width: u32, height: u32, bgra: Vec<u8>) -> Result<Self, Notice> {
        Self::from_slice(width, height, &bgra)
    }

    /// The caller keeps its pixels, also if this fails.
    pub fn from_slice(width: u32, height: u32, bgra: &[u8]) -> Result<Self, Notice> {
        validate(width, height, bgra.len())?;
        // Stable Arc<[u8]> has no fallible slice constructor. Probe the peak
        // allocation (including counters) before promotion. This cannot guard
        // against concurrent memory pressure between the probe and Arc::from.
        let mut probe = Vec::<usize>::new();
        probe
            .try_reserve_exact(bgra.len().div_ceil(size_of::<usize>()) + 2)
            .map_err(|_| Notice::OutOfMemory)?;
        drop(probe);
        Ok(Self {
            width,
            height,
            bgra: bgra.into(),
        })
    }

    pub fn from_arc(width: u32, height: u32, bgra: Arc<[u8]>) -> Result<Self, Notice> {
        validate(width, height, bgra.len())?;
        Ok(Self {
            width,
            height,
            bgra,
        })
    }

    pub fn as_output_image(&self) -> Image<'_> {
        Image {
            width: self.width,
            height: self.height,
            bgra: &self.bgra,
        }
    }

    pub fn clone_bgra(&self) -> Arc<[u8]> {
        self.bgra.clone()
    }
}
