//! Nearest-neighbour loupe pixels (06). Text and windows stay with the caller.
use ft_shot_core::{
    loupe::{samples, CELLS},
    region::Point,
};

const BLACK: [u8; 4] = [0, 0, 0, 255];
const WHITE: [u8; 4] = [255; 4];

/// Fill the top-left `CELLS * side` square of a top-down BGRA buffer that is
/// `stride` pixels wide. Points without a frozen pixel are opaque black.
///
/// The buffer must hold the whole square. `side` is at least 10, as given by
/// `ft_shot_core::loupe::block_side` from 96 DPI up.
pub fn draw(
    out: &mut [u8],
    stride: usize,
    side: usize,
    target: Point,
    pixel: impl Fn(Point) -> Option<[u8; 4]>,
) {
    let out = out.as_chunks_mut::<4>().0;
    let cells = CELLS as usize;
    for (i, at) in samples(target).enumerate() {
        let color = pixel(at).unwrap_or(BLACK);
        let first = i / cells * side * stride + i % cells * side;
        for row in 0..side {
            out[first + row * stride..][..side].fill(color);
        }
    }
    // SC-REQ-606. Black then white, both inside the middle block, so one of
    // the two contrasts with any colour around or below it.
    let first = cells / 2 * side * (stride + 1);
    for (ring, color) in [BLACK, WHITE].into_iter().enumerate() {
        let last = side - 1 - ring;
        for i in ring..=last {
            for (x, y) in [(i, ring), (i, last), (ring, i), (last, i)] {
                out[first + y * stride + x] = color;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_shot_core::{
        loupe::block_side,
        region::{DesktopRect, Layout, Monitor},
    };

    const UNTOUCHED: [u8; 4] = [9; 4];

    fn color(p: Point) -> [u8; 4] {
        [
            (p.x >> 8) as u8 ^ (p.y >> 4) as u8,
            p.y as u8,
            p.x as u8,
            255,
        ]
    }

    /// The caller's buffer is wider and taller than the magnified square.
    fn view(dpi: u32, target: Point, pixel: impl Fn(Point) -> Option<[u8; 4]>) {
        let side = block_side(dpi) as usize;
        let size = 15 * side;
        let stride = size + 3;
        let mut out = UNTOUCHED.repeat(stride * (size + 2));
        draw(&mut out, stride, side, target, &pixel);
        for (i, actual) in out.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i % stride, i / stride);
            let (column, row) = (x / side, y / side);
            let expected = if x >= size || y >= size {
                UNTOUCHED
            } else {
                let source = pixel(Point {
                    x: target.x - 7 + column as i32,
                    y: target.y - 7 + row as i32,
                })
                .unwrap_or([0, 0, 0, 255]);
                let (dx, dy) = (x % side, y % side);
                let edge = dx.min(dy).min(side - 1 - dx).min(side - 1 - dy);
                match edge {
                    0 if (column, row) == (7, 7) => [0, 0, 0, 255],
                    1 if (column, row) == (7, 7) => [255; 4],
                    _ => source,
                }
            };
            assert_eq!(*actual, expected, "{dpi} dpi at {x}, {y}");
        }
    }

    #[test]
    fn every_block_is_one_solid_source_pixel() {
        for dpi in [96, 106, 120, 144, 168, 192, 288] {
            view(dpi, Point { x: 500, y: 400 }, |p| Some(color(p)));
        }
    }

    #[test]
    fn target_marker_stays_visible_on_white_black_and_gray() {
        for gray in [0, 128, 255] {
            view(96, Point { x: 5, y: 5 }, |_| Some([gray, gray, gray, 255]));
        }
    }

    #[test]
    fn gaps_and_desktop_edges_are_black_without_moving_the_target() {
        let monitor = |left, top, dpi| Monitor {
            rect: DesktopRect {
                left,
                top,
                right: left + 1920,
                bottom: top + 1080,
            },
            dpi,
        };
        let layout = Layout::new(vec![monitor(-1920, 300, 192), monitor(0, 0, 96)]).unwrap();
        let pixel = |p| layout.at(p).map(|_| color(p));
        for (x, y) in [(0, 0), (0, 299), (-1, 300), (-1920, 300), (1919, 1079)] {
            let target = Point { x, y };
            view(layout.at(target).unwrap().dpi, target, pixel);
        }
    }
}
