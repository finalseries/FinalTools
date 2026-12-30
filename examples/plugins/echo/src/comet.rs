//! A picture of the plug-in's own that moves: two dots that go round a gauge, each with a tail. A plug-in usually has such a
//! picture as a file, made with any program that writes PNG; this one draws it, so that how it came about can be read.

use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::OnceLock;

use ft_plugin_guest::core::moving::Frames;
use ft_plugin_guest::Moving;

pub(super) const FRAMES: Frames = Frames { count: 24, fps: 12 };
/// A frame is this wide and high: 48 units on a 200 % screen.
const SIDE: usize = 96;
const WIDTH: usize = SIDE * FRAMES.count as usize;
/// How far from the middle they go, and how much of a round a tail is.
const WAY: f32 = 42.0;
const TAIL: f32 = 0.36 * TAU;

/// The frames for the light theme and for the dark one, drawn once.
pub(super) fn comet() -> Moving<'static> {
    static DRAWN: OnceLock<[Vec<u8>; 2]> = OnceLock::new();
    let [light, dark] = DRAWN.get_or_init(|| {
        let pixels = pixels();
        [png(&pixels, [190, 60, 0], [214, 96, 20]), png(&pixels, [255, 236, 190], [255, 170, 70])]
    });
    Moving { light, dark, frames: FRAMES }
}

/// The frames side by side. A pixel is how much of it is covered, up to 127, and 128 more where it is a dot's and not a tail's.
fn pixels() -> Vec<u8> {
    let at = |i: usize| {
        let (x, y) = (i % WIDTH, i / WIDTH);
        let round = (x / SIDE) as f32 / f32::from(FRAMES.count) * TAU - FRAC_PI_2;
        let middle = |n: usize| n as f32 + 0.5 - SIDE as f32 / 2.0;
        let (x, y) = (middle(x % SIDE), middle(y));
        let covered = |half: f32, off: f32| (half + 0.5 - off).clamp(0.0, 1.0);
        let one = |head: f32| {
            let dot = covered(3.6, (x - WAY * head.cos()).hypot(y - WAY * head.sin()));
            let left = 1.0 - (head - y.atan2(x)).rem_euclid(TAU) / TAIL;
            let tail = if left > 0.0 { left.powf(1.6) * covered(1.0 + 2.6 * left, (x.hypot(y) - WAY).abs()) } else { 0.0 };
            if dot > 0.0 { 128 + (dot.max(tail) * 127.0) as u8 } else { (tail * 127.0) as u8 }
        };
        one(round).max(one(round + PI))
    };
    (0..WIDTH * SIDE).map(at).collect()
}

/// `pixels` as a PNG whose palette has the colour of a tail and then that of a dot, each from clear to full.
fn png(pixels: &[u8], dot: [u8; 3], tail: [u8; 3]) -> Vec<u8> {
    let mut header = [WIDTH as u32, SIDE as u32].map(u32::to_be_bytes).concat();
    // Eight bits for a pixel, a number in the palette.
    header.extend([8, 3, 0, 0, 0]);
    let colours: Vec<u8> = (0..=255u8).flat_map(|i| if i < 128 { tail } else { dot }).collect();
    let clear: Vec<u8> = (0..=255u8).map(|i| (i % 128) * 2).collect();
    // No row is written as what it differs in from another.
    let rows: Vec<u8> = pixels.chunks(WIDTH).flat_map(|row| std::iter::once(0).chain(row.iter().copied())).collect();
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [(b"IHDR", header), (b"PLTE", colours), (b"tRNS", clear), (b"IDAT", packed(&rows)), (b"IEND", Vec::new())] {
        out.extend((data.len() as u32).to_be_bytes());
        let named = [&kind[..], &data].concat();
        out.extend(&named);
        out.extend(crc(&named).to_be_bytes());
    }
    out
}

/// `bytes` as a zlib stream of the simplest kind that makes them smaller: one block with the fixed codes, where ten that are as the
/// one before them are written as such.
fn packed(bytes: &[u8]) -> Vec<u8> {
    let mut bits = Bits(vec![0x78, 0x01], 0);
    // The last block, with the fixed codes: these two are written from their lowest bit.
    bits.put(1, 1);
    bits.put(0b10, 2);
    let mut i = 0;
    while i < bytes.len() {
        if i > 0 && bytes[i..].len() >= 10 && bytes[i..i + 10].iter().all(|&b| b == bytes[i - 1]) {
            // Ten, from one back.
            bits.put(0b000_1000, 7);
            bits.put(0, 5);
            i += 10;
            continue;
        }
        match u32::from(bytes[i]) {
            b @ 0..144 => bits.put(0x30 + b, 8),
            b => bits.put(0x190 + b - 144, 9),
        }
        i += 1;
    }
    // The end of the block.
    bits.put(0, 7);
    let (a, b) = bytes.iter().fold((1u32, 0u32), |(a, b), &x| ((a + u32::from(x)) % 65521, (b + a + u32::from(x)) % 65521));
    bits.0.extend(((b << 16) | a).to_be_bytes());
    bits.0
}

/// Bytes, and how many bits of the last one are taken; none is a whole one.
struct Bits(Vec<u8>, u8);

impl Bits {
    /// The lowest `count` bits of `code`, the highest of them first.
    fn put(&mut self, code: u32, count: u32) {
        for k in (0..count).rev() {
            if self.1 == 0 {
                self.0.push(0);
            }
            if let Some(last) = self.0.last_mut() {
                *last |= ((code >> k & 1) as u8) << self.1;
            }
            self.1 = (self.1 + 1) % 8;
        }
    }
}

fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |crc, &b| (0..8).fold(crc ^ u32::from(b), |c, _| if c & 1 == 1 { (c >> 1) ^ 0xedb8_8320 } else { c >> 1 }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sums_are_those_of_the_format() {
        assert_eq!(crc(b"IEND"), 0xae42_6082);
        assert_eq!(packed(b"").last_chunk::<4>(), Some(&[0, 0, 0, 1]));
        assert_eq!(packed(b"abc").last_chunk::<4>(), Some(&0x024d_0127u32.to_be_bytes()));
    }

    #[test]
    fn the_dots_go_round_and_the_frames_are_small_enough_to_send() {
        let drawn = comet();
        assert!(drawn.light.len().max(drawn.dark.len()) <= ft_plugin_guest::core::moving::MAX_MOVING / 4, "{}", drawn.light.len());
        let pixels = pixels();
        // A dot of the first frame is at the top; a quarter of a round later it is at the right.
        let dot = |frame: usize, x: usize, y: usize| pixels[y * WIDTH + frame * SIDE + x] > 250;
        assert!(dot(0, 48, 6) && dot(0, 48, 89) && dot(6, 89, 48) && !dot(6, 48, 6));
        assert_eq!(pixels[48 * WIDTH + 48], 0, "nothing over the gauge itself");
    }
}
