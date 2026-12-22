//! Loupe geometry, colour text and the pick key's conditions (06).
//! The caller owns the frozen pixels, the cursor and the clipboard.
use crate::{
    region::{DesktopRect, Layout, Placement, Point, Purpose},
    settings::ColorFormat,
};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Physical pixels shown, with the target in the middle of both.
pub const COLUMNS: i32 = 15;
pub const ROWS: i32 = 9;

/// Sixteen logical pixels, so that each one can be told from the next.
/// Rounded down at the loupe's own monitor.
pub fn block_side(dpi: u32) -> i32 {
    (u64::from(dpi) * 16 / 96) as i32
}

/// Row-major desktop coordinates. The range never shifts at a desktop edge,
/// so the target is always the middle one (SC-REQ-607, 608).
pub fn samples(target: Point) -> impl Iterator<Item = Point> {
    (0..ROWS).flat_map(move |row| {
        (0..COLUMNS).map(move |column| Point {
            x: target.x - COLUMNS / 2 + column,
            y: target.y - ROWS / 2 + row,
        })
    })
}

/// SC-REQ-609. Physical pixels, negative left of or above the primary monitor.
pub fn coordinates(target: Point) -> String {
    format!("{}, {}", target.x, target.y)
}

/// The start on one axis, and whether that axis alone clears the target.
fn axis(target: i32, lo: i32, hi: i32, size: i32, gap: i32) -> (i32, bool) {
    let after = hi - (target + 1) - size;
    let before = target - lo - size;
    if after >= gap {
        (target + 1 + gap, true)
    } else if before >= gap {
        (target - gap - size, true)
    } else if after >= before {
        (hi - size, after >= 0)
    } else {
        (lo, before >= 0)
    }
}

/// SC-REQ-610 and SC-EDGE-603. Measure the whole loupe, including its text,
/// at the DPI of the monitor under the cursor. None means that no position
/// on that monitor avoids the target, so the loupe must stay hidden.
pub fn place(
    layout: &Layout,
    target: Point,
    measure: impl FnOnce(u32) -> (i32, i32),
) -> Option<Placement> {
    let monitor = layout.at(target)?;
    let screen = monitor.rect;
    let (w, h) = measure(monitor.dpi);
    if !(1..=screen.width()).contains(&w) || !(1..=screen.height()).contains(&h) {
        return None;
    }
    // At least 16 logical pixels between the two, not counting the target.
    let gap = (u64::from(monitor.dpi) * 16).div_ceil(96) as i32;
    let (left, beside) = axis(target.x, screen.left, screen.right, w, gap);
    let (top, above_or_below) = axis(target.y, screen.top, screen.bottom, h, gap);
    (beside || above_or_below).then_some(Placement {
        monitor,
        rect: DesktopRect {
            left,
            top,
            right: left + w,
            bottom: top + h,
        },
    })
}

/// One picked colour. The loupe, the clipboard and the notice share its text.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColorCode {
    rgb: [u8; 3],
    format: ColorFormat,
}

impl ColorCode {
    /// Frozen pixels are BGRA. The fourth byte carries no transparency.
    pub fn from_bgra([b, g, r, _]: [u8; 4], format: ColorFormat) -> Self {
        Self {
            rgb: [r, g, b],
            format,
        }
    }

    /// SC-REQ-611. https://www.w3.org/TR/css-color-4/#hex-notation
    pub fn text(self) -> String {
        let [r, g, b] = self.rgb;
        match self.format {
            ColorFormat::Hex => format!("#{r:02X}{g:02X}{b:02X}"),
            ColorFormat::Rgb => format!("rgb({r}, {g}, {b})"),
            ColorFormat::Numbers => format!("{r}, {g}, {b}"),
        }
    }
}

/// SC-SAFE-15. A picked colour must not reach a log through a debug print.
impl fmt::Debug for ColorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ColorCode(..)")
    }
}

/// SC-REQ-601–603. `aiming` comes from `Region::aiming` and `enabled` from
/// the settings snapshot taken when the capture started.
#[derive(Clone, Copy, Debug)]
pub struct Conditions {
    pub enabled: bool,
    pub aiming: bool,
    pub dialog_open: bool,
}

impl Conditions {
    pub fn visible(self) -> bool {
        self.enabled && self.aiming && !self.dialog_open
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Press {
    /// Whether the loupe is on screen, not merely enabled.
    pub visible: bool,
    /// Any mouse button, not only the one that draws a selection.
    pub mouse_down: bool,
    /// Holding the keys is not another press.
    pub repeat: bool,
    pub purpose: Purpose,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Pick {
    #[default]
    Ready,
    Writing,
    Done,
}

/// At most one successful write per capture (SC-EDGE-606).
#[derive(Debug, Default)]
pub struct Picker(Pick);

impl Picker {
    /// True starts one write. The caller must report its outcome.
    pub fn press(&mut self, press: Press) -> bool {
        let start = self.0 == Pick::Ready
            && press.visible
            && !press.mouse_down
            && !press.repeat
            && matches!(press.purpose, Purpose::Capture(_));
        if start {
            self.0 = Pick::Writing;
        }
        start
    }

    pub fn writing(&self) -> bool {
        self.0 == Pick::Writing
    }

    /// A failure leaves the capture open for another press (SC-REQ-614).
    pub fn finish(&mut self, copied: bool) {
        if self.writing() {
            self.0 = if copied { Pick::Done } else { Pick::Ready };
        }
    }
}
