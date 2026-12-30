use super::{super::live::*, *};

const SIZE: (u32, u32) = (160, 120);
const COUNT: usize = 160 * 120;

/// Every pixel is another one, and none is like those of another `turn`.
fn picture(turn: u32) -> Vec<u8> {
    let pixel = |i: u32| {
        let [a, b, c, _] = (i + 1)
            .wrapping_mul(0x9E37_79B1 ^ (turn << 8))
            .to_le_bytes();
        [a, b, c, 255]
    };
    (0..COUNT as u32).flat_map(pixel).collect()
}

/// As [`Font`] paints it.
fn measure(text: &str, px: u32) -> (u32, u32) {
    let widest = text.lines().map(str::len).max().unwrap_or(0) as u32;
    (widest * (px / 2), px * text.lines().count() as u32)
}

fn drawn() -> Vec<Mark> {
    let color = Color {
        r: 200,
        g: 40,
        b: 90,
    };
    let mut marks = vec![
        Mark::Text {
            origin: p(100, 70),
            text: "AB\nC".into(),
            color,
            font_px: 28,
        },
        Mark::Text {
            origin: p(-5, 110),
            text: "D".into(),
            color,
            font_px: 28,
        },
    ];
    for stroke in [1, 2, 6, 7, 24] {
        let ends = [
            (p(20, 30), p(130, 90)),
            (p(130, 30), p(126, 33)),
            (p(40, 60), p(41, 118)),
            (p(-30, 50), p(200, 50)),
            (p(80, -40), p(80, 300)),
        ];
        for (start, end) in ends {
            marks.extend([
                Mark::Arrow {
                    start,
                    end,
                    color,
                    stroke,
                },
                Mark::Line {
                    start,
                    end,
                    color,
                    stroke,
                },
                Mark::Freehand {
                    points: vec![start, p(70, 70), end],
                    color,
                    stroke,
                },
            ]);
        }
        for bounds in [rect(10, 10, 90, 60), rect(-20, 90, 200, 119)] {
            marks.push(Mark::Rect {
                bounds,
                color,
                stroke,
            });
            marks.push(Mark::Ellipse {
                bounds,
                color,
                stroke,
            });
        }
    }
    for value in [1, 42, 100, 12345, u32::MAX] {
        for size in [1, 6, 24] {
            marks.push(Mark::Number {
                center: p(80, 60),
                value,
                color,
                thickness: Thickness::clamped(size),
            });
        }
    }
    marks
}

fn masks() -> [Mark; 2] {
    let size = Thickness::MEDIUM;
    [
        Mark::Mosaic {
            bounds: rect(-9, 40, 95, 101),
            size,
        },
        Mark::Blur {
            bounds: rect(60, 21, 170, 77),
            size,
        },
    ]
}

fn close(got: &[u8], want: &[u8], what: &dyn std::fmt::Debug) {
    let far = got.iter().zip(want).position(|(a, b)| a.abs_diff(*b) > 2);
    assert_eq!(far, None, "{what:?}");
}

#[test]
fn a_mark_over_any_picture_looks_as_if_it_was_painted_there() {
    let base = picture(0);
    for mark in drawn() {
        let mut stack = Stack::new(SIZE);
        let marks = std::slice::from_ref(&mark);
        stack.set(marks, &Font, measure).unwrap();
        let mut got = base.clone();
        stack.paint(&mut got).unwrap();
        let want = compose(SIZE.0, SIZE.1, &base, marks, None, &Font).unwrap();
        assert!(want != base, "{mark:?}");
        close(&got, &want, &mark);
        // And in a window over the picture.
        let area = stack.bounds().unwrap();
        let mut got = base.clone();
        let over = stack.over(area, None).unwrap();
        lay_picture(&mut got, rect(0, 0, 160, 120), area, &over, 255);
        close(&got, &want, &mark);
    }
}

#[test]
fn live_segments_match_two_pass_pixels_and_keep_their_padding() {
    let area = rect(0, 0, 160, 120);
    let mut stack = Stack::new(SIZE);
    let ink = Color {
        r: 43,
        g: 125,
        b: 209,
    };
    for (start, end, stroke, color) in [
        (p(32, 28), p(115, 83), 6, ink),
        (p(130, 88), p(28, 49), 1, Color::BLACK),
        (p(-50, 85), p(170, 0), 24, Color::WHITE),
        (p(37, 40), p(36, 41), 7, ink),
        (p(60, 60), p(60, 60), 2, ink),
        (p(130, 3), p(20, 3), 4, ink),
        (p(156, 130), p(156, 2), 9, ink),
    ] {
        for mark in [
            Mark::Arrow {
                start,
                end,
                color,
                stroke,
            },
            Mark::Line {
                start,
                end,
                color,
                stroke,
            },
        ] {
            stack
                .set(std::slice::from_ref(&mark), &Font, measure)
                .unwrap();
            let pad = match mark {
                Mark::Arrow { .. } => (2 * stroke).max(9) + 2,
                _ => stroke / 2 + 3,
            } as i32;
            let bounds = rect(
                start.x.min(end.x) - pad,
                start.y.min(end.y) - pad,
                start.x.max(end.x) + 1 + pad,
                start.y.max(end.y) + 1 + pad,
            );
            assert_eq!(stack.bounds(), bounds.clip(SIZE.0, SIZE.1));
            let layer = Drawn::of(area, |pixels| {
                apply_mark(SIZE.0, SIZE.1, pixels, &mark, &Font)
            })
            .unwrap();
            let mut want = vec![0; COUNT * 4];
            layer.lay(&mut want, area);
            assert!(stack.over(area, None).unwrap() == want, "{mark:?}");
            let mut got = picture(1);
            let mut want = got.clone();
            layer.lay(&mut want, area);
            stack.paint(&mut got).unwrap();
            assert!(got == want, "{mark:?}");
        }
    }
}

#[test]
fn live_rectangles_match_two_pass_layers_pixel_for_pixel() {
    let area = rect(0, 0, 32, 24);
    let mut stack = Stack::new((32, 24));
    let mut marks = vec![
        Mark::Ellipse {
            bounds: rect(2, 1, 29, 22),
            color: Color::RED,
            stroke: 3,
        },
        Mark::Rect {
            bounds: rect(7, 5, 21, 25),
            color: Color {
                r: 10,
                g: 20,
                b: 30,
            },
            stroke: 2,
        },
    ];
    for (bounds, stroke) in [
        (rect(-8, -3, 18, 17), 4),
        (rect(4, 9, 42, 36), 3),
        (rect(-9, -9, 42, 36), 1),
        (rect(8, 3, 12, 16), 2),
        (rect(18, 7, 19, 8), u32::MAX),
        (rect(9, 9, 9, 20), 6),
        (rect(7, 8, 21, 22), 0),
    ] {
        marks.push(Mark::Rect {
            bounds,
            color: Color::RED,
            stroke,
        });
        for _ in 0..marks.len() {
            marks.rotate_left(1);
            stack.set(&marks, &Font, measure).unwrap();
            let mut want = vec![0; 32 * 24 * 4];
            for mark in &marks {
                Drawn::of(area, |pixels| apply_mark(32, 24, pixels, mark, &Font))
                    .unwrap()
                    .lay(&mut want, area);
            }
            assert!(stack.over(area, None).unwrap() == want, "{marks:?}");
        }
        marks.pop();
    }
}

/// SC-REQ-1125.
#[test]
fn a_redaction_is_made_of_every_new_picture_in_its_place() {
    let [mosaic, blur] = masks();
    let line = Mark::Line {
        start: p(0, 50),
        end: p(159, 50),
        color: Color::RED,
        stroke: 6,
    };
    let orders = [
        vec![mosaic.clone(), blur.clone()],
        vec![line.clone(), mosaic.clone(), blur.clone()],
        vec![mosaic.clone(), line.clone(), blur.clone()],
        vec![mosaic, blur, line],
    ];
    let mut stack = Stack::new(SIZE);
    for marks in orders {
        // What was worked out before is used again.
        stack.set(&marks, &Font, measure).unwrap();
        assert!(stack.has_masks());
        for turn in 0..3 {
            let base = picture(turn);
            let want = compose(SIZE.0, SIZE.1, &base, &marks, None, &Font).unwrap();
            let mut got = base.clone();
            stack.paint(&mut got).unwrap();
            assert!(got == want);
            // On the screen nothing of what is below shows through.
            let area = stack.bounds().unwrap();
            let mut under = Vec::new();
            for y in area.top..area.bottom {
                let from = (y as usize * 160 + area.left as usize) * 4;
                under.extend_from_slice(&base[from..][..area.width() as usize * 4]);
            }
            let over = stack.over(area, Some(&under)).unwrap();
            let mut got = vec![0; COUNT * 4];
            lay_picture(&mut got, rect(0, 0, 160, 120), area, &over, 255);
            for (x, y) in [(0, 40), (94, 100), (60, 21), (159, 76), (90, 60)] {
                assert_eq!(at(&got, 160, x, y), at(&want, 160, x, y));
            }
        }
    }
}

#[test]
fn a_stack_follows_the_marks() {
    let mut stack = Stack::new(SIZE);
    let mut marks = drawn();
    marks.extend(masks());
    // One of them twice.
    marks.push(marks[3].clone());
    let base = picture(7);
    for turn in 0..marks.len() {
        marks.rotate_left(1);
        let part = &marks[..turn];
        stack.set(part, &Font, measure).unwrap();
        assert_eq!(stack.is_empty(), part.is_empty());
        let mut got = base.clone();
        stack.paint(&mut got).unwrap();
        let mut fresh = Stack::new(SIZE);
        fresh.set(part, &Font, measure).unwrap();
        let mut want = base.clone();
        fresh.paint(&mut want).unwrap();
        assert!(got == want);
    }
    // One that can not be drawn leaves it as it was.
    struct Broken;
    impl TextRasterizer for Broken {
        fn rasterize(&self, _: &str, _: u32, _: u32, _: u32) -> Result<GlyphMask, Notice> {
            Err(Notice::OutOfMemory)
        }
    }
    let [mosaic, _] = masks();
    stack
        .set(std::slice::from_ref(&mosaic), &Font, measure)
        .unwrap();
    let text = Mark::Text {
        origin: p(1, 1),
        text: "A".into(),
        color: Color::RED,
        font_px: 18,
    };
    assert!(stack.set(&[mosaic, text], &Broken, measure).is_err());
    assert!(stack.has_masks());
    // A mark beside the picture is nothing in it.
    let away = Mark::Blur {
        bounds: rect(200, 0, 300, 50),
        size: Thickness::MEDIUM,
    };
    stack.set(&[away], &Font, measure).unwrap();
    assert!(stack.bounds().is_none() && !stack.has_masks());
}

#[test]
fn a_picture_is_laid_with_its_strength_and_cut_at_the_edge() {
    let mut out = [255u8; 4 * 4];
    let over = [0, 0, 0, 255].repeat(4);
    lay_picture(&mut out, rect(0, 0, 2, 2), rect(1, 1, 3, 3), &over, 255);
    assert_eq!(out[12..], [0, 0, 0, 255]);
    assert_eq!(out[..12], [255; 12]);
    lay_picture(&mut out, rect(0, 0, 2, 2), rect(-1, -1, 1, 1), &over, 51);
    assert_eq!(out[..4], [204, 204, 204, 255]);
    lay_picture(&mut out, rect(0, 0, 2, 2), rect(5, 5, 7, 7), &over, 255);
}
