//! Where the launcher window appears: the shared placement with the launcher's size.

use ft_common::placement as shared;
pub use ft_common::placement::{
    pins_across, pins_left, primary_index, slot_at, slot_rect, window_height, Dpi, MonitorInfo, PlaceInput, Placement, PointPx, RectPx, SurfaceSpec,
};

use crate::settings::{LauncherWidth, SummonPosition};

/// The launcher window's size in the default width, kept in `ft_common` so other modules place against the same value.
pub use ft_common::placement::LAUNCHER_SURFACE as SURFACE;

/// W, the window's logical width, by default.
pub const WIDTH_DIP: u32 = SURFACE.width_dip;
pub const INPUT_HEIGHT_DIP: u32 = SURFACE.input_height_dip;
pub const LINE_HEIGHT_DIP: u32 = SURFACE.line_height_dip;
pub const FOOTER_HEIGHT_DIP: u32 = SURFACE.footer_height_dip;
/// Lines of results, headers included, that the window shows at most.
pub const MAX_LINES: u32 = SURFACE.max_lines;

/// The launcher window's size in `width`.
pub const fn surface(width: LauncherWidth) -> SurfaceSpec {
    SURFACE.wide(width.dip())
}

/// `monitors` is never empty.
pub fn place(width: LauncherWidth, mode: SummonPosition, input: PlaceInput, remembered: Option<PointPx>, monitors: &[MonitorInfo]) -> Placement {
    shared::place(surface(width), mode, input, remembered, monitors)
}

/// The placement after a drag ends on `monitor` (WIN-03): sized for that monitor, moved inside its work area.
pub fn dragged(width: LauncherWidth, top_left: PointPx, monitor: usize, monitors: &[MonitorInfo]) -> Placement {
    shared::dragged(surface(width), top_left, monitor, monitors)
}

/// The placement of a window the person put somewhere on `monitor`, once it is as wide as `width`.
pub fn centred_across(width: LauncherWidth, top_left: PointPx, monitor: usize, monitors: &[MonitorInfo]) -> Placement {
    shared::centred_across(surface(width), top_left, monitor, monitors)
}

/// The remembered position once the window is as wide as `to` instead of `from`.
pub fn remembered_for(from: LauncherWidth, to: LauncherWidth, at: PointPx, monitors: &[MonitorInfo]) -> PointPx {
    shared::remembered_for(surface(from), surface(to), at, monitors)
}
