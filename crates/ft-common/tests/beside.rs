//! 14-files, the selected file beside the results: where the input window goes for it, from the launcher's own place.

use ft_common::placement::{beside, beside_corner, dragged, place, slot_at, slot_rect, Dpi, MonitorInfo, PlaceInput, Placement, PointPx, RectPx, LAUNCHER_SURFACE, PREVIEW_SURFACE};
use ft_common::summon::SummonPosition;

fn monitor(left: i32, top: i32, width: i32, height: i32, dpi: u32) -> MonitorInfo {
    let bounds = RectPx { left, top, right: left + width, bottom: top + height };
    MonitorInfo { primary: left == 0, bounds, work: RectPx { bottom: bounds.bottom - 48, ..bounds }, dpi: Dpi(dpi) }
}

fn put(x: i32, y: i32, i: usize, m: &[MonitorInfo]) -> Placement {
    dragged(LAUNCHER_SURFACE, PointPx { x, y }, i, m)
}

/// The list is the launcher's: its input row, its lines and its bar are as high, and the corner where one types stays.
#[test]
fn it_grows_down() {
    assert_eq!(PREVIEW_SURFACE.height_dip(PREVIEW_SURFACE.max_lines), 568);
    for (width, height, dpi) in [(1920, 1080, 96), (2560, 1440, 120), (2560, 1440, 144), (3840, 2160, 192)] {
        let m = [monitor(0, 0, width, height, dpi)];
        let p = place(LAUNCHER_SURFACE, SummonPosition::PrimaryMonitor, PlaceInput { pointer_monitor: 0, foreground_monitor: 0 }, None, &m);
        let p = Placement { x: 200, ..p };
        let large = beside(&p, PREVIEW_SURFACE, &m[0]).unwrap();
        assert_eq!((large.x, large.y), (p.x, p.y), "{width}");
        assert_eq!((large.width, large.max_height, large.max_lines), (Dpi(dpi).px(860), Dpi(dpi).px(568), 12), "{width}");
        assert_eq!(slot_rect(&large, 3), slot_rect(&p, 3));
        assert_eq!((slot_at(&p, slot_rect(&large, 11).0), slot_at(&large, slot_rect(&large, 11).0)), (None, Some(11)));
    }
}

#[test]
fn it_moves_only_as_far_as_the_work_area_asks() {
    let m = [monitor(0, 0, 1920, 1080, 96), monitor(1920, -300, 2560, 1440, 144), monitor(-1366, 0, 1366, 768, 96)];
    for (i, m_i) in m.iter().enumerate() {
        for at in [(-9999, -9999), (9999, 9999), (m_i.work.left + 30, m_i.work.top + 20)] {
            let p = put(at.0, at.1, i, &m);
            let large = beside(&p, PREVIEW_SURFACE, m_i).unwrap();
            assert!(m_i.work.contains(&large.max_rect()), "{i} {at:?} {large:?}");
            assert!(large.x == p.x || large.x < p.x && large.x + large.width == m_i.work.right, "{i} {at:?} {large:?}");
            assert!(large.y == p.y || large.y < p.y && large.y + large.max_height == m_i.work.bottom, "{i} {at:?} {large:?}");
            assert_eq!(large.monitor, i);
        }
    }
}

/// K-1432: at least all of its width, or none of it; a low screen has fewer lines.
#[test]
fn a_narrow_screen_has_none_and_a_low_one_fewer_lines() {
    for (width, dpi, there) in [(860, 96, true), (859, 96, false), (1290, 144, true), (1289, 144, false), (1074, 120, false)] {
        let m = [monitor(0, 0, width, 1200, dpi)];
        assert_eq!(beside(&put(0, 0, 0, &m), PREVIEW_SURFACE, &m[0]).is_some(), there, "{width} at {dpi}");
    }
    let m = [monitor(0, 0, 1366, 48 + 40 + 5 * 40 + 48 + 10, 96)];
    let p = put(0, 0, 0, &m);
    let large = beside(&p, PREVIEW_SURFACE, &m[0]).unwrap();
    assert_eq!((large.max_lines, large.max_height, large.y), (5, 288, p.y));
}

#[test]
fn dragged_it_leaves_the_launcher_where_it_was_let_go() {
    let m = [monitor(0, 0, 1920, 1080, 96), monitor(1920, 0, 2560, 1440, 144), monitor(4480, 0, 1366, 500, 96)];
    let corner = |at, was, i: usize| beside_corner(at, was, LAUNCHER_SURFACE, PREVIEW_SURFACE, &m[i]);
    let back = |at: PointPx, i: usize| beside(&put(at.x, at.y, i, &m), PREVIEW_SURFACE, &m[i]).unwrap();
    for (i, m_i) in m.iter().enumerate() {
        let work = m_i.work;
        let large = back(PointPx { x: work.left, y: work.top }, i);
        let last = PointPx { x: work.right - large.width, y: work.bottom - large.max_height };
        for was in [PointPx { x: work.left, y: work.top }, PointPx { x: work.right - 300, y: work.bottom - 100 }, PointPx { x: -5000, y: 9000 }] {
            for (x, y) in [(work.left - 50, work.top - 9), (work.left + 40, work.top + 30), (last.x, last.y), (last.x + 1, last.y + 1), (work.right, work.bottom)] {
                let at = back(corner(PointPx { x, y }, was, i), i);
                assert_eq!((at.x, at.y), (x.clamp(work.left, last.x), y.clamp(work.top, last.y)), "{i} {was:?} {x} {y}");
            }
        }
        // Not moved, or moved one way only: the launcher keeps the place that is its own the other way.
        let p = put(work.right, work.bottom, i, &m);
        let at = back(PointPx { x: p.x, y: p.y }, i);
        assert!(at.y < p.y || large.max_height == p.max_height);
        assert_eq!(corner(PointPx { x: at.x, y: at.y }, PointPx { x: p.x, y: p.y }, i), PointPx { x: p.x, y: p.y }, "{i}");
        assert_eq!(corner(PointPx { x: at.x - 7, y: at.y }, PointPx { x: p.x, y: p.y }, i), PointPx { x: at.x - 7, y: p.y }, "{i}");
    }
}
