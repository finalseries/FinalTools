use super::{Error, Image, SaveError};
use ft_shot_core::settings::Format;
use image::{
    codecs::{jpeg::JpegEncoder, png::PngEncoder},
    ExtendedColorType, ImageEncoder, ImageError,
};
use std::io::{self, Write};

// A codec may wrap or discard the underlying I/O error. Capture its
// category at the sink so ENOSPC does not become a generic codec failure.
struct Sink<W> {
    writer: W,
    failure: Option<Error>,
}

impl<W: Write> Sink<W> {
    fn record<T>(&mut self, result: io::Result<T>) -> io::Result<T> {
        if let Err(e) = &result {
            if e.kind() != io::ErrorKind::Interrupted && self.failure.is_none() {
                self.failure = Some(super::failure(e, SaveError::Write));
            }
        }
        result
    }
}

impl<W: Write> Write for Sink<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let result = self.writer.write(buf);
        self.record(result)
    }
    fn flush(&mut self) -> io::Result<()> {
        let result = self.writer.flush();
        self.record(result)
    }
}

pub(super) struct Pixels {
    width: u32,
    height: u32,
    format: Format,
    quality: u8,
    data: Vec<u8>,
}

impl Pixels {
    pub(super) fn write(&self, writer: impl Write) -> Result<(), Error> {
        let mut sink = Sink {
            writer,
            failure: None,
        };
        let result = match self.format {
            Format::Png => PngEncoder::new(&mut sink).write_image(
                &self.data,
                self.width,
                self.height,
                ExtendedColorType::Rgba8,
            ),
            Format::Jpeg => JpegEncoder::new_with_quality(&mut sink, self.quality).write_image(
                &self.data,
                self.width,
                self.height,
                ExtendedColorType::Rgb8,
            ),
        };
        if let Some(error) = sink.failure {
            return Err(error);
        }
        result.map_err(|e| match e {
            ImageError::IoError(e) => super::write_error(e),
            _ => Error::Failed(SaveError::Write),
        })
    }
}

pub(super) fn prepare(image: &Image<'_>, format: Format, quality: u8) -> Result<Pixels, Error> {
    let invalid = Error::Failed(SaveError::Write);
    let count = (image.width as usize).checked_mul(image.height as usize);
    if image.width == 0
        || image.height == 0
        || count.and_then(|n| n.checked_mul(4)) != Some(image.bgra.len())
        || (format == Format::Jpeg && !(1..=100).contains(&quality))
    {
        return Err(invalid);
    }
    let mut data = Vec::new();
    let channels = if format == Format::Png { 4 } else { 3 };
    data.try_reserve_exact(image.bgra.len() / 4 * channels)
        .map_err(|_| Error::OutOfMemory)?;
    for &[b, g, r, a] in image.bgra.as_chunks::<4>().0 {
        match format {
            Format::Png => data.extend_from_slice(&[r, g, b, a]),
            Format::Jpeg => {
                // SC-REQ-913. Composite straight alpha over white, rounding
                // to the nearest channel value before JPEG compression.
                let white = |c: u8| {
                    let dark = u16::from(255 - c) * u16::from(a);
                    255 - ((dark + 127) / 255) as u8
                };
                data.extend_from_slice(&[white(r), white(g), white(b)]);
            }
        }
    }
    Ok(Pixels {
        width: image.width,
        height: image.height,
        format,
        quality,
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoder_preserves_disk_full_errors() {
        struct Full;
        impl Write for Full {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::from_raw_os_error(112))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let image = Image {
            width: 1,
            height: 1,
            bgra: &[0, 0, 0, 255],
        };
        for format in [Format::Png, Format::Jpeg] {
            let pixels = prepare(&image, format, 85).unwrap();
            assert_eq!(pixels.write(Full), Err(Error::Failed(SaveError::DiskFull)));
        }
    }

    #[test]
    fn rgba_keeps_hidden_rgb_and_jpeg_composites_over_white() {
        let image = Image {
            width: 3,
            height: 1,
            bgra: &[10, 20, 30, 0, 0, 127, 255, 128, 7, 8, 9, 255],
        };
        let png = prepare(&image, Format::Png, 85).unwrap();
        assert!(png.data == [30, 20, 10, 0, 255, 127, 0, 128, 9, 8, 7, 255]);
        for quality in [1, 85, 100] {
            let jpeg = prepare(&image, Format::Jpeg, quality).unwrap();
            assert!(jpeg.data == [255, 255, 255, 255, 191, 127, 9, 8, 7]);
            assert_eq!(jpeg.quality, quality);
        }
    }
}
