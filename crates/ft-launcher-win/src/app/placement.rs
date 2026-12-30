use super::*;

const EDIT_FONT_DIP: u32 = 20;

/// The window's height for this placement: the lines', or the open panel's wanted height under the input row,
/// within the placement's limit and never under one line. A large panel has all of its placement's height whatever is on it.
fn height_for(a: &App, p: &ft_launcher_core::placement::Placement) -> i32 {
    let least = window_height(p, 1);
    if panel_shows(a) && a.plugins.is_large() {
        return p.max_height.max(least);
    }
    match a.plugins.panel_height(large_room(a, p)).filter(|_| panel_shows(a)) {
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
/// strip stands, or lower at the top of a monitor while a plug-in's strip stands over it.
pub(super) fn shown_at(a: &App, p: ft_launcher_core::placement::Placement, now: Option<u32>) -> ft_launcher_core::placement::Placement {
    let Some(m) = a.monitors.infos.get(p.monitor) else { return p };
    if panel_shows(a) && a.plugins.is_large() {
        enlarged(&p, LARGE_PANEL_SURFACE, m)
    } else {
        below_strip(p, m, a.strip_at_summon, now)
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

/// How high a large panel may be under the input row of the window placed as `p`, in logical units. `None` for any other panel.
pub(super) fn large_room(a: &App, p: &ft_launcher_core::placement::Placement) -> Option<f32> {
    a.plugins.is_large().then(|| p.max_height as f32 * 96.0 / p.dpi.0 as f32 - (INPUT_HEIGHT_DIP + FOOTER_HEIGHT_DIP) as f32)
}

/// Where the launcher's top left corner is when the window was let go on `monitor` with its own at `at`: there, unless it shows a
/// large panel or was as low as a strip had put it.
pub(super) fn dragged_corner(a: &App, monitor: usize, at: PointPx) -> PointPx {
    let large = panel_shows(a) && a.plugins.is_large();
    match (a.session.placement(), a.monitors.infos.get(monitor), large) {
        (Some(p), Some(m), true) => launcher_corner(at, PointPx { x: p.x, y: p.y }, p.surface, LARGE_PANEL_SURFACE, m),
        _ => PointPx { x: at.x, y: dragged_top(a, monitor, at.y) },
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
        // A large panel came or went.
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
