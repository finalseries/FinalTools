//! Physical hit targets and painting share the same half-open rectangles.
use super::{
    frame::{local, px},
    *,
};
use crate::annotate_win::color_picker::color_to_colorref;
use ft_shot_core::{
    annotate::{Color, Thickness, Tool},
    region::Item,
};
use windows::Win32::Foundation::COLORREF;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Button {
    Tool(Tool),
    Undo,
    Redo,
    Weight(Thickness),
    Swatch(Color),
    Current,
    More,
    Output(Selection),
    SaveAs,
    Cancel,
}

use Button::{Cancel, Output, SaveAs};
type Entry = (Button, &'static str);
const TOOLS: [Entry; 11] = [
    (Button::Tool(Tool::Rect), "矩形"),
    (Button::Tool(Tool::Ellipse), "椭圆"),
    (Button::Tool(Tool::Arrow), "箭头"),
    (Button::Tool(Tool::Line), "直线"),
    (Button::Tool(Tool::Freehand), "画笔"),
    (Button::Tool(Tool::Text), "文字"),
    (Button::Tool(Tool::Number), "编号"),
    (Button::Tool(Tool::Mosaic), "马赛克"),
    (Button::Tool(Tool::Blur), "模糊"),
    (Button::Undo, "撤销"),
    (Button::Redo, "重做"),
];

const STYLE: [Entry; 11] = [
    (Button::Weight(Thickness::Thin), "细"),
    (Button::Weight(Thickness::Medium), "中"),
    (Button::Weight(Thickness::Thick), "粗"),
    (Button::Swatch(Color::RED), ""),
    (Button::Swatch(Color::YELLOW), ""),
    (Button::Swatch(Color::GREEN), ""),
    (Button::Swatch(Color::BLUE), ""),
    (Button::Swatch(Color::BLACK), ""),
    (Button::Swatch(Color::WHITE), ""),
    (Button::Current, "当前"),
    (Button::More, "更多颜色…"),
];
const BUTTONS: [(Button, &str); 4] = [
    (Output(Selection::Copy), "复制"),
    (Output(Selection::Save), "保存"),
    (Output(Selection::Pin), "贴图"),
    (Cancel, "取消"),
];

const RECOVERY: [(Button, &str); 5] = [
    BUTTONS[0],
    BUTTONS[1],
    (SaveAs, "另存为…"),
    BUTTONS[2],
    BUTTONS[3],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Bar {
    pub rect: DesktopRect,
    pub monitor: Monitor,
    buttons: &'static [Entry],
    expanded: bool,
}

impl Bar {
    pub fn grip(self) -> Option<DesktopRect> {
        self.expanded.then(|| DesktopRect {
            right: self.rect.left + px(self.monitor.dpi, 16).min(self.rect.width() / 4),
            ..self.rect
        })
    }

    pub fn at(mut self, origin: Point) -> Self {
        let screen = self.monitor.rect;
        let (w, h) = (self.rect.width(), self.rect.height());
        let left = origin.x.clamp(screen.left, screen.right - w);
        let top = origin.y.clamp(screen.top, screen.bottom - h);
        self.rect = DesktopRect {
            left,
            top,
            right: left + w,
            bottom: top + h,
        };
        self
    }
}

impl Button {
    pub fn enabled(self) -> bool {
        match self {
            Button::Current => false,
            Output(action) => super::output::available(action),
            _ => true,
        }
    }

    pub fn active(self, busy: bool) -> bool {
        self.enabled() && (!busy || self == Cancel)
    }
}

pub(super) fn place(layout: &Layout, selection: DesktopRect, recovery: bool) -> Option<Bar> {
    place_rows(layout, selection, recovery, false)
}

pub(super) fn for_purpose(
    layout: &Layout,
    selection: DesktopRect,
    recovery: bool,
    purpose: Purpose,
) -> Option<Bar> {
    if purpose == Purpose::Ocr {
        return None;
    }
    place_rows(layout, selection, recovery, true).or_else(|| place(layout, selection, recovery))
}

fn place_rows(
    layout: &Layout,
    selection: DesktopRect,
    recovery: bool,
    expanded: bool,
) -> Option<Bar> {
    // Measure on the monitor chosen by Layout, including when the anchor is in a gap.
    let screen = layout
        .place(selection, Item::Toolbar, |_| (1, 1))?
        .monitor
        .rect;
    let width = match (expanded, recovery) {
        (true, true) => 840,
        (true, false) => 760,
        (false, true) => 350,
        (false, false) => 248,
    };
    let mut p = layout.place(selection, Item::Toolbar, |dpi| {
        (
            px(dpi, width).min(screen.width()),
            px(dpi, if expanded { 82 } else { 44 }),
        )
    })?;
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
        r.top = [above, inside, below, screen.top, screen.bottom - height]
            .into_iter()
            .find(|&y| {
                y >= screen.top
                    && y + height <= screen.bottom
                    && (y + height <= label.rect.top || y >= label.rect.bottom)
            })
            .unwrap_or(r.top);
        r.bottom = r.top + height;
    }
    Some(Bar {
        rect: p.rect,
        monitor: p.monitor,
        expanded,
        buttons: if recovery { &RECOVERY } else { &BUTTONS },
    })
}

// Weighted columns keep the longer labels readable on narrower monitors.
pub(super) fn slots(p: Bar) -> impl Iterator<Item = (Button, &'static str, DesktopRect)> {
    let mut r = p.rect;
    if let Some(grip) = p.grip() {
        r.left = grip.right;
    }
    let split = if p.expanded {
        r.top.midpoint(r.bottom)
    } else {
        r.bottom
    };
    let tools = if p.expanded { &TOOLS[..] } else { &[] };
    let style = if p.expanded { &STYLE[..] } else { &[] };
    fn row(
        r: DesktopRect,
        entries: impl Iterator<Item = Entry> + Clone,
        top: i32,
        bottom: i32,
    ) -> impl Iterator<Item = (Button, &'static str, DesktopRect)> {
        let weight = |b| match b {
            Button::More => 5,
            Button::Current | SaveAs => 4,
            Button::Tool(Tool::Mosaic) => 3,
            _ => 2,
        };
        let total: i32 = entries.clone().map(|(b, _)| weight(b)).sum();
        let mut column = 0;
        entries.map(move |(b, label)| {
            let edge = |i| r.left + r.width() * i / total;
            let left = edge(column);
            column += weight(b);
            (
                b,
                label,
                DesktopRect {
                    left,
                    right: edge(column),
                    top,
                    bottom,
                },
            )
        })
    }
    row(r, tools.iter().chain(p.buttons).copied(), r.top, split).chain(row(
        r,
        style.iter().copied(),
        split,
        r.bottom,
    ))
}

pub(super) fn hit(p: Bar, at: Point) -> Option<Button> {
    if !p.rect.contains(at) {
        return None;
    }
    slots(p).find_map(|(button, _, rect)| rect.contains(at).then_some(button))
}

pub(super) fn paint(dc: HDC, p: Bar, font: HFONT, down: Option<Button>, overlay: &Overlay) -> bool {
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
        if let Some(grip) = p.grip() {
            let dot = px(p.monitor.dpi, 3).min(grip.width() / 4);
            let cx = grip.left.midpoint(grip.right);
            let cy = grip.top.midpoint(grip.bottom);
            for x in [cx - 2 * dot, cx + dot] {
                for y in [cy - 2 * dot, cy, cy + 2 * dot] {
                    let top = y - dot / 2;
                    let r = DesktopRect {
                        left: x,
                        right: x + dot,
                        top,
                        bottom: top + dot,
                    };
                    ok &= fill(&local(r, screen), 0xded5cc);
                }
            }
        }
        let pad = px(p.monitor.dpi, 3).min((p.rect.width() / 260).max(1));
        let session = overlay.annotate.borrow();
        let prefs = session.prefs();
        for (button, label, slot) in slots(p) {
            let mut rect = local(slot, screen);
            rect.left += pad;
            rect.top += pad;
            rect.right -= pad;
            rect.bottom -= pad;
            let enabled = overlay.enabled(button);
            let selected = match button {
                Button::Tool(tool) => session.selected_tool() == Some(tool),
                Button::Weight(weight) => prefs.thickness == weight,
                Button::Swatch(color) => prefs.color == color,
                _ => false,
            };
            let color = if !enabled {
                0x42352c
            } else if down == Some(button) {
                0x876027
            } else if selected {
                0xc9670b
            } else if button == Cancel {
                0x68503d
            } else {
                0x795224
            };
            ok &= fill(&rect, color);
            if matches!(button, Button::Swatch(_) | Button::Current) {
                let swatch = match button {
                    Button::Swatch(c) => c,
                    _ => prefs.color,
                };
                let mut sample = rect;
                let side = (rect.bottom - rect.top).min(rect.right - rect.left) * 2 / 3;
                sample.left = if button == Button::Current {
                    rect.right - side - pad
                } else {
                    (rect.left + rect.right - side) / 2
                };
                sample.right = sample.left + side;
                sample.top = (rect.top + rect.bottom - side) / 2;
                sample.bottom = sample.top + side;
                ok &= fill(&sample, color_to_colorref(swatch));
                if button != Button::Current {
                    continue;
                }
                rect.right = sample.left;
            }
            let mut text = [0; 5];
            for (dest, ch) in text.iter_mut().zip(label.encode_utf16()) {
                *dest = ch;
            }
            ok &= SetTextColor(dc, COLORREF(if enabled { 0xffffff } else { 0xb5aaa0 })).0
                != u32::MAX
                && DrawTextW(
                    dc,
                    &mut text[..label.encode_utf16().count()],
                    &mut rect,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                ) != 0;
        }
        RestoreDC(dc, saved).as_bool() && ok
    }
}
