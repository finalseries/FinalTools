//! 08-plugins, a large panel: where the input window goes for one, from the launcher's own place.

use ft_common::placement::{dragged, enlarged, place, Dpi, MonitorInfo, PlaceInput, PointPx, RectPx, LARGE_PANEL_SURFACE, LAUNCHER_SURFACE};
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
        assert_eq!((large.width, large.max_height), (Dpi(dpi).px(800), Dpi(dpi).px(576)), "{width}");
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
            // It covers the launcher's place, which is where it comes from and goes back to.
            assert!(large.x <= p.x && large.x + large.width >= p.x + p.width, "{i} {at:?} {large:?}");
        }
    }
}
