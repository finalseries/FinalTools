//! The magnified pixels under the cursor, on a grid. Text and windows stay
//! with the caller.
use ft_shot_core::{
    loupe::{samples, COLUMNS, ROWS},
    region::Point,
};

type Pixel = [u8; 4];

const BLACK: Pixel = [0, 0, 0, 255];
const WHITE: Pixel = [255; 4];
const BAND: Pixel = [255, 170, 60, 255];

/// `over` on top, with this many parts of 256.
const fn mix(under: Pixel, over: Pixel, parts: u32) -> Pixel {
    const fn of(a: u8, b: u8, parts: u32) -> u8 {
        ((a as u32 * (256 - parts) + b as u32 * parts) / 256) as u8
    }
    [
        of(under[0], over[0], parts),
        of(under[1], over[1], parts),
        of(under[2], over[2], parts),
        255,
    ]
}

/// Darker on bright colours and brighter on dark ones, so that the grid can
/// be seen on every picture.
fn line(p: Pixel) -> Pixel {
    let light = 114 * u32::from(p[0]) + 587 * u32::from(p[1]) + 299 * u32::from(p[2]);
    mix(p, if light > 110_000 { BLACK } else { WHITE }, 64)
}

/// Fill the top-left `COLUMNS * side` by `ROWS * side` pixels of a top-down
/// BGRA buffer that is `stride` pixels wide.
///
/// The row and the column of the target are tinted. The target itself keeps
/// its colour, inside a frame of black and white: one of the two contrasts
/// with any colour around or below it. Where there is no desktop, `pixel` is
/// None and the block is pure black, without a tint (SC-REQ-608).
///
/// The buffer must hold all of it. `side` is at least 16, as given by
/// `ft_shot_core::loupe::block_side` from 96 DPI up.
pub fn draw(
    out: &mut [u8],
    stride: usize,
    side: usize,
    target: Point,
    pixel: impl Fn(Point) -> Option<Pixel>,
) {
    let out = out.as_chunks_mut::<4>().0;
    let (columns, rows) = (COLUMNS as usize, ROWS as usize);
    let thin = side / 16;
    for (i, at) in samples(target).enumerate() {
        let (column, row) = (i % columns, i / columns);
        let color = match pixel(at) {
            Some(color) if (column == columns / 2) != (row == rows / 2) => mix(color, BAND, 88),
            Some(color) => color,
            None => BLACK,
        };
        let grid = line(color);
        let first = row * side * stride + column * side;
        for y in 0..side {
            let cell = &mut out[first + y * stride..][..side];
            cell.fill(if y < thin { grid } else { color });
            cell[..thin].fill(grid);
        }
    }
    let first = rows / 2 * side * stride + columns / 2 * side;
    for ring in 0..3 * thin {
        let color = if ring < thin { BLACK } else { WHITE };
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

    const UNTOUCHED: Pixel = [9; 4];

    fn color(p: Point) -> Pixel {
        [
            (p.x >> 8) as u8 ^ (p.y >> 4) as u8,
            p.y as u8,
            p.x as u8,
            255,
        ]
    }

    /// The caller's buffer is wider and taller than the magnified pixels.
    fn view(dpi: u32, target: Point, pixel: impl Fn(Point) -> Option<Pixel>) {
        let side = block_side(dpi) as usize;
        let thin = side / 16;
        let (width, height) = (15 * side, 9 * side);
        let stride = width + 3;
        let mut out = UNTOUCHED.repeat(stride * (height + 2));
        draw(&mut out, stride, side, target, &pixel);
        for (i, actual) in out.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i % stride, i / stride);
            if x >= width || y >= height {
                assert_eq!(*actual, UNTOUCHED);
                continue;
            }
            let (column, row) = (x / side, y / side);
            let source = pixel(Point {
                x: target.x - 7 + column as i32,
                y: target.y - 4 + row as i32,
            });
            let (dx, dy) = (x % side, y % side);
            let edge = dx.min(dy).min(side - 1 - dx).min(side - 1 - dy);
            let expected = match (column == 7, row == 4) {
                (true, true) if edge < thin => BLACK,
                (true, true) if edge < 3 * thin => WHITE,
                (true, true) => source.unwrap(),
                (a, b) => {
                    let cell = match source {
                        Some(source) if a || b => mix(source, BAND, 88),
                        Some(source) => source,
                        None => BLACK,
                    };
                    if dx < thin || dy < thin {
                        assert_ne!(line(cell), cell);
                        line(cell)
                    } else {
                        cell
                    }
                }
            };
            assert_eq!(*actual, expected, "{dpi} dpi at {x}, {y}");
        }
    }

    #[test]
    fn every_block_is_one_source_pixel_on_a_grid() {
        for dpi in [96, 106, 120, 144, 168, 192, 288] {
            view(dpi, Point { x: 500, y: 400 }, |p| Some(color(p)));
        }
    }

    #[test]
    fn target_and_grid_stay_visible_on_white_black_and_gray() {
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
