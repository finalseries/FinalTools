use ft_shot_core::{
    annotate::{AnnotateSession, LocalPoint, Tool},
    loupe::*,
    notice::{HostNotice, Notice},
    region::{DesktopRect, Input, Layout, Marks, Monitor, Point, Purpose, Region},
    settings::{ColorFormat, Context, Document, Key, Selection, Settings},
    wire::{Error, FromHelper},
};

const CAPTURE: Purpose = Purpose::Capture(Selection::Toolbar);
const PRESS: Press = Press {
    visible: true,
    mouse_down: false,
    repeat: false,
    purpose: CAPTURE,
};

fn p(x: i32, y: i32) -> Point {
    Point { x, y }
}

fn monitor(left: i32, top: i32, width: i32, height: i32, dpi: u32) -> Monitor {
    Monitor {
        rect: DesktopRect {
            left,
            top,
            right: left + width,
            bottom: top + height,
        },
        dpi,
    }
}

fn layout(monitors: &[Monitor]) -> Layout {
    Layout::new(monitors.to_vec()).unwrap()
}

/// A plausible loupe: the magnified blocks above a two-line text row.
fn size(dpi: u32) -> (i32, i32) {
    let side = block_side(dpi);
    (COLUMNS * side, ROWS * side + (dpi * 40 / 96) as i32)
}

#[test]
fn block_side_rounds_down_at_each_scale() {
    for (dpi, side) in [
        (96, 16),
        (106, 17),
        (120, 20),
        (144, 24),
        (168, 28),
        (192, 32),
        (240, 40),
        (288, 48),
        (480, 80),
    ] {
        assert_eq!(block_side(dpi), side, "{dpi}");
    }
}

#[test]
fn samples_are_row_major_around_the_target() {
    for target in [p(500, 400), p(0, 0), p(1919, 500), p(-1920, -40)] {
        let points: Vec<_> = samples(target).collect();
        assert_eq!(points.len(), 135);
        assert_eq!(points[67], target);
        for (i, at) in points.into_iter().enumerate() {
            let (column, row) = (i as i32 % 15, i as i32 / 15);
            assert_eq!(at, p(target.x - 7 + column, target.y - 4 + row));
        }
    }
}

#[test]
fn samples_cross_a_mixed_dpi_seam_and_leave_gaps_unowned() {
    let pair = layout(&[
        monitor(0, 0, 1920, 1080, 96),
        monitor(1920, 0, 3840, 2160, 192),
    ]);
    let right = samples(p(1919, 500)).filter(|at| pair.at(*at).unwrap().dpi == 192);
    assert_eq!(right.count(), 7 * 9);

    let single = layout(&[monitor(0, 0, 1920, 1080, 96)]);
    let outside: Vec<_> = samples(p(0, 0)).map(|at| single.at(at).is_none()).collect();
    for (i, outside) in outside.into_iter().enumerate() {
        assert_eq!(outside, i % 15 < 7 || i / 15 < 4);
    }

    // The gap above a lowered right monitor is inside the desktop bounds.
    let staggered = layout(&[
        monitor(0, 0, 1920, 1080, 96),
        monitor(1920, 300, 1920, 1080, 96),
    ]);
    let gaps = samples(p(1919, 299)).filter(|at| staggered.at(*at).is_none());
    assert_eq!(gaps.count(), 7 * 5);
}

#[test]
fn flips_each_axis_on_its_own_at_150_percent() {
    let l = layout(&[monitor(0, 0, 1920, 1080, 144)]);
    let (w, h) = size(144);
    for (at, right, below) in [
        (p(100, 100), true, true),
        (p(1900, 100), false, true),
        (p(100, 1060), true, false),
        (p(1900, 1060), false, false),
    ] {
        let r = place(&l, at, size).unwrap().rect;
        assert_eq!((r.width(), r.height()), (w, h));
        // Exactly 24 untouched pixels between the target and the loupe.
        let left = if right { at.x + 25 } else { at.x - 24 - w };
        let top = if below { at.y + 25 } else { at.y - 24 - h };
        assert_eq!((r.left, r.top), (left, top), "{at:?}");
    }
}

#[test]
fn switches_sides_only_when_the_gap_no_longer_fits() {
    let l = layout(&[monitor(0, 0, 1920, 1080, 96)]);
    let (w, _) = size(96);
    let last = 1920 - w - 16 - 1;
    assert_eq!(place(&l, p(last, 100), size).unwrap().rect.right, 1920);
    let flipped = place(&l, p(last + 1, 100), size).unwrap().rect;
    assert_eq!(flipped.right, last + 1 - 16);
}

#[test]
fn fractional_gaps_round_up() {
    // 16 logical pixels at 110% are 17.67 physical ones.
    let l = layout(&[monitor(0, 0, 1920, 1080, 106)]);
    let r = place(&l, p(100, 100), size).unwrap().rect;
    assert_eq!((r.left, r.top), (119, 119));
}

#[test]
fn stays_on_the_cursor_monitor_at_its_own_scale() {
    let a = monitor(0, 0, 1920, 1080, 96);
    let b = monitor(1920, 0, 3840, 2160, 192);
    let l = layout(&[a, b]);
    for (at, owner) in [(p(1919, 500), a), (p(1920, 500), b)] {
        let placed = place(&l, at, size).unwrap();
        assert_eq!(placed.monitor, owner);
        assert_eq!(placed.rect.intersection(owner.rect), Some(placed.rect));
        assert_eq!(placed.rect.width(), COLUMNS * block_side(owner.dpi));
    }
    assert!(place(&l, p(100, 1500), size).is_none());
}

#[test]
fn every_position_is_on_screen_and_clear_of_the_target() {
    for (width, height, dpi) in [
        (640, 480, 96),
        (1000, 480, 192),
        (740, 360, 144),
        (500, 200, 96),
        (250, 480, 96),
    ] {
        let m = monitor(-300, -200, width, height, dpi);
        let l = layout(&[m]);
        let (w, h) = size(dpi);
        let gap = (dpi * 16 / 96) as i32;
        for y in m.rect.top..m.rect.bottom {
            for x in m.rect.left..m.rect.right {
                let r = place(&l, p(x, y), size).unwrap().rect;
                assert_eq!(r.intersection(m.rect), Some(r), "{width} {x} {y}");
                assert!(!r.contains(p(x, y)), "{width} {x} {y}");
                // Keep the full gap wherever that axis has room for it.
                let fits_x = m.rect.right - x > w + gap || x - m.rect.left >= w + gap;
                let fits_y = m.rect.bottom - y > h + gap || y - m.rect.top >= h + gap;
                let apart_x = (r.left - x - 1).max(x - r.right);
                let apart_y = (r.top - y - 1).max(y - r.bottom);
                assert_eq!(apart_x >= gap, fits_x, "{width} {x} {y}");
                assert_eq!(apart_y >= gap, fits_y, "{width} {x} {y}");
            }
        }
    }
}

#[test]
fn hides_when_no_position_can_avoid_the_target() {
    let l = layout(&[monitor(0, 0, 300, 220, 96)]);
    assert!(place(&l, p(150, 110), size).is_none());
    // Near a corner the same loupe still clears it.
    let r = place(&l, p(10, 10), size).unwrap().rect;
    assert!(!r.contains(p(10, 10)));
    for too_big in [(301, 10), (10, 221), (0, 10), (10, 0)] {
        assert!(place(&l, p(10, 10), |_| too_big).is_none());
    }
}

#[test]
fn coordinates_are_signed_physical_pixels() {
    assert_eq!(coordinates(p(1919, 500)), "1919, 500");
    assert_eq!(coordinates(p(-1920, 0)), "-1920, 0");
}

#[test]
fn color_text_matches_each_format_exactly() {
    for (bgra, hex, rgb, numbers) in [
        (
            [60, 43, 26, 255],
            "#1A2B3C",
            "rgb(26, 43, 60)",
            "26, 43, 60",
        ),
        ([0, 0, 0, 255], "#000000", "rgb(0, 0, 0)", "0, 0, 0"),
        (
            [255, 255, 255, 0],
            "#FFFFFF",
            "rgb(255, 255, 255)",
            "255, 255, 255",
        ),
        ([10, 0, 171, 9], "#AB000A", "rgb(171, 0, 10)", "171, 0, 10"),
    ] {
        for (format, expected) in [
            (ColorFormat::Hex, hex),
            (ColorFormat::Rgb, rgb),
            (ColorFormat::Numbers, numbers),
        ] {
            assert_eq!(ColorCode::from_bgra(bgra, format).text(), expected);
        }
    }
}

#[test]
fn debug_output_never_carries_a_color() {
    for format in [ColorFormat::Hex, ColorFormat::Rgb, ColorFormat::Numbers] {
        let code = ColorCode::from_bgra([60, 43, 26, 255], format);
        assert_eq!(format!("{code:?}"), "ColorCode(..)");
        assert_eq!(format!("{:?}", Some(code)), "Some(ColorCode(..))");
    }
}

#[test]
fn an_invalid_stored_format_falls_back_to_hex() {
    let ctx = Context {
        pictures: r"C:\Pictures",
        videos: r"C:\Videos",
        installed: &|_| false,
    };
    assert!(Settings::defaults(&ctx).loupe);
    for value in [r#""hsl""#, "7", "null"] {
        let file = format!(r#"{{"v":1,"data":{{"color_format":{value}}}}}"#);
        let (settings, invalid) = Document::read(Some(&file)).unwrap().effective(&ctx);
        assert_eq!(invalid, [Key::ColorFormat]);
        let code = ColorCode::from_bgra([60, 43, 26, 255], settings.color_format);
        assert_eq!(code.text(), "#1A2B3C");
    }
}

fn visible(region: &Region, marks: Marks) -> bool {
    Conditions {
        enabled: true,
        aiming: region.aiming(marks),
        dialog_open: false,
    }
    .visible()
}

#[test]
fn visible_only_while_aiming_through_a_whole_capture() {
    let l = layout(&[monitor(0, 0, 1920, 1080, 96)]);
    let mut r = Region::new(l, CAPTURE);
    let mut s = AnnotateSession::default();
    let corner = p(299, 299);
    assert!(visible(&r, s.marks()));
    r.input(Input::Down(p(100, 100)), s.marks());
    r.input(Input::Move(p(300, 300)), s.marks());
    assert!(visible(&r, s.marks()));
    r.input(Input::Up(p(300, 300)), s.marks());
    assert!(!visible(&r, s.marks()));

    // An edge or a corner shows it, moving the whole selection does not.
    for (start, shown) in [(corner, true), (p(200, 200), false), (p(100, 200), true)] {
        r.input(Input::Down(start), s.marks());
        assert_eq!(visible(&r, s.marks()), shown);
        r.input(Input::Up(start), s.marks());
        assert!(!visible(&r, s.marks()));
    }

    s.select_tool(Tool::Number);
    r.input(Input::Down(corner), s.marks());
    assert!(!visible(&r, s.marks()));
    r.input(Input::Up(corner), s.marks());
    s.pointer_down(LocalPoint { x: 9, y: 9 }, (200, 200), false);
    s.select_tool(Tool::Number);
    r.input(Input::Down(corner), s.marks());
    assert!(!visible(&r, s.marks()));

    assert!(s.undo());
    r.input(Input::Down(corner), s.marks());
    assert!(visible(&r, s.marks()));
}

#[test]
fn the_setting_or_a_dialog_hides_it() {
    for (enabled, aiming, dialog_open) in [
        (false, true, false),
        (true, false, false),
        (true, true, true),
    ] {
        assert!(!Conditions {
            enabled,
            aiming,
            dialog_open,
        }
        .visible());
    }
}

#[test]
fn pick_needs_a_visible_loupe_a_free_mouse_and_a_fresh_press() {
    for blocked in [
        Press {
            visible: false,
            ..PRESS
        },
        Press {
            mouse_down: true,
            ..PRESS
        },
        Press {
            repeat: true,
            ..PRESS
        },
        Press {
            purpose: Purpose::Ocr,
            ..PRESS
        },
    ] {
        let mut picker = Picker::default();
        assert!(!picker.press(blocked), "{blocked:?}");
        assert!(!picker.writing());
        // An ignored press must not use up the capture's one pick.
        assert!(picker.press(PRESS));
    }
}

#[test]
fn one_success_per_capture_but_failures_can_retry() {
    let mut picker = Picker::default();
    picker.finish(true);
    assert!(picker.press(PRESS));
    assert!(picker.writing() && !picker.press(PRESS));
    picker.finish(false);
    assert!(!picker.writing());
    assert!(picker.press(PRESS));
    picker.finish(true);
    assert!(!picker.press(PRESS));
    // A late failure report cannot reopen a finished pick.
    picker.finish(false);
    assert!(!picker.press(PRESS) && !picker.writing());
}

fn frame(body: &str) -> Vec<u8> {
    let mut frame = (body.len() as u32).to_le_bytes().to_vec();
    frame.extend_from_slice(body.as_bytes());
    frame
}

#[test]
fn color_notices_carry_only_the_color_and_never_print_it() {
    for (format, text) in [
        (ColorFormat::Hex, "已复制 #1A2B3C"),
        (ColorFormat::Rgb, "已复制 rgb(26, 43, 60)"),
        (ColorFormat::Numbers, "已复制 26, 43, 60"),
    ] {
        let color = ColorCode::from_bgra([60, 43, 26, 255], format);
        let notice = Notice::ColorCopied { color };
        assert_eq!(notice.text(), text);
        let message = FromHelper::Notice(notice.clone());
        assert_eq!(
            FromHelper::decode(&message.encode().unwrap()),
            Ok(message.clone())
        );
        for debug in [
            format!("{message:?}"),
            format!("{:?}", HostNotice::Helper(notice)),
        ] {
            assert!(debug.contains("ColorCode(..)"));
            assert!(!debug.contains("26") && !debug.contains("1A"), "{debug}");
        }
    }
    let failed = FromHelper::Notice(Notice::ColorFailed);
    assert_eq!(Notice::ColorFailed.text(), "取色失败，请重试");
    assert_eq!(FromHelper::decode(&failed.encode().unwrap()), Ok(failed));
}

#[test]
fn color_notices_reject_free_text_coordinates_and_out_of_range_channels() {
    let notice = |color: &str| {
        frame(&format!(
            r#"{{"type":"notice","code":"color_copied","args":{{"color":{color}}}}}"#
        ))
    };
    assert!(FromHelper::decode(&notice(r#"{"rgb":[26,43,60],"format":"hex"}"#)).is_ok());
    for color in [
        r##""#1A2B3C""##,
        r#"{"rgb":[26,43],"format":"hex"}"#,
        r#"{"rgb":[26,43,256],"format":"hex"}"#,
        r#"{"rgb":[26,43,60],"format":"secret"}"#,
        r#"{"rgb":[26,43,60],"format":"hex","x":500}"#,
    ] {
        assert_eq!(
            FromHelper::decode(&notice(color)),
            Err(Error::InvalidMessage),
            "{color}"
        );
    }
}

#[test]
fn a_cleared_clipboard_has_its_own_notice() {
    let notice = Notice::ColorFailedCleared;
    assert_eq!(notice.text(), "取色失败，剪贴板原内容可能已清空");
    let message = FromHelper::Notice(notice);
    assert_eq!(FromHelper::decode(&message.encode().unwrap()), Ok(message));
}
