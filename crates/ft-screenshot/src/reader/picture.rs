//! What there is to read, as rows of pixels. A picture that takes little room
//! is decoded as a whole, which is fastest. A large one, such as a long
//! screenshot, comes in strips, so that the reader stays below its limit
//! (PERF-1504). Its beginning says how large it is before anything is decoded.
use super::file;
use crate::source::decode::{decode, webp, webp_size};
use ft_clip_core::store::blob::{BlobKind, PixelCheck, PixelHead, PIXEL_HEAD_LEN};
use ft_shot_core::source::{scan, sniff, Kind, Orientation};
use ft_shots_core::wire::Source;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    os::windows::io::AsRawHandle,
};
use windows::Win32::{
    Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICBitmapSource,
        IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom,
        WICDecodeMetadataCacheOnDemand, WICRect,
    },
    System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
};

pub struct Limits {
    /// What decoding as a whole may take, the file included.
    pub whole: u64,
    /// A longer file is not read into memory.
    pub file: u64,
}

const LIMITS: Limits = Limits {
    whole: 200 << 20,
    file: 64 << 20,
};
/// A long screenshot has at most 512 MiB of pixels (SC-EDGE-1001).
const MOST: u64 = (512 << 20) / 4;
/// Of the strips.
const STRIP: usize = 1 << 20;

pub struct Picture {
    width: u32,
    height: u32,
    /// What is left to do once all rows are there.
    pub turn: Orientation,
    rows: Rows,
}

enum Rows {
    Whole(Vec<u8>),
    /// The pixel file of the clipboard history, after its head.
    Stored(File, PixelCheck),
    /// The file has to stay open as long as the decoder of Windows.
    Strips(IWICBitmapSource, #[allow(dead_code)] File),
}

/// `quiet`: other programs read first.
pub fn open(source: &Source, quiet: bool) -> Option<Picture> {
    let (Source::File { path } | Source::Pixels { path }) = source;
    let file = file::open(&file::Drive, &file::path(path))?;
    if quiet {
        file::give_way(&file);
    }
    let picture = match source {
        Source::File { .. } => of_file(file, &LIMITS)?,
        Source::Pixels { .. } => stored(file)?,
    };
    let count = u64::from(picture.width) * u64::from(picture.height);
    (count != 0 && count <= MOST).then_some(picture)
}

impl Picture {
    /// As its rows come, before it is turned.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Hands over all rows from the top, as BGRA with straight alpha. None if
    /// the picture turns out to be damaged, or `take` does not want any more.
    pub fn rows(self, take: &mut dyn FnMut(&[u8]) -> Option<()>) -> Option<()> {
        let row = self.width as usize * 4;
        let strip = (STRIP / row).max(1);
        match self.rows {
            Rows::Whole(bgra) => bgra.chunks(row * strip).try_for_each(take),
            Rows::Stored(mut file, mut check) => {
                let mut bgra = vec![0; row * strip];
                let mut left = self.height as usize;
                while left > 0 {
                    let part = &mut bgra[..row * strip.min(left)];
                    file.read_exact(part).ok()?;
                    check.update(part);
                    take(part)?;
                    left -= strip.min(left);
                }
                check.matches().then_some(())
            }
            Rows::Strips(source, _file) => {
                let mut bgra = vec![0; row * strip];
                let mut top = 0;
                while top < self.height {
                    let height = (strip as u32).min(self.height - top);
                    let part = &mut bgra[..row * height as usize];
                    let at = WICRect {
                        X: 0,
                        Y: top as i32,
                        Width: self.width as i32,
                        Height: height as i32,
                    };
                    // SAFETY: the buffer has room for these rows.
                    unsafe { source.CopyPixels(&at, row as u32, part) }.ok()?;
                    take(part)?;
                    top += height;
                }
                Some(())
            }
        }
    }
}

impl Picture {
    pub fn whole(mut self) -> Option<Vec<u8>> {
        if let Rows::Whole(bgra) = &mut self.rows {
            return Some(std::mem::take(bgra));
        }
        let mut all = Vec::new();
        let len = self.width as usize * self.height as usize * 4;
        all.try_reserve_exact(len).ok()?;
        self.rows(&mut |bgra| {
            all.extend_from_slice(bgra);
            Some(())
        })?;
        Some(all)
    }
}

fn stored(mut file: File) -> Option<Picture> {
    let mut head = [0; PIXEL_HEAD_LEN];
    file.read_exact(&mut head).ok()?;
    let head = PixelHead::decode(BlobKind::Pixels, &head)?;
    if file.metadata().ok()?.len() != head.file_len() {
        return None;
    }
    Some(Picture {
        width: head.width,
        height: head.height,
        turn: Orientation::default(),
        rows: Rows::Stored(file, PixelCheck::new(head)),
    })
}

pub fn of_file(mut file: File, limits: &Limits) -> Option<Picture> {
    let mut bytes = Vec::new();
    (file.by_ref().take(limits.file + 1))
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > limits.file {
        let kind = sniff(&bytes)?;
        let layers = match kind {
            Kind::Png => png_layers(&bytes),
            Kind::Bmp => false,
            _ => true,
        };
        // How it is turned, as for a shorter one.
        let mut turn = Orientation::default();
        if kind == Kind::Jpeg {
            let facts = jpeg_start(&bytes).and_then(|start| scan::jpeg(&start).ok());
            turn = facts.map(|f| f.orientation).unwrap_or_default();
        }
        drop(bytes);
        has_end(&mut file, kind)?;
        if kind == Kind::Png {
            turn = scan::png(&without_data(&mut file, limits.file)?)
                .ok()?
                .orientation;
        }
        return strips(file, layers, turn, limits);
    }
    if let Some((width, height)) = webp_size(&bytes) {
        // The pixels as they are in the file, two more copies in the decoder.
        let room = u64::from(width) * u64::from(height) * 12;
        let fits = bytes.len() as u64 + room <= limits.whole;
        return whole(fits.then(|| webp(&bytes).ok())??);
    }
    let about = About::of(&bytes)?;
    if bytes.len() as u64 + about.room <= limits.whole {
        return whole(decode(&bytes).ok()?);
    }
    drop(bytes);
    if !about.strips {
        return None;
    }
    strips(file, about.layers, about.turn, limits)
}

/// A PNG file that says all that `scan` asks for, but has no pixels. How it is
/// turned may stand behind them. None if the file breaks off.
/// https://www.w3.org/TR/png-3/#5Chunk-layout
fn without_data(file: &mut File, most: u64) -> Option<Vec<u8>> {
    file.rewind().ok()?;
    let mut short = vec![0; 8];
    file.read_exact(&mut short).ok()?;
    let mut data = false;
    loop {
        let mut head = [0; 8];
        file.read_exact(&mut head).ok()?;
        let (len, kind) = head.split_at(4);
        let len = u32::from_be_bytes(*len.first_chunk()?);
        let wanted = matches!(kind, b"IHDR" | b"eXIf" | b"IEND");
        if wanted && short.len() as u64 + u64::from(len) <= most {
            short.extend(head);
            let whole = u64::from(len) + 4;
            let read = file.by_ref().take(whole).read_to_end(&mut short).ok()?;
            if read as u64 != whole {
                return None;
            }
        } else {
            if kind == b"IDAT" && !data {
                // No body, and a checksum that nobody asks for.
                short.extend(b"\0\0\0\0IDAT\0\0\0\0");
                data = true;
            }
            file.seek(SeekFrom::Current(i64::from(len) + 4)).ok()?;
        }
        if kind == b"IEND" {
            return Some(short);
        }
    }
}

/// A JPEG file up to its first pixels, with an end. All that tells how it is
/// turned stands there.
/// https://www.w3.org/Graphics/JPEG/itu-t81.pdf, annex B
fn jpeg_start(file: &[u8]) -> Option<Vec<u8>> {
    let mut at = 2;
    while let &[0xff, marker, high, low] = file.get(at..at + 4)? {
        if marker == 0xff {
            // Fill.
            at += 1;
            continue;
        }
        at += 2 + usize::from(u16::from_be_bytes([high, low]));
        if marker == 0xda {
            return Some([file.get(..at)?, b"\xff\xd9"].concat());
        }
    }
    None
}

/// Windows makes up the rows that a file which was cut off lacks.
fn has_end(file: &mut File, kind: Kind) -> Option<()> {
    let end: &[u8] = match kind {
        Kind::Png => b"\0\0\0\0IEND\xae\x42\x60\x82",
        Kind::Jpeg => b"\xff\xd9",
        _ => b"",
    };
    let mut found = vec![0; end.len()];
    file.seek(SeekFrom::End(-(end.len() as i64))).ok()?;
    file.read_exact(&mut found).ok()?;
    (found == end).then_some(())
}

fn whole(pixels: ft_shot_core::source::Pixels) -> Option<Picture> {
    Some(Picture {
        width: pixels.width(),
        height: pixels.height(),
        turn: Orientation::default(),
        rows: Rows::Whole(pixels.into_bgra()),
    })
}

struct About {
    /// What `decode` takes besides the file.
    room: u64,
    /// Each pass over the picture makes all of it sharper, so that no part can
    /// be had without the whole.
    layers: bool,
    /// Whether Windows decodes it in strips.
    strips: bool,
    turn: Orientation,
}

impl About {
    fn of(file: &[u8]) -> Option<Self> {
        let about = |width: u32, height: u32, bytes: u64, layers, strips, turn| Self {
            room: u64::from(width) * u64::from(height) * bytes,
            layers,
            strips,
            turn,
        };
        Some(match sniff(file)? {
            Kind::Png => {
                let facts = scan::png(file).ok()?;
                let bytes = if facts.deep { 12 } else { 8 };
                let layers = png_layers(file);
                let (width, height) = (facts.width, facts.height);
                about(width, height, bytes, layers, true, facts.orientation)
            }
            Kind::Jpeg => {
                let facts = scan::jpeg(file).ok()?;
                let layers = jpeg_layers(file);
                let bytes = if layers { 13 } else { 7 };
                let (width, height) = (facts.width, facts.height);
                about(width, height, bytes, layers, true, facts.orientation)
            }
            Kind::Gif => {
                let facts = scan::gif(file).ok()?;
                about(facts.width, facts.height, 9, true, false, facts.orientation)
            }
            Kind::Bmp => {
                let (width, height) = bmp_size(file)?;
                about(width, height, 4, false, true, Orientation::default())
            }
        })
    }
}

/// Adam7. https://www.w3.org/TR/png-3/#11IHDR
fn png_layers(file: &[u8]) -> bool {
    file.get(28) != Some(&0)
}

/// Whether the frame is progressive, as its marker says.
/// https://www.w3.org/Graphics/JPEG/itu-t81.pdf, annex B
fn jpeg_layers(file: &[u8]) -> bool {
    let mut at = 2;
    while let Some(&[0xff, marker, high, low]) = file.get(at..at + 4) {
        match marker {
            // Fill.
            0xff => at += 1,
            0xc0 | 0xc1 => return false,
            0xc2..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => return true,
            _ => at += 2 + usize::from(u16::from_be_bytes([high, low])),
        }
    }
    true
}

/// https://learn.microsoft.com/en-us/windows/win32/gdi/bitmap-storage
fn bmp_size(file: &[u8]) -> Option<(u32, u32)> {
    let u32_at = |at: usize| Some(u32::from_le_bytes(*file.get(at..)?.first_chunk()?));
    Some(match u32_at(14)? {
        12 => (u32_at(18)? & 0xffff, u32_at(18)? >> 16),
        _ => (u32_at(18)?, (u32_at(22)? as i32).unsigned_abs()),
    })
}

/// Call with the runtime entered.
/// https://learn.microsoft.com/en-us/windows/win32/api/wincodec/nf-wincodec-iwicimagingfactory-createdecoderfromfilehandle
fn strips(mut file: File, layers: bool, turn: Orientation, limits: &Limits) -> Option<Picture> {
    file.rewind().ok()?;
    // SAFETY: COM calls on objects created here. The file outlives them.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let handle = file.as_raw_handle() as usize;
        let decoder = factory
            .CreateDecoderFromFileHandle(handle, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height).ok()?;
        // Windows keeps the whole of such a picture.
        let kept = u64::from(width) * u64::from(height) * 6;
        if layers && kept > limits.whole {
            return None;
        }
        let bgra = factory.CreateFormatConverter().ok()?;
        bgra.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.,
            WICBitmapPaletteTypeCustom,
        )
        .ok()?;
        Some(Picture {
            width,
            height,
            turn,
            rows: Rows::Strips(bgra.into(), file),
        })
    }
}
