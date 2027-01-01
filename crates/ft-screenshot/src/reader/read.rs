//! The text in a picture. The engine of Windows misses small characters, above
//! all Chinese ones, so it gets the picture enlarged (REQ-1527). Measured with
//! 192 words and 192 terms of four characters, 14 pixels high: twice the size
//! finds 48 % and 82 % of them, three times the size as many, but others. Both
//! together find 62 % and 91 %. It sees grey only, so grey is all that is kept.
use super::{
    parts::{self, Line, Part},
    picture::Picture,
    Stops,
};
use ft_shot_core::{
    ocr::{Layout, Page},
    source::Orientation,
};
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};

/// Pixels of one enlarged part. The engine takes about six bytes for each.
const AREA: u32 = 12_000_000;
/// A picture with more pixels takes so much room itself that its parts are half
/// as large. It is read once: a second time would take too long.
const LARGE: usize = 64_000_000;
/// After so long, the second reading begins no further part. A third of the
/// limit of REQ-1529: what the first one found must not be lost to it.
pub const ENOUGH: Duration = Duration::from_secs(10);

pub struct Grey {
    width: usize,
    height: usize,
    light: Vec<u8>,
}

impl Grey {
    pub fn of(picture: Picture, stops: &Stops) -> Option<Self> {
        let (width, height) = picture.size();
        let (width, height, turn) = (width as usize, height as usize, picture.turn);
        let mut light = Vec::new();
        light.try_reserve_exact(width * height).ok()?;
        picture.rows(&mut |bgra| {
            light.extend(bgra.as_chunks::<4>().0.iter().map(grey));
            (!stops.requested()).then_some(())
        })?;
        let grey = Self {
            width,
            height,
            light,
        };
        (grey.light.len() == width * height).then(|| grey.upright(turn))?
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width as u32, self.height as u32)
    }

    fn upright(mut self, turn: Orientation) -> Option<Self> {
        let (w, h) = (self.width, self.height);
        // Which stored pixel is at this place.
        let from: fn(usize, usize, usize, usize) -> (usize, usize) = match turn.value() {
            2 => |x, y, w, _| (w - 1 - x, y),
            3 => |x, y, w, h| (w - 1 - x, h - 1 - y),
            4 => |x, y, _, h| (x, h - 1 - y),
            5 => |x, y, _, _| (y, x),
            6 => |x, y, _, h| (y, h - 1 - x),
            7 => |x, y, w, h| (w - 1 - y, h - 1 - x),
            8 => |x, y, w, _| (w - 1 - y, x),
            _ => return Some(self),
        };
        if turn.swaps_sides() {
            (self.width, self.height) = (h, w);
        }
        let mut turned = Vec::new();
        turned.try_reserve_exact(w * h).ok()?;
        for y in 0..self.height {
            turned.extend((0..self.width).map(|x| {
                let (x, y) = from(x, y, w, h);
                self.light[y * w + x]
            }));
        }
        self.light = turned;
        Some(self)
    }

    /// `scale` times the size in both directions, without steps: each new
    /// pixel lies between the middles of two old ones, across and down.
    pub fn enlarge(&self, part: Part, scale: usize, out: &mut [u8]) {
        // Keep the divisors constant in the pixel loops for both OCR passes.
        match scale {
            2 => self.enlarge_by(part, 2, out),
            3 => self.enlarge_by(part, 3, out),
            _ => self.enlarge_by(part, scale, out),
        }
    }

    #[inline(always)]
    fn enlarge_by(&self, part: Part, scale: usize, out: &mut [u8]) {
        // Of a new pixel: the old one before its middle, and how far the
        // middle is from there, in parts of `unit`.
        let unit = 2 * scale;
        let between = |new: usize, last: usize| {
            let at = 2 * new + 1 + scale;
            let (after, part) = (at / unit, at % unit);
            (after.saturating_sub(1), after.min(last), part as u32)
        };
        let width = part.width as usize * scale;
        let start = part.left as usize * scale;
        let across = |y: usize, dest: &mut [u16]| {
            let row = &self.light[y * self.width..][..self.width];
            for (pixel, x) in dest.iter_mut().zip(start..start + width) {
                let (a, b, part) = between(x, self.width - 1);
                *pixel =
                    (u32::from(row[a]) * (unit as u32 - part) + u32::from(row[b]) * part) as u16;
            }
        };
        let empty = || (usize::MAX, vec![0; width]);
        let mut rows = [empty(), empty()];
        let whole = (unit * unit) as u32;
        let first = part.top as usize * scale;
        for (n, out) in out.chunks_exact_mut(width).enumerate() {
            let (a, b, part) = between(first + n, self.height - 1);
            if rows[1].0 == a {
                rows.swap(0, 1);
            }
            for (row, y) in rows.iter_mut().zip([a, b]) {
                if row.0 != y {
                    across(y, &mut row.1);
                    row.0 = y;
                }
            }
            for ((out, a), b) in out.iter_mut().zip(&rows[0].1).zip(&rows[1].1) {
                let sum = u32::from(*a) * (unit as u32 - part) + u32::from(*b) * part;
                *out = ((sum + whole / 2) / whole) as u8;
            }
        }
    }
}

/// On white, as for the recognition of a capture.
fn grey(&[blue, green, red, alpha]: &[u8; 4]) -> u8 {
    let light = u32::from(blue) * 29 + u32::from(green) * 150 + u32::from(red) * 77;
    if alpha == 255 {
        return ((light + 128) >> 8) as u8;
    }
    let alpha = u32::from(alpha);
    ((light * alpha / 255 + (255 - alpha) * 256 + 128) >> 8).min(255) as u8
}

/// What finds text in one part.
pub trait Engine: Sync {
    /// The longest side it takes.
    fn side(&self) -> u32;
    /// So many parts at once.
    fn hands(&self) -> usize;
    /// The lines, at their places in the enlarged part. None if it failed.
    fn lines(&self, grey: &Grey, part: Part, scale: u32, stops: &Stops) -> Option<Vec<Line>>;
}

pub fn text(grey: Grey, engine: &impl Engine, stops: &Stops, enough: Duration) -> Option<String> {
    let start = Instant::now();
    let large = grey.light.len() > LARGE;
    let area = if large { AREA / 2 } else { AREA };
    let mut text = joined(&lines(&grey, 2, area, engine, stops, &|| true)?)?;
    let go_on = || !large && start.elapsed() < enough;
    if go_on() {
        // What the first one found is there, whatever becomes of the second.
        let second = lines(&grey, 3, area, engine, stops, &go_on);
        let second = second.and_then(|lines| joined(&lines)).unwrap_or_default();
        // Only what was read in another way, so that nothing is there twice. By
        // paragraphs: a phrase may begin in a line that was read as before.
        let plain = |text: &str| -> String { text.split_whitespace().collect() };
        let known = plain(&text);
        for paragraph in second.split("\r\n") {
            if !known.contains(&plain(paragraph)) {
                if !text.is_empty() {
                    text += "\r\n";
                }
                text += paragraph;
            }
        }
    }
    (!stops.requested()).then_some(text)
}

/// Parts that begin when `go_on` says no have no lines.
fn lines(
    grey: &Grey,
    scale: u32,
    area: u32,
    engine: &impl Engine,
    stops: &Stops,
    go_on: &(dyn Fn() -> bool + Sync),
) -> Option<Vec<Line>> {
    let rows = parts::plan(grey.size(), engine.side() / scale, area / (scale * scale))?;
    let all: Vec<Part> = rows.iter().flatten().copied().collect();
    let found: Mutex<Vec<Option<Vec<Line>>>> = Mutex::new(all.iter().map(|_| None).collect());
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let hand = || {
            loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(part) = all.get(at) else { return };
                let lines = if stops.requested() {
                    None
                } else if go_on() {
                    engine.lines(grey, *part, scale, stops)
                } else {
                    Some(Vec::new())
                };
                let Some(lines) = lines else {
                    // The others need not go on.
                    next.store(all.len(), Ordering::Relaxed);
                    return;
                };
                let mut found = found.lock().unwrap_or_else(|e| e.into_inner());
                found[at] = Some(placed(lines, *part, scale as f32));
            }
        };
        for _ in 1..engine.hands().min(all.len()) {
            // Without another thread this one does it all.
            let _ = std::thread::Builder::new().spawn_scoped(scope, hand);
        }
        hand();
    });
    let mut found = (found.into_inner().unwrap_or_else(|e| e.into_inner())).into_iter();
    // In the middle of what two neighbours share.
    let cut = |start: u32| (start + parts::OVERLAP / 2) as f32;
    let mut lines = Vec::new();
    for row in &rows {
        let mut beside = Vec::new();
        for part in row {
            let part_lines = found.next()??;
            beside = match part.left {
                0 => part_lines,
                left => parts::beside(beside, part_lines, cut(left)),
            };
        }
        lines = match row.first()?.top {
            0 => beside,
            top => parts::below(lines, beside, cut(top)),
        };
    }
    Some(lines)
}

fn placed(mut lines: Vec<Line>, part: Part, scale: f32) -> Vec<Line> {
    for word in lines.iter_mut().flatten() {
        let at = &mut word.at;
        for (x, y) in [(&mut at.left, &mut at.top), (&mut at.right, &mut at.bottom)] {
            *x = *x / scale + part.left as f32;
            *y = *y / scale + part.top as f32;
        }
    }
    lines
}

/// No space between Chinese characters, and none of the line breaks inside a
/// paragraph: a phrase is found wherever the picture broke the line.
fn joined(lines: &[Line]) -> Option<String> {
    let mut page = Page::default();
    for line in lines {
        for word in line {
            page.word(&word.text, word.at).ok()?;
        }
        page.end_line();
    }
    let text = page.text(Layout::Paragraphs).ok()?;
    Some(String::from_utf16_lossy(&text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::parts::Word;
    use ft_shot_core::ocr::Area;

    fn grey_of(width: usize, height: usize, light: impl Fn(usize, usize) -> u8) -> Grey {
        let at = |i| light(i % width, i / width);
        Grey {
            width,
            height,
            light: (0..width * height).map(at).collect(),
        }
    }

    #[test]
    fn colours_become_grey_and_nothing_becomes_white() {
        assert_eq!(grey(&[255, 255, 255, 255]), 255);
        assert_eq!(grey(&[0, 0, 0, 255]), 0);
        assert_eq!(grey(&[90, 90, 90, 255]), 90);
        assert_eq!(grey(&[0, 0, 0, 0]), 255);
        assert_eq!(grey(&[0, 0, 0, 128]), 127);
        assert!(grey(&[0, 255, 0, 255]) > grey(&[0, 0, 255, 255]));
    }

    #[test]
    fn a_turned_picture_is_put_upright() {
        // 1 2 3
        // 4 5 6
        for (turn, size, light) in [
            (1, (3, 2), [1, 2, 3, 4, 5, 6]),
            (2, (3, 2), [3, 2, 1, 6, 5, 4]),
            (3, (3, 2), [6, 5, 4, 3, 2, 1]),
            (4, (3, 2), [4, 5, 6, 1, 2, 3]),
            (5, (2, 3), [1, 4, 2, 5, 3, 6]),
            (6, (2, 3), [4, 1, 5, 2, 6, 3]),
            (7, (2, 3), [6, 3, 5, 2, 4, 1]),
            (8, (2, 3), [3, 6, 2, 5, 1, 4]),
        ] {
            let stored = grey_of(3, 2, |x, y| (y * 3 + x + 1) as u8);
            let upright = stored.upright(Orientation::new(turn).unwrap()).unwrap();
            assert_eq!(upright.size(), size, "{turn}");
            assert_eq!(upright.light, light, "{turn}");
        }
    }

    #[test]
    fn a_part_is_enlarged_as_the_whole_would_be() {
        let grey = grey_of(9, 7, |x, y| (x * 23 + y * 11) as u8);
        let all = Part {
            left: 0,
            top: 0,
            width: 9,
            height: 7,
        };
        let part = Part {
            left: 2,
            top: 3,
            width: 4,
            height: 3,
        };
        // 0 and 23 side by side: a quarter of the way and three, or thirds.
        for (scale, start) in [
            (1, &[0, 23][..]),
            (2, &[0, 6, 17, 29]),
            (3, &[0, 0, 8, 15, 23]),
        ] {
            let mut whole = vec![0; 9 * 7 * scale * scale];
            grey.enlarge(all, scale, &mut whole);
            assert_eq!(&whole[..start.len()], start);
            assert_eq!(whole.last(), grey.light.last());
            let mut out = vec![0; 4 * 3 * scale * scale];
            grey.enlarge(part, scale, &mut out);
            for (y, row) in out.chunks(4 * scale).enumerate() {
                let at = (y + 3 * scale) * 9 * scale + 2 * scale;
                assert_eq!(row, &whole[at..][..row.len()], "{scale}, {y}");
            }
        }
    }

    #[test]
    fn a_single_column_is_clamped_at_both_ends() {
        let grey = grey_of(1, 3, |_, y| if y == 1 { 255 } else { 0 });
        let part = Part {
            left: 0,
            top: 0,
            width: 1,
            height: 3,
        };
        for (scale, expected) in [
            (2, &[0, 64, 191, 191, 64, 0][..]),
            (3, &[0, 0, 85, 170, 255, 170, 85, 0, 0]),
        ] {
            let mut out = vec![0; 3 * scale * scale];
            grey.enlarge(part, scale, &mut out);
            for (row, &light) in out.chunks_exact(scale).zip(expected) {
                assert!(row.iter().all(|&pixel| pixel == light));
            }
        }
    }

    /// Sees a character in each dark row, and says where it is.
    struct Rows {
        side: u32,
        fails: Option<u32>,
    }

    impl Engine for Rows {
        fn side(&self) -> u32 {
            self.side
        }

        fn hands(&self) -> usize {
            3
        }

        fn lines(&self, grey: &Grey, part: Part, scale: u32, _: &Stops) -> Option<Vec<Line>> {
            assert!(part.width.max(part.height) * scale <= self.side);
            if self.fails == Some(part.top) {
                return None;
            }
            let dark = |y: &u32| grey.light[*y as usize * grey.width] == 0;
            let word = |y: u32| {
                let top = ((y - part.top) * scale) as f32;
                let at = Area {
                    left: 0.,
                    top,
                    right: 20.,
                    bottom: top + 20.,
                };
                let text = char::from_u32(0x4e00 + y / 100).unwrap().to_string();
                vec![Word {
                    text: text.encode_utf16().collect(),
                    at,
                }]
            };
            let rows = part.top..part.top + part.height;
            Some(rows.filter(dark).map(word).collect())
        }
    }

    #[test]
    fn a_long_picture_is_read_from_its_first_to_its_last_line() {
        // A line every 100 rows, so that some are in two parts.
        let long = || grey_of(4, 9001, |_, y| if y % 100 == 0 { 0 } else { 255 });
        let engine = Rows {
            side: 2000,
            fails: None,
        };
        let text = text(long(), &engine, &Stops::default(), ENOUGH).unwrap();
        let expected: Vec<String> = (0..=90)
            .map(|n| char::from_u32(0x4e00 + n).unwrap().to_string())
            .collect();
        assert_eq!(text.split_whitespace().collect::<Vec<_>>(), expected);

        let failing = Rows {
            side: 2000,
            fails: Some(0),
        };
        assert_eq!(
            super::text(long(), &failing, &Stops::default(), ENOUGH),
            None
        );
        let stops = Stops::default();
        stops.request();
        assert_eq!(super::text(long(), &engine, &stops, ENOUGH), None);
    }

    /// Reads another word at each size, and one that is always the same.
    struct Two;

    impl Engine for Two {
        fn side(&self) -> u32 {
            10_000
        }

        fn hands(&self) -> usize {
            1
        }

        fn lines(&self, _: &Grey, part: Part, scale: u32, _: &Stops) -> Option<Vec<Line>> {
            if part.top > 0 {
                return Some(Vec::new());
            }
            let line = |text: &str, top: f32| {
                let at = Area {
                    left: 0.,
                    top,
                    right: 40.,
                    bottom: top + 20.,
                };
                let text = text.encode_utf16().collect();
                vec![Word { text, at }]
            };
            let other = if scale == 2 { "金硕" } else { "金额" };
            Some(vec![line("发票", 0.), line(other, 400.)])
        }
    }

    #[test]
    fn a_picture_is_read_twice_and_nothing_is_there_twice() {
        let small = grey_of(100, 300, |_, _| 255);
        let found = text(small, &Two, &Stops::default(), ENOUGH);
        assert_eq!(found.unwrap(), "发票\r\n金硕\r\n金额");
        // Without any time left, what the first reading found is all.
        let small = grey_of(100, 300, |_, _| 255);
        let found = text(small, &Two, &Stops::default(), Duration::ZERO);
        assert_eq!(found.unwrap(), "发票\r\n金硕");
    }

    /// Two lines of one paragraph. At three times the size it reads the second
    /// one better, or fails, or is told to stop.
    struct Lines<'a> {
        second: Option<&'a str>,
        stop: bool,
    }

    impl Engine for Lines<'_> {
        fn side(&self) -> u32 {
            10_000
        }

        fn hands(&self) -> usize {
            1
        }

        fn lines(&self, _: &Grey, _: Part, scale: u32, stops: &Stops) -> Option<Vec<Line>> {
            if self.stop && scale == 3 {
                stops.request();
            }
            let last = if scale == 2 {
                "发票金硕"
            } else {
                self.second?
            };
            let lines = ["请核对", last].into_iter().enumerate().map(|(n, text)| {
                let word = |(at, c): (usize, char)| {
                    let (left, top) = (at as f32 * 14., n as f32 * 20.);
                    let at = Area {
                        left: left * scale as f32,
                        top: top * scale as f32,
                        right: (left + 14.) * scale as f32,
                        bottom: (top + 14.) * scale as f32,
                    };
                    let text = c.to_string().encode_utf16().collect();
                    Word { text, at }
                };
                text.chars().enumerate().map(word).collect()
            });
            Some(lines.collect())
        }
    }

    #[test]
    fn a_phrase_across_lines_that_the_second_reading_corrects_is_whole() {
        let engine = Lines {
            second: Some("发票金额"),
            stop: false,
        };
        let small = grey_of(100, 300, |_, _| 255);
        let found = text(small, &engine, &Stops::default(), ENOUGH);
        assert_eq!(found.unwrap(), "请核对发票金硕\r\n请核对发票金额");
    }

    #[test]
    fn a_second_reading_that_fails_does_not_cost_the_first() {
        let read = |stop| {
            let engine = Lines { second: None, stop };
            let small = grey_of(100, 300, |_, _| 255);
            text(small, &engine, &Stops::default(), ENOUGH)
        };
        assert_eq!(read(false).unwrap(), "请核对发票金硕");
        assert_eq!(read(true), None);
    }

    #[test]
    fn a_phrase_is_found_across_spaces_and_a_line_break() {
        let word = |text: &str, left: f32, top: f32| Word {
            text: text.encode_utf16().collect(),
            at: Area {
                left,
                top,
                right: left + 14.,
                bottom: top + 14.,
            },
        };
        let lines = vec![
            vec![word("请", 0., 0.), word("核", 15., 0.), word("对", 30., 0.)],
            vec![
                word("发", 0., 20.),
                word("票", 15., 20.),
                word("金", 30., 20.),
            ],
            vec![word("额", 0., 40.), word("OK", 15., 40.)],
        ];
        assert_eq!(joined(&lines).unwrap(), "请核对发票金额 OK");
        assert_eq!(joined(&[]).unwrap(), "");
    }
}
