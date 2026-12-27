use super::*;

fn pattern(w: usize, h: usize) -> Vec<u8> {
    (0..w * h)
        .flat_map(|i| [(i % w) as u8, (i / w) as u8, (i % 251) as u8, 255])
        .collect()
}

#[test]
fn clipped_mosaic_averages_every_edge_block_and_black_gap() {
    for (bounds, x0, y0) in [(rect(2, 3, 32, 23), 2, 3), (rect(-9, -8, 30, 20), 0, 0)] {
        let w = x0 + 30;
        let h = y0 + 20;
        let base = pattern(w, h);
        let buf = compose(
            w as u32,
            h as u32,
            &base,
            &[Mark::Mosaic {
                bounds,
                size: Thickness::MEDIUM,
            }],
            None,
            &Font,
        )
        .unwrap();
        for y in 0..h {
            for x in 0..w {
                if x < x0 || y < y0 {
                    assert_eq!(at(&buf, w, x, y), at(&base, w, x, y));
                }
            }
        }
        for (dx, bw) in [(0, 12), (12, 12), (24, 6)] {
            for (dy, bh) in [(0, 12), (12, 8)] {
                let (left, top) = (x0 + dx, y0 + dy);
                let mut red = 0usize;
                for y in top..top + bh {
                    for x in left..left + bw {
                        red += at(&base, w, x, y)[2] as usize;
                    }
                }
                let expected = [
                    (left + bw / 2) as u8,
                    (top + bh / 2) as u8,
                    ((red + bw * bh / 2) / (bw * bh)) as u8,
                    255,
                ];
                for y in top..top + bh {
                    for x in left..left + bw {
                        assert_eq!(at(&buf, w, x, y), expected);
                    }
                }
            }
        }
    }
    let mut buf = [WHITE.repeat(20), BLACK.repeat(20)].concat();
    apply_mark(
        8,
        5,
        &mut buf,
        &Mark::Mosaic {
            size: Thickness::MEDIUM,
            bounds: rect(-7, -7, 20, 20),
        },
        &Font,
    )
    .unwrap();
    assert_eq!(buf, [128, 128, 128, 255].repeat(40));
}

#[test]
fn blur_matches_clamped_convolution_and_preserves_exterior() {
    for (w, h, size) in [
        (1, 1, Thickness::MIN),
        (5, 5, Thickness::MEDIUM),
        (43, 39, Thickness::MEDIUM),
        (1, 151, Thickness::MAX),
        (513, 1, Thickness::THICK),
        (519, 7, Thickness::MAX),
    ] {
        let radius = size.blur_px() as usize;
        let n = 2 * radius + 1;
        let pitch = w + 6;
        let mut base = pattern(pitch, h + 4);
        for pixel in base.as_chunks_mut::<4>().0 {
            pixel[1] = 255 - pixel[1];
            pixel[3] = pixel[2];
        }
        let mut expected = base.clone();
        let mut output = base.clone();
        let bounds = rect(3, 2, (w + 3) as i32, (h + 2) as i32);
        apply_mark(
            pitch as u32,
            (h + 4) as u32,
            &mut output,
            &Mark::Blur { bounds, size },
            &Font,
        )
        .unwrap();
        for horizontal in [true, false].repeat(3) {
            let src = expected.clone();
            for y in 2..h + 2 {
                for x in 3..w + 3 {
                    let mut sums = [0u32; 3];
                    for i in 0..n {
                        let (sx, sy) = if horizontal {
                            ((x + i).saturating_sub(radius).clamp(3, w + 2), y)
                        } else {
                            (x, (y + i).saturating_sub(radius).clamp(2, h + 1))
                        };
                        let pixel = at(&src, pitch, sx, sy);
                        for c in 0..3 {
                            sums[c] += u32::from(pixel[c]);
                        }
                    }
                    let offset = 4 * (y * pitch + x);
                    expected[offset..offset + 3]
                        .copy_from_slice(&sums.map(|s| ((s as usize + radius) / n) as u8));
                    expected[offset + 3] = 255;
                }
            }
        }
        assert!(output == expected);
    }
}

pub(super) const W: usize = 352;
pub(super) const H: usize = 184;
const LINES: [(i32, u32, &str); 3] = [
    (18, 12, "0123456789ABCDEF"),
    (68, 24, "A1B2C3D4E5F60789"),
    (126, 40, "FEDCBA9876543210"),
];

pub(super) fn sample() -> Vec<u8> {
    let marks = LINES.map(|(y, font_px, text)| Mark::Text {
        origin: p(16, y),
        color: Color::BLACK,
        font_px,
        text: text.into(),
    });
    compose(
        W as u32,
        H as u32,
        &WHITE.repeat(W * H),
        &marks,
        None,
        &Font,
    )
    .unwrap()
}

// Sum squared first differences on both axes and peak 3x3 contrast.
fn metrics(image: &[u8], top: usize, size: usize) -> (u64, u8) {
    let mut energy = 0;
    let mut peak = 0;
    for y in top..top + size {
        for x in 16..16 + 8 * size {
            let gray = |x, y| at(image, W, x, y)[0];
            let diff = |v| u64::from(gray(x, y).abs_diff(v)).pow(2);
            energy += diff(gray(x + 1, y)) + diff(gray(x, y + 1));
            let mut lo = 255;
            let mut hi = 0;
            for j in y - 1..=y + 1 {
                for i in x - 1..=x + 1 {
                    lo = lo.min(gray(i, j));
                    hi = hi.max(gray(i, j));
                }
            }
            peak = peak.max(hi - lo);
        }
    }
    (energy, peak)
}

#[test]
fn blur_suppresses_all_three_text_sizes() {
    let base = sample();
    let mut buf = base.clone();
    apply_mark(
        W as u32,
        H as u32,
        &mut buf,
        &Mark::Blur {
            size: Thickness::MEDIUM,
            bounds: rect(4, 4, 348, 180),
        },
        &Font,
    )
    .unwrap();
    for (y, size, _) in LINES {
        let measure = |buf: &[u8]| metrics(buf, y as usize, size as usize);
        let (energy, contrast) = measure(&base);
        let (after, peak) = measure(&buf);
        assert_eq!(contrast, 255);
        assert!(after * 10 < energy && u16::from(peak) * 10 < u16::from(contrast));
        println!("{size}px: energy {energy} -> {after}, peak {contrast} -> {peak}");
    }
}

#[test]
fn redactions_read_prior_marks_and_draft_is_last() {
    let line = |y, color| Mark::Line {
        start: p(0, y),
        end: p(95, y),
        stroke: 3,
        color,
    };
    let bounds = rect(0, 0, 96, 96);
    for mask in [
        Mark::Mosaic {
            bounds,
            size: Thickness::MEDIUM,
        },
        Mark::Blur {
            bounds,
            size: Thickness::MEDIUM,
        },
    ] {
        let marks = [line(48, Color::RED), mask];
        let draft = line(50, Color::BLUE);
        let base = WHITE.repeat(96 * 96);
        let mut buf = compose(96, 96, &base, &marks, None, &Font).unwrap();
        let [b, g, r, a] = at(&buf, 96, 48, 48);
        assert!(b > 0 && b < 255 && b == g && r == 255 && a == 255);
        apply_mark(96, 96, &mut buf, &draft, &Font).unwrap();
        assert!(buf == compose(96, 96, &base, &marks, Some(&draft), &Font).unwrap());
        for x in 0..96 {
            for y in 49..52 {
                assert_eq!(at(&buf, 96, x, y), BLUE);
            }
        }
    }
}
