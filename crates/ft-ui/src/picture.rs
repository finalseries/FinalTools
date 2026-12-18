//! Pictures from pixels the host already holds (an entry's icon, the brand logo), and from encoded bytes a plug-in
//! sent or a dropped file holds (08-plugins).

use std::io::Cursor;
use std::sync::Arc;

use gpui::RenderImage;
use image::{DynamicImage, Frame, ImageFormat, ImageReader, Limits, RgbaImage};

/// The most pixels a decoded picture keeps on either side: a larger one is scaled down to fit, so a plug-in's
/// picture or a dropped photograph costs at most this square of pixels whatever its file says.
pub const MAX_SIDE: u32 = 1_024;
/// The widest or tallest picture the decoder opens at all; the memory a decode may take is bounded with it.
const DECODE_SIDE: u32 = 16_384;
const DECODE_BYTES: u64 = 512 * 1024 * 1024;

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

    /// From an encoded image (PNG, JPEG, GIF, BMP or WebP, told apart by its bytes, not by a name). The first frame
    /// of an animation. Scaled down to [`MAX_SIDE`] when larger. `None` for bytes that are no picture of those
    /// kinds, or one the decoder's limits refuse.
    pub fn from_encoded(bytes: &[u8]) -> Option<Picture> {
        let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
        // The five kinds a plug-in may send, named here: GPUI switches on more of the decoder's formats (TIFF and
        // others), which a plug-in's bytes must not reach.
        if !matches!(reader.format(), Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Gif | ImageFormat::Bmp)) {
            return None;
        }
        let mut limits = Limits::default();
        limits.max_image_width = Some(DECODE_SIDE);
        limits.max_image_height = Some(DECODE_SIDE);
        limits.max_alloc = Some(DECODE_BYTES);
        reader.limits(limits);
        let decoded = reader.decode().ok()?;
        let fitted = if decoded.width() > MAX_SIDE || decoded.height() > MAX_SIDE { decoded.thumbnail(MAX_SIDE, MAX_SIDE) } else { decoded };
        let rgba = match fitted {
            DynamicImage::ImageRgba8(b) => b,
            other => other.into_rgba8(),
        };
        if rgba.width() == 0 || rgba.height() == 0 {
            return None;
        }
        // GPUI draws BGRA: the channels are swapped as `img` expects of a `RenderImage`.
        let mut buffer = rgba;
        for p in (*buffer).as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        Some(Picture(Arc::new(RenderImage::new(vec![Frame::new(buffer)]))))
    }

    /// The picture's size in pixels.
    pub fn size(&self) -> (u32, u32) {
        let s = self.0.size(0);
        (s.width.0 as u32, s.height.0 as u32)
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

    /// A PNG, a JPEG, a GIF, a BMP and a WebP decode; text and an empty file do not; a picture wider than the limit
    /// comes out scaled to it.
    #[test]
    fn encoded_pictures_decode_and_are_bounded() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(3, 2, image::Rgba([255, 0, 0, 255])).write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        assert_eq!(Picture::from_encoded(&png).unwrap().size(), (3, 2));
        let mut jpeg = Vec::new();
        image::RgbImage::from_pixel(4, 4, image::Rgb([0, 255, 0])).write_to(&mut Cursor::new(&mut jpeg), image::ImageFormat::Jpeg).unwrap();
        assert_eq!(Picture::from_encoded(&jpeg).unwrap().size(), (4, 4));
        let mut gif = Vec::new();
        image::RgbaImage::from_pixel(2, 3, image::Rgba([0, 0, 255, 255])).write_to(&mut Cursor::new(&mut gif), image::ImageFormat::Gif).unwrap();
        assert_eq!(Picture::from_encoded(&gif).unwrap().size(), (2, 3));
        let mut bmp = Vec::new();
        image::RgbaImage::from_pixel(5, 1, image::Rgba([0, 0, 0, 255])).write_to(&mut Cursor::new(&mut bmp), image::ImageFormat::Bmp).unwrap();
        assert_eq!(Picture::from_encoded(&bmp).unwrap().size(), (5, 1));
        let mut webp = Vec::new();
        image::RgbaImage::from_pixel(6, 2, image::Rgba([9, 9, 9, 255])).write_to(&mut Cursor::new(&mut webp), image::ImageFormat::WebP).unwrap();
        assert_eq!(Picture::from_encoded(&webp).unwrap().size(), (6, 2));
        assert!(Picture::from_encoded(b"not a picture").is_none());
        // A kind GPUI's decoders know but a plug-in may not send.
        let mut tiff = Vec::new();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([1, 2, 3, 255])).write_to(&mut Cursor::new(&mut tiff), image::ImageFormat::Tiff).unwrap();
        assert!(image::load_from_memory(&tiff).is_ok(), "the decoder itself reads it");
        assert!(Picture::from_encoded(&tiff).is_none());
        assert!(Picture::from_encoded(b"").is_none());
        let mut wide = Vec::new();
        image::RgbaImage::from_pixel(MAX_SIDE * 2, 10, image::Rgba([1, 2, 3, 255])).write_to(&mut Cursor::new(&mut wide), image::ImageFormat::Png).unwrap();
        assert_eq!(Picture::from_encoded(&wide).unwrap().size(), (MAX_SIDE, 5));
    }
}
