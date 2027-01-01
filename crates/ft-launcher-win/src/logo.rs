//! The brand logo of the input row: the owner's in-app logo (a round silver-rimmed F), pre-rendered by the brand
//! tool at the exact pixel sizes the row needs at 100, 125, 150, 175 and 200 percent, as premultiplied BGRA rows,
//! top row first. The bytes are decoded from the committed base64 text at compile time: the row never loads or
//! decodes a picture file for the logo. Where it sits in the row is `ft-ui`'s business.

use ft_ui::picture::Picture;

use crate::base64::{decode, decoded_len};

/// The pre-rendered sides, in pixels: the logo's 28 DIP at 96, 120, 144, 168 and 192 DPI.
pub const SIDES: [u32; 5] = [28, 35, 42, 49, 56];

static PX28: [u8; 28 * 28 * 4] = decode(include_bytes!("../../../assets/brand/in-app-logo-28.bgra.b64"));
static PX35: [u8; 35 * 35 * 4] = decode(include_bytes!("../../../assets/brand/in-app-logo-35.bgra.b64"));
static PX42: [u8; 42 * 42 * 4] = decode(include_bytes!("../../../assets/brand/in-app-logo-42.bgra.b64"));
static PX49: [u8; 49 * 49 * 4] = decode(include_bytes!("../../../assets/brand/in-app-logo-49.bgra.b64"));
static PX56: [u8; 56 * 56 * 4] = decode(include_bytes!("../../../assets/brand/in-app-logo-56.bgra.b64"));

const LARGE_TEXT: &[u8] = include_bytes!("../../../assets/brand/setup-logo-208.png.b64");
static LARGE: [u8; decoded_len(LARGE_TEXT)] = decode(LARGE_TEXT);

/// The logo 208 pixels on a side, for where it is shown larger than in the row.
pub fn large() -> Option<Picture> {
    Picture::from_encoded(&LARGE)
}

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

/// The pre-rendered picture for a box `want` pixels on a side, and its own side: the exact one where there is one,
/// else the smallest larger one (scaled down when drawn), else the largest.
pub fn for_side(want: u32) -> (&'static [u8], u32) {
    let side = SIDES.iter().copied().find(|&s| s >= want).unwrap_or(SIDES[SIDES.len() - 1]);
    (pixels(side).unwrap_or(&PX56), side)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each side asked for has its picture.
    #[test]
    fn every_side_has_its_picture() {
        for side in SIDES {
            let (px, s) = for_side(side);
            assert_eq!(s, side);
            assert_eq!(px.len(), (side * side * 4) as usize, "side {side}");
        }
        assert_eq!(for_side(31).1, 35, "between two: the next larger");
        assert_eq!(for_side(84).1, 56, "beyond 200 %: the largest");
        assert_eq!(for_side(21).1, 28);
    }

    /// The pictures are a round logo: premultiplied (no channel above alpha), transparent with zero colour at the
    /// corners, opaque in the middle, and with no faint haze outside the circle.
    #[test]
    fn the_pictures_are_clean_and_premultiplied() {
        for side in SIDES {
            let px = pixels(side).expect("pre-rendered");
            let n = side as usize;
            let at = |x: usize, y: usize| &px[(y * n + x) * 4..(y * n + x) * 4 + 4];
            for p in px.as_chunks::<4>().0 {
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
