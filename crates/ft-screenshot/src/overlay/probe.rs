//! Acceptance-only numeric observations. Never expose screenshot bytes.
use super::*;

pub(super) const QUERY: u32 = WM_APP + 40;
pub(super) const KEY: u32 = WM_APP + 41;
pub(super) const CHANGE: u32 = WM_APP + 42;
pub(super) const FAIL_OUTPUT: u32 = WM_APP + 43;

pub(super) fn handle(overlay: &Overlay, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == FAIL_OUTPUT {
        overlay.fail_output.set(true);
        return LRESULT(0);
    }
    if m == KEY {
        overlay.key(VIRTUAL_KEY(w.0 as u16), l.0 & 1 != 0, l.0 & 2 != 0);
        return LRESULT(0);
    }
    if m == CHANGE {
        overlay.check_layout.set(true);
        overlay.simulate_change.set(true);
        return LRESULT(0);
    }
    let r = overlay.region.borrow();
    let value = match w.0 {
        0 => r.rect().is_some() as isize,
        1..=4 => coordinate(r.rect(), w.0 - 1),
        5..=8 => coordinate(
            r.rect()
                .and_then(|rect| frame::dimensions(r.layout(), rect))
                .map(|p| p.rect),
            w.0 - 5,
        ),
        17 => overlay.annotate.borrow().active_count() as isize,
        18 => overlay.allows_loupe() as isize,
        19 => overlay.dialog_open() as isize,
        20 => overlay.annotate.borrow().marks().text_editing as isize,
        21 => overlay.annotate.borrow().marks().composing as isize,
        22 => overlay.annotate.borrow().can_redo() as isize,
        23..=26 => coordinate(
            overlay
                .toolbar
                .get()
                .and_then(|bar| toolbar::slots(bar).get(l.0 as usize).copied())
                .map(|(_, slot)| slot),
            w.0 - 23,
        ),
        27..=30 => coordinate(shown(overlay).map(|v| v.at.rect), w.0 - 27),
        31 => shown(overlay).map_or(0, |v| v.target.x as isize),
        32 => shown(overlay).map_or(0, |v| v.target.y as isize),
        33 => overlay.detect.shown.get().is_some() as isize,
        34..=37 => coordinate(overlay.detect.shown.get(), w.0 - 34),
        38 => overlay.detect.cursor.get().map_or(-1, |p| p.x as isize),
        39 => overlay.detect.cursor.get().map_or(-1, |p| p.y as isize),
        9 => differences(&overlay.frozen, r.layout()),
        10 => overlay.panes.len() as isize,
        12 => overlay.frozen_at as isize,
        13..=16 => coordinate(overlay.toolbar.get().map(|p| p.rect), w.0 - 13),
        11 => overlay
            .panes
            .get(l.0 as usize)
            .map_or(0, |p| (p.window.0).0 as isize),
        _ => -1,
    };
    LRESULT(value)
}

fn shown(overlay: &Overlay) -> Option<loupe::View> {
    overlay.loupe.as_ref()?.shown.get()
}

fn coordinate(rect: Option<DesktopRect>, i: usize) -> isize {
    rect.map_or(0, |r| [r.left, r.top, r.right, r.bottom][i] as isize)
}

fn differences(frozen: &Frozen, layout: &Layout) -> isize {
    frozen
        .screens()
        .map(|(rect, pixels)| count_errors(layout, rect, pixels))
        .sum()
}

pub(super) fn count_errors(layout: &Layout, rect: DesktopRect, pixels: &[u8]) -> isize {
    let origin = layout.bounds();
    let mut errors = 0;
    for (i, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let at = rect.desktop(Point {
            x: (i % rect.width() as usize) as i32,
            y: (i / rect.width() as usize) as i32,
        });
        let x = at.x.abs_diff(origin.left);
        let y = at.y.abs_diff(origin.top);
        let expected = if layout.at(at).is_none() {
            [0, 0, 0, 255]
        } else {
            [
                ((x >> 8) & 15 | (y >> 4) & 240) as u8,
                y as u8,
                x as u8,
                255,
            ]
        };
        errors += isize::from(*pixel != expected);
    }
    errors
}
