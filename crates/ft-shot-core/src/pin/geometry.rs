use super::{PinId, PinView};
use crate::region::{DesktopRect, Point};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DisplayMonitor {
    pub monitor: DesktopRect,
    pub work: DesktopRect,
    pub dpi: u32,
    pub primary: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayLayout {
    monitors: Vec<DisplayMonitor>,
    bounds: DesktopRect,
    primary_work: DesktopRect,
}

// DesktopRect::width and height use signed differences.
fn valid(rect: DesktopRect) -> bool {
    rect.left < rect.right
        && rect.top < rect.bottom
        && rect.right.checked_sub(rect.left).is_some()
        && rect.bottom.checked_sub(rect.top).is_some()
}

impl DisplayLayout {
    pub fn new(mut monitors: Vec<DisplayMonitor>) -> Option<Self> {
        monitors.sort_unstable();
        let first = monitors.first()?;
        let mut bounds = first.monitor;
        for m in &monitors {
            if m.dpi == 0 || !valid(m.work) || m.monitor.intersection(m.work) != Some(m.work) {
                return None;
            }
            bounds.left = bounds.left.min(m.monitor.left);
            bounds.top = bounds.top.min(m.monitor.top);
            bounds.right = bounds.right.max(m.monitor.right);
            bounds.bottom = bounds.bottom.max(m.monitor.bottom);
        }
        // Stable fallback even if enumeration order changes.
        let primary_work = monitors.iter().find(|m| m.primary).unwrap_or(first).work;
        valid(bounds).then_some(Self {
            monitors,
            bounds,
            primary_work,
        })
    }

    pub fn monitors(&self) -> &[DisplayMonitor] {
        &self.monitors
    }

    pub fn bounds(&self) -> DesktopRect {
        self.bounds
    }

    pub fn primary_work(&self) -> DesktopRect {
        self.primary_work
    }

    pub fn overlaps(&self, content: DesktopRect) -> bool {
        self.monitors
            .iter()
            .any(|m| m.monitor.intersection(content).is_some())
    }

    // A valid origin leaves at least one content pixel on a real monitor.
    // Project onto each monitor's allowed origins, then pick the nearest.
    pub(super) fn clamp(&self, target: Point, (w, h): (i32, i32)) -> Point {
        fn axis(pos: i32, start: i32, end: i32, size: i32) -> i32 {
            pos.clamp(
                start.saturating_sub(size - 1),
                (end - 1).min(i32::MAX - size),
            )
        }
        self.monitors
            .iter()
            .map(|m| Point {
                x: axis(target.x, m.monitor.left, m.monitor.right, w),
                y: axis(target.y, m.monitor.top, m.monitor.bottom, h),
            })
            .min_by_key(|p| {
                i128::from(p.x.abs_diff(target.x)).pow(2)
                    + i128::from(p.y.abs_diff(target.y)).pow(2)
            })
            .expect("nonempty layout")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinPlacement {
    AtDesktop { left: i32, top: i32 },
    CenteredOnMonitor { work_area: DesktopRect },
}

/// All rectangles are half-open. Use the full content rectangle as the
/// sampling transform so clipping never changes the phase of the image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    pub outer: DesktopRect,
    pub window: DesktopRect,
    pub content: DesktopRect,
    /// Content pixels to paint in desktop coordinates, excluding the frame.
    pub destination: Option<DesktopRect>,
    /// Outward-rounded original pixel coverage before filtering.
    pub source: Option<DesktopRect>,
    pub borders: Borders,
}

/// True when any part of the corresponding original frame strip is visible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Borders {
    pub left: bool,
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
}

impl PinView {
    pub fn new(
        id: PinId,
        image_width: u32,
        image_height: u32,
        placement: PinPlacement,
        topmost: bool,
    ) -> Option<Self> {
        let w = i32::try_from(image_width).ok()?;
        let h = i32::try_from(image_height).ok()?;
        if w == 0 || h == 0 {
            return None;
        }
        // Even at maximum zoom, dimensions must fit DesktopRect.
        w.checked_mul(super::MAX_SCALE as i32)?;
        h.checked_mul(super::MAX_SCALE as i32)?;
        let (left, top) = match placement {
            PinPlacement::AtDesktop { left, top } => (left, top),
            PinPlacement::CenteredOnMonitor { work_area: r } => {
                if !valid(r) {
                    return None;
                }
                if w > r.width() || h > r.height() {
                    (r.left, r.top)
                } else {
                    (r.left + (r.width() - w) / 2, r.top + (r.height() - h) / 2)
                }
            }
        };
        left.checked_add(w)?;
        top.checked_add(h)?;
        Some(Self {
            id,
            image_width,
            image_height,
            left,
            top,
            scale: 1.0,
            opacity_percent: 100,
            topmost,
            user_hidden: false,
            capture_hidden: false,
        })
    }

    pub(super) fn size_at(&self, scale: f64) -> (i32, i32) {
        let pixels = |n| ((f64::from(n) * scale).round() as i32).max(1);
        (pixels(self.image_width), pixels(self.image_height))
    }

    pub fn display_size(&self) -> (i32, i32) {
        self.size_at(self.scale)
    }

    pub fn content_rect(&self) -> DesktopRect {
        let (w, h) = self.display_size();
        DesktopRect {
            left: self.left,
            top: self.top,
            right: self.left.saturating_add(w),
            bottom: self.top.saturating_add(h),
        }
    }

    pub fn outer_rect(&self, border_px: i32) -> DesktopRect {
        let r = self.content_rect();
        let margin = (i32::MAX - r.width().max(r.height())) / 2;
        let b = border_px.clamp(0, margin);
        DesktopRect {
            left: r.left.saturating_sub(b),
            top: r.top.saturating_sub(b),
            right: r.right.saturating_add(b),
            bottom: r.bottom.saturating_add(b),
        }
    }

    /// Small windows can move without repainting. Only oversized windows
    /// need a new desktop intersection on each drag.
    pub fn viewport(&self, desktop: DesktopRect, border_px: i32) -> Option<Viewport> {
        if !valid(desktop) {
            return None;
        }
        let content = self.content_rect();
        let outer = self.outer_rect(border_px);
        let window = if outer.width().max(outer.height()) > 4096 {
            outer.intersection(desktop)?
        } else {
            outer
        };
        let destination = content.intersection(window);
        let source = destination.map(|d| {
            fn span(a: i32, b: i32, offset: i32, display: i32, original: u32) -> (i32, i32) {
                let scaled = |p| (p - offset) as u64 * u64::from(original);
                (
                    (scaled(a) / display as u64) as i32,
                    scaled(b).div_ceil(display as u64) as i32,
                )
            }
            let (left, right) = span(
                d.left,
                d.right,
                content.left,
                content.width(),
                self.image_width,
            );
            let (top, bottom) = span(
                d.top,
                d.bottom,
                content.top,
                content.height(),
                self.image_height,
            );
            DesktopRect {
                left,
                top,
                right,
                bottom,
            }
        });
        let borders = Borders {
            left: window.left < content.left,
            top: window.top < content.top,
            right: window.right > content.right,
            bottom: window.bottom > content.bottom,
        };
        Some(Viewport {
            outer,
            window,
            content,
            destination,
            source,
            borders,
        })
    }
}
