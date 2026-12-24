use super::*;

const WHITE: u32 = 0xffff_ffff;

/// Same numbers on every run.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Lines {
    /// Every line different, of different lengths.
    Text,
    /// A table whose rows differ in one short column.
    Table,
    /// Every line the same.
    Same,
}

/// What lies over the page and does not scroll with it.
#[derive(Clone, Copy, Default)]
struct Chrome {
    head: usize,
    foot: usize,
    /// The page shines through head and foot.
    glass: bool,
    bar: bool,
    side: bool,
    /// It is one row lower while the page is at an odd one.
    jitter: bool,
}

const BARS: Chrome = Chrome {
    head: 40,
    foot: 30,
    glass: false,
    bar: true,
    side: false,
    jitter: false,
};

struct Page {
    width: usize,
    pixels: Vec<u32>,
    chrome: Chrome,
}

const LINE: usize = 16;
const GLYPH: usize = 7;

impl Page {
    fn new(width: usize, height: usize, lines: Lines, seed: u64, chrome: Chrome) -> Self {
        let mut rng = Rng(seed * 7919);
        let glyphs: Vec<Vec<u32>> = (0..48)
            .map(|_| {
                let ink = |_| [WHITE, 0xff20_2020, 0xff90_5040, 0xff40_60a0][rng.below(4)];
                (0..(GLYPH - 1) * 10).map(ink).collect()
            })
            .collect();
        let columns = width / GLYPH;
        let same: Vec<usize> = (0..columns).map(|_| rng.below(48)).collect();
        let mut pixels = vec![WHITE; width * height];
        for top in (4..height.saturating_sub(LINE)).step_by(LINE) {
            // A blank line now and then.
            if lines == Lines::Text && rng.below(9) == 0 {
                continue;
            }
            let end = match lines {
                Lines::Text => columns / 4 + rng.below(columns / 2),
                _ => columns - 4,
            };
            for (column, &same) in same.iter().enumerate().take(end).skip(1) {
                let glyph = match lines {
                    Lines::Text => rng.below(60),
                    Lines::Table if (20..24).contains(&column) => rng.below(48),
                    _ => same,
                };
                // Some are spaces.
                let Some(glyph) = glyphs.get(glyph) else {
                    continue;
                };
                for (y, row) in glyph.chunks(GLYPH - 1).enumerate() {
                    let at = (top + y) * width + column * GLYPH;
                    pixels[at..at + row.len()].copy_from_slice(row);
                }
            }
        }
        Self {
            width,
            pixels,
            chrome,
        }
    }

    fn height(&self) -> usize {
        self.pixels.len() / self.width
    }

    fn view(&self, top: usize, height: usize) -> Vec<u8> {
        let (w, c) = (self.width, self.chrome);
        let mut view = self.pixels[top * w..(top + height) * w].to_vec();
        for (i, pixel) in view.iter_mut().enumerate() {
            let (x, y) = (i % w, i / w);
            if c.side && x < w / 5 {
                let y = y + usize::from(c.jitter && top % 2 == 1);
                *pixel = 0xff33_5577 + ((y * 31 + x / 5 * 7) % 997) as u32;
            }
            if y < c.head || y >= height - c.foot {
                *pixel = if c.glass {
                    (*pixel >> 2 & 0x003f_3f3f) + 0xff80_8080
                } else {
                    0xff12_3456 + ((x / 7 * 13 + y / 3 * 29) % 50) as u32
                };
            }
            if c.bar && x >= w - 10 {
                let thumb = top * height / self.height();
                let on = (thumb..thumb + 30).contains(&y);
                *pixel = if on { 0xff80_8080 } else { 0xfff4_f4f4 };
            }
        }
        bytes(&view)
    }

    /// Whether the picture has the page's own rows between the bars.
    fn check(&self, picture: &[u8], top: usize) {
        let (w, c) = (self.width, self.chrome);
        let from = if c.side { w / 5 } else { 0 };
        let to = if c.bar { w - 10 } else { w };
        let height = picture.len() / (w * 4);
        let page = bytes(&self.pixels);
        for y in c.head..height - c.foot {
            let part = |of: &[u8], y: usize| of[(y * w + from) * 4..(y * w + to) * 4].to_vec();
            assert!(part(picture, y) == part(&page, top + y), "row {y}");
        }
    }
}

fn bytes(pixels: &[u32]) -> Vec<u8> {
    pixels.iter().flat_map(|p| p.to_le_bytes()).collect()
}

fn finish(stitcher: Stitcher) -> (usize, usize, Vec<u8>) {
    let pixels = stitcher.pixels().to_vec();
    (stitcher.width(), stitcher.height(), pixels)
}

const W: usize = 300;
const H: usize = 300;

/// Scrolls to the end in steps of 2 to `most` rows.
fn scroll(lines: Lines, chrome: Chrome, most: usize) {
    for seed in 1..=3 {
        let page = Page::new(W, 1500, lines, seed, chrome);
        let mut rng = Rng(seed);
        let mut stitcher = Stitcher::new(W, H, &page.view(0, H)).unwrap();
        let mut top = 0;
        while top < page.height() - H {
            let left = page.height() - H - top;
            let by = (2 + rng.below(most - 1)).min(left);
            let by = if left - by == 1 { left } else { by };
            top += by;
            assert_eq!(stitcher.feed(&page.view(top, H)), Ok(Step::Added(by)));
            assert_eq!(stitcher.height(), top + H);
        }
        let (width, height, picture) = finish(stitcher);
        assert_eq!((width, height), (W, page.height()));
        page.check(&picture, 0);
        // The bars are there once: at the top of the first, the end of the last.
        let end = page.view(top, H);
        let foot = chrome.foot * W * 4;
        assert!(picture[picture.len() - foot..] == end[end.len() - foot..]);
        let head = chrome.head * W * 4;
        assert!(picture[..head] == page.view(0, H)[..head]);
    }
}

#[test]
fn a_page_of_text_comes_back_pixel_for_pixel() {
    scroll(Lines::Text, Chrome::default(), H * 7 / 10);
}

#[test]
fn bars_that_do_not_scroll_are_there_once() {
    scroll(Lines::Text, BARS, H / 2);
    let side = Chrome { side: true, ..BARS };
    scroll(Lines::Text, side, H / 2);
    let jitter = Chrome {
        jitter: true,
        ..side
    };
    scroll(Lines::Text, jitter, H / 2);
}

#[test]
fn a_side_bar_that_moves_by_itself_is_no_scroll() {
    let chrome = Chrome {
        side: true,
        jitter: true,
        ..BARS
    };
    let page = Page::new(W, 900, Lines::Text, 12, chrome);
    let first = page.view(0, H);
    let mut moved = first.clone();
    let next = page.view(1, H);
    for y in 0..H {
        let side = y * W * 4..(y * W + W / 5) * 4;
        moved[side.clone()].copy_from_slice(&next[side]);
    }
    let mut stitcher = Stitcher::new(W, H, &first).unwrap();
    // There is too little beside it to say that nothing was scrolled.
    assert_eq!(stitcher.feed(&moved), Ok(Step::Lost));
    assert_eq!(stitcher.feed(&page.view(51, H)), Ok(Step::Added(51)));
    assert_eq!(stitcher.feed(&page.view(100, H)), Ok(Step::Added(49)));
}

#[test]
fn a_part_that_scrolls_by_itself_is_no_scroll() {
    let chrome = Chrome { side: true, ..BARS };
    let page = Page::new(W, 900, Lines::Text, 13, chrome);
    let first = page.view(0, H);
    let other = Page::new(W, 900, Lines::Text, 14, Chrome::default());
    // At the left edge, and as text in the middle.
    for (from, to) in [(0, W / 5), (100, 175)] {
        for by in [2, 3, 20, 120] {
            let with = |top: usize| {
                let mut frame = first.clone();
                let part = other.view(top, H);
                for y in 0..H {
                    let at = (y * W + from) * 4..(y * W + to) * 4;
                    frame[at.clone()].copy_from_slice(&part[at]);
                }
                frame
            };
            let mut stitcher = Stitcher::new(W, H, &with(0)).unwrap();
            let step = stitcher.feed(&with(by)).unwrap();
            assert!(matches!(step, Step::Still | Step::Lost), "{by}: {step:?}");
            assert_eq!(stitcher.height(), H);
        }
    }
}

/// The page has its text at the left edge, the bars theirs beside that.
#[test]
fn bars_with_all_they_have_beside_the_text_do_not_stop_it() {
    let text = Page::new(W, 900, Lines::Text, 16, Chrome::default());
    let bars = Page::new(W, 900, Lines::Text, 17, BARS);
    let from = W / 4;
    for (head, foot) in [(24, 0), (0, 24), (40, 30)] {
        let bars = bars.view(0, H);
        let view = |top: usize| {
            let text = text.view(top, H);
            let mut frame = vec![255; W * H * 4];
            for y in 0..H {
                let (of, at) = if y < head || y >= H - foot {
                    (&bars, (y * W + from) * 4..(y + 1) * W * 4)
                } else {
                    (&text, y * W * 4..(y * W + from) * 4)
                };
                frame[at.clone()].copy_from_slice(&of[at]);
            }
            frame
        };
        for by in [2, 3, 40, 100] {
            let mut stitcher = Stitcher::new(W, H, &view(0)).unwrap();
            for top in [by, 2 * by] {
                assert_eq!(
                    stitcher.feed(&view(top)),
                    Ok(Step::Added(by)),
                    "{head} {foot}"
                );
            }
        }
    }
}

/// A frame with something in the pixel at `x`, `y` where `ink` says so. No two
/// numbers look alike.
fn drawn(height: usize, ink: impl Fn(usize, usize) -> Option<usize>) -> Vec<u8> {
    let pixel = |i: usize| {
        let (strip, y) = (i % W * STRIPS / W, i / W);
        let number = ink(strip, y).filter(|_| i % 5 < 3)?;
        // Mixed well, or rows at some distances would nearly be the same.
        let mixed = (number as u32 * 12 + strip as u32).wrapping_mul(0x9e37_79b9);
        let mixed = (mixed ^ mixed >> 15).wrapping_mul(0x85eb_ca6b);
        Some(0xff00_0000 | mixed >> 8)
    };
    let pixels: Vec<_> = (0..W * height).map(|i| pixel(i).unwrap_or(WHITE)).collect();
    bytes(&pixels)
}

/// The side bar goes down the whole frame, the text only a part of it.
#[test]
fn a_long_side_bar_beside_a_short_text_does_not_stop_it() {
    let view = |top: usize| {
        drawn(240, |strip, y| match strip {
            0 => Some(5_000 + y),
            _ => (y + top < 80).then_some(y + top),
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
    for top in [2, 4, 20] {
        let added = top + 240 - stitcher.height();
        assert_eq!(stitcher.feed(&view(top)), Ok(Step::Added(added)));
    }
}

/// Every sixth row of the others is new, so one full strip has more to show.
#[test]
fn full_strips_that_roll_do_not_outweigh_the_others() {
    for (every, rolls) in [(6, 1), (12, 1), (18, 1), (6, 3), (12, 4)] {
        let view = |top: usize| {
            drawn(240, |strip, y| match strip {
                _ if strip < rolls => Some(y + top),
                _ => (y % every == 0).then_some(3_000 + y + top * 1_000),
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        assert_eq!(stitcher.feed(&view(6)), Ok(Step::Lost), "{every} {rolls}");
    }
}

/// A line at the lower edge that shows up at the upper one instead.
#[test]
fn a_line_that_changes_edges_is_no_scroll() {
    // The picture between them can have rows that are alike, or repeat.
    for (alike, every) in [(1, 240), (2, 240), (3, 240), (1, 16), (2, 8)] {
        let view = |by: usize| {
            drawn(240, |_, y| match y {
                20..220 => Some(y / alike % every),
                _ => (220..240).contains(&(y + by)).then_some(5_000 + y + by),
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        let step = stitcher.feed(&view(220)).unwrap();
        assert!(
            matches!(step, Step::Still | Step::Lost),
            "{alike}, {every}: {step:?}"
        );
    }
}

/// Five strips move by one row. There is less on the other seven, but it stays.
#[test]
fn one_row_needs_more_strips_that_move_than_stay() {
    let view = |by: usize| {
        drawn(240, |strip, y| match strip {
            0..5 => Some(1_000 + y + by),
            _ => (y % 2 == 0).then_some(y),
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
    let step = stitcher.feed(&view(1)).unwrap();
    assert!(matches!(step, Step::Still | Step::Lost), "{step:?}");
}

/// The least height there is, and little on the page beside the strip.
#[test]
fn a_low_frame_with_little_on_it_is_told_apart_too() {
    for every in [4, 8, 16] {
        for by in [2, 8, 16] {
            let view = |top: usize| {
                drawn(64, |strip, y| match strip {
                    1 => Some(y + top),
                    _ => (y % every == 0).then_some(3_000 + y + top * 1_000),
                })
            };
            let mut stitcher = Stitcher::new(W, 64, &view(0)).unwrap();
            assert_eq!(stitcher.feed(&view(by)), Ok(Step::Lost), "{every} {by}");
        }
    }
}

/// The page has as little on it, and stays.
#[test]
fn a_strip_that_rolls_beside_little_that_stays_is_no_scroll() {
    for every in [6, 12, 24, 48] {
        let view = |top: usize| {
            drawn(240, |strip, y| match strip {
                1 => Some(5_000 + y + top),
                _ => (y % every == 0).then_some(y),
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        let step = stitcher.feed(&view(8)).unwrap();
        assert!(
            matches!(step, Step::Still | Step::Lost),
            "{every}: {step:?}"
        );
    }
}

/// More of the frame stays than scrolls.
#[test]
fn wide_bars_do_not_hide_that_the_page_went_too_far() {
    let view = |top: usize| {
        drawn(240, |strip, y| match strip {
            0..7 => Some(y),
            _ => Some(5_000 + y + top),
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
    assert_eq!(stitcher.feed(&view(20)), Ok(Step::Added(20)));
    assert_eq!(stitcher.feed(&view(320)), Ok(Step::Lost));
}

/// The side bar goes two rows while the page goes one.
#[test]
fn a_side_bar_that_is_faster_does_not_stop_the_page() {
    let view = |top: usize| {
        drawn(240, |strip, y| match strip {
            0 => Some(5_000 + y + 2 * top),
            _ => Some(y + top),
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
    for top in 1..4 {
        assert_eq!(stitcher.feed(&view(top)), Ok(Step::Added(1)));
    }
}

/// Nearly half of the width, so a single row can not tell which is the page.
#[test]
fn a_wide_side_bar_that_is_faster_is_not_the_page() {
    let view = |top: usize| {
        drawn(240, |strip, y| match strip {
            0..5 => Some(5_000 + y + 2 * top),
            _ => Some(y + top),
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
    for (top, step) in [
        (1, Step::Lost),
        (2, Step::Added(2)),
        (3, Step::Lost),
        (30, Step::Added(28)),
        (10, Step::Behind),
        (40, Step::Added(10)),
    ] {
        assert_eq!(stitcher.feed(&view(top)), Ok(step), "{top}");
    }
    let page = drawn(280, |strip, y| (strip > 4).then_some(y));
    assert!(beside(&finish(stitcher).2) == beside(&page));
}

/// The strips of the picture between them change one after the other, so each
/// of them looks nearly the same two rows further on.
#[test]
fn bands_around_a_picture_of_steps_are_no_scroll() {
    let view = |by: usize| {
        drawn(240, |strip, y| match y {
            40..200 => Some((y + strip) / 12),
            _ => Some(5_000 + y + by),
        })
    };
    for by in [2, 3, 5] {
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        let step = stitcher.feed(&view(by)).unwrap();
        assert!(matches!(step, Step::Still | Step::Lost), "{by}: {step:?}");
    }
}

/// Up by 60 rows or down by 180: the page is there twice.
#[test]
fn a_page_that_starts_again_can_have_gone_either_way() {
    for end in [360, 384, 400] {
        let twice = |top: usize| {
            drawn(240, |_, y| {
                let p = y + top;
                Some(if (240..end).contains(&p) { p - 240 } else { p })
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &twice(180)).unwrap();
        assert_eq!(stitcher.feed(&twice(0)), Ok(Step::Lost), "{end}");
    }
}

/// Parts that are there again further down, so there is a shorter way, or one
/// back, that looks right as well. For the last there are two, and one row.
#[test]
fn a_part_that_is_there_twice_does_not_hide_the_long_way() {
    let once = |p: usize| if (240..340).contains(&p) { p - 140 } else { p };
    let back = |p: usize| if (300..440).contains(&p) { p - 300 } else { p };
    let row = |p: usize| match p {
        240..276 => p - 48,
        276..419 => p - 227,
        _ => p,
    };
    let pages: [(&dyn Fn(usize) -> usize, usize); 3] = [(&once, 200), (&back, 200), (&row, 228)];
    for (page, by) in pages {
        let view = |top: usize| drawn(240, |_, y| Some(page(y + top)));
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        assert_eq!(stitcher.feed(&view(by)), Ok(Step::Lost));
    }
}

/// One line across the frame is no side bar, however many strips it is in and
/// also if there is a real one.
#[test]
fn a_line_that_stays_does_not_hide_a_lost_page() {
    for (bar, high) in [(4, 1), (5, 1), (4, 6)] {
        let view = |top: usize| {
            drawn(240, |strip, y| match strip {
                0..4 => Some(y + top),
                _ if strip < bar => Some(5_000 + y),
                _ => (120..120 + high).contains(&y).then_some(5_000 + y),
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        // More than a rule in this many strips, and it is not taken at all.
        let step = if high == 1 {
            Step::Added(20)
        } else {
            Step::Lost
        };
        assert_eq!(stitcher.feed(&view(20)), Ok(step));
        assert_eq!(stitcher.feed(&view(400)), Ok(Step::Lost), "{bar}, {high}");
    }
}

/// Many short ways that look right first, and the long one has fewer votes.
#[test]
fn a_way_that_was_not_looked_at_is_not_ruled_out() {
    let page = |p: usize| match p {
        240..345 => 120 + (6 - (p - 240) / 15) * 15 + (p - 240) % 15,
        348..468 => p - 348,
        _ => p,
    };
    let view = |top: usize| drawn(240, |_, y| Some(page(y + top)));
    let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
    assert_eq!(stitcher.feed(&view(228)), Ok(Step::Lost));
}

/// Something floats over the lower or the upper end of a third of the page.
#[test]
fn what_floats_over_a_part_of_the_page_is_there_once() {
    // Whether it is there at a row of the frame, and at one of the picture.
    type Over = fn(usize) -> bool;
    let floats: [(Over, Over, usize); 2] = [
        (|y| y >= 160, |y| y >= 260, 100),
        (|y| y < 80, |y| y < 80, 0),
    ];
    for (frame, picture, gone) in floats {
        let view = |top: usize| {
            drawn(240, |strip, y| {
                Some(if strip < 4 && frame(y) {
                    5_000 + y
                } else {
                    y + top
                })
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        assert_eq!(stitcher.feed(&view(100)), Ok(Step::Added(100)));
        let whole = drawn(340, |strip, y| {
            Some(if strip < 4 && picture(y) {
                5_000 + y - gone
            } else {
                y
            })
        });
        assert!(finish(stitcher).2 == whole, "{gone}");
    }
}

/// One thing floats low on the left and another high on the right. No row is
/// free of both, so each side has its own. After the longest way that is the
/// first or the last one there is, and there may be nothing on it.
#[test]
fn what_floats_on_both_sides_is_there_once() {
    for (by, every) in [(100, 1), (120, 1), (140, 1), (160, 1), (100, 4), (160, 4)] {
        let page = |p: usize| (p % every == 1 % every).then_some(p);
        let view = |top: usize| {
            drawn(240, |strip, y| {
                let over = strip == 0 && y >= 160 || strip == 11 && y < 80;
                over.then_some(5_000 + y).or_else(|| page(y + top))
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        for times in 1..=2 {
            assert_eq!(stitcher.feed(&view(times * by)), Ok(Step::Added(by)));
        }
        let end = 2 * by;
        let whole = drawn(240 + end, |strip, y| match strip {
            0 if y >= 160 + end => Some(5_000 + y - end),
            11 if y < 80 => Some(5_000 + y),
            _ => page(y),
        });
        assert!(finish(stitcher).2 == whole, "{by}, {every}");
    }
}

/// All that both frames share is there twice, so it has no vote. What has one
/// is a shorter way, which fits for the most part or from end to end.
#[test]
fn a_part_that_follows_itself_does_not_hide_the_long_way() {
    let twice = |p: usize| if (240..360).contains(&p) { p - 120 } else { p };
    let often = |p: usize| if p >= 60 { 60 + (p - 60) % 120 } else { p };
    let pages: [&dyn Fn(usize) -> usize; 2] = [&twice, &often];
    for page in pages {
        let view = |top: usize| drawn(240, |_, y| Some(page(y + top)));
        // Down and up again.
        for (from, to) in [(0, 180), (180, 0)] {
            let mut stitcher = Stitcher::new(W, 240, &view(from)).unwrap();
            assert_eq!(stitcher.feed(&view(to)), Ok(Step::Lost), "{from}");
        }
    }
}

/// Something floats in the middle, over all of the page or a part of it. What
/// was below it before or comes up above it later is the page.
#[test]
fn what_floats_in_the_middle_does_not_hide_the_page() {
    for (from, high) in [(0, 20), (0, 40), (9, 20), (9, 60), (11, 100)] {
        for by in [15, 50, 90] {
            let over = |strip: usize, y: usize| strip >= from && (100..100 + high).contains(&y);
            let view = |top: usize| {
                drawn(240, |strip, y| {
                    Some(if over(strip, y) { 5_000 + y } else { y + top })
                })
            };
            let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
            for times in 1..=8 {
                let step = stitcher.feed(&view(times * by));
                assert_eq!(step, Ok(Step::Added(by)), "{from}, {high}, {by}");
            }
            let height = 240 + 8 * by;
            let page = drawn(height, |_, y| Some(y));
            let picture = finish(stitcher).2;
            // All that was in a frame without anything over it, at some time.
            for y in 0..height {
                let seen = (0..=8).map(|times| y.wrapping_sub(times * by));
                let row = |of: &[u8]| of[y * W * 4..(y + 1) * W * 4].to_vec();
                if seen.filter(|y| *y < 240).any(|y| !over(11, y)) {
                    assert!(row(&picture) == row(&page), "{from}, {high}, {by}, row {y}");
                }
            }
        }
    }
}

/// Blank or not, over all or a part of the page, and all of that comes up.
#[test]
fn what_is_blank_in_the_middle_does_not_hide_the_page() {
    for (from, to, every) in [(0, 12, 1), (4, 8, 1), (4, 5, 1), (4, 8, 3)] {
        let page = |p: usize| p.is_multiple_of(every).then_some(p);
        let view = |top: usize| {
            drawn(240, |strip, y| {
                let over = (from..to).contains(&strip) && (100..120).contains(&y);
                page(y + top).filter(|_| !over)
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        for times in 1..=4 {
            assert_eq!(stitcher.feed(&view(times * 40)), Ok(Step::Added(40)));
        }
        assert!(!stitcher.covered());
        assert!(
            finish(stitcher).2 == drawn(400, |_, y| page(y)),
            "{from}, {every}"
        );
    }
}

/// It is known as long as something is over a part of the page in all frames,
/// and for good if that part went away with it.
#[test]
fn a_part_that_never_came_up_is_known() {
    for (from, ink) in [(0, true), (8, true), (8, false)] {
        let view = |top: usize| {
            drawn(240, |strip, y| {
                let over = strip >= from && (100..160).contains(&y);
                (ink || !over).then_some(if over { 5_000 + y } else { y + top })
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        let steps = [
            (30, true),
            (60, false),
            (90, false),
            // From here on it is over rows that only the last frame has.
            (210, true),
            (240, true),
            (400, true),
            (420, true),
        ];
        for (top, covered) in steps {
            let by = top + 240 - stitcher.height();
            assert_eq!(stitcher.feed(&view(top)), Ok(Step::Added(by)));
            assert_eq!(stitcher.covered(), covered, "{from}, {ink}, {top}");
        }
    }
    // Bars at the edges are over the page in every frame, and that is fine.
    let bars = Page::new(W, 1500, Lines::Text, 21, BARS);
    let mut stitcher = Stitcher::new(W, H, &bars.view(0, H)).unwrap();
    for top in [10, 20, 90, 100] {
        assert!(matches!(
            stitcher.feed(&bars.view(top, H)),
            Ok(Step::Added(_))
        ));
        assert!(!stitcher.covered(), "{top}");
    }
}

/// Every row of it is the same, so both frames have the same over the page.
#[test]
fn what_is_the_same_in_all_its_rows_is_known_too() {
    for from in [0, 8] {
        let view = |top: usize| {
            drawn(240, |strip, y| {
                let over = strip >= from && (100..160).contains(&y);
                Some(if over { 5_000 } else { y + top })
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        for (top, covered) in [(30, true), (60, false), (90, false)] {
            assert_eq!(stitcher.feed(&view(top)), Ok(Step::Added(30)));
            assert_eq!(stitcher.covered(), covered, "{from}, {top}");
        }
        assert!(finish(stitcher).2[..190 * W * 4] == drawn(190, |_, y| Some(y)));
    }
}

/// It is over nothing that the old frame had, only over what came with the new
/// one. Rows of the same colour are no different.
#[test]
fn what_floats_over_the_new_rows_only_is_known_too() {
    for blank in [false, true] {
        let view = |top: usize| {
            drawn(240, |_, y| match y {
                180..210 => (!blank).then_some(5_000 + y),
                _ => Some(y + top),
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        assert!(!stitcher.covered());
        assert_eq!(stitcher.feed(&view(80)), Ok(Step::Added(80)));
        assert!(stitcher.covered(), "{blank}");
        // What was under it comes up, and nothing new goes there.
        assert_eq!(stitcher.feed(&view(110)), Ok(Step::Added(30)));
        assert!(!stitcher.covered(), "{blank}");
        let whole = drawn(290, |_, y| Some(y));
        assert!(finish(stitcher).2[..290 * W * 4] == whole, "{blank}");
    }
}

/// A few rows each time, and none of them comes up again.
#[test]
fn what_goes_away_covered_adds_up() {
    let view = |top: usize| {
        drawn(240, |_, y| {
            Some(if (4..34).contains(&y) {
                5_000 + y
            } else {
                y + top
            })
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(200)).unwrap();
    for times in 1..=4 {
        assert_eq!(stitcher.feed(&view(200 + 10 * times)), Ok(Step::Added(10)));
    }
    assert!(stitcher.covered());
}

/// Six rows went away, and ten are still there. Neither is much by itself.
#[test]
fn what_is_gone_and_what_is_still_covered_count_together() {
    let view = |top: usize| {
        drawn(240, |_, y| {
            Some(if (4..24).contains(&y) {
                5_000 + y
            } else {
                y + top
            })
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(200)).unwrap();
    assert_eq!(stitcher.feed(&view(210)), Ok(Step::Added(10)));
    assert!(stitcher.covered());
}

/// A side bar twice as wide as the page. One strip that rolls is no page.
#[test]
fn a_narrow_page_beside_a_wide_bar_is_not_taken_for_still() {
    for (from, step) in [(8, Step::Lost), (9, Step::Lost), (11, Step::Still)] {
        let view = |top: usize| {
            drawn(240, |strip, y| {
                Some(if strip < from { 5_000 + y } else { y + top })
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        assert_eq!(stitcher.feed(&view(30)), Ok(step), "{from}");
    }
}

/// The same bar, and nothing of the page is left in the frame.
#[test]
fn a_narrow_page_that_is_gone_is_not_taken_for_still() {
    let view = |top: usize| {
        drawn(240, |strip, y| {
            Some(if strip < 9 { 5_000 + y } else { y + top })
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
    assert_eq!(stitcher.feed(&view(1_000)), Ok(Step::Lost));
    assert_eq!(stitcher.feed(&view(0)), Ok(Step::Still));
    // It is low instead, a quarter of the frame.
    let view = |top: usize| drawn(240, |_, y| Some(if y < 180 { 5_000 + y } else { y + top }));
    let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
    assert_eq!(stitcher.feed(&view(60)), Ok(Step::Lost));
}

/// Two kinds of rows, one after the other, so it looks the same two rows on.
#[test]
fn a_pattern_over_the_page_is_known_too() {
    let view = |top: usize| {
        drawn(240, |_, y| match y {
            100..140 => Some(5_000 + y % 2),
            _ => Some(y + top),
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
    assert_eq!(stitcher.feed(&view(10)), Ok(Step::Added(10)));
    assert!(stitcher.covered());
}

/// Four strips show only forty rows of it, and it went sixty.
#[test]
fn a_gap_in_strips_that_show_little_of_the_page_is_known() {
    for (by, covered) in [(60, true), (30, false)] {
        let view = |top: usize| {
            drawn(240, |strip, y| {
                let bar = strip >= 8 && !(100..140).contains(&y);
                Some(if bar { 5_000 + y } else { y + top })
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        assert_eq!(stitcher.feed(&view(by)), Ok(Step::Added(by)));
        assert_eq!(stitcher.covered(), covered, "{by}");
    }
}

/// Twelve rows that are alike, at the top of one frame and at the bottom of the
/// other. The bar beside them does not make them twelve different ones.
#[test]
fn a_bar_beside_it_does_not_prove_another_way() {
    for bar in [0, 1] {
        let view = |top: usize| {
            drawn(240, |strip, y| {
                Some(match y + top {
                    _ if strip < bar => 5_000 + y,
                    0..12 | 258..270 => 9_000,
                    p => p,
                })
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        assert_eq!(stitcher.feed(&view(30)), Ok(Step::Added(30)), "{bar}");
    }
}

/// Every row has one colour, and each has another.
#[test]
fn a_shaded_ground_over_the_page_is_known_too() {
    let view = |top: usize| {
        let mut view = drawn(240, |_, y| Some(y + top));
        for y in 100..140 {
            for pixel in view[y * W * 4..(y + 1) * W * 4].as_chunks_mut::<4>().0 {
                *pixel = [y as u8, 40, 90, 255];
            }
        }
        view
    };
    let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
    assert_eq!(stitcher.feed(&view(10)), Ok(Step::Added(10)));
    assert!(stitcher.covered());
}

/// One other pixel in the strip, far from what is over the page. The strip is
/// no longer taken apart, but a part of the page is missing as before.
#[test]
fn a_change_elsewhere_does_not_hide_that_something_is_covered() {
    for odd in [false, true] {
        let view = |top: usize| {
            drawn(240, |strip, y| match (strip, y) {
                (0, 100..160) => Some(5_000 + y),
                (0, 50) if odd && top == 30 => Some(9_000),
                _ => Some(y + top),
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        assert_eq!(stitcher.feed(&view(30)), Ok(Step::Added(30)));
        assert!(stitcher.covered(), "{odd}");
    }
}

/// The page is blank right above and below it, so only that tells where it is.
#[test]
fn what_is_between_blank_rows_is_known_too() {
    let view = |top: usize| {
        drawn(240, |_, y| match (y, y + top) {
            (100..160, _) => Some(5_000),
            (_, 100..130 | 160..190) => None,
            (_, p) => Some(p),
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
    assert_eq!(stitcher.feed(&view(30)), Ok(Step::Added(30)));
    assert!(stitcher.covered());
}

/// The page is taken, and what is beside it has a gap.
#[test]
fn what_goes_its_own_way_beside_the_page_is_known() {
    for (strips, by) in [(5, 2), (2, 2), (5, 1)] {
        let view = |top: usize| {
            drawn(240, |strip, y| {
                Some(if strip < strips {
                    5_000 + y + by * top
                } else {
                    y + top
                })
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        assert_eq!(stitcher.feed(&view(30)), Ok(Step::Added(30)));
        assert_eq!(stitcher.covered(), by > 1, "{strips}, {by}");
    }
}

/// Bars that are higher than the page between them.
#[test]
fn a_low_page_under_a_high_bar_is_not_taken_for_still() {
    for (bar, by) in [(130, 30), (180, 30), (180, 20), (190, 10)] {
        let view = |top: usize| drawn(240, |_, y| Some(if y < bar { 5_000 + y } else { y + top }));
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        assert_eq!(stitcher.feed(&view(by)), Ok(Step::Lost), "{bar}, {by}");
    }
}

/// Seven strips show another page, and five went a short way.
#[test]
fn a_part_that_is_slower_is_not_the_page() {
    let view = |far: usize, near: usize| {
        drawn(240, |strip, y| {
            Some(if strip < 7 { y + far } else { 5_000 + y + near })
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(0, 0)).unwrap();
    assert_eq!(stitcher.feed(&view(240, 30)), Ok(Step::Lost));
}

/// The head and the foot of some strips leave a gap, but not the others. They
/// can be blank.
#[test]
fn bars_that_hide_a_part_in_both_frames_are_no_overlap() {
    for (strips, blank) in [(7, false), (5, true)] {
        let view = |top: usize| {
            drawn(240, |strip, y| {
                let bar = strip < strips && !(60..180).contains(&y);
                match bar {
                    true => (!blank).then_some(5_000 + y),
                    false => Some(y + top),
                }
            })
        };
        for (by, step) in [
            (140, Step::Lost),
            (121, Step::Lost),
            (120, Step::Added(120)),
        ] {
            let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
            assert_eq!(stitcher.feed(&view(by)), Ok(step), "{by}, {blank}");
        }
    }
}

/// Only a head, or only a foot, and the page went further than what it leaves.
#[test]
fn one_bar_can_hide_a_part_in_both_frames() {
    for (bar, blank) in [
        (0..100, false),
        (140..240, false),
        (0..100, true),
        (140..240, true),
    ] {
        let view = |top: usize| {
            drawn(240, |strip, y| match strip < 5 && bar.contains(&y) {
                true => (!blank).then_some(5_000 + y),
                false => Some(y + top),
            })
        };
        for (by, step) in [(180, Step::Lost), (140, Step::Added(140))] {
            let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
            assert_eq!(stitcher.feed(&view(by)), Ok(step), "{bar:?}, {by}, {blank}");
        }
    }
}

/// What both frames share is there twice, and the same ten rows four times in
/// it.
#[test]
fn a_part_that_repeats_in_itself_does_not_hide_the_long_way() {
    let page = |p: usize| match p {
        40..80 => 1_000 + p % 10,
        80..200 => 2_000 + p - 80,
        200..240 | 360..400 => 1_000 + p % 10,
        240..360 => 2_000 + p - 240,
        _ => p,
    };
    let view = |top: usize| drawn(240, |_, y| Some(page(y + top)));
    let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
    assert_eq!(stitcher.feed(&view(200)), Ok(Step::Lost));
}

/// A bar at the top does not tell that the blank page below it stayed.
#[test]
fn text_that_comes_up_on_a_blank_page_is_not_overlooked() {
    let view = |text: bool| {
        drawn(240, |strip, y| {
            let new = text && strip < 4 && (190..230).contains(&y);
            (y < 24 || new).then_some(5_000 + y)
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(false)).unwrap();
    assert_eq!(stitcher.feed(&view(true)), Ok(Step::Lost));
}

/// A bar over all but one strip, which has something of its own at the top or
/// at the bottom.
#[test]
fn a_bar_over_the_others_does_not_cut_a_strip_short() {
    let over = |strip: usize, y: usize, low: bool| match (strip, low) {
        (11, true) => y < 90,
        (11, false) => y >= 150,
        (_, true) => y >= 220,
        (_, false) => y < 20,
    };
    for low in [true, false] {
        let view = |top: usize| {
            drawn(240, |strip, y| {
                Some(if over(strip, y, low) {
                    5_000 + y
                } else {
                    y + top
                })
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        assert_eq!(stitcher.feed(&view(140)), Ok(Step::Added(140)));
        let whole = drawn(380, |strip, y| {
            // What is at the top is from the first frame, the rest from the last.
            let at = if low == (strip == 11) {
                y
            } else {
                y.wrapping_sub(140)
            };
            Some(if at < 240 && over(strip, at, low) {
                5_000 + at
            } else {
                y
            })
        });
        assert!(finish(stitcher).2 == whole, "{low}");
    }
}

/// Twelve votes for the long way, from a strip that did not go it.
#[test]
fn votes_from_elsewhere_do_not_hide_the_long_way() {
    let view = |top: usize| {
        drawn(240, |strip, y| {
            Some(match (strip, y + top) {
                (0..11, p @ 240..360) => p - 120,
                (0..11, p) => p,
                _ if top == 180 && y < 12 => 5_180 + y,
                _ => 5_000 + 2 * top + y,
            })
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
    assert_eq!(stitcher.feed(&view(180)), Ok(Step::Lost));
}

/// The same beside something that moves by itself: that fits neither way.
#[test]
fn what_moves_beside_it_does_not_hide_that_a_part_is_there_twice() {
    // Parts of 40 rows each.
    let parts = [0, 1, 2, 3, 1, 0, 0, 1, 2, 3];
    for beside in [11, 9] {
        let view = |top: usize| {
            drawn(240, |strip, y| {
                let p = y + top;
                Some(if strip < beside {
                    parts[p / 40] * 40 + p % 40
                } else {
                    5_000 + 2 * top + y
                })
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        assert_eq!(stitcher.feed(&view(160)), Ok(Step::Lost), "{beside}");
    }
}

/// High bars, little on the page, and a line across the middle of it.
#[test]
fn a_line_across_the_page_does_not_hide_that_it_went_too_far() {
    for line in [120..121, 118..126, 114..126, 108..132] {
        let view = |top: usize| {
            drawn(240, |_, y| match y {
                0 | 239 => Some(5_000 + y + top),
                1..=45 | 195..=238 => Some(9_000 + y),
                _ if line.contains(&y) => Some(9_000 + y),
                _ => (y + top).is_multiple_of(4).then_some(y + top),
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        // With a higher one the bars are more than all that goes along.
        let step = if line.len() < PROOF {
            Step::Added(20)
        } else {
            Step::Lost
        };
        assert_eq!(stitcher.feed(&view(20)), Ok(step), "{line:?}");
        assert_eq!(stitcher.feed(&view(400)), Ok(Step::Lost), "{line:?}");
    }
}

/// Two halves side by side, and none is wider than the other.
#[test]
fn two_halves_with_their_own_pace_are_no_page() {
    let view = |top: usize| {
        drawn(240, |strip, y| {
            let p = if strip < 6 { y + top } else { y + 2 * top };
            (20..220).contains(&p).then_some(p)
        })
    };
    for by in [1, 2, 10] {
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        assert_eq!(stitcher.feed(&view(by)), Ok(Step::Lost), "{by}");
    }
}

/// The side bar has text on every row, the page only on every third.
#[test]
fn a_page_with_little_on_it_is_not_outvoted() {
    let view = |top: usize| {
        drawn(240, |strip, y| match (strip, y + top) {
            (0..5, _) => Some(5_000 + y + 2 * top),
            (_, p) => p.is_multiple_of(3).then_some(p),
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
    for by in [3, 20, 7] {
        let top = stitcher.height() - 240 + by;
        assert_eq!(stitcher.feed(&view(top)), Ok(Step::Added(by)));
        // One row could be the side bar, which went two.
        assert_eq!(stitcher.feed(&view(top + 1)), Ok(Step::Lost));
        assert_eq!(stitcher.feed(&view(top + 2)), Ok(Step::Added(2)));
    }
    let end = stitcher.height();
    let page = drawn(end, |strip, y| {
        (strip > 4 && y.is_multiple_of(3)).then_some(y)
    });
    assert!(beside(&finish(stitcher).2) == beside(&page));
}

/// What is right of the first five strips.
fn beside(of: &[u8]) -> Vec<u8> {
    let rows = of.chunks(W * 4);
    rows.flat_map(|row| row[W * 5 / STRIPS * 4..].to_vec())
        .collect()
}

/// A caret or a hint in the blank part, that comes and goes.
#[test]
fn something_small_in_the_blank_is_no_scroll() {
    let view = |hint: bool| {
        drawn(240, |strip, y| match (strip, y) {
            (_, 0..100) => Some(y),
            (0, 160..176) if hint => Some(5_000 + y),
            _ => None,
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(false)).unwrap();
    assert_eq!(stitcher.feed(&view(true)), Ok(Step::Still));
    let mut stitcher = Stitcher::new(W, 240, &view(true)).unwrap();
    assert_eq!(stitcher.feed(&view(false)), Ok(Step::Still));
}

/// A clock above, a counter below, and the page in between is another one.
#[test]
fn bars_with_something_new_in_them_do_not_hide_a_lost_page() {
    let view = |top: usize| {
        drawn(240, |_, y| match y {
            0 | 239 => Some(5_000 + y + top),
            1..40 | 200..239 => Some(9_000 + y),
            _ => (y + top).is_multiple_of(4).then_some(y + top),
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
    assert_eq!(stitcher.feed(&view(20)), Ok(Step::Added(20)));
    assert_eq!(stitcher.feed(&view(400)), Ok(Step::Lost));
}

/// It is only in one strip that the rows show how far the page went back.
#[test]
fn a_short_part_that_repeats_does_not_outvote_the_page() {
    let view = |top: usize| {
        drawn(240, |strip, y| {
            let p = y + top;
            let k = if (240..288).contains(&p) { p - 240 } else { p };
            Some(if strip == 0 || k < 48 {
                k
            } else {
                1_000 + k / 2
            })
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(80)).unwrap();
    assert_eq!(stitcher.feed(&view(0)), Ok(Step::Lost));
}

/// Rows of one colour each, so none of them has anything on it.
#[test]
fn another_shade_beside_a_strip_that_rolls_is_no_scroll() {
    let view = |top: usize, shade: u32| {
        let strip = drawn(240, |strip, y| (strip == 0).then_some(y + top));
        let mut frame = strip;
        for (i, pixel) in frame.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if i % W >= W / STRIPS {
                *pixel = (0xff00_0000 | ((i / W) as u32) << shade).to_le_bytes();
            }
        }
        frame
    };
    let mut stitcher = Stitcher::new(W, 240, &view(0, 0)).unwrap();
    assert_eq!(stitcher.feed(&view(6, 16)), Ok(Step::Lost));
}

/// The others have a ground that gets darker from row to row, and stays.
#[test]
fn a_strip_that_rolls_beside_a_shaded_ground_is_no_scroll() {
    let view = |top: usize| {
        let mut frame = drawn(240, |strip, y| (strip == 0).then_some(y + top));
        for (i, pixel) in frame.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if i % W >= W / STRIPS {
                *pixel = (0xff00_0000 | (i / W) as u32).to_le_bytes();
            }
        }
        frame
    };
    for by in [8, 100, 200] {
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        let step = stitcher.feed(&view(by)).unwrap();
        assert!(matches!(step, Step::Still | Step::Lost), "{by}: {step:?}");
    }
}

/// The same ground, with a band across it that rolls.
#[test]
fn a_band_that_rolls_on_a_shaded_ground_is_no_scroll() {
    for by in [2, 8, 20] {
        let view = |top: usize| {
            let mut frame = drawn(240, |_, y| (100..140).contains(&y).then_some(y + top));
            for (i, pixel) in frame.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                if !(100..140).contains(&(i / W)) {
                    *pixel = (0xff00_0000 | (i / W) as u32).to_le_bytes();
                }
            }
            frame
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        let step = stitcher.feed(&view(by)).unwrap();
        assert!(matches!(step, Step::Still | Step::Lost), "{by}: {step:?}");
    }
}

/// A white page and a black one have nothing but a line in common.
#[test]
fn a_line_on_a_page_of_another_colour_is_no_overlap() {
    for by in [60, 120, 180] {
        let view = |top: usize, ground: u8| {
            let line = by..by + 16;
            let mut frame = drawn(240, |_, y| line.contains(&(y + top)).then_some(y + top));
            for (i, pixel) in frame.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                if !line.contains(&(i / W + top)) {
                    *pixel = [ground, ground, ground, 255];
                }
            }
            frame
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0, 255)).unwrap();
        assert_eq!(stitcher.feed(&view(by, 0)), Ok(Step::Lost), "{by}");
    }
}

/// Two lines in common, far apart, are not more of an overlap than one.
#[test]
fn two_lines_on_a_page_of_another_colour_are_no_overlap() {
    let view = |top: usize, ground: u8| {
        let line = |p: usize| (60..68).contains(&p) || (232..240).contains(&p);
        let mut frame = drawn(240, |_, y| line(y + top).then_some(y + top));
        for (i, pixel) in frame.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if !line(i / W + top) {
                *pixel = [ground, ground, ground, 255];
            }
        }
        frame
    };
    let mut stitcher = Stitcher::new(W, 240, &view(0, 255)).unwrap();
    assert_eq!(stitcher.feed(&view(60, 0)), Ok(Step::Lost));
}

/// The side bar is slower, so it has an overlap when the page has none left.
#[test]
fn a_slow_side_bar_does_not_speak_for_a_page_that_is_gone() {
    let view = |top: usize| {
        drawn(240, |strip, y| match (strip, y) {
            (0, _) => Some(5_000 + y + top / 2),
            (_, 40..200) => Some(y + top),
            _ => None,
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
    assert_eq!(stitcher.feed(&view(400)), Ok(Step::Lost));
}

/// A table whose rows are alike went 24 rows. Something small went 8.
#[test]
fn a_table_does_not_follow_what_moves_beside_it() {
    let view = |top: usize, small: usize| {
        drawn(240, |strip, y| match strip {
            0 if (100..112).contains(&(y + small)) => Some(9_000 + y + small),
            0 => Some(20_000 + top * 1_000 + y),
            _ => Some((y + top) % 16),
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(0, 0)).unwrap();
    let step = stitcher.feed(&view(24, 8)).unwrap();
    assert!(matches!(step, Step::Still | Step::Lost), "{step:?}");
}

/// Two rows are the only ones that are there once, and in all strips.
#[test]
fn two_rows_are_no_proof_however_wide_they_are() {
    let view = |top: usize| {
        drawn(240, |_, y| {
            let p = y + top;
            let k = if (224..264).contains(&p) { p - 224 } else { p };
            Some(if k == 20 { 9_000 } else { k / 2 })
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(40)).unwrap();
    let step = stitcher.feed(&view(0)).unwrap();
    assert!(!matches!(step, Step::Added(_)), "{step:?}");
}

/// Little text between bars, and all of it is new.
#[test]
fn a_page_with_much_blank_between_its_bars_can_go_too_far() {
    let view = |page: usize| {
        drawn(240, |_, y| match y {
            0..40 | 210.. => Some(9_000 + y),
            60..124 => Some(page + y),
            _ => None,
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(1_000)).unwrap();
    assert_eq!(stitcher.feed(&view(2_000)), Ok(Step::Lost));
}

/// Only the side bar reaches the lower end.
#[test]
fn a_long_side_bar_does_not_hide_that_a_short_page_is_another() {
    let view = |page: usize| {
        drawn(240, |strip, y| match strip {
            0 => Some(y),
            _ => (y < 80).then_some(1_000 * page + y),
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(1)).unwrap();
    assert_eq!(stitcher.feed(&view(2)), Ok(Step::Lost));
}

/// The lines between the columns are the same in every row.
#[test]
fn the_lines_of_a_table_do_not_hide_that_it_went_too_far() {
    let view = |page: usize| {
        drawn(240, |strip, y| match strip {
            0..8 => Some(7),
            _ => Some(1_000 * page + y),
        })
    };
    let mut stitcher = Stitcher::new(W, 240, &view(1)).unwrap();
    assert_eq!(stitcher.feed(&view(2)), Ok(Step::Lost));
}

/// Together they go from edge to edge, and still the page between them stays.
#[test]
fn bands_that_roll_at_both_edges_are_no_scroll() {
    for band in [20, 40, 55] {
        let view = |by: usize| {
            drawn(240, |_, y| match y {
                _ if y < band || y >= 240 - band => Some(5_000 + y + by),
                _ => Some(y),
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        for by in [2, 4, 6] {
            let step = stitcher.feed(&view(by)).unwrap();
            assert!(matches!(step, Step::Still | Step::Lost), "{band}: {step:?}");
        }
        assert_eq!(stitcher.height(), 240);
    }
}

/// One strip rolls, and all the others show something else.
#[test]
fn a_new_page_beside_a_strip_that_rolls_is_no_scroll() {
    for by in [2, 40, 120, 200] {
        let view = |top: usize| {
            drawn(240, |strip, y| match strip {
                1 => Some(y + top),
                _ => Some(3_000 + y + top * 1_000),
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(0)).unwrap();
        assert_eq!(stitcher.feed(&view(by)), Ok(Step::Lost));
    }
}

/// A side bar full of things beside a page with little on it.
#[test]
fn a_side_bar_does_not_hide_that_the_page_went_too_far() {
    for bars in [0, 30] {
        let view = |page: usize| {
            drawn(240, |strip, y| match strip {
                0..3 => Some(y),
                _ if y < bars || y >= 240 - bars => Some(500 + y),
                _ => (y % 4 == 0).then_some(1_000 * page + y),
            })
        };
        let mut stitcher = Stitcher::new(W, 240, &view(1)).unwrap();
        assert_eq!(stitcher.feed(&view(2)), Ok(Step::Lost), "{bars}");
    }
}

/// Two lists that roll, with a title between them, in the middle of a page.
#[test]
fn lists_that_roll_around_a_title_are_no_scroll() {
    let view = |by: usize| {
        drawn(1_300, |_, y| match y {
            500..620 | 680..800 => Some(5_000 + y + by),
            _ => Some(y),
        })
    };
    let mut stitcher = Stitcher::new(W, 1_300, &view(0)).unwrap();
    assert_eq!(stitcher.feed(&view(2)), Ok(Step::Still));
}

/// The strip with the evidence mostly stays, so its evidence does not count.
#[test]
fn a_strip_that_is_left_out_proves_nothing() {
    let view = |by: usize| {
        drawn(202, |strip, y| match strip {
            0 => (y + by == 2).then_some(9_000),
            1 if y < 160 => Some(y),
            1 => Some(1_000 + y + by),
            _ => None,
        })
    };
    let mut stitcher = Stitcher::new(W, 202, &view(0)).unwrap();
    let step = stitcher.feed(&view(2)).unwrap();
    assert!(matches!(step, Step::Still | Step::Lost), "{step:?}");
}

/// The two frames share no part of the page, only a line that is in both.
#[test]
fn one_line_in_common_is_no_overlap() {
    let page = Page::new(W, 1600, Lines::Text, 15, Chrome::default());
    let line: Vec<u8> = (0..W as u32)
        .flat_map(|x| (0xff00_0000 | (x * 7919)).to_le_bytes())
        .collect();
    for thick in [1, 2, 5] {
        let mut old = page.view(0, H);
        let mut new = page.view(900, H);
        for y in 0..thick {
            // Each row of it is different.
            let mut row = line.clone();
            row.rotate_left(y * 4);
            old[(H - thick + y) * W * 4..][..W * 4].copy_from_slice(&row);
            new[y * W * 4..][..W * 4].copy_from_slice(&row);
        }
        let mut stitcher = Stitcher::new(W, H, &old).unwrap();
        assert_eq!(stitcher.feed(&new), Ok(Step::Lost), "{thick}");
        assert!(finish(stitcher).2 == old);
    }
}

#[test]
fn the_first_frame_has_to_be_within_the_limits_too() {
    // Never touched, so the system does not have to find the memory.
    let large = vec![0; (MAX_BYTES / 4 / 16_384 + 1) * 16_384 * 4];
    let height = large.len() / 4 / 16_384;
    let first = Stitcher::new(16_384, height, &large);
    assert_eq!(first.err(), Some(Error::Size));
    let high = Stitcher::new(1, MAX_ROWS + 1, &large[..(MAX_ROWS + 1) * 4]);
    assert_eq!(high.err(), Some(Error::Size));
}

#[test]
fn a_page_that_shines_through_its_bars_is_not_taken_from_them() {
    let glass = Chrome {
        glass: true,
        ..BARS
    };
    scroll(Lines::Text, glass, H * 2 / 5);
}

#[test]
fn rows_that_differ_in_one_column_are_told_apart() {
    scroll(Lines::Table, BARS, H / 2);
}

/// Next to bars that stay, one row can wait for the next one.
#[test]
fn single_rows_at_a_time_add_up() {
    for chrome in [Chrome::default(), BARS] {
        let page = Page::new(W, 700, Lines::Text, 3, chrome);
        let mut stitcher = Stitcher::new(W, H, &page.view(0, H)).unwrap();
        let mut waiting = 0;
        for top in 1..=60 {
            waiting += 1;
            match stitcher.feed(&page.view(top, H)).unwrap() {
                Step::Still => assert_eq!(waiting, 1),
                step => {
                    assert_eq!(step, Step::Added(waiting));
                    waiting = 0;
                }
            }
        }
        assert_eq!(stitcher.height(), H + 60 - waiting);
        page.check(&finish(stitcher).2, 0);
    }
}

#[test]
fn going_back_adds_nothing_and_going_on_continues() {
    let page = Page::new(W, 1600, Lines::Text, 4, BARS);
    let mut stitcher = Stitcher::new(W, H, &page.view(100, H)).unwrap();
    for (top, step) in [
        (100, Step::Still),
        (200, Step::Added(100)),
        (150, Step::Behind),
        // Above the first frame as well: a picture only grows downwards.
        (0, Step::Behind),
        (170, Step::Behind),
        (200, Step::Still),
        (320, Step::Added(120)),
    ] {
        assert_eq!(stitcher.feed(&page.view(top, H)), Ok(step), "{top}");
    }
    let (_, height, picture) = finish(stitcher);
    assert_eq!(height, H + 220);
    page.check(&picture, 100);
}

#[test]
fn a_jump_too_far_adds_nothing_and_can_be_made_good() {
    let page = Page::new(W, 2400, Lines::Text, 5, BARS);
    let mut stitcher = Stitcher::new(W, H, &page.view(0, H)).unwrap();
    assert_eq!(stitcher.feed(&page.view(900, H)), Ok(Step::Lost));
    assert_eq!(stitcher.height(), H);
    for top in [120, 240] {
        assert_eq!(stitcher.feed(&page.view(top, H)), Ok(Step::Added(120)));
    }
    page.check(&finish(stitcher).2, 0);
}

/// Any distance of whole lines would fit, so none is taken.
#[test]
fn rows_that_repeat_are_never_guessed() {
    let page = Page::new(W, 2400, Lines::Same, 6, Chrome::default());
    for by in 1..=3 * LINE {
        let mut stitcher = Stitcher::new(W, H, &page.view(0, H)).unwrap();
        let step = stitcher.feed(&page.view(by, H)).unwrap();
        assert!(matches!(step, Step::Lost | Step::Still), "{by}: {step:?}");
        assert_eq!(stitcher.height(), H);
    }
}

#[test]
fn a_change_without_a_scroll_adds_nothing() {
    let page = Page::new(W, 2400, Lines::Text, 7, BARS);
    let first = page.view(0, H);
    let mut stitcher = Stitcher::new(W, H, &first).unwrap();
    // A caret, a line under the cursor, and a ticker that itself scrolls.
    let mut caret = first.clone();
    for y in 100..112 {
        caret[(y * W + 60) * 4..][..8].fill(0);
    }
    let mut line = first.clone();
    for pixel in line[150 * W * 4..166 * W * 4].as_chunks_mut::<4>().0 {
        pixel[2] ^= 0x20;
    }
    let mut ticker = first.clone();
    let part = 200 * W * 4..230 * W * 4;
    ticker[part.clone()].copy_from_slice(&first[part.start + 9 * W * 4..part.end + 9 * W * 4]);
    for changed in [caret, line, ticker] {
        assert!(changed != first);
        assert_eq!(stitcher.feed(&changed), Ok(Step::Still));
    }
    assert!(finish(stitcher).2 == first);
}

/// Something that plays on the page scrolls with it and never fits.
#[test]
fn a_video_on_the_page_does_not_stop_it() {
    let page = Page::new(W, 1600, Lines::Text, 8, BARS);
    let mut rng = Rng(9);
    let mut frame = |top: usize| {
        let mut view = page.view(top, H);
        for y in 500..600_usize {
            let Some(y) = y.checked_sub(top).filter(|y| (40..H - 30).contains(y)) else {
                continue;
            };
            for x in 200..280 {
                view[(y * W + x) * 4] = rng.below(256) as u8;
            }
        }
        view
    };
    let mut stitcher = Stitcher::new(W, H, &frame(0)).unwrap();
    for top in (90..=1170).step_by(90) {
        assert_eq!(stitcher.feed(&frame(top)), Ok(Step::Added(90)));
    }
    let (_, height, picture) = finish(stitcher);
    assert_eq!(height, H + 1170);
    let page = bytes(&page.pixels);
    for y in 40..height - 30 {
        // Beside it every row is the page's own.
        let row = |of: &[u8]| of[y * W * 4..][..200 * 4].to_vec();
        assert!(row(&picture) == row(&page), "row {y}");
    }
}

#[test]
fn it_stops_growing_at_the_limit_and_keeps_what_it_has() {
    let page = Page::new(W, 1600, Lines::Text, 10, BARS);
    let mut stitcher = Stitcher::new(W, H, &page.view(0, H))
        .unwrap()
        .limited((H + 250) * W * 4);
    for (top, step) in [
        (150, Step::Added(150)),
        (300, Step::Full),
        (250, Step::Added(100)),
    ] {
        assert_eq!(stitcher.feed(&page.view(top, H)), Ok(step));
    }
    assert_eq!(stitcher.feed(&page.view(252, H)), Ok(Step::Full));
    let (_, height, picture) = finish(stitcher);
    assert_eq!(height, H + 250);
    page.check(&picture, 0);
}

#[test]
fn every_frame_has_the_size_of_the_first() {
    let page = Page::new(W, 900, Lines::Text, 11, BARS);
    let first = page.view(0, H);
    for (w, h) in [(0, H), (W, 0), (W + 1, H), (usize::MAX, 2)] {
        assert_eq!(Stitcher::new(w, h, &first).err(), Some(Error::Size));
    }
    let mut stitcher = Stitcher::new(W, H, &first).unwrap();
    assert_eq!(stitcher.feed(&first[4..]), Err(Error::Size));
    assert_eq!(stitcher.feed(&page.view(0, H + 1)), Err(Error::Size));
    assert!(finish(stitcher).2 == first);
}

/// Fewer columns than strips, and blank from edge to edge.
#[test]
fn narrow_and_blank_frames_are_no_trouble() {
    for w in [1, 5, STRIPS + 1] {
        let blank = vec![255; w * 50 * 4];
        let mut stitcher = Stitcher::new(w, 50, &blank).unwrap();
        assert_eq!(stitcher.feed(&blank), Ok(Step::Still));
        assert_eq!(finish(stitcher), (w, 50, blank));
    }
}

/// A page as `Page` has it, drawn a part of a row further down, and the numbers
/// of a few pixels a bit off.
fn drawn_anew(page: &Page, top: usize, eighths: u32, seed: u64) -> Vec<u8> {
    let (mut view, below) = (page.view(top, H), page.view(top + 1, H));
    let mut rng = Rng(seed);
    for (a, b) in view.iter_mut().zip(below) {
        *a = ((u32::from(*a) * (8 - eighths) + u32::from(b) * eighths + 4) / 8) as u8;
        if rng.below(20) == 0 {
            *a = a.saturating_sub(rng.below(3) as u8);
        }
    }
    view
}

/// Text between two pixels while it scrolls. Every frame is unlike the page.
#[test]
fn a_page_that_is_drawn_anew_with_every_frame_goes_on() {
    for seed in 1..=3 {
        let page = Page::new(W, 1500, Lines::Text, seed, BARS);
        let mut stitcher = Stitcher::new(W, H, &page.view(0, H)).unwrap();
        for (i, top) in (31..=1023).step_by(31).enumerate() {
            let step = stitcher.feed(&drawn_anew(&page, top, i as u32 % 2, i as u64 + 1));
            assert!(matches!(step, Ok(Step::Near | Step::Added(_))), "{step:?}");
        }
        // At rest it is sharp, and as far down as the page is.
        stitcher.feed(&page.view(1054, H)).unwrap();
        stitcher.rest();
        assert_eq!(stitcher.height(), 1054 + H);
        let (_, _, picture) = finish(stitcher);
        let end = page.view(1054, H);
        assert!(picture[picture.len() - H * W * 2..] == end[H * W * 2..]);
    }
}

#[test]
fn what_is_only_near_is_added_when_nothing_better_comes() {
    let page = Page::new(W, 900, Lines::Text, 5, Chrome::default());
    let near = |top| drawn_anew(&page, top, 3, 9);
    let start = || Stitcher::new(W, H, &page.view(0, H)).unwrap();
    let mut stitcher = start();
    assert_eq!(stitcher.rest(), None);
    assert_eq!(stitcher.feed(&near(40)), Ok(Step::Near));
    assert_eq!(stitcher.height(), H);
    // The screen has not changed since.
    assert_eq!(stitcher.rest(), Some(Ok(Step::Added(40))));
    assert_eq!(stitcher.rest(), None);
    // The end of the picture.
    let mut stitcher = start();
    assert_eq!(stitcher.feed_last(&near(40)), Ok(Step::Added(40)));
    // It fits better a moment later.
    let mut stitcher = start();
    assert_eq!(stitcher.feed(&near(40)), Ok(Step::Near));
    assert_eq!(stitcher.feed(&page.view(41, H)), Ok(Step::Added(41)));
    assert!(finish(stitcher).2 == page.view(0, H + 41));
    // Only the frame between them shows how they belong together.
    let mut stitcher = start();
    assert_eq!(stitcher.feed(&near(90)), Ok(Step::Near));
    assert_eq!(stitcher.feed(&near(290)), Ok(Step::Added(290)));
    assert_eq!(stitcher.height(), H + 290);
}

/// Up to a third of the frame, in the middle of the page: that is more than a
/// distance may leave open which has to fit pixel for pixel.
#[test]
fn a_wide_video_that_scrolls_along_does_not_stop_it() {
    let page = Page::new(W, 1200, Lines::Text, 21, Chrome::default());
    let view = |top: usize, shown: u32| {
        let mut view = page.view(top, H);
        let mut rng = Rng(u64::from(shown) + 5);
        for (i, pixel) in view.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = (i % W, i / W + top);
            if (60..240).contains(&x) && (230..320).contains(&y) {
                let shade = (x as u32 / 12 * 31 + y as u32 / 12 * 57 + shown * 83) % 256;
                let color = (shade * 0x01_01_01 + rng.below(3) as u32) | 0xff00_0000;
                *pixel = color.to_le_bytes();
            }
        }
        view
    };
    let mut stitcher = Stitcher::new(W, H, &view(0, 0)).unwrap();
    for (i, top) in (40..=600).step_by(40).enumerate() {
        let step = stitcher.feed(&view(top, i as u32 + 1));
        assert!(matches!(step, Ok(Step::Near | Step::Added(_))), "{step:?}");
    }
    stitcher.rest();
    assert_eq!(stitcher.height(), H + 600);
}

/// The row under the pointer has another ground, before and after.
#[test]
fn a_row_under_the_pointer_does_not_stop_it() {
    let page = Page::new(W, 1200, Lines::Text, 8, Chrome::default());
    let view = |top: usize| {
        let mut view = page.view(top, H);
        let row = (top + 150) / 48 * 48;
        for (i, pixel) in view.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if (row..row + 48).contains(&(i / W + top)) && (20..280).contains(&(i % W)) {
                *pixel = pixel.map(|c| (u32::from(c) * 9 / 10) as u8);
            }
        }
        view
    };
    let mut stitcher = Stitcher::new(W, H, &view(0)).unwrap();
    for top in (60..=780).step_by(60) {
        let step = stitcher.feed(&view(top));
        assert!(matches!(step, Ok(Step::Near | Step::Added(_))), "{step:?}");
    }
    stitcher.rest();
    assert_eq!(stitcher.height(), H + 780);
}

/// To allow for differences must not make two parts of a page one. The lines
/// of the table fit in many places.
#[test]
fn views_with_nothing_in_common_are_not_near_either() {
    for lines in [Lines::Text, Lines::Table, Lines::Same] {
        let mut page = Page::new(W, 2400, lines, 17, Chrome::default());
        if lines != Lines::Text {
            for (i, pixel) in page.pixels.iter_mut().enumerate() {
                if (i / W).is_multiple_of(2 * LINE) {
                    *pixel = 0xffd0_d0d0;
                }
            }
        }
        let mut rng = Rng(3);
        for _ in 0..15 {
            let (from, to) = (rng.below(800), 1200 + rng.below(800));
            let mut stitcher = Stitcher::new(W, H, &page.view(from, H)).unwrap();
            let step = stitcher.feed_last(&drawn_anew(&page, to, 3, 7));
            assert_eq!(step, Ok(Step::Lost), "{from} {to}");
        }
    }
}

#[test]
fn a_view_far_above_is_behind_and_not_lost() {
    let page = Page::new(W, 2400, Lines::Text, 6, Chrome::default());
    let mut stitcher = Stitcher::new(W, H, &page.view(0, H)).unwrap();
    for top in (100..=1800).step_by(100) {
        assert_eq!(stitcher.feed(&page.view(top, H)), Ok(Step::Added(100)));
    }
    // One of the earlier frames is looked at with each.
    let mut found =
        |top: usize| (0..30).any(|_| stitcher.feed(&page.view(top, H)) == Ok(Step::Behind));
    assert!(found(420));
    assert!(found(1300));
    assert!(!found(2100));
    assert_eq!(stitcher.feed(&page.view(1850, H)), Ok(Step::Added(50)));
    assert!(finish(stitcher).2 == page.view(0, 1850 + H));
}

/// The screen rests, so there is no other frame to look at the next one with.
#[test]
fn a_view_far_above_is_found_while_it_rests() {
    let page = Page::new(W, 2400, Lines::Text, 6, Chrome::default());
    let mut stitcher = Stitcher::new(W, H, &page.view(0, H)).unwrap();
    for top in (100..=1800).step_by(100) {
        assert_eq!(stitcher.feed(&page.view(top, H)), Ok(Step::Added(100)));
    }
    let mut rest = |top: usize| {
        let first = stitcher.feed(&page.view(top, H));
        assert_eq!(first, Ok(Step::Lost), "{top}");
        std::iter::from_fn(|| stitcher.rest()).last()
    };
    assert_eq!(rest(420), Some(Ok(Step::Behind)));
    // It ends, also if there is none.
    assert_eq!(rest(2100), Some(Ok(Step::Lost)));
    assert_eq!(rest(0), Some(Ok(Step::Behind)));
}

#[test]
fn what_waits_and_has_no_room_says_so() {
    let page = Page::new(W, 900, Lines::Text, 5, Chrome::default());
    let stitcher = Stitcher::new(W, H, &page.view(0, H)).unwrap();
    let mut stitcher = stitcher.limited((H + 39) * W * 4);
    assert_eq!(stitcher.feed(&drawn_anew(&page, 40, 3, 9)), Ok(Step::Near));
    assert_eq!(stitcher.rest(), Some(Ok(Step::Full)));
    assert_eq!(stitcher.rest(), None);
    assert!(finish(stitcher).2 == page.view(0, H));
}

/// Green and magenta are as bright as each other, with as much red as blue.
/// Every part of every row has as much of the one as of the other.
#[test]
fn patterns_with_the_same_colours_in_them_are_told_apart() {
    const WIDE: usize = 1280;
    let view = |seed: u64| {
        let mut rng = Rng(seed);
        let mut pixels = Vec::new();
        for _ in 0..H * WIDE / 20 {
            let mut part = [0xff00_ff00_u32; 20];
            part[10..].fill(0xffff_00ff);
            for i in (1..20).rev() {
                part.swap(i, rng.below(i + 1));
            }
            pixels.extend(part);
        }
        bytes(&pixels)
    };
    let mut stitcher = Stitcher::new(WIDE, H, &view(7)).unwrap();
    assert_eq!(stitcher.feed(&view(7)), Ok(Step::Still));
    assert_eq!(stitcher.feed_last(&view(1234)), Ok(Step::Lost));
}

/// As `what_goes_its_own_way_beside_the_page_is_known`, for text that is drawn
/// anew. The side is a third of the width.
#[test]
fn what_goes_its_own_way_is_known_if_the_page_is_only_near_too() {
    let page = Page::new(W, 1200, Lines::Text, 21, Chrome::default());
    let side = Page::new(W, 1200, Lines::Text, 33, Chrome::default());
    let view = |top: usize, beside: usize| {
        let mut view = drawn_anew(&page, top, 3, 9);
        let side = drawn_anew(&side, beside, 5, 4);
        for y in 0..H {
            let row = y * W * 4;
            let part = row + W / 3 * 2 * 4..row + W * 4;
            view[part].copy_from_slice(&side[row..row + W / 3 * 4]);
        }
        view
    };
    // Faster, another one, and one that a browser moves by a row.
    for (beside, covered) in [(80, true), (700, true), (1, false), (40, false)] {
        let mut stitcher = Stitcher::new(W, H, &view(0, 0)).unwrap();
        let step = stitcher.feed_last(&view(40, beside));
        assert_eq!(step, Ok(Step::Added(40)), "{beside}");
        assert_eq!(stitcher.covered(), covered, "{beside}");
    }
}

/// A page shown twice as large, so every two pixels are alike. Each part is
/// dark on the one side in the first view and on the other side in the next,
/// with the same means 40 rows further up.
#[test]
fn what_lies_the_other_way_round_is_not_the_same() {
    const WIDE: usize = 256;
    let view = |top: usize, turned: bool| {
        let pixel = |i: usize| {
            let (x, y) = (i % WIDE, i / WIDE + top);
            let mut rng =
                Rng((y as u64 * 64 + x as u64 / 4 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let shade = 100 + rng.below(150) as u32;
            let on = (x % 4 < 2) == turned;
            0xff00_0000 | if on { shade * 0x01_01_01 } else { 0 }
        };
        bytes(&(0..WIDE * H).map(pixel).collect::<Vec<_>>())
    };
    let start = || Stitcher::new(WIDE, H, &view(0, false)).unwrap();
    assert_eq!(start().feed(&view(40, false)), Ok(Step::Added(40)));
    assert_eq!(start().feed_last(&view(40, true)), Ok(Step::Lost));
    assert_eq!(start().feed_last(&view(0, true)), Ok(Step::Lost));
}

/// Three rows at a time have a colour as bright as all others. One row less
/// fits two of three, and by brightness alone it fits better.
#[test]
fn brightness_alone_does_not_tell_the_row() {
    const COLORS: [[u8; 3]; 5] = [
        [200, 0, 200],
        [0, 200, 0],
        [100, 100, 100],
        [0, 100, 200],
        [200, 100, 0],
    ];
    let view = |top: usize, off: usize| {
        let mut view = Vec::new();
        for y in 0..H {
            for x in 0..W {
                let group = ((y + top) / 3 * 60 + x / 5 + 1) as u64;
                let color = COLORS[Rng(group.wrapping_mul(0x9e37_79b9_7f4a_7c15)).below(5)];
                let by = ((y + off) % 3) as u8;
                // One pixel of a strip keeps it from being the same.
                let odd = u8::from(off > 0 && x % 25 == 7);
                view.extend(color.map(|c| c + by + odd));
                view.push(255);
            }
        }
        view
    };
    let mut stitcher = Stitcher::new(W, H, &view(0, 0)).unwrap();
    assert_eq!(stitcher.feed_last(&view(33, 2)), Ok(Step::Added(33)));
}
