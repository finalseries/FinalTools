//! Physical desktop geometry shared by the overlay and the frozen image.
//! Coordinates are signed Win32 virtual-screen coordinates. DPI scales UI only.
mod boxes;
mod detect;
mod selection;
pub use boxes::boxes;
pub use detect::{detectable, exposed, Kind, TopLevel, Traits};
pub use selection::{Direction, Effect, Hit, Input, Marks, Purpose, Region};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// Grid lines. The right and bottom edges are exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DesktopRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl DesktopRect {
    pub fn width(self) -> i32 {
        self.right - self.left
    }
    pub fn height(self) -> i32 {
        self.bottom - self.top
    }

    pub fn dimensions(self) -> String {
        format!("{} × {}", self.width(), self.height())
    }

    pub fn contains(self, p: Point) -> bool {
        (self.left..self.right).contains(&p.x) && (self.top..self.bottom).contains(&p.y)
    }

    pub fn intersection(self, other: Self) -> Option<Self> {
        Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
        .nonempty()
    }

    fn nonempty(self) -> Option<Self> {
        (self.left < self.right && self.top < self.bottom).then_some(self)
    }

    fn clamp(self, p: Point) -> Point {
        Point {
            x: p.x.clamp(self.left, self.right),
            y: p.y.clamp(self.top, self.bottom),
        }
    }

    /// Origin of this rectangle is (0, 0) in local coordinates.
    pub fn local(self, p: Point) -> Point {
        Point {
            x: p.x - self.left,
            y: p.y - self.top,
        }
    }

    /// Signed offsets may lie outside the window during mouse capture.
    pub fn desktop(self, p: Point) -> Point {
        Point {
            x: self.left + p.x,
            y: self.top + p.y,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Monitor {
    pub rect: DesktopRect,
    pub dpi: u32,
}

/// Sorted so an enumeration order change alone never cancels a capture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    monitors: Vec<Monitor>,
    bounds: DesktopRect,
}

impl Layout {
    pub fn new(mut monitors: Vec<Monitor>) -> Option<Self> {
        monitors.sort_unstable();
        let mut bounds = monitors.first()?.rect;
        for &Monitor { rect, dpi } in &monitors {
            rect.nonempty()?;
            if dpi == 0 {
                return None;
            }
            bounds.left = bounds.left.min(rect.left);
            bounds.top = bounds.top.min(rect.top);
            bounds.right = bounds.right.max(rect.right);
            bounds.bottom = bounds.bottom.max(rect.bottom);
        }
        Some(Self { monitors, bounds })
    }

    pub fn monitors(&self) -> &[Monitor] {
        &self.monitors
    }
    pub fn bounds(&self) -> DesktopRect {
        self.bounds
    }

    /// None in a desktop gap. The image reader supplies opaque black there.
    pub fn at(&self, p: Point) -> Option<Monitor> {
        self.monitors.iter().copied().find(|m| m.rect.contains(p))
    }

    // Only exposed edges extend to the far grid line. Check the next pixel
    // along each axis independently, including on staggered monitors.
    fn grid(&self, p: Point) -> Point {
        let Some(m) = self.at(p) else {
            return self.bounds.clamp(p);
        };
        let right = p.x == m.rect.right - 1
            && self
                .at(Point {
                    x: m.rect.right,
                    ..p
                })
                .is_none();
        let bottom = p.y == m.rect.bottom - 1
            && self
                .at(Point {
                    y: m.rect.bottom,
                    ..p
                })
                .is_none();
        Point {
            x: p.x + i32::from(right),
            y: p.y + i32::from(bottom),
        }
    }

    /// Measure in physical pixels at the chosen monitor's DPI. Return None
    /// if the component cannot fit on that monitor at its measured size.
    pub fn place(
        &self,
        selection: DesktopRect,
        item: Item,
        measure: impl FnOnce(u32) -> (i32, i32),
    ) -> Option<Placement> {
        selection.nonempty()?;
        let anchor = match item {
            Item::Dimensions => Point {
                x: selection.left,
                y: selection.top,
            },
            Item::Toolbar => Point {
                x: selection.right - 1,
                y: selection.bottom - 1,
            },
        };
        let monitor = self.at(anchor).unwrap_or_else(|| {
            self.monitors
                .iter()
                .copied()
                .max_by_key(|m| {
                    m.rect
                        .intersection(selection)
                        .map_or(0, |r| i64::from(r.width()) * i64::from(r.height()))
                })
                .expect("nonempty layout")
        });
        let screen = monitor.rect;
        let (w, h) = measure(monitor.dpi);
        if !(1..=screen.width()).contains(&w) || !(1..=screen.height()).contains(&h) {
            return None;
        }
        let above = selection.top - h;
        let (x, y) = match item {
            Item::Dimensions => (
                selection.left,
                if above >= screen.top {
                    above
                } else {
                    selection.top
                },
            ),
            Item::Toolbar => {
                let y = if selection.bottom + h <= screen.bottom {
                    selection.bottom
                } else if above >= screen.top {
                    above
                } else {
                    selection.bottom - h
                };
                // Under the middle of what this screen shows of the selection.
                let left = selection.left.max(screen.left);
                let right = selection.right.min(screen.right);
                (left.midpoint(right) - w / 2, y)
            }
        };
        let left = x.clamp(screen.left, screen.right - w);
        let top = y.clamp(screen.top, screen.bottom - h);
        Some(Placement {
            monitor,
            rect: DesktopRect {
                left,
                top,
                right: left + w,
                bottom: top + h,
            },
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Dimensions,
    Toolbar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub monitor: Monitor,
    pub rect: DesktopRect,
}
