//! 08-plugins, a large panel and a strip: where the input window goes for one, from the launcher's own place.

use ft_common::placement::{centred_under, dragged, enlarged, launcher_left, lowered, place, under_strip, Dpi, MonitorInfo, PlaceInput, PointPx, RectPx, LARGE_PANEL_SURFACE, LAUNCHER_SURFACE};
use ft_common::summon::SummonPosition;

fn monitor(left: i32, width: i32, height: i32, dpi: u32) -> MonitorInfo {
    let bounds = RectPx { left, top: 0, right: left + width, bottom: height };
    MonitorInfo { primary: left == 0, bounds, work: RectPx { bottom: height - 48, ..bounds }, dpi: Dpi(dpi) }
}

#[test]
fn it_grows_around_the_launcher_and_down() {
    for (width, height, dpi) in [(1920, 1080, 96), (2560, 1440, 144), (3840, 2160, 192)] {
        let m = [monitor(0, width, height, dpi)];
        let p = place(LAUNCHER_SURFACE, SummonPosition::PrimaryMonitor, PlaceInput { pointer_monitor: 0, foreground_monitor: 0 }, None, &m);
        let large = enlarged(&p, LARGE_PANEL_SURFACE, &m[0]);
        assert_eq!((large.width, large.max_height), (Dpi(dpi).px(980), Dpi(dpi).px(640)), "{width}");
        assert_eq!(large.y, p.y, "the input row stays where the person types");
        assert_eq!(large.x + large.width / 2, p.x + p.width / 2);
    }
}

#[test]
fn it_stays_in_the_work_area_and_is_never_smaller() {
    let m = [monitor(0, 1920, 1080, 96), monitor(1920, 1366, 768, 96), monitor(3286, 700, 460, 96)];
    for (i, m_i) in m.iter().enumerate() {
        for at in [(-9999, -9999), (9999, 9999), (m_i.work.left + 300, 100)] {
            let p = dragged(LAUNCHER_SURFACE, PointPx { x: at.0, y: at.1 }, i, &m);
            let large = enlarged(&p, LARGE_PANEL_SURFACE, m_i);
            assert!(large.x >= m_i.work.left && large.x + large.width <= m_i.work.right, "{i} {at:?} {large:?}");
            assert!(large.y == p.y && large.y + large.max_height <= m_i.work.bottom, "{i} {at:?} {large:?}");
            assert!(large.width >= p.width && large.max_height >= p.max_height, "{i} {at:?} {large:?}");
            // As many lines as its height has room for, and not one more.
            let high = |lines| m_i.dpi.px(LARGE_PANEL_SURFACE.height_dip(lines));
            assert!(high(large.max_lines) <= large.max_height, "{i} {at:?} {large:?}");
            assert!(large.max_lines == LARGE_PANEL_SURFACE.max_lines || high(large.max_lines + 1) > large.max_height, "{i} {at:?} {large:?}");
            // It covers the launcher's place, which is where it comes from and goes back to.
            assert!(large.x <= p.x && large.x + large.width >= p.x + p.width, "{i} {at:?} {large:?}");
        }
    }
}

/// In the middle of the work area, not of the monitor, also where that starts below 0 or has a bar at the top.
#[test]
fn it_is_in_the_middle_and_so_is_it_with_a_strip() {
    let at = PlaceInput { pointer_monitor: 0, foreground_monitor: 0 };
    let middle = |top: i32, bottom: i32, m: &MonitorInfo| ((top - m.work.top) - (m.work.bottom - bottom)).abs() <= 1;
    for (top, width, height, dpi, bar) in [(0, 2560, 1440, 144, 0), (0, 1920, 1080, 96, 48), (-1201, 1920, 1201, 120, 0), (0, 1366, 768, 96, 0)] {
        let bounds = RectPx { left: 0, top, right: width, bottom: top + height };
        let m = [MonitorInfo { primary: true, bounds, work: RectPx { top: top + bar, bottom: top + height - 72 + bar, ..bounds }, dpi: Dpi(dpi) }];
        let room = Dpi(dpi).px(80);
        let p = place(LAUNCHER_SURFACE, SummonPosition::PointerMonitor, at, None, &m);
        assert!(middle(p.y, p.y + p.max_height, &m[0]), "{p:?}");
        let under = centred_under(&p, room, &m[0]);
        assert!(middle(under.y - room, under.y + under.max_height, &m[0]), "{under:?}");
        assert_eq!((under.x, under.width, under.max_height), (p.x, p.width, p.max_height));
        assert_eq!(lowered(&under, room, &m[0]), under, "it has its room");
        // Where the person let it go, it stays, in the very middle too.
        let put = dragged(LAUNCHER_SURFACE, PointPx { x: p.x, y: p.y }, 0, &m);
        assert_eq!(centred_under(&put, room, &m[0]), put);
        let again = place(LAUNCHER_SURFACE, SummonPosition::Remembered, at, Some(PointPx { x: p.x, y: p.y }), &m);
        assert_eq!(centred_under(&again, room, &m[0]), again);
    }
    // No room for both: the window keeps its place.
    let low = [monitor(0, 1366, 540, 96)];
    let p = place(LAUNCHER_SURFACE, SummonPosition::PointerMonitor, at, None, &low);
    assert_eq!(centred_under(&p, 80, &low[0]), p);
}

/// A work area with room for a strip, but not for one over a window that is in the middle alone.
#[test]
fn a_strip_that_comes_later_does_not_move_the_row() {
    let m = [monitor(0, 1366, 448 + 120 + 48, 96)];
    let at = PlaceInput { pointer_monitor: 0, foreground_monitor: 0 };
    let p = place(LAUNCHER_SURFACE, SummonPosition::PointerMonitor, at, None, &m);
    assert_eq!((p.y, p.max_height), (60, 448));
    let y = |p: &_, at_summon, now| under_strip(p, 80, at_summon, now, &m[0]).y;
    assert_eq!((y(&p, false, false), y(&p, false, true)), (60, 60), "it came later");
    assert_eq!((y(&p, true, true), y(&p, true, false)), (100, 100), "it was there, and went");
    let put = dragged(LAUNCHER_SURFACE, PointPx { x: p.x, y: p.y }, 0, &m);
    assert_eq!((y(&put, false, false), y(&put, false, true), y(&put, true, true)), (60, 80, 80), "where the person put it");
}

#[test]
fn it_goes_down_for_a_strip_only_at_the_top_and_keeps_its_height() {
    let m = [monitor(0, 1920, 1080, 96), monitor(1920, 1366, 500, 96)];
    let at = |y: i32, i: usize| dragged(LAUNCHER_SURFACE, PointPx { x: 2000 * i as i32, y }, i, &m);
    for (y, to) in [(0, 80), (79, 80), (80, 80), (300, 300)] {
        let (p, l) = (at(y, 0), lowered(&at(y, 0), 80, &m[0]));
        assert_eq!((l.y, l.x, l.max_height), (to, p.x, p.max_height));
    }
    assert_eq!(lowered(&at(0, 1), 80, &m[1]), at(0, 1), "it would reach past the bottom");
}

#[test]
fn dragged_it_stays_where_it_was_let_go() {
    let m = [monitor(0, 1920, 1080, 96), monitor(1920, 1366, 768, 144), monitor(3286, 700, 460, 96)];
    let back = |x: i32, i: usize| enlarged(&dragged(LAUNCHER_SURFACE, PointPx { x, y: 100 }, i, &m), LARGE_PANEL_SURFACE, &m[i]);
    for (i, m_i) in m.iter().enumerate() {
        let last = m_i.work.right - back(m_i.work.left, i).width;
        // The launcher was at the left edge, in the middle, at the right edge or on another monitor.
        for was in [m_i.work.left, (m_i.work.left + m_i.work.right) / 2, m_i.work.right - 640, -5000, 9000] {
            for left in (m_i.work.left - 50..m_i.work.right).step_by(7).chain([last - 1, last, last + 1]) {
                let x = launcher_left(left, was, LAUNCHER_SURFACE, LARGE_PANEL_SURFACE, m_i);
                assert_eq!(back(x, i).x, left.clamp(m_i.work.left, last), "{i} {was} {left}");
            }
        }
        // Not moved, or only up and down: the launcher stays in its own place, at an edge too.
        for x in m_i.work.left..=m_i.work.right - dragged(LAUNCHER_SURFACE, PointPx { x: 0, y: 0 }, i, &m).width {
            assert_eq!(launcher_left(back(x, i).x, x, LAUNCHER_SURFACE, LARGE_PANEL_SURFACE, m_i), x);
        }
    }
}

#[test]
fn a_taller_strip_leaves_the_remembered_place_intact() {
    let m = [monitor(0, 1920, 1080, 96)];
    let p = dragged(LAUNCHER_SURFACE, PointPx { x: 200, y: 60 }, 0, &m);
    assert_eq!(under_strip(&p, 96 + 8, true, true, &m[0]).y, 104);
    assert_eq!(under_strip(&p, 96 + 8, true, false, &m[0]).y, 60);
}
