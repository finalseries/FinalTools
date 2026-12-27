//! Walks a file from its first to its last marker before it is decoded.
//! Decoders accept files that stop early and fill in the rest, so a missing
//! end is found here (SC-EDGE-904). Bytes after the end are allowed.
use super::{u16_at, Error, Orientation};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    pub width: u32,
    pub height: u32,
    /// SC-REQ-915. More than 8 bits per channel.
    pub deep: bool,
    pub orientation: Orientation,
}

struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], Error> {
        let (taken, rest) = self.rest.split_at_checked(len).ok_or(Error::Damaged)?;
        self.rest = rest;
        Ok(taken)
    }

    fn byte(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32, Error> {
        let field = self.take(4)?.first_chunk().ok_or(Error::Damaged)?;
        Ok(u32::from_be_bytes(*field))
    }

    fn u16(&mut self) -> Result<u16, Error> {
        let field = self.take(2)?.first_chunk().ok_or(Error::Damaged)?;
        Ok(u16::from_be_bytes(*field))
    }
}

/// The value of a second Exif block is not known to describe the picture, so
/// two of them leave it as it is.
#[derive(Default)]
struct Exif {
    seen: bool,
    orientation: Orientation,
}

impl Exif {
    fn add(&mut self, tiff: &[u8]) {
        self.orientation = if self.seen {
            Orientation::default()
        } else {
            Orientation::read(tiff)
        };
        self.seen = true;
    }
}

/// <https://www.w3.org/TR/png-3/>. The decoder checks the pixel data.
pub fn png(file: &[u8]) -> Result<Facts, Error> {
    let mut file = Reader { rest: file };
    file.take(8)?;
    let mut header = None;
    let mut exif = Exif::default();
    let mut data = false;
    loop {
        let len = file.u32()? as usize;
        let chunk = file.rest;
        let kind = file.take(4)?;
        let body = file.take(len)?;
        let stored = file.u32()?;
        // Not for the pixel data, which the decoder checks.
        let intact = || stored == crc(&chunk[..4 + len]);
        match (kind, header) {
            (b"IHDR", None) if intact() => header = Some(png_header(body)?),
            (b"IHDR", _) | (_, None) => return Err(Error::Damaged),
            (b"IDAT", _) => data = true,
            (b"eXIf", _) if intact() => exif.add(body),
            (b"IEND", Some((width, height, deep))) => {
                if !intact() || !body.is_empty() || !data {
                    return Err(Error::Damaged);
                }
                return Ok(Facts {
                    width,
                    height,
                    deep,
                    orientation: exif.orientation,
                });
            }
            _ => {}
        }
    }
}

fn png_header(body: &[u8]) -> Result<(u32, u32, bool), Error> {
    let mut fields = Reader { rest: body };
    let (width, height) = (fields.u32()?, fields.u32()?);
    let depth = fields.byte()?;
    if body.len() != 13 || width == 0 || height == 0 {
        return Err(Error::Damaged);
    }
    Ok((width, height, depth > 8))
}

fn crc(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut i = 0;
        while i < 256 {
            let mut value = i as u32;
            let mut bit = 0;
            while bit < 8 {
                value = (value >> 1) ^ (0xedb8_8320 * (value & 1));
                bit += 1;
            }
            table[i] = value;
            i += 1;
        }
        table
    };
    !bytes.iter().fold(!0, |crc, byte| {
        (crc >> 8) ^ TABLE[usize::from(crc as u8 ^ byte)]
    })
}

/// <https://www.w3.org/Graphics/JPEG/itu-t81.pdf>, annex B.
pub fn jpeg(file: &[u8]) -> Result<Facts, Error> {
    let mut file = Reader { rest: file };
    if file.take(2)? != b"\xff\xd8" {
        return Err(Error::Damaged);
    }
    let mut frame = None;
    let mut exif = Exif::default();
    let mut scanned = false;
    loop {
        if file.byte()? != 0xff {
            return Err(Error::Damaged);
        }
        // Any number of fill bytes may precede a marker.
        let marker = loop {
            match file.byte()? {
                0xff => {}
                marker => break marker,
            }
        };
        match (marker, frame) {
            (0xd9, Some((width, height))) if scanned => {
                return Ok(Facts {
                    width,
                    height,
                    deep: false,
                    orientation: exif.orientation,
                })
            }
            // A second start, a stray restart or an early end.
            (0x00..=0x01 | 0xd0..=0xd9, _) => return Err(Error::Damaged),
            _ => {}
        }
        let len = usize::from(file.u16()?);
        let body = file.take(len.checked_sub(2).ok_or(Error::Damaged)?)?;
        match marker {
            // Baseline, extended and progressive, all with Huffman coding.
            0xc0..=0xc2 if frame.is_none() => frame = Some(jpeg_frame(body)?),
            0xc0..=0xc2 => return Err(Error::Damaged),
            // Not DHT and DAC, which are tables.
            0xc3 | 0xc5..=0xcb | 0xcd..=0xcf => return Err(Error::Unsupported),
            0xe1 => {
                if let Some(tiff) = body.strip_prefix(b"Exif\0\0") {
                    exif.add(tiff);
                }
            }
            0xda => {
                if frame.is_none() {
                    return Err(Error::Damaged);
                }
                scanned = true;
                skip_scan(&mut file)?;
            }
            _ => {}
        }
    }
}

fn jpeg_frame(body: &[u8]) -> Result<(u32, u32), Error> {
    let mut fields = Reader { rest: body };
    let depth = fields.byte()?;
    let (height, width) = (fields.u16()?, fields.u16()?);
    let components = fields.byte()?;
    if width == 0 || fields.rest.len() != usize::from(components) * 3 {
        return Err(Error::Damaged);
    }
    // A height of 0 is given after the first scan instead.
    if depth != 8 || height == 0 || !matches!(components, 1 | 3 | 4) {
        return Err(Error::Unsupported);
    }
    Ok((width.into(), height.into()))
}

/// Stops before the marker that ends the coded data.
fn skip_scan(file: &mut Reader) -> Result<(), Error> {
    loop {
        let at = file.rest.iter().position(|&byte| byte == 0xff);
        file.take(at.ok_or(Error::Damaged)?)?;
        match file.rest.get(1).ok_or(Error::Damaged)? {
            // A coded 0xff, or a restart.
            0x00 | 0xd0..=0xd7 => file.take(2)?,
            0xff => file.take(1)?,
            _ => return Ok(()),
        };
    }
}

/// <https://www.w3.org/Graphics/GIF/spec-gif89a.txt>. The size is that of the
/// logical screen, which the first frame need not fill.
pub fn gif(file: &[u8]) -> Result<Facts, Error> {
    let mut file = Reader { rest: file };
    file.take(6)?;
    let screen = file.take(7)?;
    let side = |at| u16_at(screen, at).unwrap_or(0).into();
    let (width, height) = (side(0), side(2));
    if width == 0 || height == 0 {
        return Err(Error::Damaged);
    }
    skip_colours(&mut file, screen[4])?;
    let mut frames = false;
    loop {
        match file.byte()? {
            0x21 => {
                file.byte()?;
                skip_blocks(&mut file)?;
            }
            0x2c => {
                let frame = file.take(9)?;
                skip_colours(&mut file, frame[8])?;
                file.byte()?;
                skip_blocks(&mut file)?;
                frames = true;
            }
            0x3b if frames => {
                return Ok(Facts {
                    width,
                    height,
                    deep: false,
                    orientation: Orientation::default(),
                })
            }
            _ => return Err(Error::Damaged),
        }
    }
}

fn skip_colours(file: &mut Reader, flags: u8) -> Result<(), Error> {
    if flags & 0x80 != 0 {
        file.take(3 << ((flags & 7) + 1))?;
    }
    Ok(())
}

fn skip_blocks(file: &mut Reader) -> Result<(), Error> {
    loop {
        match file.byte()? {
            0 => return Ok(()),
            len => file.take(len.into())?,
        };
    }
}
