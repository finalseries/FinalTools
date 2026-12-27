//! Pictures on their way into a note (REQ-1116, REQ-1117, REQ-1118, REQ-1121): a thread reads and checks them, one after
//! the other, and has the keeper write the copies. Decoding a large picture takes a second, in which neither the window
//! nor the saving of the notes may wait.

use std::fs::File;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};

use ft_clip_core::content::ImageBody;
use ft_clip_core::dib::{self, DibError};
use ft_notes_core::note::{Picture, Source};
use ft_win_common::util::guarded;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder as _};

use crate::keeper::Ask;
use crate::local::is_local;
use crate::picture::{self, Refused, FILE_LIMIT, PIXEL_LIMIT};

/// What became of the pictures of one request.
#[derive(Default)]
pub struct Taken {
    /// Their copies are on the disk. In the order they were given.
    pub pictures: Vec<Picture>,
    /// For the user to be told: the file, or `None` for one from the clipboard, and why.
    pub refused: Vec<(Option<PathBuf>, Refused)>,
}

/// A request: its number, and what is to be taken in.
pub(crate) type Request = (u64, Vec<Source>);

/// Answers every request, until there is none any more or `stop` is set.
pub(crate) fn run(asked: &Receiver<Request>, keeper: &Sender<Ask>, stop: &AtomicBool) {
    for (number, sources) in asked {
        let mut taken = Taken::default();
        for source in sources {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            const WHAT: &str = "a note's picture";
            let (file, read) = match source {
                Source::File(path) => {
                    let read = guarded(WHAT, || from_file(&path));
                    (Some(path), read)
                }
                Source::Pasted(bytes) => (None, guarded(WHAT, || pasted(bytes))),
                Source::Kept(picture) => {
                    taken.pictures.push(picture);
                    continue;
                }
            };
            let kept = read
                .unwrap_or(Err(Refused::Damaged))
                .and_then(|(picture, bytes)| keep(keeper, picture, bytes));
            match kept {
                Ok(picture) => taken.pictures.push(picture),
                Err(why) => taken.refused.push((file, why)),
            }
        }
        if keeper.send(Ask::Taken(number, taken)).is_err() {
            return;
        }
    }
}

fn keep(keeper: &Sender<Ask>, picture: Picture, bytes: Vec<u8>) -> Result<Picture, Refused> {
    let (answer, answered) = std::sync::mpsc::channel();
    let sent = keeper.send(Ask::Picture(picture, bytes, answer)).is_ok();
    match sent && answered.recv().unwrap_or(false) {
        true => Ok(picture),
        false => Err(Refused::NotKept),
    }
}

fn from_file(path: &Path) -> Result<(Picture, Vec<u8>), Refused> {
    if !is_local(path) {
        return Err(Refused::Network);
    }
    let bytes = read_file(path)?;
    Ok((picture::check(&bytes)?, bytes))
}

/// Never more than the limit, whatever the file is.
fn read_file(path: &Path) -> Result<Vec<u8>, Refused> {
    let file = File::open(path).map_err(|_| match path.is_dir() {
        true => Refused::Unsupported,
        false => Refused::NoAccess,
    })?;
    let about = file.metadata().map_err(|_| Refused::NoAccess)?;
    if !about.is_file() {
        return Err(Refused::Unsupported);
    }
    if about.len() > FILE_LIMIT as u64 {
        return Err(Refused::TooLarge);
    }
    let mut bytes = Vec::with_capacity(about.len() as usize);
    let read = file.take(FILE_LIMIT as u64 + 1).read_to_end(&mut bytes);
    read.map_err(|_| Refused::NoAccess)?;
    Ok(bytes)
}

/// The size of a `.bmp` file's header. A bitmap on the clipboard (`CF_DIB`) has none. GPUI puts one before it, and what that
/// says of where the pixels begin is worked out by GPUI and wrong for some bitmaps: they follow the colours at once. A real
/// `.bmp` file is never pasted as bytes: it is a [`Source::File`], and is read by what its header says.
const FILE_HEADER: usize = 14;

/// A picture from the clipboard is no file, so only its pixels are limited. One in a format of its own stays as it is. A
/// bitmap is read as the clipboard history reads it, and becomes a PNG.
fn pasted(bytes: Vec<u8>) -> Result<(Picture, Vec<u8>), Refused> {
    if bytes.starts_with(b"BM") {
        let bitmap = bytes.get(FILE_HEADER..).ok_or(Refused::Damaged)?;
        match dib::read(bitmap, PIXEL_LIMIT) {
            Ok(image) => return png(&image),
            Err(DibError::TooLarge) => return Err(Refused::TooLarge),
            Err(DibError::Truncated | DibError::Malformed | DibError::Empty) => {
                return Err(Refused::Damaged)
            }
            // Another decoder may know it.
            Err(DibError::Header(_) | DibError::Layout) => {}
        }
    }
    Ok((picture::check_pixels(&bytes)?, bytes))
}

fn png(image: &ImageBody) -> Result<(Picture, Vec<u8>), Refused> {
    let (width, height) = (image.width(), image.height());
    let mut pixels = image.pixels().to_vec();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let mut bytes = Vec::new();
    PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, FilterType::Adaptive)
        .write_image(&pixels, width, height, ExtendedColorType::Rgba8)
        .map_err(|_| Refused::Damaged)?;
    let picture =
        picture::of_png(&bytes, width, height).map_err(|_: io::Error| Refused::Damaged)?;
    Ok((picture, bytes))
}
