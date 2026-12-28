use super::*;
use ft_shot_core::annotate::{constrain_line, constrain_rect, AnnotateSession, Tool};

mod ellipse;
mod live;
mod redaction;
mod replay;

const RED: Pixel = [0, 0, 255, 255];
const WHITE: Pixel = [255; 4];
const BLACK: Pixel = [0, 0, 0, 255];
const BLUE: Pixel = [255, 121, 41, 255];

fn p(x: i32, y: i32) -> LocalPoint {
    LocalPoint { x, y }
}
fn rect(left: i32, top: i32, right: i32, bottom: i32) -> LocalRect {
    LocalRect {
        left,
        top,
        right,
        bottom,
    }
}

fn at(buf: &[u8], w: usize, x: usize, y: usize) -> Pixel {
    buf.as_chunks::<4>().0[y * w + x]
}
fn one(mark: Mark) -> Vec<u8> {
    compose(96, 96, &[255; 96 * 96 * 4], &[mark], None, &Font).unwrap()
}

struct Font;

// Small, deterministic 3x5 glyphs with a blank column between characters.
impl TextRasterizer for Font {
    fn rasterize(&self, text: &str, font: u32, _: u32, _: u32) -> Result<GlyphMask, Notice> {
        let advance = font / 2;
        let width = text
            .lines()
            .map(|line| line.len() as u32 * advance)
            .max()
            .unwrap_or(0);
        let height = font * text.lines().count() as u32;
        let mut alpha = vec![0; (width * height) as usize];
        for (line, s) in text.lines().enumerate() {
            for (column, ch) in s.bytes().enumerate() {
                let rows = match ch {
                    b'0' => [7, 5, 5, 5, 7],
                    b'1' => [2, 6, 2, 2, 7],
                    b'2' => [7, 1, 7, 4, 7],
                    b'3' => [7, 1, 7, 1, 7],
                    b'4' => [5, 5, 7, 1, 1],
                    b'5' => [7, 4, 7, 1, 7],
                    b'6' => [7, 4, 7, 5, 7],
                    b'7' => [7, 1, 2, 2, 2],
                    b'8' => [7, 5, 7, 5, 7],
                    b'9' => [7, 5, 7, 1, 7],
                    b'A' => [2, 5, 7, 5, 5],
                    b'B' => [6, 5, 6, 5, 6],
                    b'C' => [7, 4, 4, 4, 7],
                    b'D' => [6, 5, 5, 5, 6],
                    b'E' => [7, 4, 6, 4, 7],
                    b'F' => [7, 4, 6, 4, 4],
                    _ => panic!("unexpected fixture character"),
                };
                for y in 0..font {
                    for x in 0..advance {
                        let bits: u8 = rows[(5 * y / font) as usize];
                        if bits & (8 >> (4 * x / advance + 1)) != 0 {
                            let offset =
                                (line as u32 * font + y) * width + column as u32 * advance + x;
                            alpha[offset as usize] = 255;
                        }
                    }
                }
            }
        }
        Ok(GlyphMask {
            width,
            height,
            alpha,
        })
    }
}

#[test]
fn axis_lines_are_exact_opaque_bands() {
    for (thickness, size) in [
        (Thickness::THIN, 3),
        (Thickness::MEDIUM, 6),
        (Thickness::THICK, 12),
    ] {
        for vertical in [false, true] {
            let point = |x| if vertical { p(48, x) } else { p(x, 48) };
            let buf = one(Mark::Line {
                start: point(80),
                end: point(12),
                stroke: thickness.stroke_px(),
                color: Color::RED,
            });
            for y in 0..96 {
                for x in 0..96 {
                    let (along, across) = if vertical { (y, x) } else { (x, y) };
                    let first = 48 - size / 2;
                    let inside =
                        (12..=80).contains(&along) && (first..first + size).contains(&across);
                    assert_eq!(at(&buf, 96, x, y), if inside { RED } else { WHITE });
                }
            }
        }
    }
}

#[test]
fn inset_frames_and_shift_shapes() {
    let square = constrain_rect(p(10, 10), p(50, 30), true).unwrap();
    for bounds in [square, rect(10, 10, 80, 22), rect(10, 10, 14, 70)] {
        let buf = one(Mark::Rect {
            bounds,
            color: Color::RED,
            stroke: 6,
        });
        for y in 0..96 {
            for x in 0..96 {
                let margin = (x - 10)
                    .min(y - 10)
                    .min(bounds.right - x - 1)
                    .min(bounds.bottom - y - 1);
                assert_eq!(
                    at(&buf, 96, x as usize, y as usize),
                    if (0..6).contains(&margin) { RED } else { WHITE }
                );
            }
        }
    }
    for bounds in [square, rect(10, 10, 82, 50)] {
        let buf = one(Mark::Ellipse {
            bounds,
            color: Color::RED,
            stroke: 6,
        });
        let cx = (bounds.left + bounds.right) as usize / 2;
        assert_eq!(at(&buf, 96, cx, 30), WHITE);
        assert_eq!(at(&buf, 96, 10, 10), WHITE);
        assert_eq!(at(&buf, 96, cx, 9), WHITE);
        assert_eq!(at(&buf, 96, cx, 11), RED);
        assert_eq!(at(&buf, 96, 14, 30), RED);
        assert_eq!(at(&buf, 96, 17, 30), WHITE);
        assert!(buf
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| (1..255).contains(&p[0])));
    }
}

#[test]
fn diagonals_arrow_tips_and_round_pen() {
    let start = p(10, 10);
    let end = constrain_line(start, p(90, 60), true).unwrap();
    let line = one(Mark::Line {
        start,
        end,
        color: Color::RED,
        stroke: 3,
    });
    for i in 10..=75 {
        assert_eq!(at(&line, 96, i, i), RED);
    }
    assert!((1..255).contains(&at(&line, 96, 40, 42)[0]));
    for (start, end) in [(start, end), (p(8, 48), p(85, 48)), (p(61, 48), p(58, 48))] {
        let arrow = one(Mark::Arrow {
            start,
            end,
            color: Color::RED,
            stroke: 12,
        });
        let (x, y) = (end.x as usize, end.y as usize);
        assert_eq!(at(&arrow, 96, x, y), RED);
        assert_eq!(
            at(&arrow, 96, if start.x > end.x { x - 1 } else { x + 1 }, y),
            WHITE
        );
        if end.x == 85 {
            assert_eq!(at(&arrow, 96, 45, 66), RED);
            assert_eq!(at(&arrow, 96, 41, 66), WHITE);
        }
    }
    let pen = |points, stroke| {
        one(Mark::Freehand {
            points,
            color: Color::RED,
            stroke,
        })
    };
    assert!(pen(vec![], 3).iter().all(|&b| b == 255));
    let path = pen(vec![p(10, 50), p(50, 50), p(50, 10)], 3);
    for i in 10..=50 {
        assert_eq!(at(&path, 96, i, 50), RED);
        assert_eq!(at(&path, 96, 50, i), RED);
    }
    for stroke in [3, 6, 12] {
        let dot = pen(vec![p(48, 48)], stroke);
        assert_eq!(
            (0..96).filter(|&x| at(&dot, 96, x, 48) != WHITE).count(),
            stroke as usize
        );
        assert_eq!(at(&dot, 96, 48, 48), RED);
    }
}

#[test]
fn badges_center_digits_and_choose_contrast() {
    for (value, thickness) in [
        (1, Thickness::THIN),
        (23, Thickness::MEDIUM),
        (123, Thickness::THICK),
    ] {
        for (color, ink) in [
            (Color::RED, WHITE),
            (Color::GREEN, WHITE),
            (Color::BLUE, WHITE),
            (Color::BLACK, WHITE),
            (Color::YELLOW, BLACK),
            (Color::WHITE, BLACK),
            (
                Color {
                    r: 161,
                    g: 161,
                    b: 161,
                },
                BLACK,
            ),
        ] {
            let mark = Mark::Number {
                center: p(48, 48),
                value,
                color,
                thickness,
            };
            let buf = compose(96, 96, &[90; 96 * 96 * 4], &[mark], None, &Font).unwrap();
            let glyph = Font
                .rasterize(&value.to_string(), thickness.badge_font_px(), 96, 96)
                .unwrap();
            for (i, &a) in glyph.alpha.iter().enumerate() {
                if a == 255 {
                    let x = 48 - glyph.width as usize / 2 + i % glyph.width as usize;
                    let y = 48 - glyph.height as usize / 2 + i / glyph.width as usize;
                    assert_eq!(at(&buf, 96, x, y), ink);
                }
            }
            let radius = thickness.badge_diameter_px() as usize / 2;
            assert_eq!(at(&buf, 96, 48, 48 - radius + 2), opaque(color));
            assert_eq!(at(&buf, 96, 48, 47 - radius), [90, 90, 90, 255]);
            assert_eq!(
                at(&buf, 96, 48 + radius, 48) != [90, 90, 90, 255],
                value >= 100
            );
        }
    }
}

struct Fixed;
impl TextRasterizer for Fixed {
    fn rasterize(&self, text: &str, font: u32, w: u32, h: u32) -> Result<GlyphMask, Notice> {
        assert_eq!((text, font, w, h), ("A\nB", 18, 1, 1));
        Ok(GlyphMask {
            width: 2,
            height: 2,
            alpha: vec![128, 0, 255, 255],
        })
    }
}

#[test]
fn clip_without_moving_geometry_or_wrapping_text() {
    let text = |origin| Mark::Text {
        origin,
        text: "A\nB".into(),
        font_px: 18,
        color: Color::RED,
    };
    let mut buf = [255; 64];
    for origin in [p(4, 0), p(0, 4), p(3, 3)] {
        apply_mark(4, 4, &mut buf, &text(origin), &Fixed).unwrap();
    }
    assert_eq!(at(&buf, 4, 3, 3), [127, 127, 255, 255]);
    assert!(buf[..60].iter().all(|&b| b == 255));
    let crop = compose(4, 4, &[255; 64], &[text(p(-1, -17))], None, &Font).unwrap();
    assert_eq!(at(&crop, 4, 0, 0), RED);
    assert_eq!(at(&crop, 4, 0, 1), RED);
    for (point, edge) in [
        (p(-3, 48), (0, 48)),
        (p(98, 48), (95, 48)),
        (p(48, -3), (48, 0)),
        (p(48, 98), (48, 95)),
    ] {
        let buf = one(Mark::Number {
            center: point,
            value: 1,
            color: Color::BLACK,
            thickness: Thickness::THIN,
        });
        assert!(buf.len() == 96 * 96 * 4 && buf.as_chunks::<4>().0.contains(&BLACK));
        let buf = one(Mark::Line {
            start: p(48, 48),
            end: point,
            color: Color::RED,
            stroke: 3,
        });
        assert_eq!(at(&buf, 96, edge.0, edge.1), RED);
    }
    let buf = one(Mark::Rect {
        bounds: rect(-6, -6, 102, 102),
        color: Color::RED,
        stroke: 6,
    });
    assert!(buf.iter().all(|&b| b == 255));
    let buf = one(Mark::Rect {
        bounds: rect(-3, -3, 99, 99),
        color: Color::RED,
        stroke: 6,
    });
    for (x, y) in [(0, 48), (95, 48), (48, 0), (48, 95)] {
        assert_eq!(at(&buf, 96, x, y), RED);
    }
    assert_eq!(at(&buf, 96, 3, 3), WHITE);
}

#[test]
fn invalid_inputs_and_failed_reservations_are_atomic() {
    let blur = Mark::Blur {
        size: Thickness::MEDIUM,
        bounds: rect(-1, 1, 2, 9),
    };
    for (w, h) in [(0, 0), (0, 1), (1, 0), (1, 2), (u32::MAX, u32::MAX)] {
        let mut bytes = [1; 4];
        assert!(compose(w, h, &bytes, &[], None, &Font).is_err());
        assert!(apply_mark(w, h, &mut bytes, &blur, &Font).is_err());
        assert_eq!(bytes, [1; 4]);
    }
    let original = [42; 64];
    let mut bytes = original;
    assert_eq!(
        render(4, 4, &bytes, &[], None, &Font, |_, _| Err(
            Notice::OutOfMemory
        )),
        Err(Notice::OutOfMemory)
    );
    assert_eq!(
        Canvas::new(4, 4, &mut bytes).paint(&blur, &Font, |_, n| {
            assert_eq!(n, 2 * 3 * 4);
            Err(Notice::OutOfMemory)
        }),
        Err(Notice::OutOfMemory)
    );
    assert_eq!(bytes, original);
    struct Bad(bool);
    impl TextRasterizer for Bad {
        fn rasterize(&self, _: &str, _: u32, _: u32, _: u32) -> Result<GlyphMask, Notice> {
            if self.0 {
                return Err(Notice::OutOfMemory);
            }
            Ok(GlyphMask {
                width: 2,
                height: 2,
                alpha: vec![77],
            })
        }
    }
    for mark in [
        Mark::Number {
            center: p(2, 2),
            value: 1,
            color: Color::RED,
            thickness: Thickness::THIN,
        },
        Mark::Text {
            origin: p(0, 0),
            text: "A".into(),
            color: Color::RED,
            font_px: 18,
        },
    ] {
        for (bad, error) in [
            (Bad(true), Notice::OutOfMemory),
            (Bad(false), Notice::CaptureFailed),
        ] {
            assert_eq!(apply_mark(4, 4, &mut bytes, &mark, &bad), Err(error));
            assert_eq!(bytes, original);
        }
    }
    assert_eq!(
        format!("{:?}", Bad(false).rasterize("", 0, 0, 0).unwrap()),
        "GlyphMask"
    );
}
