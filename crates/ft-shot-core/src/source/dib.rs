//! Device-independent bitmaps, from the clipboard and from BMP files.
//!
//! Headers: <https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-bitmapinfoheader>,
//! <https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-bitmapv5header>.
//! Run lengths: <https://learn.microsoft.com/en-us/windows/win32/gdi/bitmap-compression>.
//! An embedded colour profile follows the rows and is ignored (SC-REQ-916).
use super::{pixels::room, u16_at, u32_at, Error, Pixels};

/// `BITMAPFILEHEADER`.
pub(super) const FILE_HEADER: usize = 14;

const CORE: usize = 12;
const INFO: usize = 40;
const OS2: usize = 64;
/// Sizes from here on have an alpha mask field.
const V3: usize = 56;
const V4: usize = 108;
const V5: usize = 124;

const RGB: u32 = 0;
const RLE8: u32 = 1;
const RLE4: u32 = 2;
const BITFIELDS: u32 = 3;
const ALPHA_BITFIELDS: u32 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alpha {
    /// `CF_DIB`: the fourth byte has no meaning.
    Ignored,
    /// `CF_DIBV5`. A picture that would be entirely invisible is opaque
    /// (SC-EDGE-901).
    AsDeclared,
}

pub(super) fn known_header(size: u32) -> bool {
    matches!(size, 12 | 40 | 52 | 56 | 64 | 108 | 124)
}

/// The contents of `CF_DIB` or `CF_DIBV5`.
pub fn from_clipboard(dib: &[u8], alpha: Alpha) -> Result<Pixels, Error> {
    let mut layout = Layout::parse(dib, None)?;
    if alpha == Alpha::Ignored {
        layout.alpha = None;
    }
    let declared = layout.alpha.is_some();
    let mut pixels = layout.decode(dib)?;
    if declared {
        pixels.show_if_invisible();
    }
    Ok(pixels)
}

/// A whole BMP file.
pub fn from_file(file: &[u8]) -> Result<Pixels, Error> {
    let rows = u32_at(file, 10).ok_or(Error::Damaged)? as usize;
    let rows = rows.checked_sub(FILE_HEADER).ok_or(Error::Damaged)?;
    let dib = &file[FILE_HEADER..];
    Layout::parse(dib, Some(rows))?.decode(dib)
}

/// False for anything unreadable.
pub fn declares_alpha(dib: &[u8]) -> bool {
    Layout::parse(dib, None).is_ok_and(|layout| layout.alpha.is_some())
}

/// One colour channel within a 16- or 32-bit pixel.
#[derive(Clone, Copy)]
struct Channel {
    shift: u32,
    bits: u32,
}

impl Channel {
    const NONE: Self = Self { shift: 0, bits: 0 };

    fn new(mask: u32, depth: u16) -> Result<Self, Error> {
        if mask == 0 {
            return Ok(Self::NONE);
        }
        let shift = mask.trailing_zeros();
        let bits = (mask >> shift).trailing_ones();
        let contiguous = mask.count_ones() == bits;
        if !contiguous || shift + bits > u32::from(depth) {
            return Err(Error::Damaged);
        }
        Ok(Self { shift, bits })
    }

    /// Scaled to 8 bits, to the nearest value.
    fn get(self, pixel: u32) -> u8 {
        let max = (1u64 << self.bits) - 1;
        let value = u64::from(pixel) >> self.shift & max;
        match self.bits {
            0 => 0,
            8 => value as u8,
            _ => ((value * 255 + max / 2) / max) as u8,
        }
    }
}

enum Coding {
    Rows { stride: usize },
    Runs,
}

struct Layout {
    width: u32,
    height: u32,
    top_down: bool,
    depth: u16,
    coding: Coding,
    /// Blue, green, red. Only for 16 and 32 bits.
    colours: [Channel; 3],
    alpha: Option<Channel>,
    /// Offsets from the start of the header.
    table: usize,
    entry: usize,
    entries: usize,
    data: usize,
    /// Where the coded runs end at the latest.
    end: usize,
}

impl Layout {
    /// Allocates nothing. `data` is where a file says its rows are. Without
    /// it they follow the colour table.
    fn parse(dib: &[u8], data: Option<usize>) -> Result<Self, Error> {
        let short = Error::Damaged;
        let size = u32_at(dib, 0).ok_or(short)?;
        if !known_header(size) {
            return Err(Error::Unsupported);
        }
        let size = size as usize;
        let header = dib.get(..size).ok_or(short)?;
        let (width, height, planes, depth, coding, used);
        if size == CORE {
            width = u16_at(header, 4).ok_or(short)?.into();
            height = u16_at(header, 6).ok_or(short)?.into();
            planes = u16_at(header, 8).ok_or(short)?;
            depth = u16_at(header, 10).ok_or(short)?;
            (coding, used) = (RGB, 0);
        } else {
            width = u32_at(header, 4).ok_or(short)? as i32;
            height = u32_at(header, 8).ok_or(short)? as i32;
            planes = u16_at(header, 12).ok_or(short)?;
            depth = u16_at(header, 14).ok_or(short)?;
            coding = u32_at(header, 16).ok_or(short)?;
            used = u32_at(header, 32).ok_or(short)?;
        }
        if width <= 0 || height == 0 || planes != 1 {
            return Err(Error::Damaged);
        }
        let (top_down, width, height) = (height < 0, width as u32, height.unsigned_abs());
        let masked = matches!(coding, BITFIELDS | ALPHA_BITFIELDS);
        match (coding, depth) {
            (RGB, 1 | 4 | 8 | 24) => {}
            (RGB, 16 | 32) if size != CORE => {}
            (BITFIELDS | ALPHA_BITFIELDS, 16 | 32) if size != OS2 => {}
            (RLE8, 8) | (RLE4, 4) if top_down => return Err(Error::Damaged),
            (RLE8, 8) | (RLE4, 4) => {}
            _ => return Err(Error::Unsupported),
        }

        // The masks are part of the longer headers, at the same place.
        let mut table = size;
        if masked && size == INFO {
            table += if coding == BITFIELDS { 12 } else { 16 };
        }
        let has_alpha_field =
            size >= V3 && size != OS2 || size == INFO && coding == ALPHA_BITFIELDS;
        let mask = |i: usize| u32_at(dib, INFO + i * 4).ok_or(short);
        let [red, green, blue] = match (masked, depth) {
            (true, _) => [mask(0)?, mask(1)?, mask(2)?],
            (_, 16) => [0x7c00, 0x03e0, 0x001f],
            (_, 32) => [0x00ff_0000, 0x0000_ff00, 0x0000_00ff],
            _ => [0; 3],
        };
        let alpha = if has_alpha_field && (masked || depth == 32) {
            mask(3)?
        } else {
            0
        };
        let masks = [red, green, blue, alpha];
        let bits: u32 = masks.iter().map(|mask| mask.count_ones()).sum();
        let overlap = (red | green | blue | alpha).count_ones() != bits;
        if overlap || masked && bits == alpha.count_ones() {
            return Err(Error::Damaged);
        }
        let colours = [
            Channel::new(blue, depth)?,
            Channel::new(green, depth)?,
            Channel::new(red, depth)?,
        ];
        let alpha = match alpha {
            0 => None,
            mask => Some(Channel::new(mask, depth)?),
        };

        let entry = if size == CORE { 3 } else { 4 };
        let mut entries = match used {
            0 if depth <= 8 => 1 << depth,
            used => used as usize,
        };
        let data = match data {
            Some(data) => {
                // Some files leave out the unused end of the table.
                entries = entries.min(data.checked_sub(table).ok_or(short)? / entry);
                data
            }
            None => {
                let end = entries.checked_mul(entry);
                let mut data = end.and_then(|n| n.checked_add(table)).ok_or(short)?;
                // A V4 or V5 header has the masks, yet Windows may repeat
                // them after it.
                let repeated = coding == BITFIELDS
                    && size >= V4
                    && entries == 0
                    && dib.get(size..size + 12) == Some(&dib[INFO..INFO + 12]);
                // A profile must not count as the end of longer rows.
                let rows = &dib[..profile(header).unwrap_or(dib.len()).min(dib.len())];
                if repeated && rows_fit(rows, data + 12, width, height, depth).is_some() {
                    data += 12;
                }
                data
            }
        };
        // Zero if unknown. Longer than the input is found while decoding.
        let image_size = match size {
            CORE => 0,
            _ => u32_at(header, 20).ok_or(short)? as usize,
        };
        let end = match image_size {
            0 => dib.len(),
            size => data.saturating_add(size).min(dib.len()),
        };
        let coding = if matches!(coding, RLE8 | RLE4) {
            if data > dib.len() {
                return Err(short);
            }
            Coding::Runs
        } else {
            let stride = rows_fit(dib, data, width, height, depth).ok_or(short)?;
            Coding::Rows { stride }
        };
        Ok(Self {
            width,
            height,
            top_down,
            depth,
            coding,
            colours,
            alpha,
            table,
            entry,
            entries,
            data,
            end,
        })
    }

    fn decode(&self, dib: &[u8]) -> Result<Pixels, Error> {
        let mut out = room(self.width, self.height)?;
        match self.coding {
            Coding::Rows { stride } => self.rows(dib, stride, &mut out)?,
            Coding::Runs => self.runs(dib, &mut out)?,
        }
        let channels = self.colours.iter().chain(&self.alpha);
        let reduced = channels.into_iter().any(|channel| channel.bits > 8);
        Pixels::new(self.width, self.height, out, reduced)
    }

    fn rows(&self, dib: &[u8], stride: usize, out: &mut Vec<u8>) -> Result<(), Error> {
        let (width, height) = (self.width as usize, self.height as usize);
        let palette = self.palette(dib);
        let [blue, green, red] = self.colours;
        let colour = |pixel: u32| {
            let alpha = self.alpha.map_or(0xff, |alpha| alpha.get(pixel));
            [blue.get(pixel), green.get(pixel), red.get(pixel), alpha]
        };
        let in_place = [(blue, 0), (green, 8), (red, 16)]
            .into_iter()
            .chain(self.alpha.map(|alpha| (alpha, 24)))
            .all(|(channel, shift)| (channel.bits, channel.shift) == (8, shift));
        for y in 0..height {
            let stored = if self.top_down { y } else { height - 1 - y };
            let row = &dib[self.data + stored * stride..][..stride];
            match self.depth {
                32 if in_place => {
                    for p in &row.as_chunks::<4>().0[..width] {
                        let alpha = if self.alpha.is_some() { p[3] } else { 0xff };
                        out.extend_from_slice(&[p[0], p[1], p[2], alpha]);
                    }
                }
                32 => {
                    for p in &row.as_chunks::<4>().0[..width] {
                        out.extend_from_slice(&colour(u32::from_le_bytes(*p)));
                    }
                }
                24 => {
                    for p in &row.as_chunks::<3>().0[..width] {
                        out.extend_from_slice(&[p[0], p[1], p[2], 0xff]);
                    }
                }
                16 => {
                    for p in &row.as_chunks::<2>().0[..width] {
                        out.extend_from_slice(&colour(u16::from_le_bytes(*p).into()));
                    }
                }
                depth => {
                    let depth = usize::from(depth);
                    for x in 0..width {
                        let bit = x * depth;
                        let index = row[bit / 8] >> (8 - depth - bit % 8) & (0xff >> (8 - depth));
                        out.extend_from_slice(&palette.get(index)?);
                    }
                }
            }
        }
        Ok(())
    }

    /// Pixels that no run covers get the first colour of the table.
    fn runs(&self, dib: &[u8], out: &mut Vec<u8>) -> Result<(), Error> {
        let (width, height) = (self.width as usize, self.height as usize);
        let palette = self.palette(dib);
        let background = palette.get(0)?;
        for _ in 0..width * height {
            out.extend_from_slice(&background);
        }
        let (pixels, _) = out.as_chunks_mut::<4>();
        let (mut x, mut y) = (0, 0);
        let mut put = |x: usize, y: usize, index: u8| {
            if x >= width || y >= height {
                return Err(Error::Damaged);
            }
            pixels[(height - 1 - y) * width + x] = palette.get(index)?;
            Ok(())
        };
        // Which half of a byte holds pixel `i` of a run.
        let index = |byte: u8, i: usize| match (self.depth, i % 2) {
            (4, 0) => byte >> 4,
            (4, _) => byte & 0xf,
            _ => byte,
        };
        let mut data = dib[self.data..self.end].iter().copied();
        let mut next = || data.next().ok_or(Error::Damaged);
        loop {
            match (next()?, next()?) {
                // The last line may be ended too.
                (0, 0) if y < height => (x, y) = (0, y + 1),
                (0, 0) => return Err(Error::Damaged),
                (0, 1) => return Ok(()),
                (0, 2) => {
                    let right = usize::from(next()?);
                    x += right;
                    y += usize::from(next()?);
                    // Straight up from the end of a full line is still valid.
                    if right > 0 && x >= width || y >= height {
                        return Err(Error::Damaged);
                    }
                }
                (0, count) => {
                    let count = usize::from(count);
                    let per_byte = if self.depth == 4 { 2 } else { 1 };
                    let bytes = count.div_ceil(per_byte);
                    let mut byte = 0;
                    for i in 0..count {
                        if i % per_byte == 0 {
                            byte = next()?;
                        }
                        put(x, y, index(byte, i))?;
                        x += 1;
                    }
                    if bytes % 2 == 1 {
                        next()?;
                    }
                }
                (count, byte) => {
                    for i in 0..usize::from(count) {
                        put(x, y, index(byte, i))?;
                        x += 1;
                    }
                }
            }
        }
    }

    fn palette(&self, dib: &[u8]) -> Palette {
        let mut palette = Palette {
            colours: [[0; 4]; 256],
            len: 0,
        };
        if self.depth <= 8 {
            let table = dib.get(self.table..self.data).unwrap_or_default();
            let entries = table.chunks_exact(self.entry).take(self.entries);
            for (colour, entry) in palette.colours.iter_mut().zip(entries) {
                *colour = [entry[0], entry[1], entry[2], 0xff];
                palette.len += 1;
            }
        }
        palette
    }
}

struct Palette {
    colours: [[u8; 4]; 256],
    len: usize,
}

impl Palette {
    fn get(&self, index: u8) -> Result<[u8; 4], Error> {
        let index = usize::from(index);
        let colour = self.colours[..self.len].get(index);
        colour.copied().ok_or(Error::Damaged)
    }
}

/// Where a V5 header says its colour profile starts.
fn profile(header: &[u8]) -> Option<usize> {
    const EMBEDDED: u32 = 0x4d42_4544;
    const LINKED: u32 = 0x4c49_4e4b;
    let kind = u32_at(header, 56)?;
    let start = u32_at(header, 112)? as usize;
    (header.len() == V5 && matches!(kind, EMBEDDED | LINKED)).then_some(start)
}

/// The length of one stored row, if all of them are there.
fn rows_fit(dib: &[u8], data: usize, width: u32, height: u32, depth: u16) -> Option<usize> {
    let stride = (u64::from(width) * u64::from(depth)).div_ceil(32) * 4;
    let end = stride.checked_mul(height.into())?;
    let end = end.checked_add(data as u64)?;
    (end <= dib.len() as u64).then_some(stride as usize)
}
