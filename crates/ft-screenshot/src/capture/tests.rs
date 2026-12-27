use super::*;
use ft_shot_core::region::{Layout, Monitor};
use std::cell::Cell;

fn r(left: i32, top: i32, right: i32, bottom: i32) -> DesktopRect {
    DesktopRect {
        left,
        top,
        right,
        bottom,
    }
}

fn expected(x: i32, y: i32) -> [u8; 4] {
    [(x >> 8) as u8 ^ (y >> 4) as u8, y as u8, x as u8, 255]
}

fn pattern(rect: DesktopRect) -> Result<Vec<u8>, Notice> {
    let mut bytes = Vec::with_capacity(dimensions(rect)?.2);
    for y in rect.top..rect.bottom {
        for x in rect.left..rect.right {
            let [b, g, r, _] = expected(x, y);
            bytes.extend_from_slice(&[b, g, r, 0]);
        }
    }
    Ok(bytes)
}

fn synthetic(rects: Vec<DesktopRect>) -> Frozen<Vec<u8>> {
    acquire(|| true, || Ok(()), || Ok(rects), pattern)
        .unwrap()
        .unwrap()
}

fn check(frozen: &Frozen<Vec<u8>>, rect: DesktopRect, gap: impl Fn(i32, i32) -> bool) {
    let shot = frozen.copy_rect(rect).unwrap();
    assert_eq!(shot.rect, rect);
    assert_eq!(shot.bgra.len(), dimensions(rect).unwrap().2);
    let mut pixels = shot.bgra.as_chunks::<4>().0.iter();
    for y in rect.top..rect.bottom {
        for x in rect.left..rect.right {
            let wanted = if gap(x, y) { BLACK } else { expected(x, y) };
            assert!(pixels.next() == Some(&wanted));
            assert!(frozen.pixel(Point { x, y }) == Some(wanted));
        }
    }
    assert!(pixels.next().is_none());
}

#[test]
fn mixed_dpi_crossing_and_right_monitor_border_are_physical_pixels() {
    let left = r(0, 0, 1920, 1080);
    let right = r(1920, 0, 5760, 2160);
    let frozen = synthetic(vec![left, right]);
    for (dpi, selection) in [(192, r(1800, 100, 2120, 300)), (144, r(5750, 0, 5760, 10))] {
        let layout = Layout::new(vec![
            Monitor {
                rect: left,
                dpi: 96,
            },
            Monitor { rect: right, dpi },
        ])
        .unwrap();
        assert_eq!(layout.bounds(), frozen.bounds());
        assert_eq!(
            layout
                .at(Point {
                    x: selection.right - 1,
                    y: selection.top
                })
                .unwrap()
                .dpi,
            dpi
        );
        check(&frozen, selection, |_, _| false);
    }
}

#[test]
fn staggered_monitors_fill_exactly_the_uncovered_area_with_opaque_black() {
    let frozen = synthetic(vec![r(0, 0, 1920, 1080), r(1920, 300, 3840, 1380)]);
    check(&frozen, r(1800, 0, 2040, 400), |x, y| x >= 1920 && y < 300);
    check(&frozen, r(1920, 0, 2040, 300), |_, _| true);
}

#[test]
fn negative_desktop_portrait_full_extent_and_single_pixel_strips() {
    let frozen = synthetic(vec![
        r(-24, -30, 0, 20),
        r(0, 0, 48, 20),
        r(48, -30, 60, 20),
    ]);
    assert_eq!(frozen.bounds(), r(-24, -30, 60, 20));
    check(&frozen, frozen.bounds(), |x, y| {
        (0..48).contains(&x) && y < 0
    });
    check(&frozen, r(-24, -30, -23, 20), |_, _| false);
    check(&frozen, r(-24, 19, 60, 20), |_, _| false);
    check(&frozen, r(59, 19, 60, 20), |_, _| false);
    assert!(frozen.pixel(Point { x: 60, y: 19 }).is_none());
    for bad in [r(-25, 1, -20, 3), r(-1, 0, -1, 1), r(0, 0, 61, 20)] {
        assert!(matches!(frozen.copy_rect(bad), Err(Notice::CaptureFailed)));
    }
}

#[test]
fn one_flush_and_one_read_per_screen_no_recapture_or_overlay_pixels() {
    let flushes = Cell::new(0);
    let reads = Cell::new(0);
    let frozen = acquire(
        || true,
        || {
            flushes.set(flushes.get() + 1);
            Ok(())
        },
        || Ok(vec![r(0, 0, 2, 2), r(2, 0, 4, 2)]),
        |rect| {
            assert_eq!(flushes.get(), 1);
            reads.set(reads.get() + 1);
            pattern(rect)
        },
    )
    .unwrap()
    .unwrap();
    let mut layer = frozen.copy_rect(frozen.bounds()).unwrap();
    layer.bgra.fill(0);
    check(&frozen, frozen.bounds(), |_, _| false);
    assert_eq!((flushes.get(), reads.get()), (1, 2));
}

#[test]
fn non_default_desktop_skips_and_switches_discard_results_or_errors() {
    let skipped = acquire::<Vec<u8>>(|| false, || panic!(), || panic!(), |_| panic!());
    assert!(matches!(skipped, Ok(None)));
    for fail in [false, true] {
        let desktop = Cell::new(true);
        let result = acquire(
            || desktop.get(),
            || Ok(()),
            || Ok(vec![r(0, 0, 1, 1)]),
            |rect| {
                desktop.set(false);
                if fail {
                    Err(Notice::CaptureFailed)
                } else {
                    pattern(rect)
                }
            },
        );
        assert!(matches!(result, Ok(None)));
    }
    let calls = Cell::new(0);
    let result = acquire(
        || {
            calls.set(calls.get() + 1);
            calls.get() != 3
        },
        || Ok(()),
        || Ok(vec![r(0, 0, 1, 1), r(1, 0, 2, 1)]),
        |rect| {
            assert_eq!(rect.left, 0);
            pattern(rect)
        },
    );
    assert!(matches!(result, Ok(None)));
}

#[test]
fn errors_release_all_frames_without_publishing_a_partial_desktop() {
    struct Frame<'a>(&'a Cell<bool>);
    impl AsRef<[u8]> for Frame<'_> {
        fn as_ref(&self) -> &[u8] {
            &[0; 4]
        }
    }
    impl Drop for Frame<'_> {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }
    for failure in [Notice::OutOfMemory, Notice::CaptureFailed] {
        let released = Cell::new(false);
        let result = acquire(
            || true,
            || Ok(()),
            || Ok(vec![r(0, 0, 1, 1), r(1, 0, 2, 1)]),
            |rect| {
                if rect.left == 0 {
                    Ok(Frame(&released))
                } else {
                    Err(failure.clone())
                }
            },
        );
        assert_eq!(result.err(), Some(failure));
        assert!(released.get());
    }
}

#[test]
fn invalid_geometry_truncated_planes_and_unrepresentable_sizes_fail_closed() {
    for rects in [vec![], vec![r(0, 0, 0, 1)], vec![r(0, 0, 2, 2)]] {
        let result = acquire(|| true, || Ok(()), || Ok(rects), |_| Ok([0; 4]));
        assert!(matches!(result, Err(Notice::CaptureFailed)));
    }
    for rect in [r(i32::MIN, 0, 0, 1), r(0, 0, i32::MAX, i32::MAX)] {
        assert_eq!(dimensions(rect), Err(Notice::OutOfMemory));
    }
    let result = acquire::<Vec<u8>>(
        || true,
        || Err(Notice::CaptureFailed),
        || panic!(),
        |_| panic!(),
    );
    assert!(matches!(result, Err(Notice::CaptureFailed)));
}
