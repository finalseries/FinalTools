//! A whole picture file to pixels. The file comes from anywhere: it is walked
//! to its end first, because decoders fill in what a truncated file lacks
//! (SC-EDGE-904). No colour profile is applied (SC-REQ-916).
use ft_shot_core::source::{
    dib, eight_bits, scan, sniff, Error, Kind, Orientation, Pixels, MAX_SIDE,
};
use image::{
    codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder},
    ColorType, ImageDecoder, ImageError, Limits,
};
use std::io::Cursor;
use zune_jpeg::{
    errors::DecodeErrors,
    zune_core::{colorspace::ColorSpace, options::DecoderOptions},
    JpegDecoder,
};

/// What a decoder may allocate for itself, besides the picture.
const WORKSPACE: u64 = 64 << 20;

pub fn decode(file: &[u8]) -> Result<Pixels, Error> {
    let kind = sniff(file).ok_or(Error::Unsupported)?;
    let facts = match kind {
        Kind::Bmp => return dib::from_file(file),
        Kind::Png => scan::png(file)?,
        Kind::Jpeg => scan::jpeg(file)?,
        Kind::Gif => scan::gif(file)?,
    };
    // Room for the result comes first. A small file can declare a huge one.
    let size = (facts.width, facts.height);
    let len = u64::from(facts.width) * u64::from(facts.height) * 4;
    if facts.width.max(facts.height) > MAX_SIDE {
        return Err(Error::OutOfMemory);
    }
    let mut bgra = zeroed(len)?;
    match kind {
        Kind::Jpeg => jpeg(file, size, &mut bgra)?,
        Kind::Gif => gif(file, size, &mut bgra)?,
        _ => png(file, size, &mut bgra)?,
    }
    let (pixels, _) = bgra.as_chunks_mut::<4>();
    for pixel in pixels {
        pixel.swap(0, 2);
    }
    Pixels::new(facts.width, facts.height, bgra, facts.deep)?.upright(facts.orientation)
}

fn room(len: u64) -> Result<Vec<u8>, Error> {
    let len = usize::try_from(len).map_err(|_| Error::OutOfMemory)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(len)?;
    Ok(bytes)
}

fn zeroed(len: u64) -> Result<Vec<u8>, Error> {
    let mut bytes = room(len)?;
    bytes.resize(len as usize, 0);
    Ok(bytes)
}

fn limits(max: u64) -> Limits {
    let mut limits = Limits::no_limits();
    limits.max_alloc = Some(max);
    limits
}

fn failure(error: ImageError) -> Error {
    match error {
        ImageError::Limits(_) => Error::OutOfMemory,
        ImageError::Unsupported(_) => Error::Unsupported,
        _ => Error::Damaged,
    }
}

/// Of an animation, the default image (09, "不做的事").
fn png(file: &[u8], size: (u32, u32), rgba: &mut [u8]) -> Result<(), Error> {
    let decoder = PngDecoder::with_limits(Cursor::new(file), limits(WORKSPACE + rgba.len() as u64))
        .map_err(failure)?;
    if decoder.dimensions() != size {
        return Err(Error::Damaged);
    }
    let colour = decoder.color_type();
    if colour == ColorType::Rgba8 {
        return decoder.read_image(rgba).map_err(failure);
    }
    let mut raw = zeroed(decoder.total_bytes())?;
    decoder.read_image(&mut raw).map_err(failure)?;
    expand(&raw, colour, rgba);
    Ok(())
}

fn expand(raw: &[u8], colour: ColorType, rgba: &mut [u8]) {
    let channels = usize::from(colour.channel_count());
    let stride = usize::from(colour.bytes_per_pixel());
    let deep = stride == channels * 2;
    let stored = raw.chunks_exact(stride);
    for (to, from) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(stored) {
        let c = |at: usize| match deep {
            true => eight_bits(u16::from_ne_bytes([from[at * 2], from[at * 2 + 1]])),
            false => from[at],
        };
        *to = match channels {
            1 => [c(0), c(0), c(0), 255],
            2 => [c(0), c(0), c(0), c(1)],
            3 => [c(0), c(1), c(2), 255],
            _ => [c(0), c(1), c(2), c(3)],
        };
    }
}

/// The first frame. The rest of the logical screen stays transparent.
fn gif(file: &[u8], size: (u32, u32), rgba: &mut [u8]) -> Result<(), Error> {
    let mut decoder = GifDecoder::new(Cursor::new(file)).map_err(failure)?;
    if decoder.dimensions() != size {
        return Err(Error::Damaged);
    }
    // A frame that does not span the screen gets a buffer of its own. The
    // decoder cannot report that there is no room for it, so ask first.
    let frame = (rgba.len() as u64).max(WORKSPACE);
    drop(room(frame)?);
    decoder.set_limits(limits(frame)).map_err(failure)?;
    decoder.read_image(rgba).map_err(failure)
}

/// Strict: whatever the decoder finds wrong with the file is damage. It turns
/// every colour model into RGB, but not into RGBA.
fn jpeg(file: &[u8], size: (u32, u32), rgba: &mut [u8]) -> Result<(), Error> {
    let side = usize::from(u16::MAX);
    let options = DecoderOptions::default()
        .set_strict_mode(true)
        .set_max_width(side)
        .set_max_height(side)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let failure = |error| match error {
        DecodeErrors::Unsupported(_) => Error::Unsupported,
        _ => Error::Damaged,
    };
    let mut decoder = JpegDecoder::new_with_options(Cursor::new(file), options);
    decoder.decode_headers().map_err(failure)?;
    let decoded = decoder.output_dimensions();
    let mut rgb = zeroed(rgba.len() as u64 / 4 * 3)?;
    if decoded != Some((size.0 as usize, size.1 as usize))
        || decoder.output_buffer_size() != Some(rgb.len())
    {
        return Err(Error::Damaged);
    }
    decoder.decode_into(&mut rgb).map_err(failure)?;
    expand(&rgb, ColorType::Rgb8, rgba);
    Ok(())
}

/// Not among the pictures a person can choose to pin (SC-REQ-907), so `sniff`
/// does not know it. None for any other file.
/// https://developers.google.com/speed/webp/docs/riff_container
pub fn webp_size(file: &[u8]) -> Option<(u32, u32)> {
    let decoder = is_webp(file).then(|| WebPDecoder::new(Cursor::new(file)).ok())??;
    Some(decoder.dimensions())
}

/// Whether a file that begins like this is one.
pub fn is_webp(head: &[u8]) -> bool {
    head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP")
}

/// Of an animation, the first frame.
pub fn webp(file: &[u8]) -> Result<Pixels, Error> {
    let size = file.get(4..).and_then(|f| f.first_chunk());
    let size = u32::from_le_bytes(*size.ok_or(Error::Damaged)?) as usize;
    if file.len() - 8 < size {
        return Err(Error::Damaged);
    }
    let mut decoder = WebPDecoder::new(Cursor::new(file)).map_err(failure)?;
    let (width, height) = decoder.dimensions();
    let exif = decoder
        .exif_metadata()
        .map_err(failure)?
        .unwrap_or_default();
    let exif = exif.strip_prefix(b"Exif\0\0").unwrap_or(&exif);
    let colour = decoder.color_type();
    let mut raw = zeroed(decoder.total_bytes())?;
    decoder.read_image(&mut raw).map_err(failure)?;
    let mut bgra = raw;
    if colour != ColorType::Rgba8 {
        let mut rgba = zeroed(u64::from(width) * u64::from(height) * 4)?;
        expand(&bgra, colour, &mut rgba);
        bgra = rgba;
    }
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Pixels::new(width, height, bgra, false)?.upright(Orientation::read(exif))
}

#[cfg(test)]
mod tests;
