use super::*;

// Evaluate the original distance at every clipped pixel, including the center
// of odd-sized ellipses and pixels that only have their alpha changed.
fn compare(width: u32, height: u32, bounds: LocalRect, stroke: u32) {
    let color = Color::BLUE;
    let mut expected: Vec<u8> = (0..width * height * 4)
        .map(|i| (i * 37 + i / 4) as u8)
        .collect();
    let mut actual = expected.clone();
    let mark = Mark::Ellipse {
        bounds,
        color,
        stroke,
    };
    apply_mark(width, height, &mut actual, &mark, &Font).unwrap();

    if let Some(area) = bounds.clip(width, height) {
        let a = f64::from(bounds.width()) / 2.;
        let b = f64::from(bounds.height()) / 2.;
        let cx = f64::from(bounds.left) + a;
        let cy = f64::from(bounds.top) + b;
        let s = f64::from(stroke);
        let pixels = expected.as_chunks_mut::<4>().0;
        for y in area.top..area.bottom {
            for x in area.left..area.right {
                let dx = f64::from(x) + 0.5 - cx;
                let dy = f64::from(y) + 0.5 - cy;
                let distance = |rx: f64, ry: f64| {
                    let u = dx / (rx * rx);
                    let v = dy / (ry * ry);
                    (dx * u + dy * v - 1.) / (2. * (u * u + v * v).sqrt())
                };
                let mut d = distance(a, b);
                if a > s && b > s {
                    d = d.max(-distance(a - s, b - s));
                }
                let pixel = &mut pixels[y as usize * width as usize + x as usize];
                blend(pixel, color, coverage(d));
            }
        }
    }
    if let Some(i) = actual.iter().zip(&expected).position(|(a, b)| a != b) {
        let x = i / 4 % width as usize;
        let y = i / 4 / width as usize;
        panic!(
            "{bounds:?} stroke {stroke} at ({x}, {y}) channel {}: {} != {}",
            i % 4,
            actual[i],
            expected[i]
        );
    }
}

#[test]
fn ellipse_spans_match_full_scan_at_edges() {
    for bounds in [
        rect(1, 1, 2, 2),
        rect(1, 1, 14, 14),
        rect(0, 0, 64, 48),
        rect(3, 2, 60, 47),
        rect(-1000, 10, 1000, 13),
        rect(30, -2000, 35, 2000),
        rect(-10, -10, 0, 0),
        rect(12, 4, 12, 30),
        rect(i32::MIN, -30, 53, 80),
        rect(-30, i32::MIN, 80, 42),
        rect(i32::MIN, 3, i32::MAX, 46),
        rect(1, i32::MIN, 60, i32::MAX),
        rect(i32::MIN, i32::MIN, i32::MAX, i32::MAX),
    ] {
        for stroke in [0, 1, 3, 6, 12, 23, 24, i32::MAX as u32, u32::MAX] {
            compare(64, 48, bounds, stroke);
        }
    }
    compare(1920, 1080, rect(32, 32, 1881, 1041), 6);
}

#[test]
fn ellipse_spans_match_full_scan_with_random_clipping() {
    let mut seed = 0x2545_f491_u32;
    let mut random = |limit: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed % limit) as i32
    };
    for _ in 0..512 {
        let x = random(96) - 48;
        let y = random(72) - 36;
        let bounds = rect(x, y, x + random(128), y + random(96));
        compare(48, 36, bounds, random(20) as u32);
    }
}
