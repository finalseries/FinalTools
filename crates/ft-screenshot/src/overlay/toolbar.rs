//! Physical hit targets and painting share the same half-open rectangles.
use super::{
    frame::{local, px},
    *,
};
use ft_shot_core::region::{Item, Placement};
use windows::Win32::Foundation::COLORREF;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Button {
    Output(Selection),
    Cancel,
}

use Button::{Cancel, Output};
const BUTTONS: [(Button, &str); 4] = [
    (Output(Selection::Copy), "复制"),
    (Output(Selection::Save), "保存"),
    (Output(Selection::Pin), "贴图"),
    (Cancel, "取消"),
];

impl Button {
    pub fn enabled(self) -> bool {
        match self {
            Cancel => true,
            Output(action) => super::available(action),
        }
    }
}

pub(super) fn place(layout: &Layout, selection: DesktopRect) -> Option<Placement> {
    // Allow room for the resize handles even when the strip goes inside.
    let mut p = layout.place(selection, Item::Toolbar, |dpi| (px(dpi, 248), px(dpi, 44)))?;
    let gap = px(p.monitor.dpi, 6);
    let r = &mut p.rect;
    if r.top >= selection.bottom {
        r.top += gap;
    } else {
        r.bottom -= gap;
    }
    // Both controls can go above a narrow selection. Stack them if space
    // allows, or move the bar to the inside edge.
    if let Some(label) =
        frame::dimensions(layout, selection).filter(|label| label.rect.intersection(*r).is_some())
    {
        let screen = p.monitor.rect;
        let height = r.height();
        let above = label.rect.top - height;
        let inside = selection.bottom.min(screen.bottom) - height - gap;
        let below = label.rect.bottom + gap;
        r.top = [above, inside, below]
            .into_iter()
            .find(|&y| {
                y >= screen.top
                    && y + height <= screen.bottom
                    && (y + height <= label.rect.top || y >= label.rect.bottom)
            })
            .unwrap_or(r.top);
        r.bottom = r.top + height;
    }
    Some(p)
}

fn slot(r: DesktopRect, i: i32) -> DesktopRect {
    let edge = |n| r.left + r.width() * n / BUTTONS.len() as i32;
    DesktopRect {
        left: edge(i),
        right: edge(i + 1),
        ..r
    }
}

pub(super) fn hit(p: Placement, at: Point) -> Option<Button> {
    BUTTONS
        .iter()
        .enumerate()
        .find_map(|(i, (button, _))| slot(p.rect, i as i32).contains(at).then_some(*button))
}

pub(super) fn paint(dc: HDC, p: Placement, font: HFONT, down: Option<Button>) -> bool {
    // Paint after the frozen back buffer, clipped by BeginPaint.
    unsafe {
        let saved = SaveDC(dc);
        if saved == 0 {
            return false;
        }
        let mut ok = !SelectObject(dc, font.into()).is_invalid() && SetBkMode(dc, TRANSPARENT) != 0;
        let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
        let screen = p.monitor.rect;
        let fill = |r: &windows::Win32::Foundation::RECT, color| {
            SetDCBrushColor(dc, COLORREF(color)).0 != u32::MAX && FillRect(dc, r, brush) != 0
        };
        ok &= fill(&local(p.rect, screen), 0x30221b);
        let pad = px(p.monitor.dpi, 3);
        for (i, (button, label)) in BUTTONS.iter().enumerate() {
            let mut rect = local(slot(p.rect, i as i32), screen);
            rect.left += pad;
            rect.top += pad;
            rect.right -= pad;
            rect.bottom -= pad;
            let enabled = button.enabled();
            let color = if !enabled {
                0x42352c
            } else if down == Some(*button) {
                0x876027
            } else if *button == Cancel {
                0x68503d
            } else {
                0x795224
            };
            let mut text = [0; 2];
            for (dest, ch) in text.iter_mut().zip(label.encode_utf16()) {
                *dest = ch;
            }
            ok &= fill(&rect, color)
                && SetTextColor(dc, COLORREF(if enabled { 0xffffff } else { 0xb5aaa0 })).0
                    != u32::MAX
                && DrawTextW(
                    dc,
                    &mut text,
                    &mut rect,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                ) != 0;
        }
        RestoreDC(dc, saved).as_bool() && ok
    }
}
