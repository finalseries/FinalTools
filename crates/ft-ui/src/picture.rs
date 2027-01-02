//! Pictures from pixels the host already holds (an entry's icon, the brand logo), and from encoded bytes a plug-in
//! sent or a dropped file holds (08-plugins).

use std::cell::RefCell;
use std::io::Cursor;
use std::sync::{Arc, Weak};

use ft_plugin_core::moving::Frames;
use gpui::{Hsla, RenderImage, Rgba};
use image::{DynamicImage, Frame, ImageFormat, ImageReader, Limits, RgbaImage};

/// The most pixels a decoded picture keeps on either side: a larger one is scaled down to fit, so a plug-in's
/// picture or a dropped photograph costs at most this square of pixels whatever its file says.
pub const MAX_SIDE: u32 = 1_024;
/// The widest or tallest picture the decoder opens at all; the memory a decode may take is bounded with it.
const DECODE_SIDE: u32 = 16_384;
const DECODE_BYTES: u64 = 512 * 1024 * 1024;
/// The widest or tallest picture a plug-in sends (or an installed plug-in's icon) that is decoded at all, and the
/// most its decode may take: a few compressed kilobytes can say a picture of hundreds of megabytes, so a plug-in's
/// pictures get these tighter bounds; a dropped photograph keeps the wider ones above.
pub const SENT_SIDE: u32 = 4_096;
pub const SENT_BYTES: u64 = 64 * 1024 * 1024;
/// The most pixels a screenshot of the store keeps on either side.
pub const SHOT_SIDE: u32 = 1_920;
/// The same of one that is shown small, of which there may be many at once.
pub const SMALL_SIDE: u32 = 768;
/// How many pictures are kept at the size they were last drawn at ([`Picture::drawn_at`]).
const MAX_DRAWN: usize = 64;

thread_local! {
    static DRAWN: RefCell<Vec<Drawn>> = const { RefCell::new(Vec::new()) };
}

/// A picture made smaller, by the picture it was made of and the width it was made for.
struct Drawn {
    of: Weak<RenderImage>,
    width: u32,
    /// All of it in this colour.
    ink: Option<[u8; 3]>,
    made: Picture,
}

/// The five kinds a plug-in may send, named here: GPUI switches on more of the decoder's formats (TIFF and others),
/// which a plug-in's bytes must not reach.
pub(crate) fn reader(bytes: &[u8]) -> Option<ImageReader<Cursor<&[u8]>>> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    matches!(reader.format(), Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Gif | ImageFormat::Bmp)).then_some(reader)
}

/// A square or rectangular picture GPUI can draw. Cheap to clone.
#[derive(Clone)]
pub struct Picture(pub(crate) Arc<RenderImage>);

impl PartialEq for Picture {
    fn eq(&self, other: &Picture) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Picture {}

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

    /// From an encoded image (PNG, JPEG, GIF, BMP or WebP, told apart by its bytes, not by a name), as a dropped
    /// file holds it. The first frame of an animation. Scaled down to [`MAX_SIDE`] when larger. `None` for bytes
    /// that are no picture of those kinds, or one the decoder's limits refuse.
    pub fn from_encoded(bytes: &[u8]) -> Option<Picture> {
        Picture::decode(bytes, DECODE_SIDE, DECODE_BYTES, MAX_SIDE)
    }

    /// From an encoded image a plug-in sent, or an installed plug-in's icon: as [`Picture::from_encoded`], within
    /// [`SENT_SIDE`] and [`SENT_BYTES`].
    pub fn from_sent(bytes: &[u8]) -> Option<Picture> {
        Picture::decode(bytes, SENT_SIDE, SENT_BYTES, MAX_SIDE)
    }

    /// A screenshot of the store, which is also looked at nearly as large as the window: as [`Picture::from_sent`], kept
    /// at up to [`SHOT_SIDE`].
    pub fn from_shot(bytes: &[u8]) -> Option<Picture> {
        Picture::decode(bytes, SENT_SIDE, SENT_BYTES, SHOT_SIDE)
    }

    /// The same screenshot for where it is shown small: kept at up to [`SMALL_SIDE`].
    pub fn from_small_shot(bytes: &[u8]) -> Option<Picture> {
        Picture::decode(bytes, SENT_SIDE, SENT_BYTES, SMALL_SIDE)
    }

    /// One beside a text, as tall for its width as `shape`: what is below that is cut off, and it is kept at up to
    /// [`SMALL_SIDE`].
    pub fn from_top(bytes: &[u8], shape: (u32, u32)) -> Option<Picture> {
        Picture::cut(bytes, SENT_SIDE, SENT_BYTES, SMALL_SIDE, Some(shape))
    }

    /// The width and height an encoded image's header says, read without decoding it: what decoding it would hold is
    /// width × height × 4 bytes. `None` for bytes that are no picture of the kinds a plug-in may send.
    pub fn sent_size(bytes: &[u8]) -> Option<(u32, u32)> {
        reader(bytes)?.into_dimensions().ok()
    }

    /// A picture of a plug-in's own that moves: its frames, side by side in `bytes`. `None` where it cannot be cut so or is over
    /// the limits ([`Frames::cut`]), which is seen before anything is decoded.
    pub fn moving(bytes: &[u8], frames: Frames) -> Option<Picture> {
        let (width, height) = frames.cut(Picture::sent_size(bytes)?)?;
        let mut reader = reader(bytes)?;
        let mut limits = Limits::default();
        limits.max_alloc = Some(SENT_BYTES);
        reader.limits(limits);
        let mut all = reader.decode().ok()?.into_rgba8();
        for p in (*all).as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        let cut = |k| Frame::new(image::imageops::crop_imm(&all, k * width, 0, width, height).to_image());
        Some(Picture(Arc::new(RenderImage::new((0..u32::from(frames.count)).map(cut).collect::<Vec<_>>()))))
    }

    fn decode(bytes: &[u8], side: u32, alloc: u64, keep: u32) -> Option<Picture> {
        Picture::cut(bytes, side, alloc, keep, None)
    }

    fn cut(bytes: &[u8], side: u32, alloc: u64, keep: u32, shape: Option<(u32, u32)>) -> Option<Picture> {
        let mut reader = reader(bytes)?;
        let mut limits = Limits::default();
        limits.max_image_width = Some(side);
        limits.max_image_height = Some(side);
        limits.max_alloc = Some(alloc);
        reader.limits(limits);
        let mut decoded = reader.decode().ok()?;
        if let Some((wide, high)) = shape {
            let most = (u64::from(decoded.width()) * u64::from(high) / u64::from(wide.max(1))).max(1);
            if most < u64::from(decoded.height()) {
                decoded = decoded.crop_imm(0, 0, decoded.width(), most as u32);
            }
        }
        let fitted = if decoded.width() > keep || decoded.height() > keep { decoded.thumbnail(keep, keep) } else { decoded };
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

    /// The picture for a box `width` physical pixels wide: a much larger one is made smaller once, every pixel of it
    /// counted, since the graphics card looks at four of them for each it draws and an icon would come out jagged. Main
    /// thread only, as all drawing is.
    pub(crate) fn drawn_at(&self, width: u32) -> Picture {
        let (w, h) = self.size();
        if width == 0 || w < width * 3 / 2 {
            return self.clone();
        }
        self.kept(width, None, || self.shrunk(width, (h * width).div_ceil(w).max(1)))
    }

    /// The shape of the picture in one colour, for a box `width` physical pixels wide: a sign whose colour is the host's. Main
    /// thread only.
    pub(crate) fn in_colour(&self, width: u32, ink: Hsla) -> Picture {
        let ink = Rgba::from(ink);
        let bgr = [ink.b, ink.g, ink.r].map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        self.kept(width, Some(bgr), || {
            let small = self.drawn_at(width);
            let (w, h) = small.size();
            let mut pixels = small.0.as_bytes(0)?.to_vec();
            pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[..3].copy_from_slice(&bgr));
            Some(Picture(Arc::new(RenderImage::new(vec![Frame::new(RgbaImage::from_raw(w, h, pixels)?)]))))
        })
    }

    /// What was made of it for this width and colour, made now if it was not before.
    fn kept(&self, width: u32, ink: Option<[u8; 3]>, make: impl FnOnce() -> Option<Picture>) -> Picture {
        let found = DRAWN.with_borrow_mut(|drawn| {
            drawn.retain(|d| d.of.strong_count() > 0);
            drawn.iter().find(|d| (d.width, d.ink) == (width, ink) && std::ptr::eq(d.of.as_ptr(), Arc::as_ptr(&self.0))).map(|d| d.made.clone())
        });
        if let Some(made) = found {
            return made;
        }
        let Some(made) = make() else { return self.clone() };
        DRAWN.with_borrow_mut(|drawn| {
            if drawn.len() >= MAX_DRAWN {
                drawn.remove(0);
            }
            drawn.push(Drawn { of: Arc::downgrade(&self.0), width, ink, made: made.clone() });
        });
        made
    }

    /// The picture that fills a box of so many physical pixels, its middle alone where it has another shape: what the box
    /// would cut off goes with the corners, which are then not round. Made anew each time: who draws it keeps it.
    pub(crate) fn filling(&self, width: u32, height: u32) -> Picture {
        let (w, h) = self.size();
        if width == 0 || height == 0 || (u64::from(w) * u64::from(height) == u64::from(h) * u64::from(width) && w < width * 3 / 2) {
            return self.clone();
        }
        // As much of it as has the shape of the box, to a pixel of its own; what that is off goes as it gets the box's size.
        let wide = (u64::from(h) * u64::from(width)).div_ceil(u64::from(height)).clamp(1, u64::from(w)) as u32;
        let high = (u64::from(w) * u64::from(height)).div_ceil(u64::from(width)).clamp(1, u64::from(h)) as u32;
        let made = || {
            let all = RgbaImage::from_raw(w, h, self.0.as_bytes(0)?.to_vec())?;
            let middle = image::imageops::crop_imm(&all, (w - wide) / 2, (h - high) / 2, wide, high).to_image();
            Picture(Arc::new(RenderImage::new(vec![Frame::new(middle)]))).shrunk(width, height)
        };
        made().unwrap_or_else(|| self.clone())
    }

    /// The picture turned around its middle, in the same box: for one that is drawn turning.
    pub(crate) fn turned(&self, angle: f32) -> Option<Picture> {
        let (w, h) = self.size();
        let pixels = self.0.as_bytes(0)?.as_chunks::<4>().0;
        let (sin, cos) = angle.sin_cos();
        let (mx, my) = ((w as f32 - 1.0) / 2.0, (h as f32 - 1.0) / 2.0);
        // Its colour with the alpha in it, or nothing beside the picture.
        let at = |x: i64, y: i64| -> [f32; 4] {
            if x < 0 || y < 0 || x >= i64::from(w) || y >= i64::from(h) {
                return [0.0; 4];
            }
            let p = pixels[(y * i64::from(w) + x) as usize].map(f32::from);
            let a = p[3] / 255.0;
            [p[0] * a, p[1] * a, p[2] * a, p[3]]
        };
        let mut out = Vec::with_capacity(pixels.len() * 4);
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (x as f32 - mx, y as f32 - my);
                let (fx, fy) = (cos * dx + sin * dy + mx, cos * dy - sin * dx + my);
                let (x0, y0) = (fx.floor(), fy.floor());
                let (tx, ty) = (fx - x0, fy - y0);
                let (x0, y0) = (x0 as i64, y0 as i64);
                let four = [at(x0, y0), at(x0 + 1, y0), at(x0, y0 + 1), at(x0 + 1, y0 + 1)];
                let parts = [(1.0 - tx) * (1.0 - ty), tx * (1.0 - ty), (1.0 - tx) * ty, tx * ty];
                out.extend((0..4).map(|c| four.iter().zip(parts).map(|(p, part)| p[c] * part).sum::<f32>().round() as u8));
            }
        }
        Picture::from_premultiplied_bgra(w, h, &out)
    }

    pub(crate) fn shrunk(&self, width: u32, height: u32) -> Option<Picture> {
        let (w, h) = self.size();
        // What lies under no paint has a colour too, which must not run into its neighbours.
        let mut buffer = RgbaImage::from_raw(w, h, self.0.as_bytes(0)?.to_vec())?;
        for p in (*buffer).as_chunks_mut::<4>().0 {
            let a = u32::from(p[3]);
            for c in &mut p[..3] {
                *c = ((u32::from(*c) * a + 127) / 255) as u8;
            }
        }
        let made = image::imageops::resize(&buffer, width, height, image::imageops::FilterType::Triangle);
        Picture::from_premultiplied_bgra(width, height, &made)
    }

    /// The colour there is most of, as its hue and its saturation from 0 to 1, for what goes with the picture. `None` for one that
    /// is grey, black and white, as far as it can be seen.
    pub fn tint(&self) -> Option<(f32, f32)> {
        const HUES: usize = 12;
        let pixels = self.0.as_bytes(0)?.as_chunks::<4>().0;
        let step = (pixels.len() / 4_096).max(1);
        // How much colour there is of each hue, and its sum: a pale or a dark pixel counts for little.
        let mut of = [(0.0f32, [0.0f32; 3]); HUES];
        let mut seen = 0.0;
        for p in pixels.iter().step_by(step) {
            let [b, g, r, a] = p.map(|c| f32::from(c) / 255.0);
            seen += a;
            let (most, least) = (r.max(g).max(b), r.min(g).min(b));
            let much = (most - least) * a;
            let hue = gpui::Hsla::from(Rgba { r, g, b, a: 1.0 }).h;
            let (sum, colour) = &mut of[((hue * HUES as f32).round() as usize) % HUES];
            *sum += much;
            for (c, v) in colour.iter_mut().zip([r, g, b]) {
                *c += v * much;
            }
        }
        let (much, colour) = of.into_iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
        if much < seen * 0.03 || much <= 0.0 {
            return None;
        }
        let [r, g, b] = colour.map(|c| c / much);
        let c = gpui::Hsla::from(Rgba { r, g, b, a: 1.0 });
        Some((c.h, c.s))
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
    fn a_picture_is_made_smaller_once_for_the_box_it_is_drawn_in() {
        // Black and white pixels by turns, half of them see-through: all of them count.
        let pixels: Vec<u8> = (0..64 * 64u32).flat_map(|i| if (i + i / 64) % 2 == 0 { [255, 255, 255, 255] } else { [0, 0, 0, 0] }).collect();
        let large = Picture::from_premultiplied_bgra(64, 64, &pixels).unwrap();
        assert_eq!(large.drawn_at(60), large, "about as large as its box");
        let small = large.drawn_at(8);
        assert_eq!(small.size(), (8, 8));
        assert_eq!(large.drawn_at(8), small, "kept");
        assert_ne!(large.drawn_at(16), small);
        let middle = &small.0.as_bytes(0).unwrap()[(3 * 8 + 3) * 4..][..4];
        assert!(middle[..3].iter().all(|c| *c > 250), "the see-through ones darken nothing: {middle:?}");
        assert!((110..146).contains(&middle[3]), "{middle:?}");
    }

    #[test]
    fn a_moving_picture_is_cut_into_its_frames() {
        let row = RgbaImage::from_fn(6, 2, |x, _| image::Rgba([x as u8 / 2 * 100, 0, 7, 255]));
        let mut png = Cursor::new(Vec::new());
        row.write_to(&mut png, ImageFormat::Png).unwrap();
        let frames = |count| Frames { count, fps: 12 };
        let three = Picture::moving(png.get_ref(), frames(3)).unwrap();
        assert_eq!((three.0.frame_count(), three.size()), (3, (2, 2)));
        assert_eq!([0, 1, 2].map(|k| three.0.as_bytes(k).unwrap()[..4].to_vec()), [[7, 0, 0, 255], [7, 0, 100, 255], [7, 0, 200, 255]].map(Vec::from));
        assert_eq!((Picture::moving(png.get_ref(), frames(4)), Picture::moving(b"no picture", frames(3))), (None, None));
    }

    #[test]
    fn the_tint_is_the_colour_there_is_most_of() {
        let of = |parts: &[(usize, [u8; 4])]| {
            let pixels: Vec<u8> = parts.iter().flat_map(|(n, bgra)| bgra.repeat(*n)).collect();
            Picture::from_premultiplied_bgra((pixels.len() / 4) as u32, 1, &pixels).unwrap().tint()
        };
        let (orange, blue, grey, none) = ([0, 90, 230, 255], [220, 60, 20, 255], [128, 128, 128, 255], [0; 4]);
        let (h, s) = of(&[(60, orange), (20, blue), (400, grey)]).unwrap();
        assert!((0.04..0.1).contains(&h) && s > 0.8, "{h} {s}");
        assert!((0.55..0.7).contains(&of(&[(20, orange), (60, blue)]).unwrap().0));
        assert_eq!((of(&[(500, grey)]), of(&[(9, none)]), of(&[(1, orange), (99, grey)])), (None, None, None));
    }

    #[test]
    fn wrong_sizes_are_refused() {
        assert!(Picture::from_premultiplied_bgra(2, 2, &[0; 16]).is_some());
        assert!(Picture::from_premultiplied_bgra(2, 2, &[0; 15]).is_none());
        assert!(Picture::from_premultiplied_bgra(0, 2, &[]).is_none());
    }

    /// A PNG, a JPEG, a GIF, a BMP and a WebP decode; text and an empty file do not; a picture wider than the limit
    /// comes out scaled to it.
    /// A picture beside a text keeps its top: what is too much is cut off below, and a wide one is left as it is.
    #[test]
    fn a_tall_picture_is_cut_below() {
        let made = |wide, high| {
            let mut png = Vec::new();
            image::RgbaImage::from_fn(wide, high, |_, y| image::Rgba([y as u8, 0, 0, 255])).write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
            Picture::from_top(&png, (2, 1)).unwrap()
        };
        let cut = made(100, 120);
        let pixels = cut.0.as_bytes(0).unwrap();
        assert_eq!((cut.size(), pixels[2], pixels[pixels.len() - 2]), ((100, 50), 0, 49), "from the first line to the fiftieth");
        assert_eq!(made(100, 20).size(), (100, 20));
        assert_eq!(made(1_536, 2_000).size(), (SMALL_SIDE, SMALL_SIDE / 2));
    }

    /// One that fills a box has the shape of it, whichever way it has too much.
    #[test]
    fn a_picture_fills_a_box_of_another_shape() {
        let made = |w: u32, h: u32| Picture::from_premultiplied_bgra(w, h, &[255; 4].repeat((w * h) as usize)).unwrap();
        let tall = made(1_224, 900);
        assert_eq!(tall.filling(414, 300).size(), (414, 300));
        assert_eq!(tall.filling(1_224, 444).size(), (1_224, 444));
        assert_eq!(made(300, 100).filling(100, 100).size(), (100, 100));
        assert_eq!(made(900, 100).filling(50, 50).size(), (50, 50));
        assert_eq!(made(2, 2).filling(414, 300).size(), (414, 300), "a pixel of it is many of the box");
        let fits = made(50, 50);
        assert_eq!(fits.filling(50, 50), fits);
    }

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

    /// A plug-in's picture is sized by its header before it is decoded, and one past the tighter bounds is not
    /// decoded: a small PNG that says 5000 × 5000 pixels (100 MB decoded) is refused as sent, and opens as a dropped
    /// photograph.
    #[test]
    fn a_sent_picture_is_sized_first_and_bounded_tighter() {
        let mut big = Vec::new();
        image::GrayImage::new(5_000, 5_000).write_to(&mut Cursor::new(&mut big), image::ImageFormat::Png).unwrap();
        assert!(big.len() < 1 << 20, "a few compressed bytes: {}", big.len());
        assert_eq!(Picture::sent_size(&big), Some((5_000, 5_000)));
        assert!(Picture::from_sent(&big).is_none(), "past the side a plug-in's picture may have");
        assert_eq!(Picture::from_encoded(&big).unwrap().size(), (MAX_SIDE, MAX_SIDE));
        let mut fits = Vec::new();
        image::RgbaImage::new(2_000, 1_000).write_to(&mut Cursor::new(&mut fits), image::ImageFormat::Png).unwrap();
        assert_eq!(Picture::sent_size(&fits), Some((2_000, 1_000)));
        assert_eq!(Picture::from_sent(&fits).unwrap().size(), (MAX_SIDE, 512));
        assert_eq!(Picture::sent_size(b"not a picture"), None);
        let mut tiff = Vec::new();
        image::RgbaImage::new(2, 2).write_to(&mut Cursor::new(&mut tiff), image::ImageFormat::Tiff).unwrap();
        assert_eq!(Picture::sent_size(&tiff), None, "a kind a plug-in may not send");
    }
}
