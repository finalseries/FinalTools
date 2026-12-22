//! Synthetic picture files for the acceptance of "从文件贴图".
use image::{
    codecs::{gif::GifEncoder, jpeg::JpegEncoder, png::PngEncoder},
    Delay, ExtendedColorType, Frame, ImageEncoder, Rgba, RgbaImage,
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use windows::{
    core::{w, PCWSTR},
    Win32::{Foundation::HWND, UI::WindowsAndMessaging::*},
};

/// A gradient within four coloured corners, so that a turn or a swap of colours shows.
pub fn picture(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, y| {
        let (dx, dy) = ((x * 200 / width) as u8, (y * 200 / height) as u8);
        Rgba(match (x < width / 2, y < height / 2) {
            (true, true) => [220, dx, dy, 255],
            (false, true) => [dx, 220, dy, 255],
            (true, false) => [dx, dy, 220, 255],
            (false, false) => [230, 200, dy, 255],
        })
    })
}

pub fn png(of: &RgbaImage) -> Vec<u8> {
    let mut file = Vec::new();
    PngEncoder::new(&mut file)
        .write_image(of, of.width(), of.height(), ExtendedColorType::Rgba8)
        .unwrap();
    file
}

pub fn deep_png(of: &RgbaImage) -> Vec<u8> {
    let bytes: Vec<u8> = of
        .iter()
        .flat_map(|&v| (u16::from(v) * 257).to_ne_bytes())
        .collect();
    let mut file = Vec::new();
    PngEncoder::new(&mut file)
        .write_image(&bytes, of.width(), of.height(), ExtendedColorType::Rgba16)
        .unwrap();
    file
}

/// `orientation` as in EXIF. 6: turn to the right to show it.
pub fn jpeg(of: &RgbaImage, orientation: u8) -> Vec<u8> {
    let rgb: Vec<u8> = of.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut file = Vec::new();
    JpegEncoder::new_with_quality(&mut file, 90)
        .write_image(&rgb, of.width(), of.height(), ExtendedColorType::Rgb8)
        .unwrap();
    // One directory with one entry, right behind the start of the file.
    let mut exif = b"\xff\xe1\0\x22Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    exif.extend([orientation, 0, 0, 0, 0, 0, 0, 0]);
    file.splice(2..2, exif);
    file
}

/// The picture, then two others.
pub fn gif(of: &RgbaImage) -> Vec<u8> {
    let plain = |colour| RgbaImage::from_pixel(of.width(), of.height(), Rgba(colour));
    let frames = [of.clone(), plain([255, 0, 0, 255]), plain([0, 0, 255, 255])];
    let pause = Delay::from_saturating_duration(Duration::from_millis(500));
    let mut file = Vec::new();
    // The fastest search for colours.
    let mut encoder = GifEncoder::new_with_speed(&mut file, 30);
    encoder
        .set_repeat(image::codecs::gif::Repeat::Infinite)
        .unwrap();
    encoder
        .encode_frames(frames.map(|f| Frame::from_parts(f, 0, 0, pause)))
        .unwrap();
    drop(encoder);
    file
}

/// 24 bits, from the bottom up.
pub fn bmp(of: &RgbaImage) -> Vec<u8> {
    let row = (of.width() as usize * 3).next_multiple_of(4);
    let size = row * of.height() as usize;
    let mut file = b"BM".to_vec();
    for v in [54 + size as u32, 0, 54, 40, of.width(), of.height()] {
        file.extend(v.to_le_bytes());
    }
    file.extend([1, 0, 24, 0]);
    file.resize(54, 0);
    for pixels in of.rows().rev() {
        file.extend(pixels.flat_map(|p| [p[2], p[1], p[0]]));
        file.resize(54 + (file.len() - 54).next_multiple_of(4), 0);
    }
    file
}

pub fn four(of: &RgbaImage) -> [(&'static str, Vec<u8>); 4] {
    [
        ("png", png(of)),
        ("jpg", jpeg(of, 1)),
        ("gif", gif(of)),
        ("bmp", bmp(of)),
    ]
}

/// Every visible dialog of the process.
pub fn dialogs(process: u32) -> Vec<HWND> {
    let (mut found, mut after) = (Vec::new(), None);
    while let Ok(h) = unsafe { FindWindowExW(None, after, w!("#32770"), PCWSTR::null()) } {
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(h, Some(&mut owner)) };
        if owner == process && unsafe { IsWindowVisible(h) }.as_bool() {
            found.push(h);
        }
        after = Some(h);
    }
    found
}

/// Deletes the file as soon as the dialog that chose it is gone. A program that
/// does not wait for this may have opened it already.
pub fn delete_after(dialog: HWND, file: &Path, limit: Duration) -> bool {
    let start = Instant::now();
    while unsafe { IsWindowVisible(dialog) }.as_bool() {
        if start.elapsed() > limit {
            return false;
        }
        std::hint::spin_loop();
    }
    std::fs::remove_file(file).is_ok()
}

/// Goes with everything in it.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Self {
        let folder = std::env::temp_dir().join(format!("ft-shot-files-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        Self(folder)
    }

    pub fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
