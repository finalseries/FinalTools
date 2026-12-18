//! Pictures from pixels the host already holds (an entry's icon, the brand logo).

use std::sync::Arc;

use gpui::RenderImage;
use image::{Frame, RgbaImage};

/// A square or rectangular picture GPUI can draw. Cheap to clone.
#[derive(Clone)]
pub struct Picture(pub(crate) Arc<RenderImage>);

impl PartialEq for Picture {
    fn eq(&self, other: &Picture) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Picture")
    }
}

impl Picture {
    /// From premultiplied BGRA rows, top row first: what the shell's icons and the brand logo are kept as. GPUI
    /// draws straight alpha in the same byte order, so each colour is divided by its alpha. `None` when the bytes
    /// are not `width` x `height` pixels.
    pub fn from_premultiplied_bgra(width: u32, height: u32, pixels: &[u8]) -> Option<Picture> {
        if width == 0 || height == 0 || pixels.len() != width as usize * height as usize * 4 {
            return None;
        }
        let mut straight = pixels.to_vec();
        for p in straight.as_chunks_mut::<4>().0 {
            let a = u32::from(p[3]);
            if a != 0 && a != 255 {
                for c in &mut p[..3] {
                    *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        let buffer = RgbaImage::from_raw(width, height, straight)?;
        Some(Picture(Arc::new(RenderImage::new(vec![Frame::new(buffer)]))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_sizes_are_refused() {
        assert!(Picture::from_premultiplied_bgra(2, 2, &[0; 16]).is_some());
        assert!(Picture::from_premultiplied_bgra(2, 2, &[0; 15]).is_none());
        assert!(Picture::from_premultiplied_bgra(0, 2, &[]).is_none());
    }
}
