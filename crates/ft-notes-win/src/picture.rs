//! Whether a file is a picture that a note can hold (REQ-1117, REQ-1121), and what is seen of it. The content decides, never the
//! name.

use std::io::{self, Cursor};

use ft_notes_core::note::{Digest, Format, Picture};
use ft_win_common::util::guarded;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder as _, ImageFormat, ImageReader, Limits, RgbaImage};

use crate::sys;

/// REQ-1121: the largest file.
pub const FILE_LIMIT: usize = 20 * 1024 * 1024;
/// REQ-1121: the largest width × height × 4 (REQ-240 of 02).
pub const PIXEL_LIMIT: u64 = 64 * 1024 * 1024;

/// What a decoder may use: a pixel can have 16 bytes, and there is the decoder's own work.
const MEMORY: u64 = PIXEL_LIMIT * 5;

/// Why a picture is not put in a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// None of the five formats, or a kind of them that cannot be read.
    Unsupported,
    Damaged,
    TooLarge,
    /// The file is not there, or Windows does not let it be read.
    NoAccess,
    /// The file is on another computer (SAFE-1104).
    Network,
    /// The program could not write its own copy.
    NotKept,
}

/// Decodes the whole picture, so that a note never gets one that cannot be shown. That can take a second: not for the
/// window's thread, nor for the keeper's.
///
/// Many bytes of a file are only looked at here, and whatever they are, the program goes on (SAFE-1106).
pub fn check(bytes: &[u8]) -> Result<Picture, Refused> {
    if bytes.len() > FILE_LIMIT {
        return Err(Refused::TooLarge);
    }
    check_pixels(bytes)
}

/// The same for what is no file: only the pixels are limited.
pub(crate) fn check_pixels(bytes: &[u8]) -> Result<Picture, Refused> {
    let decoded = decode(bytes)?;
    let (width, height) = decoded.size();
    Ok(Picture {
        sha256: Digest(sys::sha256(bytes).map_err(|_| Refused::Damaged)?),
        format: decoded.format,
        width,
        height,
    })
}

/// A PNG that has just been made.
pub(crate) fn of_png(bytes: &[u8], width: u32, height: u32) -> io::Result<Picture> {
    Ok(Picture {
        sha256: Digest(sys::sha256(bytes)?),
        format: Format::Png,
        width,
        height,
    })
}

/// What is shown of a picture: the first image of an animation, turned as its camera says. `None` when it is not as large as
/// the note says.
pub(crate) fn pixels(bytes: &[u8], picture: &Picture) -> Option<RgbaImage> {
    let decoded = decode(bytes).ok()?;
    if decoded.size() != (picture.width, picture.height) {
        return None;
    }
    guarded("a note's picture", move || {
        let mut image = decoded.image;
        image.apply_orientation(decoded.orientation);
        image.into_rgba8()
    })
}

struct Decoded {
    format: Format,
    image: DynamicImage,
    orientation: Orientation,
}

impl Decoded {
    /// As it is shown: a photo taken on its side has its sides exchanged.
    fn size(&self) -> (u32, u32) {
        let (width, height) = (self.image.width(), self.image.height());
        match turned(self.orientation) {
            true => (height, width),
            false => (width, height),
        }
    }
}

fn decode(bytes: &[u8]) -> Result<Decoded, Refused> {
    guarded("a note's picture", || decode_any(bytes)).unwrap_or(Err(Refused::Damaged))
}

fn decode_any(bytes: &[u8]) -> Result<Decoded, Refused> {
    let guessed = image::guess_format(bytes).map_err(|_| Refused::Unsupported)?;
    let format = match guessed {
        ImageFormat::Png => Format::Png,
        ImageFormat::Jpeg => Format::Jpeg,
        ImageFormat::WebP => Format::Webp,
        ImageFormat::Gif => Format::Gif,
        ImageFormat::Bmp => Format::Bmp,
        _ => return Err(Refused::Unsupported),
    };
    let mut reader = ImageReader::with_format(Cursor::new(bytes), guessed);
    let mut limits = Limits::no_limits();
    limits.max_alloc = Some(MEMORY);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(refused)?;
    let (width, height) = decoder.dimensions();
    if width == 0 || height == 0 {
        return Err(Refused::Damaged);
    }
    if u64::from(width) * u64::from(height) * 4 > PIXEL_LIMIT {
        return Err(Refused::TooLarge);
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    Ok(Decoded {
        format,
        image: DynamicImage::from_decoder(decoder).map_err(refused)?,
        orientation,
    })
}

/// Whether a photo is shown on its side, so that its width is the height it was stored with.
fn turned(orientation: Orientation) -> bool {
    matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    )
}

fn refused(error: image::ImageError) -> Refused {
    match error {
        image::ImageError::Unsupported(_) => Refused::Unsupported,
        image::ImageError::Limits(_) => Refused::TooLarge,
        _ => Refused::Damaged,
    }
}
