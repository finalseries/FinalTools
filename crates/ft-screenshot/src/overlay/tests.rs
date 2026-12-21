use super::*;

fn monitor(left: i32, top: i32, dpi: u32) -> Monitor {
    Monitor {
        rect: DesktopRect {
            left,
            top,
            right: left + 640,
            bottom: top + 480,
        },
        dpi,
    }
}

fn pixel(frame: &Frame, x: i32, y: i32) -> u32 {
    let dc = unsafe { CreateCompatibleDC(None) };
    assert!(!dc.is_invalid());
    // SAFETY: a private 1x1 target. Shift the viewport so the queried
    // source pixel lands at (0,0) without reading a real screen.
    unsafe {
        let bitmap = windows::core::Owned::new(CreateBitmap(1, 1, 1, 32, None));
        let old = SelectObject(dc, (*bitmap).into());
        assert!(SetViewportOrgEx(dc, -x, -y, None).as_bool());
        let drawn = frame.present(
            dc,
            windows::Win32::Foundation::RECT {
                left: x,
                top: y,
                right: x + 1,
                bottom: y + 1,
            },
        );
        let result = GetPixel(dc, x, y).0;
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
        assert!(drawn);
        result
    }
}

#[test]
fn mixed_dpi_render_has_exact_edges_and_no_seam() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let selection = DesktopRect {
        left: -50,
        top: 120,
        right: 160,
        bottom: 240,
    };
    let pixels = [44, 80, 160, 255].repeat(640 * 480);
    for dpi in [144, 192] {
        let a = monitor(-640, -40, 96);
        let b = monitor(0, 0, dpi);
        let layout = Layout::new(vec![a, b]).unwrap();
        for m in [a, b] {
            let mut frame = Frame::new(m, &pixels).unwrap();
            assert_eq!(pixel(&frame, 100, 100), 0x162850);
            let damage = frame
                .update(&pixels, &layout, None, Some(selection))
                .unwrap()
                .unwrap();
            assert!(
                damage.left >= 0 && damage.top >= 0 && damage.right <= 640 && damage.bottom <= 480
            );
            let y = 150 - m.rect.top;
            let edge = if m == a { 590 } else { 159 };
            let delta = if m == a { 1 } else { -1 };
            assert_eq!(pixel(&frame, edge, y), 0xf0c828);
            assert_eq!(pixel(&frame, edge + delta, y), 0x2c50a0);
            assert_eq!(pixel(&frame, edge - delta, y), 0x162850);
            let seam = if m == a { 639 } else { 0 };
            assert_eq!(pixel(&frame, seam, y), 0x2c50a0);
            for row in [120, 239] {
                assert_eq!(pixel(&frame, seam, row - m.rect.top), 0xf0c828);
            }
            frame
                .update(&pixels, &layout, Some(selection), None)
                .unwrap();
            assert_eq!(pixel(&frame, edge, y), 0x162850);
        }
    }
    assert!(pixels
        .as_chunks::<4>()
        .0
        .iter()
        .all(|p| *p == [44, 80, 160, 255]));
}

#[test]
fn moving_selection_erases_label_and_handles_on_previous_monitor() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let a = monitor(-640, 0, 96);
    let b = monitor(0, 0, 192);
    let layout = Layout::new(vec![a, b]).unwrap();
    let old = DesktopRect {
        left: -400,
        top: 120,
        right: -300,
        bottom: 200,
    };
    let pixels = vec![255; 640 * 480 * 4];
    let mut frame = Frame::new(a, &pixels).unwrap();
    frame.update(&pixels, &layout, None, Some(old)).unwrap();
    assert_eq!(old.dimensions(), "100 × 80");
    let label = frame::dimensions(&layout, old).unwrap();
    assert_eq!(label.rect.bottom, old.top);
    assert_eq!(pixel(&frame, 242, label.rect.top + 1), 0x30221b);
    assert_eq!(pixel(&frame, 238, 160), 0xffffff);
    frame
        .update(&pixels, &layout, Some(old), Some(b.rect))
        .unwrap();
    assert_eq!(pixel(&frame, 242, label.rect.top + 1), 0x7f7f7f);
    assert_eq!(pixel(&frame, 238, 160), 0x7f7f7f);
    let inside = frame::dimensions(&layout, b.rect).unwrap();
    assert_eq!(inside.monitor, b);
    assert_eq!(inside.rect.top, b.rect.top);
    assert_eq!(inside.rect.height(), 2 * label.rect.height());
}

#[test]
fn capture_coordinates_are_signed_and_cursors_follow_hit_targets() {
    let screen = monitor(-640, -40, 192).rect;
    assert_eq!(
        point(screen, LPARAM(0xfffe_fffd_u32 as isize)),
        Point { x: -643, y: -42 }
    );
    for (hit, expected) in [
        (Hit::Outside, IDC_CROSS),
        (Hit::Interior, IDC_SIZEALL),
        (Hit::Right, IDC_SIZEWE),
        (Hit::Top, IDC_SIZENS),
        (Hit::TopLeft, IDC_SIZENWSE),
        (Hit::BottomLeft, IDC_SIZENESW),
    ] {
        assert_eq!(shape(hit), expected);
    }
}

#[test]
fn rejects_incomplete_frame_before_upload() {
    assert!(matches!(
        Frame::new(monitor(0, 0, 96), &[0; 4]),
        Err(Notice::CaptureFailed)
    ));
}

#[test]
fn toolbar_follows_physical_edges_and_separates_the_label() {
    let a = monitor(-640, -40, 96);
    for dpi in [96, 144, 192] {
        let b = monitor(0, 0, dpi);
        let layout = Layout::new(vec![a, b]).unwrap();
        for (selection, expected) in [
            (
                DesktopRect {
                    left: -300,
                    top: 30,
                    right: 540,
                    bottom: 190,
                },
                b,
            ),
            (
                DesktopRect {
                    left: 130,
                    top: 280,
                    right: 370,
                    bottom: 480,
                },
                b,
            ),
            (
                DesktopRect {
                    left: -345,
                    top: 360,
                    right: -340,
                    bottom: 414,
                },
                a,
            ),
            (b.rect, b),
        ] {
            let p = toolbar::place(&layout, selection, false).unwrap();
            assert_eq!(p.monitor, expected);
            assert_eq!(p.rect.intersection(expected.rect), Some(p.rect));
            assert_eq!(p.rect.width(), frame::px(expected.dpi, 248));
            assert!(p
                .rect
                .intersection(frame::dimensions(&layout, selection).unwrap().rect)
                .is_none());
            if selection == b.rect {
                assert_eq!(p.rect.intersection(selection), Some(p.rect));
            } else {
                assert_eq!(p.rect.intersection(selection), None);
            }
        }
    }
}

#[test]
fn recovery_adds_save_as_between_save_and_pin() {
    let m = monitor(-640, 0, 144);
    let p = toolbar::place(&Layout::new(vec![m]).unwrap(), m.rect, true).unwrap();
    for (i, button) in [
        Button::Output(Selection::Copy),
        Button::Output(Selection::Save),
        Button::SaveAs,
        Button::Output(Selection::Pin),
        Button::Cancel,
    ]
    .into_iter()
    .enumerate()
    {
        let x = p.rect.left + (2 * i as i32 + 1) * p.rect.width() / 10;
        assert_eq!(toolbar::hit(p, Point { x, y: p.rect.top }), Some(button));
        assert_eq!(button.active(true), button == Button::Cancel);
    }
    assert!(Button::SaveAs.active(false));
    let m = monitor(0, 0, 192);
    let p = toolbar::place(&Layout::new(vec![m]).unwrap(), m.rect, true).unwrap();
    assert_eq!(p.rect.intersection(m.rect), Some(p.rect));
    assert_eq!(
        toolbar::hit(
            p,
            Point {
                x: p.rect.left + p.rect.width() / 2,
                y: p.rect.top
            }
        ),
        Some(Button::SaveAs)
    );
    assert_eq!(
        toolbar::hit(
            p,
            Point {
                x: p.rect.right - 1,
                y: p.rect.top
            }
        ),
        Some(Button::Cancel)
    );
}

#[test]
fn toolbar_hit_boundaries_and_output_availability() {
    let m = monitor(-640, 0, 144);
    let p = toolbar::place(&Layout::new(vec![m]).unwrap(), m.rect, false).unwrap();
    let r = p.rect;
    let at = |x| toolbar::hit(p, Point { x, y: r.top });
    assert_eq!(at(r.left - 1), None);
    assert_eq!(at(r.right), None);
    for (i, button) in [
        Button::Output(Selection::Copy),
        Button::Output(Selection::Save),
        Button::Output(Selection::Pin),
        Button::Cancel,
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(at(r.left + (i as i32) * r.width() / 4), Some(button));
        assert_eq!(
            at(r.left + (i as i32 + 1) * r.width() / 4 - 1),
            Some(button)
        );
        assert_eq!(
            button.enabled(),
            matches!(
                button,
                Button::Cancel | Button::Output(Selection::Save | Selection::Pin)
            ) || cfg!(feature = "shot-test-actions")
        );
        assert_eq!(button.active(true), button == Button::Cancel);
    }
    assert_eq!(
        toolbar::hit(
            p,
            Point {
                x: r.left,
                y: r.bottom
            }
        ),
        None
    );
}

#[cfg(feature = "shot-test-actions")]
#[test]
fn result_validation_checks_alpha_and_global_coordinates() {
    let layout = Layout::new(vec![monitor(-640, -40, 96), monitor(0, 100, 192)]).unwrap();
    let origin = &layout;
    let rect = DesktopRect {
        left: -385,
        top: -39,
        right: -383,
        bottom: -38,
    };
    assert_eq!(
        probe::count_errors(origin, rect, &[0, 1, 255, 255, 1, 1, 0, 255]),
        0
    );
    assert_eq!(
        probe::count_errors(origin, rect, &[0, 1, 255, 0, 0, 1, 0, 255]),
        2
    );
    let gap = DesktopRect {
        left: 0,
        top: 0,
        right: 1,
        bottom: 1,
    };
    assert_eq!(probe::count_errors(origin, gap, &[0, 0, 0, 255]), 0);
    assert_eq!(probe::count_errors(origin, gap, &[2, 40, 128, 255]), 1);
}
