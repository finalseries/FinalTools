//! The program's own copy of a picture the person chose for 「我的图片」 (04's REQ-447): any of the kinds [`crate::picture`]
//! reads, upright, made as small as an 外观主题's picture may be, and written as one of the two kinds a theme has. Slow for a
//! large photo: it is made on a thread of its own.

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
use image::imageops::{self, FilterType};
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageError, Limits, RgbImage, RgbaImage};

use crate::picture::{reader, Picture};

/// The largest picture that is read, in pixels, and the most memory its pixels may take: 8 bytes each.
pub const MOST_PIXELS: u64 = 64_000_000;
const MOST_MEMORY: u64 = MOST_PIXELS * 8;
/// How good a JPEG is written, of a hundred.
const QUALITY: u8 = 90;

/// What becomes of the shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// All of the largest size there is, what is beyond it cut off as a window cuts it: at the bottom, and as much on the
    /// left as on the right.
    Filled,
    /// Nothing cut off.
    Whole,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Copied {
    pub bytes: Vec<u8>,
    /// `png` for one that can be seen through anywhere, else `jpg`.
    pub kind: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotCopied {
    /// It is no picture this program reads.
    Unreadable,
    /// It has more than [`MOST_PIXELS`].
    TooLarge,
}

/// The copy of the picture in `bytes`, no larger than `size` pixels and `most` bytes.
pub fn copy(bytes: &[u8], shape: Shape, size: (u32, u32), most: usize) -> Result<Copied, NotCopied> {
    // The decoder tells a picture that would take too much memory itself, before its size can be asked for.
    let refused = |e| if matches!(e, ImageError::Limits(_)) { NotCopied::TooLarge } else { NotCopied::Unreadable };
    let mut reader = reader(bytes).ok_or(NotCopied::Unreadable)?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MOST_MEMORY);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(refused)?;
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > MOST_PIXELS || decoder.total_bytes() > MOST_MEMORY {
        return Err(NotCopied::TooLarge);
    }
    // A camera writes a photo as its sensor lies, and beside it which side is up.
    let turned = decoder.orientation().ok();
    let mut whole = DynamicImage::from_decoder(decoder).map_err(refused)?;
    if let Some(turned) = turned {
        whole.apply_orientation(turned);
    }
    let mut small = Small::of(whole, shape, size).ok_or(NotCopied::Unreadable)?;
    loop {
        let copied = small.written().ok_or(NotCopied::Unreadable)?;
        if copied.bytes.len() <= most {
            return Ok(copied);
        }
        small = small.smaller().ok_or(NotCopied::TooLarge)?;
    }
}

/// The picture at the size it is kept at.
enum Small {
    Solid(RgbImage),
    /// Some of it can be seen through.
    Clear(RgbaImage),
}

impl Small {
    /// `None` for one with no pixels.
    fn of(whole: DynamicImage, shape: Shape, size: (u32, u32)) -> Option<Small> {
        let (w, h) = (whole.width(), whole.height());
        if w == 0 || h == 0 {
            return None;
        }
        let of = |to: u32, from: u32| f64::from(to) / f64::from(from);
        let to = |side: u32, scale: f64| ((f64::from(side) * scale).round() as u32).max(1);
        let scale = match shape {
            Shape::Filled => of(size.0, w).max(of(size.1, h)),
            Shape::Whole => of(size.0, w).min(of(size.1, h)),
        };
        let small = if whole.color().has_alpha() { Small::clear(whole.into_rgba8()) } else { Small::Solid(whole.into_rgb8()) };
        let small = if scale < 1.0 { small.resized(to(w, scale), to(h, scale))? } else { small };
        Some(small.cut(size))
    }

    /// One with nothing to see through is solid, whatever its file could hold.
    fn clear(pixels: RgbaImage) -> Small {
        if pixels.pixels().all(|p| p[3] == 255) {
            Small::Solid(DynamicImage::ImageRgba8(pixels).into_rgb8())
        } else {
            Small::Clear(pixels)
        }
    }

    fn size(&self) -> (u32, u32) {
        match self {
            Small::Solid(p) => p.dimensions(),
            Small::Clear(p) => p.dimensions(),
        }
    }

    fn resized(&self, w: u32, h: u32) -> Option<Small> {
        Some(match self {
            Small::Solid(p) => Small::Solid(imageops::resize(p, w, h, FilterType::Triangle)),
            // As a theme's: the colour of what cannot be seen stays out of its neighbours.
            Small::Clear(p) => {
                let made = Picture::from_straight(p.clone()).shrunk(w, h)?;
                Small::Clear(RgbaImage::from_raw(w, h, made.0.as_bytes(0)?.to_vec())?)
            }
        })
    }

    fn cut(self, size: (u32, u32)) -> Small {
        let (w, h) = self.size();
        let (kept, high) = (w.min(size.0), h.min(size.1));
        if (kept, high) == (w, h) {
            return self;
        }
        let left = (w - kept) / 2;
        match self {
            Small::Solid(p) => Small::Solid(imageops::crop_imm(&p, left, 0, kept, high).to_image()),
            Small::Clear(p) => Small::clear(imageops::crop_imm(&p, left, 0, kept, high).to_image()),
        }
    }

    /// For a file that came out too long. `None` when there is no less of it.
    fn smaller(&self) -> Option<Small> {
        let (w, h) = self.size();
        // Rounded down: each step has fewer pixels than the one before, so there is a last.
        (w > 1 || h > 1).then(|| self.resized((w * 4 / 5).max(1), (h * 4 / 5).max(1))).flatten()
    }

    fn written(&self) -> Option<Copied> {
        let mut bytes = Vec::new();
        let kind = match self {
            Small::Solid(p) => {
                JpegEncoder::new_with_quality(&mut bytes, QUALITY).encode_image(p).ok()?;
                "jpg"
            }
            Small::Clear(p) => {
                PngEncoder::new_with_quality(&mut bytes, CompressionType::Default, PngFilter::Adaptive).write_image(p, p.width(), p.height(), image::ExtendedColorType::Rgba8).ok()?;
                "png"
            }
        };
        Some(Copied { bytes, kind })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgb, Rgba};
    use std::io::Cursor;

    fn file(image: DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image.write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    fn read(copied: &Copied) -> DynamicImage {
        let format = if copied.kind == "png" { ImageFormat::Png } else { ImageFormat::Jpeg };
        image::load_from_memory_with_format(&copied.bytes, format).unwrap()
    }

    /// The sum at the end of a PNG's chunk.
    fn crc(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(!0u32, |sum, b| (0..8).fold(sum ^ u32::from(*b), |s, _| if s & 1 == 1 { s >> 1 ^ 0xEDB8_8320 } else { s >> 1 }))
    }

    /// Red on the left, green in the middle, blue on the right.
    fn stripes(w: u32, h: u32) -> DynamicImage {
        RgbImage::from_fn(w, h, |x, _| Rgb([[255, 0, 0], [0, 255, 0], [0, 0, 255]][(x * 3 / w) as usize])).into()
    }

    #[test]
    fn a_large_photo_becomes_a_theme_sized_one() {
        // Wider than the largest: its middle stays.
        let c = copy(&file(stripes(3000, 500), ImageFormat::Png), Shape::Filled, (100, 50), 1 << 20).unwrap();
        let p = read(&c).into_rgb8();
        assert_eq!((c.kind, p.dimensions()), ("jpg", (100, 50)));
        for x in [2, 50, 97] {
            assert!(p.get_pixel(x, 25)[1] > 200, "green at {x}");
        }
        // Higher than it: its top stays.
        let tall: DynamicImage = RgbImage::from_fn(200, 800, |_, y| if y < 200 { Rgb([255, 0, 0]) } else { Rgb([0, 0, 255]) }).into();
        let p = read(&copy(&file(tall, ImageFormat::Bmp), Shape::Filled, (100, 50), 1 << 20).unwrap()).into_rgb8();
        assert!(p.dimensions() == (100, 50) && p.get_pixel(50, 45)[0] > 200);
        // Whole: nothing is cut off. A small one is not made larger.
        let p = read(&copy(&file(stripes(3000, 500), ImageFormat::WebP), Shape::Whole, (300, 100), 1 << 20).unwrap()).into_rgb8();
        assert!(p.dimensions() == (300, 50) && p.get_pixel(5, 25)[0] > 200 && p.get_pixel(295, 25)[2] > 200);
        assert_eq!(read(&copy(&file(stripes(30, 20), ImageFormat::Gif), Shape::Filled, (100, 50), 1 << 20).unwrap()).into_rgb8().dimensions(), (30, 20));
    }

    /// The person around whom there is nothing stays so, and the colour hidden there does not come out at the edge.
    #[test]
    fn what_can_be_seen_through_stays_so() {
        let half: DynamicImage = RgbaImage::from_fn(400, 400, |x, _| if x < 201 { Rgba([0, 255, 0, 0]) } else { Rgba([255, 0, 0, 255]) }).into();
        let c = copy(&file(half, ImageFormat::Png), Shape::Whole, (100, 100), 1 << 20).unwrap();
        let p = read(&c).into_rgba8();
        assert_eq!((c.kind, p.dimensions(), p.get_pixel(10, 50)[3], p.get_pixel(90, 50).0), ("png", (100, 100), 0, [255, 0, 0, 255]));
        assert!(p.pixels().all(|p| p[3] == 0 || (p[0] > 250 && p[1] < 5)));
        // A file that could be seen through and is not, is a photo.
        let solid: DynamicImage = RgbaImage::from_pixel(10, 10, Rgba([9, 9, 9, 255])).into();
        assert_eq!(copy(&file(solid, ImageFormat::Png), Shape::Whole, (100, 100), 1 << 20).unwrap().kind, "jpg");
    }

    /// The bytes a theme's picture may have hold for the copy: it is made smaller until it does.
    #[test]
    fn a_copy_is_no_longer_than_it_may_be() {
        let mut seed = 1u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 24) as u8
        };
        let noisy: DynamicImage = RgbaImage::from_fn(200, 200, |_, _| Rgba([noise(), noise(), noise(), noise()])).into();
        let c = copy(&file(noisy, ImageFormat::Png), Shape::Whole, (200, 200), 20_000).unwrap();
        assert!(c.bytes.len() <= 20_000 && read(&c).width() > 20, "{}", c.bytes.len());
        assert_eq!(copy(&file(stripes(30, 20), ImageFormat::Png), Shape::Whole, (200, 200), 10), Err(NotCopied::TooLarge));
    }

    /// The mark a camera leaves: 6 is a quarter turn to the right.
    #[test]
    fn a_photo_stands_upright() {
        let jpeg = file(stripes(60, 30), ImageFormat::Jpeg);
        let mut exif = b"\xFF\xE1\x00\x22Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec();
        let mut turned = jpeg[..2].to_vec();
        turned.append(&mut exif);
        turned.extend_from_slice(&jpeg[2..]);
        let p = read(&copy(&turned, Shape::Whole, (100, 100), 1 << 20).unwrap()).into_rgb8();
        assert_eq!(p.dimensions(), (30, 60));
        assert!(p.get_pixel(15, 5)[0] > 200 && p.get_pixel(15, 55)[2] > 200, "the left is up");
    }

    #[test]
    fn what_is_no_picture_or_too_large_is_told_apart() {
        let of = |bytes: &[u8]| copy(bytes, Shape::Filled, (100, 50), 1 << 20);
        let png = file(stripes(30, 20), ImageFormat::Png);
        for bytes in [&b""[..], b"text", b"II*\0\x08\0\0\0", &png[..60]] {
            assert_eq!(of(bytes), Err(NotCopied::Unreadable));
        }
        // A header of 10 000 by 10 000 pixels, and nothing after it.
        let mut bmp = file(stripes(4, 4), ImageFormat::Bmp);
        bmp[18..22].copy_from_slice(&10_000u32.to_le_bytes());
        bmp[22..26].copy_from_slice(&10_000u32.to_le_bytes());
        assert_eq!(of(&bmp), Err(NotCopied::TooLarge));
        // The same said by a PNG, whose decoder looks at the memory itself: 12 000 by 12 000 and 14 000 by 14 000 pixels.
        for (side, kind) in [(12_000u32, DynamicImage::new_rgba8(4, 4)), (14_000, DynamicImage::new_rgb8(4, 4)), (65_000, DynamicImage::new_rgba16(4, 4))] {
            let mut png = file(kind, ImageFormat::Png);
            png[16..20].copy_from_slice(&side.to_be_bytes());
            png[20..24].copy_from_slice(&side.to_be_bytes());
            let sum = crc(&png[12..29]).to_be_bytes();
            png[29..33].copy_from_slice(&sum);
            assert_eq!(of(&png), Err(NotCopied::TooLarge), "{side}");
        }
    }
}
