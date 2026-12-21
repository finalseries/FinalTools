//! Acceptance-only numeric observations. Never expose screenshot bytes.
use super::*;

pub(super) const QUERY: u32 = WM_APP + 40;
pub(super) const KEY: u32 = WM_APP + 41;
pub(super) const CHANGE: u32 = WM_APP + 42;

pub(super) fn handle(overlay: &Overlay, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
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
        9 => differences(&overlay.frozen),
        10 => overlay.panes.len() as isize,
        12 => overlay.frozen_at as isize,
        11 => overlay
            .panes
            .get(l.0 as usize)
            .map_or(0, |p| (p.window.0).0 as isize),
        _ => -1,
    };
    LRESULT(value)
}

fn coordinate(rect: Option<DesktopRect>, i: usize) -> isize {
    rect.map_or(0, |r| [r.left, r.top, r.right, r.bottom][i] as isize)
}

fn differences(frozen: &Frozen) -> isize {
    let origin = frozen.bounds();
    let mut errors = 0;
    for (rect, pixels) in frozen.screens() {
        for (i, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let x = rect.left.abs_diff(origin.left) + (i % rect.width() as usize) as u32;
            let y = rect.top.abs_diff(origin.top) + (i / rect.width() as usize) as u32;
            let expected = [
                ((x >> 8) & 15 | (y >> 4) & 240) as u8,
                y as u8,
                x as u8,
                255,
            ];
            errors += isize::from(*pixel != expected);
        }
    }
    errors
}
