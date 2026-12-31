use ft_common::placement::{beside, beside_corner, with_preview};
use super::*;

const EDIT_FONT_DIP: u32 = 20;

/// The window's height for this placement: the lines', or the open panel's wanted height under the input row,
/// within the placement's limit and never under one line. A large panel has all of its placement's height whatever is on it, and so
/// has a file beside the lines.
fn height_for(a: &App, p: &ft_launcher_core::placement::Placement) -> i32 {
    let least = window_height(p, 1);
    if panel_shows(a) && a.plugins.is_large() || preview::shows(a) {
        return p.max_height.max(least);
    }
    match a.plugins.panel_height(large_room(a, p), panel_wide(a)).filter(|_| panel_shows(a)) {
        Some(h) => {
            let dip = INPUT_HEIGHT_DIP + h.ceil().max(0.0) as u32 + FOOTER_HEIGHT_DIP;
            p.dpi.px(dip).min(p.max_height).max(least)
        }
        None => window_height(p, shown_lines(a) + files::question_lines(a)),
    }
}

/// The launcher's own place for its placement `p`: there, or with a plug-in's `strip` over it, the two together in the middle.
pub(super) fn launcher_at(a: &App, p: ft_launcher_core::placement::Placement, height: Option<u32>) -> ft_launcher_core::placement::Placement {
    a.monitors.infos.get(p.monitor).zip(height).map_or(p, |(m, h)| centred_under(&p, strip::room(p.dpi, h), m))
}

/// Where the window goes for the launcher's placement `p`: its own place, larger around it while it shows a large panel, over which no
/// strip stands, or lower at the top of a monitor while a plug-in's strip stands over it; and from there larger to the right and down
/// while it shows a file beside its lines.
pub(super) fn shown_at(a: &App, p: ft_launcher_core::placement::Placement, now: Option<u32>) -> ft_launcher_core::placement::Placement {
    let Some(m) = a.monitors.infos.get(p.monitor) else { return p };
    if panel_shows(a) && a.plugins.is_large() {
        enlarged(&p, LARGE_PANEL_SURFACE, m)
    } else {
        let p = below_strip(p, m, a.strip_at_summon, now);
        if preview::shows(a) { beside(&p, with_preview(p.surface), m).unwrap_or(p) } else { p }
    }
}

pub(super) fn below_strip(
    p: ft_launcher_core::placement::Placement,
    m: &ft_launcher_core::placement::MonitorInfo,
    at_summon: Option<u32>,
    now: Option<u32>,
) -> ft_launcher_core::placement::Placement {
    // A centred input row stays put until the next summon, even across a resize.
    let height = if p.centred { at_summon } else { now };
    height.map_or(p, |h| under_strip(&p, strip::room(p.dpi, h), at_summon.is_some(), now.is_some(), m))
}

pub(super) fn strip_height(a: &App) -> Option<u32> {
    strip::wanted(a).map(|s| s.strip.height())
}

/// How wide the window is with the open plug-in's panel, in logical units: the launcher's width, or a large panel's own.
pub(super) fn panel_wide(a: &App) -> f32 {
    let large = a.plugins.is_large();
    match a.session.placement().and_then(|p| Some((p, a.monitors.infos.get(p.monitor)?))) {
        Some((p, m)) => width_with_panel(p, large, m),
        None if large => LARGE_PANEL_SURFACE.width_dip as f32,
        None => a.prefs.launcher_width.dip() as f32,
    }
}

fn width_with_panel(p: &ft_launcher_core::placement::Placement, large: bool, m: &ft_launcher_core::placement::MonitorInfo) -> f32 {
    let width = if large { enlarged(p, LARGE_PANEL_SURFACE, m).width } else { p.width };
    width as f32 * 96.0 / p.dpi.0 as f32
}

/// How high a large panel may be under the input row of the window placed as `p`, in logical units. `None` for any other panel.
pub(super) fn large_room(a: &App, p: &ft_launcher_core::placement::Placement) -> Option<f32> {
    a.plugins.is_large().then(|| p.max_height as f32 * 96.0 / p.dpi.0 as f32 - (INPUT_HEIGHT_DIP + FOOTER_HEIGHT_DIP) as f32)
}

/// Where the launcher's top left corner is when the window was let go on `monitor` with its own at `at`: there, unless it shows a
/// large panel or a file beside its lines, or was as low as a strip had put it.
pub(super) fn dragged_corner(a: &App, monitor: usize, at: PointPx) -> PointPx {
    let large = panel_shows(a) && a.plugins.is_large();
    match (a.session.placement(), a.monitors.infos.get(monitor), large) {
        (Some(p), Some(m), true) => launcher_corner(at, PointPx { x: p.x, y: p.y }, p.surface, LARGE_PANEL_SURFACE, m),
        (Some(p), Some(m), false) if preview::shows(a) => {
            let was = a.monitors.infos.get(p.monitor).map_or(*p, |m| below_strip(*p, m, a.strip_at_summon, a.strip_at_place));
            let at = released_beside(&was, m, at);
            PointPx { y: dragged_top(a, monitor, at.y), ..at }
        }
        _ => PointPx { x: at.x, y: dragged_top(a, monitor, at.y) },
    }
}

/// The same for a window with a file beside its lines, without which it was at `was`. On a monitor that has no room for that it is
/// where it was let go.
fn released_beside(was: &ft_launcher_core::placement::Placement, m: &ft_launcher_core::placement::MonitorInfo, at: PointPx) -> PointPx {
    match beside(was, with_preview(was.surface), m) {
        Some(_) => beside_corner(at, PointPx { x: was.x, y: was.y }, was.surface, with_preview(was.surface), m),
        None => at,
    }
}

fn dragged_top(a: &App, monitor: usize, top: i32) -> i32 {
    let p = a.session.placement().filter(|p| p.monitor == monitor && !a.plugins.is_large());
    p.zip(a.monitors.infos.get(monitor)).map_or(top, |(p, m)| released_top(*p, m, a.strip_at_summon, a.strip_at_place, top))
}

pub(super) fn released_top(
    p: ft_launcher_core::placement::Placement,
    m: &ft_launcher_core::placement::MonitorInfo,
    at_summon: Option<u32>,
    at_place: Option<u32>,
    top: i32,
) -> i32 {
    if below_strip(p, m, at_summon, at_place).y == top {
        at_summon.map_or(p.y, |h| centred_under(&p, strip::room(p.dpi, h), m).y)
    } else {
        top
    }
}

pub(super) fn place(p: ft_launcher_core::placement::Placement) {
    let p = with(|a| {
        preview::take_flipped();
        a.strip_at_place = strip_height(a);
        shown_at(a, p, a.strip_at_place)
    })
    .unwrap_or(p);
    let h = with(|a| height_for(a, &p)).unwrap_or_else(|| window_height(&p, 1));
    gui::place_at(p.x, p.y, p.width, h);
}

pub(super) fn resize(p: ft_launcher_core::placement::Placement) {
    // What was there before a panel is still shown.
    if with(|a| glide::holds(a)).unwrap_or(false) {
        return;
    }
    if preview::take_flipped() {
        glide::or_because(glide::Why::Changes);
    }
    let (at, height) = with(|a| {
        let height = strip_height(a);
        (shown_at(a, p, height), height)
    })
    .unwrap_or((p, None));
    let h = with(|a| height_for(a, &at)).unwrap_or_else(|| window_height(&at, 1));
    let is = glide::rests();
    let to = if is.right - is.left == at.width {
        RECT { bottom: is.top + h, ..is }
    } else {
        // A large panel, or a file beside the lines, came or went.
        with(|a| a.strip_at_place = height);
        RECT { left: at.x, top: at.y, right: at.x + at.width, bottom: at.y + h }
    };
    glide::go(to);
}

/// The open panel changed: the window takes its height and draws it.
pub(super) fn plugin_resize() {
    with(|a| glide::changed(a));
    if let Some(p) = with(|a| a.session.placement().copied().filter(|_| a.surface.shown() != Some(Mode::History))).flatten() {
        resize(p);
    }
    gui::refresh();
}

/// The font of our dialogs for this DPI (the input box's size), made again only when the DPI changes.
pub(super) fn set_edit_font(dpi: u32) {
    let made = with(|a| {
        if a.font_dpi == dpi && !a.font.is_invalid() {
            return None;
        }
        // SAFETY: a font owned by the app; the old one is deleted after the control lets go of it.
        let font = unsafe {
            CreateFontW(
                -px(dpi, EDIT_FONT_DIP),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                FONT,
            )
        };
        let old = std::mem::replace(&mut a.font, font);
        a.font_dpi = dpi;
        Some(old)
    })
    .flatten();
    if let Some(old) = made.filter(|old| !old.is_invalid()) {
        // SAFETY: deleting a font of ours that nothing uses any more.
        unsafe {
            let _ = DeleteObject(old.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_launcher_core::placement::{dragged, Dpi, MonitorInfo, RectPx};
    use ft_launcher_core::settings::LauncherWidth;

    fn monitor(left: i32, width: i32) -> MonitorInfo {
        let bounds = RectPx { left, top: 0, right: left + width, bottom: 1080 };
        MonitorInfo { primary: left == 0, bounds, work: RectPx { bottom: 1040, ..bounds }, dpi: Dpi(96) }
    }

    /// A large panel is as wide whatever the launcher is, and neither is wider than the screen has room for.
    #[test]
    fn a_panel_is_measured_for_the_window_it_is_in() {
        let m = [monitor(0, 1920), monitor(1920, 800), MonitorInfo { dpi: Dpi(144), ..monitor(0, 1920) }];
        for (width, dip) in [(LauncherWidth::Narrow, 640f32), (LauncherWidth::Medium, 760.0), (LauncherWidth::Wide, 860.0)] {
            for (i, most) in [(0, f32::MAX), (1, 800.0), (2, f32::MAX)] {
                let p = dragged(width, PointPx { x: 0, y: 0 }, i, &m);
                assert_eq!((width_with_panel(&p, false, &m[i]), width_with_panel(&p, true, &m[i])), (dip.min(most), 980f32.min(most)), "{width:?} on {i}");
            }
        }
    }

    /// REQ-1435 and K-1422: the file beside the lines moves nothing that is remembered. Dragged with it, the launcher is where the
    /// window was let go, and one way only where it was dragged one way only; also under a strip.
    #[test]
    fn a_window_let_go_with_a_file_beside_its_lines() {
        let m = [monitor(0, 1920), monitor(1920, 800)];
        for (width, strip) in LauncherWidth::ALL.into_iter().flat_map(|w| [(w, None), (w, Some(60))]) {
            let p = dragged(width, PointPx { x: 1000, y: 580 }, 0, &m);
            let was = below_strip(p, &m[0], strip, strip);
            let large = beside(&was, with_preview(was.surface), &m[0]).unwrap();
            assert_eq!((large.x, large.width), (1000, width.dip() as i32));
            let let_go = |x, y| {
                let at = released_beside(&was, &m[0], PointPx { x, y });
                PointPx { y: released_top(p, &m[0], strip, strip, at.y), ..at }
            };
            assert_eq!(let_go(large.x, large.y), PointPx { x: 1000, y: 580 }, "not moved");
            assert_eq!(let_go(large.x, 300), PointPx { x: 1000, y: 300 });
            assert_eq!(let_go(300, large.y), PointPx { x: 300, y: p.y });
        }
        let p = dragged(LauncherWidth::Wide, PointPx { x: 1000, y: 580 }, 0, &m);
        assert_eq!(released_beside(&p, &m[1], PointPx { x: 2000, y: 300 }), PointPx { x: 2000, y: 300 }, "no room for it there");
    }
}
