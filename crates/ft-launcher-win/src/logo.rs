//! The brand logo of the input row: the owner's in-app logo (a round silver-rimmed F), pre-rendered by the brand
//! tool at the exact pixel sizes the row needs at 100, 125, 150, 175 and 200 percent, as premultiplied BGRA rows,
//! top row first, the format Direct2D takes. The bytes are decoded from the committed base64 text at compile time:
//! the program never loads or decodes a picture file for the logo.

use crate::base64::decode;

/// The logo's side in DIP: the input box's height (32) less 4, centred in the 56-DIP input row.
pub const LOGO_DIP: u32 = 28;

/// The gap between the logo and the input box (or the chip), in DIP.
pub const GAP_DIP: u32 = 8;
/// The logo's distance from the window's edge, in DIP: the input box's own inset (`EDIT_LEFT` in the app).
pub const EDGE_DIP: u32 = 16;

/// Which end of the input row holds the logo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// The pre-rendered sides, in pixels: `LOGO_DIP` at 96, 120, 144, 168 and 192 DPI.
pub const SIDES: [u32; 5] = [28, 35, 42, 49, 56];

static PX28: [u8; 28 * 28 * 4] = decode(include_bytes!("../../../assets/brand/in-app-logo-28.bgra.b64"));
static PX35: [u8; 35 * 35 * 4] = decode(include_bytes!("../../../assets/brand/in-app-logo-35.bgra.b64"));
static PX42: [u8; 42 * 42 * 4] = decode(include_bytes!("../../../assets/brand/in-app-logo-42.bgra.b64"));
static PX49: [u8; 49 * 49 * 4] = decode(include_bytes!("../../../assets/brand/in-app-logo-49.bgra.b64"));
static PX56: [u8; 56 * 56 * 4] = decode(include_bytes!("../../../assets/brand/in-app-logo-56.bgra.b64"));

/// The pixels pre-rendered at `side`, if that side is one of [`SIDES`].
pub fn pixels(side: u32) -> Option<&'static [u8]> {
    Some(match side {
        28 => &PX28,
        35 => &PX35,
        42 => &PX42,
        49 => &PX49,
        56 => &PX56,
        _ => return None,
    })
}

/// The logo's side in pixels at `dpi`, rounded as every other length of the window (`Dpi::px`).
pub fn side_px(dpi: u32) -> i32 {
    ft_launcher_core::placement::Dpi(dpi.max(1)).px(LOGO_DIP)
}

/// The pre-rendered picture for `dpi` and its side: the exact one where there is one, else the smallest larger one
/// (scaled down when drawn), else the largest.
pub fn for_dpi(dpi: u32) -> (&'static [u8], u32) {
    let want = side_px(dpi).max(1) as u32;
    let side = SIDES.iter().copied().find(|&s| s >= want).unwrap_or(SIDES[SIDES.len() - 1]);
    (pixels(side).unwrap_or(&PX56), side)
}

fn px(dpi: u32, dip: u32) -> i32 {
    ft_launcher_core::placement::Dpi(dpi.max(1)).px(dip)
}

/// The room the logo takes from the input box, in pixels: its side and the gap.
pub fn room_px(dpi: u32) -> i32 {
    side_px(dpi) + px(dpi, GAP_DIP)
}

/// The logo's box in a window `width` pixels wide, in pixels from the window's top left: left, top, side. Whole
/// pixels, centred in the input row, so an exact pre-rendered side is drawn one to one.
pub fn rect_px(side: Side, width: i32, dpi: u32) -> (i32, i32, i32) {
    let n = side_px(dpi);
    let row = px(dpi, ft_launcher_core::placement::INPUT_HEIGHT_DIP);
    let top = (row - n) / 2;
    let left = match side {
        Side::Left => px(dpi, EDGE_DIP),
        Side::Right => width - px(dpi, EDGE_DIP) - n,
    };
    (left, top, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each DPI bucket has its exact picture.
    #[test]
    fn every_scale_has_its_exact_side() {
        for (dpi, side) in [(96, 28), (120, 35), (144, 42), (168, 49), (192, 56)] {
            assert_eq!(side_px(dpi), side as i32, "dpi {dpi}");
            let (px, s) = for_dpi(dpi);
            assert_eq!(s, side, "dpi {dpi}");
            assert_eq!(px.len(), (side * side * 4) as usize, "dpi {dpi}");
        }
        assert_eq!(for_dpi(108).1, 35, "between buckets: the next larger");
        assert_eq!(for_dpi(288).1, 56, "beyond 200 %: the largest");
        assert_eq!(for_dpi(72).1, 28);
    }

    /// The box is whole pixels, centred in the input row, `EDGE_DIP` in from its end, at every scale; the room is the
    /// side and the gap.
    #[test]
    fn the_box_sits_at_its_end_of_the_row() {
        for (dpi, side, row, edge, gap) in [(96, 28, 56, 16, 8), (120, 35, 70, 20, 10), (144, 42, 84, 24, 12), (168, 49, 98, 28, 14), (192, 56, 112, 32, 16)] {
            let width = 640 * dpi as i32 / 96;
            assert_eq!(rect_px(Side::Left, width, dpi), (edge, (row - side) / 2, side), "dpi {dpi}");
            assert_eq!(rect_px(Side::Right, width, dpi), (width - edge - side, (row - side) / 2, side), "dpi {dpi}");
            assert_eq!(room_px(dpi), side + gap, "dpi {dpi}");
        }
    }

    /// The pictures are a round logo: premultiplied (no channel above alpha), transparent with zero colour at the
    /// corners, opaque in the middle, and with no faint haze outside the circle.
    #[test]
    fn the_pictures_are_clean_and_premultiplied() {
        for side in SIDES {
            let px = pixels(side).expect("pre-rendered");
            let n = side as usize;
            let at = |x: usize, y: usize| &px[(y * n + x) * 4..(y * n + x) * 4 + 4];
            for p in px.chunks_exact(4) {
                assert!(p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3], "{side}: premultiplied");
            }
            for (x, y) in [(0, 0), (n - 1, 0), (0, n - 1), (n - 1, n - 1)] {
                assert_eq!(at(x, y), [0, 0, 0, 0], "{side}: corner ({x}, {y})");
            }
            assert_eq!(at(n / 2, n / 2)[3], 255, "{side}: the middle is opaque");
            let r = n as f64 / 2.0;
            for y in 0..n {
                for x in 0..n {
                    let (dx, dy) = (x as f64 + 0.5 - r, y as f64 + 0.5 - r);
                    if (dx * dx + dy * dy).sqrt() > r + 0.75 {
                        assert_eq!(at(x, y), [0, 0, 0, 0], "{side}: ({x}, {y}) is outside the circle");
                    }
                }
            }
        }
    }
}
