//! The program's icon (04-preferences' REQ-411): the owner's brand icon, which the root package's build script embeds
//! in `finaltools.exe` as icon group [`ICON_ID`] (16 to 256 pixels, the small sizes redrawn for the pixel grid). The
//! settings window's class and the tray load it from there at the side they need. A binary without the resource (a
//! test binary of this crate) gets the earlier drawn tile instead: a rounded tile in the accent with a bold "F".
//! One owner per handle: the two process-life icons are never destroyed; a remake after a DPI change belongs to the
//! tray, which retires and destroys it once the shell has let go of it.

use std::sync::OnceLock;

use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::core::PCWSTR;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, LoadImageW, HICON, ICONINFO, IMAGE_ICON, LR_DEFAULTCOLOR, SM_CXICON, SM_CXSMICON,
};

use crate::theme::Rgb;

/// The tile's colour: the fixed accent of the light palette.
pub const FILL: Rgb = Rgb(0x00, 0x5F, 0xB8);
pub const GLYPH: Rgb = Rgb(0xFF, 0xFF, 0xFF);
/// The large icon's side when the system gives none.
pub const LARGE_PX: i32 = 32;
/// The icon group's resource id in `finaltools.exe`; the root package's `build.rs` writes the same number.
pub const ICON_ID: u16 = 1;

/// The pixels of the icon at `px` a side, premultiplied BGRA, top-down. Pure, so the shape is testable.
pub fn pixels(px: i32, fill: Rgb, glyph: Rgb) -> Vec<u32> {
    let n = px.max(1) as usize;
    let f = n as f64;
    let radius = f * 0.22;
    // The glyph's boxes in fractions of the side: the stem, the top bar, the middle bar.
    let boxes = [(0.28, 0.20, 0.42, 0.80), (0.28, 0.20, 0.76, 0.33), (0.28, 0.46, 0.68, 0.58)];
    let thick = |a: f64, b: f64| -> (i64, i64) {
        let (lo, hi) = ((a * f).round() as i64, (b * f).round() as i64);
        if hi - lo < 2 { (lo, lo + 2) } else { (lo, hi) }
    };
    let rects: Vec<(i64, i64, i64, i64)> = boxes
        .iter()
        .map(|&(l, t, r, b)| {
            let (x0, x1) = thick(l, r);
            let (y0, y1) = thick(t, b);
            (x0, y0, x1, y1)
        })
        .collect();
    let pack = |c: Rgb| u32::from(c.2) | (u32::from(c.1) << 8) | (u32::from(c.0) << 16) | 0xFF00_0000;
    let mut out = vec![0u32; n * n];
    for y in 0..n {
        for x in 0..n {
            let (cx, cy) = (x as f64 + 0.5, y as f64 + 0.5);
            // Inside the rounded rectangle: within the straight part, or within a corner's circle.
            let dx = (radius - cx).max(cx - (f - radius)).max(0.0);
            let dy = (radius - cy).max(cy - (f - radius)).max(0.0);
            if dx * dx + dy * dy > radius * radius {
                continue;
            }
            let (xi, yi) = (x as i64, y as i64);
            let in_glyph = rects.iter().any(|&(x0, y0, x1, y1)| xi >= x0 && xi < x1 && yi >= y0 && yi < y1);
            out[y * n + x] = pack(if in_glyph { glyph } else { fill });
        }
    }
    out
}

/// The icon's monochrome AND mask from the pixels' alpha: 1 where the pixel is transparent, 0 where it is drawn, each
/// row padded to a 16-bit boundary as `CreateBitmap` lays a 1-bpp bitmap out. Pure, so the shape is testable.
pub fn mask_bits(px: i32, src: &[u32]) -> Vec<u8> {
    let n = px.max(1) as usize;
    let stride = n.div_ceil(16) * 2;
    let mut out = vec![0u8; stride * n];
    for y in 0..n {
        for x in 0..n {
            if src.get(y * n + x).is_none_or(|&p| p >> 24 == 0) {
                out[y * stride + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    out
}

/// A square icon at `px` pixels: a rounded rectangle in `fill` with a bold "F" in `glyph`, the rest transparent.
/// 32-bit premultiplied BGRA through `CreateDIBSection`, a mask from the alpha, then `CreateIconIndirect`. The HICON
/// is the caller's.
pub fn draw(px: i32, fill: Rgb, glyph: Rgb) -> Option<HICON> {
    let px = px.max(1);
    let src = pixels(px, fill, glyph);
    let mask_bits = mask_bits(px, &src);
    let header = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: px,
        // Negative: top-down rows, as `pixels` lays them out.
        biHeight: -px,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: a DIB of `px` by `px` 32-bit pixels is made and its bits pointer filled; exactly that many pixels are
    // written into it; the mask's bits are a buffer of the size `CreateBitmap` reads for `px` by `px` at 1 bpp; the
    // icon copies both bitmaps, which are then deleted here.
    unsafe {
        let color: HBITMAP = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(color.into());
            return None;
        }
        std::ptr::copy_nonoverlapping(src.as_ptr(), bits.cast::<u32>(), src.len());
        let mask = CreateBitmap(px, px, 1, 1, Some(mask_bits.as_ptr().cast()));
        if mask.is_invalid() {
            let _ = DeleteObject(color.into());
            return None;
        }
        let ii = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&ii).ok();
        let _ = DeleteObject(mask.into());
        let _ = DeleteObject(color.into());
        icon
    }
}

/// The brand icon at `px` a side from the program's own icon group, or `None` in a binary without it. The group has
/// 16, 20, 24, 32, 40, 48, 64 and 256 pixels; the desktop tests check that an exact side comes out as its own entry.
/// Not shared (`LR_SHARED` is for standard sizes only), so the HICON is the caller's.
pub fn brand(px: i32) -> Option<HICON> {
    let px = px.max(1);
    // SAFETY: the module handle of this process, never freed; the resource is named by its integer id
    // (`MAKEINTRESOURCE`), which `LoadImageW` takes in place of a string pointer.
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        let h = LoadImageW(Some(module.into()), PCWSTR(usize::from(ICON_ID) as *const u16), IMAGE_ICON, px, px, LR_DEFAULTCOLOR).ok()?;
        (!h.is_invalid()).then_some(HICON(h.0))
    }
}

/// The program's icon at `px` a side: the brand icon, else the drawn tile. The HICON is the caller's.
pub fn make(px: i32) -> Option<HICON> {
    brand(px).or_else(|| draw(px, FILL, GLYPH))
}

/// The primary monitor's DPI as the monitors module reads it, else the system's.
pub fn primary_dpi() -> u32 {
    crate::monitors::complete_now()
        .and_then(|infos| infos.iter().find(|m| m.primary).map(|m| m.dpi.0))
        // SAFETY: a plain query.
        .unwrap_or_else(|| unsafe { GetDpiForSystem() })
        .max(96)
}

/// The large icon's side at the primary monitor's DPI (Alt+Tab shows it).
pub fn large_px() -> i32 {
    // SAFETY: a plain query.
    let n = unsafe { GetSystemMetricsForDpi(SM_CXICON, primary_dpi()) };
    if n <= 0 { LARGE_PX } else { n }
}

/// The small icon's side at the primary monitor's DPI.
pub fn small_px() -> i32 {
    // SAFETY: a plain query.
    let n = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, primary_dpi()) };
    if n <= 0 { 16 } else { n }
}

static LARGE: OnceLock<usize> = OnceLock::new();
/// The small icon's handle and the side it was drawn at.
static SMALL: OnceLock<(usize, i32)> = OnceLock::new();

/// The process-life large icon at the primary DPI of its first use, made at first use and never destroyed.
pub fn large() -> HICON {
    HICON(*LARGE.get_or_init(|| make(large_px()).map_or(0, |h| h.0 as usize)) as *mut _)
}

/// The process-life small icon at the primary DPI of its first use, never destroyed, with the side it was drawn at:
/// a caller that needs another side remakes.
pub fn small_with_side() -> (HICON, i32) {
    let &(h, side) = SMALL.get_or_init(|| {
        let px = small_px();
        (make(px).map_or(0, |h| h.0 as usize), px)
    });
    (HICON(h as *mut _), side)
}

/// The process-life small icon.
pub fn small() -> HICON {
    small_with_side().0
}

/// Makes the pair now: the program calls this once at start, so every later user finds it made.
pub fn make_now() {
    large();
    small();
}

/// The pair, only if it has been made: a caller that must not add an object of its own (the settings window's class,
/// whose first open a headless test counts) takes the system's icons instead when it is not.
pub fn made() -> Option<(HICON, HICON)> {
    match (LARGE.get(), SMALL.get()) {
        (Some(&l), Some(&(s, _))) if l != 0 && s != 0 => Some((HICON(l as *mut _), HICON(s as *mut _))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tile is opaque inside, transparent at the corners, and holds both colours at every size the shell asks for.
    #[test]
    fn the_tile_has_both_colours_and_round_corners() {
        for px in [16, 20, 24, 32, 48] {
            let p = pixels(px, FILL, GLYPH);
            let n = px as usize;
            assert_eq!(p.len(), n * n);
            assert_eq!(p[0], 0, "{px}: the corner is transparent");
            assert_eq!(p[n - 1], 0);
            assert_eq!(p[n * (n - 1)], 0);
            let fill = 0xFF00_5FB8u32;
            let glyph = 0xFFFF_FFFF;
            assert!(p.contains(&fill), "{px}: the fill");
            assert!(p.contains(&glyph), "{px}: the glyph");
            assert_eq!(p[n * (n / 2) + 2], fill, "{px}: the left edge at mid height is fill");
            assert!(p.iter().all(|&v| v == 0 || v == fill || v == glyph), "{px}: three values only");
        }
    }

    /// The mask is 1 exactly where the tile is transparent, with each row padded to a word.
    #[test]
    fn the_mask_follows_the_alpha() {
        for px in [16, 20, 24, 32, 48] {
            let n = px as usize;
            let p = pixels(px, FILL, GLYPH);
            let m = mask_bits(px, &p);
            let stride = n.div_ceil(16) * 2;
            assert_eq!(m.len(), stride * n, "{px}: one padded row per line");
            for y in 0..n {
                for x in 0..n {
                    let bit = m[y * stride + x / 8] & (0x80 >> (x % 8)) != 0;
                    assert_eq!(bit, p[y * n + x] == 0, "{px}: ({x}, {y})");
                }
                for x in n..stride * 8 {
                    assert_eq!(m[y * stride + x / 8] & (0x80 >> (x % 8)), 0, "{px}: the padding is clear");
                }
            }
            assert!(m[0] & 0x80 != 0, "{px}: the corner is masked out");
            assert_eq!(m[(n / 2) * stride] & 0x80, 0, "{px}: the left edge at mid height is drawn");
        }
    }
}
