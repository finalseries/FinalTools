/// Physical grid coordinates relative to the selection. Drags may leave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalPoint {
    pub x: i32,
    pub y: i32,
}

/// Exclusive right and bottom grid lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl LocalRect {
    pub fn width(self) -> u32 {
        self.right.max(self.left).abs_diff(self.left)
    }

    pub fn height(self) -> u32 {
        self.bottom.max(self.top).abs_diff(self.top)
    }

    fn nonempty(self) -> Option<Self> {
        (self.left < self.right && self.top < self.bottom).then_some(self)
    }

    /// The least rectangle that holds both.
    pub fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    pub fn clip(self, width: u32, height: u32) -> Option<Self> {
        Self {
            left: self.left.max(0),
            top: self.top.max(0),
            right: self.right.min(i32::try_from(width).unwrap_or(i32::MAX)),
            bottom: self.bottom.min(i32::try_from(height).unwrap_or(i32::MAX)),
        }
        .nonempty()
    }

    /// Iterate over the clipped target in row order, including partial edge blocks.
    pub fn mosaic_blocks(self, block: u32) -> impl Iterator<Item = Self> {
        let step = block.max(1) as usize;
        let bottom = if self.left < self.right {
            self.bottom
        } else {
            self.top
        };
        (self.top..bottom).step_by(step).flat_map(move |top| {
            (self.left..self.right).step_by(step).map(move |left| Self {
                left,
                top,
                right: left.saturating_add_unsigned(block).min(self.right),
                bottom: top.saturating_add_unsigned(block).min(self.bottom),
            })
        })
    }
}

// Limit both axes together so even an extreme projection remains exactly diagonal.
// A stationary axis expands towards positive coordinates unless already at MAX.
fn diagonal(start: LocalPoint, end: LocalPoint, distance: u32) -> LocalPoint {
    let limit = |s, e| {
        if e < s || s == i32::MAX {
            i32::MIN
        } else {
            i32::MAX
        }
    };
    let x = limit(start.x, end.x);
    let y = limit(start.y, end.y);
    let d = distance.min(start.x.abs_diff(x)).min(start.y.abs_diff(y));
    let offset = |s: i32, edge| {
        if edge < s {
            s.saturating_sub_unsigned(d)
        } else {
            s.saturating_add_unsigned(d)
        }
    };
    LocalPoint {
        x: offset(start.x, x),
        y: offset(start.y, y),
    }
}

pub fn constrain_rect(start: LocalPoint, end: LocalPoint, square: bool) -> Option<LocalRect> {
    let end = if square {
        let side = start.x.abs_diff(end.x).max(start.y.abs_diff(end.y));
        diagonal(start, end, side)
    } else {
        end
    };
    LocalRect {
        left: start.x.min(end.x),
        top: start.y.min(end.y),
        right: start.x.max(end.x),
        bottom: start.y.max(end.y),
    }
    .nonempty()
}

/// Snap to the nearest octant, projecting the endpoint onto that direction.
pub fn constrain_line(start: LocalPoint, end: LocalPoint, shift: bool) -> Option<LocalPoint> {
    if start == end {
        return None;
    }
    if !shift {
        return Some(end);
    }
    let dx = i64::from(end.x) - i64::from(start.x);
    let dy = i64::from(end.y) - i64::from(start.y);
    let octant = ((dy as f64).atan2(dx as f64) / std::f64::consts::FRAC_PI_4).round() as i32;
    Some(match octant.rem_euclid(4) {
        0 => LocalPoint { y: start.y, ..end },
        2 => LocalPoint { x: start.x, ..end },
        _ => diagonal(start, end, ((dx.abs() + dy.abs() + 1) / 2) as u32),
    })
}
