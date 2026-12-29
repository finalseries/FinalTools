//! Where everything on the glass is. Painting and hit tests share the same
//! half-open rectangles, in physical pixels.
//!
//! The main row holds the tools and what happens to the picture. The second
//! row adjusts the tool or the layer at hand, and is there only for one. The
//! palette opens from the one colour button in it.
use super::*;
use ft_common::tr;
use ft_screenshot::glass::{to_hsv, to_rgb};
use ft_shot_core::{
    annotate::{Color, Thickness, Tool},
    region::Item,
};

mod paint;
pub(crate) use paint::{icon_of, Brush, Texts, DANGER};
pub(super) use paint::{paint, Cache};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Button {
    /// No tool: takes hold of the layers and of the selection.
    Pointer,
    Tool(Tool),
    Undo,
    Redo,
    /// 长截图. Goes on over the live screen, while the user scrolls. The spec
    /// 03-actions leaves it to this plug-in.
    Scroll,
    /// 錄屏. Goes on over the live screen as well.
    Record,
    Recognize,
    Output(Selection),
    SaveAs,
    Cancel,
    Size,
    /// Opens and closes the palette.
    Color,
    LayerUp,
    LayerDown,
    LayerDelete,
    /// Saturation and value.
    Shade,
    Hue,
    Swatch(Color),
    More,
    /// 全部清除, only on the bar of a recording.
    Clear,
}

impl Button {
    pub fn enabled(self) -> bool {
        match self {
            Button::Output(action) => super::output::available(action),
            _ => true,
        }
    }

    pub fn active(self, busy: bool) -> bool {
        self.enabled() && (!busy || self == Button::Cancel)
    }

    /// Follows the pointer from the press on, instead of acting on release.
    pub fn slides(self) -> bool {
        matches!(self, Button::Size | Button::Shade | Button::Hue)
    }

    /// Changes how the text that is being typed looks.
    pub fn styles(self) -> bool {
        self.slides() || matches!(self, Button::Color | Button::Swatch(_) | Button::More)
    }

    /// While a film is made the keys belong to the program below.
    pub fn live_name(self, mask: bool) -> &'static str {
        match self {
            Button::Undo => tr!("撤销", "Undo"),
            Button::Redo => tr!("重做", "Redo"),
            Button::LayerDelete => tr!("删除图层", "Delete Layer"),
            _ => self.name(mask),
        }
    }

    fn name(self, mask: bool) -> &'static str {
        match self {
            Button::Clear => tr!("全部清除", "Clear All"),
            Button::Pointer => tr!("选择与移动", "Select and Move"),
            Button::Tool(tool) => match tool {
                Tool::Rect => tr!("矩形", "Rectangle"),
                Tool::Ellipse => tr!("椭圆", "Ellipse"),
                Tool::Arrow => tr!("箭头", "Arrow"),
                Tool::Line => tr!("直线", "Line"),
                Tool::Freehand => tr!("画笔", "Pen"),
                Tool::Text => tr!("文字", "Text"),
                Tool::Number => tr!("编号", "Number"),
                Tool::Mosaic => tr!("马赛克", "Mosaic"),
                Tool::Blur => tr!("模糊", "Blur"),
            },
            Button::Undo => tr!("撤销 Ctrl+Z", "Undo (Ctrl+Z)"),
            Button::Redo => tr!("重做 Ctrl+Y", "Redo (Ctrl+Y)"),
            Button::Scroll => tr!("长截图", "Scrolling Screenshot"),
            Button::Record => tr!("录屏", "Record Screen"),
            Button::Recognize => tr!("识别文字", "Recognize Text"),
            Button::Output(Selection::Copy) => {
                tr!("复制到剪贴板 Enter", "Copy to Clipboard (Enter)")
            }
            Button::Output(Selection::Pin) => tr!("贴图", "Pin"),
            Button::Output(_) => tr!("保存", "Save"),
            Button::SaveAs => tr!("另存为…", "Save As…"),
            Button::Cancel => tr!("放弃截图 Esc", "Discard Screenshot (Esc)"),
            Button::Size if mask => tr!("强度", "Strength"),
            Button::Size => tr!("粗细", "Thickness"),
            Button::Color => tr!("颜色", "Color"),
            Button::LayerUp => tr!("上移一层", "Move Layer Up"),
            Button::LayerDown => tr!("下移一层", "Move Layer Down"),
            Button::LayerDelete => tr!("删除图层 Delete", "Delete Layer (Delete)"),
            Button::Shade | Button::Hue | Button::Swatch(_) | Button::More => "",
        }
    }
}

/// One piece of a row, from left to right.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Piece {
    Button(Button),
    Space,
    Rule,
    Grip,
    /// Which layer is selected.
    Layer,
}

// Logical pixels.
const MAIN: i32 = 52;
const SUB: i32 = 44;
const GAP: i32 = 8;
const BUTTON: i32 = 38;
const TIP: i32 = 28;
pub(crate) const PALETTE: (i32, i32) = (232, 258);
/// How far shadows and the light of the glass reach.
const SHADOW: i32 = 20;
/// The track in the size control, from its left edge.
pub(crate) const TRACK: (i32, i32) = (24, 146);

fn at(dpi: u32, n: i32) -> i32 {
    (dpi as i32 * n + 48) / 96
}

fn main_row(recovery: bool) -> impl Iterator<Item = (Piece, i32)> {
    let button = |b| (Piece::Button(b), BUTTON);
    let tools = [
        Button::Tool(Tool::Arrow),
        Button::Tool(Tool::Rect),
        Button::Tool(Tool::Ellipse),
        Button::Tool(Tool::Line),
        Button::Tool(Tool::Freehand),
        Button::Tool(Tool::Text),
        Button::Tool(Tool::Number),
        Button::Tool(Tool::Mosaic),
        Button::Tool(Tool::Blur),
    ];
    let rule = (Piece::Rule, 13);
    [
        (Piece::Space, 8),
        (Piece::Button(Button::Output(Selection::Copy)), 112),
        (Piece::Space, 8),
        (Piece::Grip, 14),
        (Piece::Space, 8),
    ]
    .into_iter()
    .chain(tools.map(button))
    .chain([rule, button(Button::Undo), button(Button::Redo), rule])
    .chain(
        [
            Button::Scroll,
            Button::Record,
            Button::Recognize,
            Button::Output(Selection::Pin),
            Button::Output(Selection::Save),
        ]
        .map(button),
    )
    .chain(recovery.then_some(button(Button::SaveAs)))
    // The way back to the picture itself ends the row, away from the tools
    // that draw.
    .chain([rule, button(Button::Cancel), rule, button(Button::Pointer)])
    .chain([(Piece::Space, 8)])
}

/// Where the first tool begins, and with it the second row.
fn tools() -> i32 {
    let before = |(piece, _): &(Piece, i32)| !matches!(piece, Piece::Button(Button::Tool(_)));
    width(main_row(false).take_while(before))
}

fn sub_row(sub: Sub) -> impl Iterator<Item = (Piece, i32)> {
    let rule = (Piece::Rule, 13);
    [(Piece::Space, 8), (Piece::Button(Button::Size), 206)]
        .into_iter()
        .chain(
            (!sub.mask)
                .then_some([rule, (Piece::Button(Button::Color), 56)])
                .into_iter()
                .flatten(),
        )
        .chain(
            sub.layer
                .then_some([
                    rule,
                    (Piece::Layer, 76),
                    (Piece::Button(Button::LayerUp), 36),
                    (Piece::Button(Button::LayerDown), 36),
                    (Piece::Button(Button::LayerDelete), 36),
                ])
                .into_iter()
                .flatten(),
        )
        .chain([(Piece::Space, 8)])
}

fn width(row: impl Iterator<Item = (Piece, i32)>) -> i32 {
    row.map(|(_, w)| w).sum()
}

fn lay(
    pane: DesktopRect,
    dpi: u32,
    row: impl Iterator<Item = (Piece, i32)>,
) -> impl Iterator<Item = (Piece, DesktopRect)> {
    let mut x = 0;
    row.map(move |(piece, w)| {
        let left = pane.left + at(dpi, x);
        x += w;
        let right = pane.left + at(dpi, x);
        (
            piece,
            DesktopRect {
                left,
                right,
                ..pane
            },
        )
    })
}

/// What the second row is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Sub {
    pub mask: bool,
    pub layer: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Bar {
    /// The main row.
    pub rect: DesktopRect,
    pub monitor: Monitor,
    /// That of the monitor, or less where the row would not fit.
    dpi: u32,
    recovery: bool,
    /// The second row is above the main one.
    above: bool,
    pub sub: Option<Sub>,
    pub palette: bool,
    pub hover: Option<Button>,
}

fn inside(r: DesktopRect, screen: DesktopRect) -> DesktopRect {
    let left = r.left.min(screen.right - r.width()).max(screen.left);
    let top = r.top.min(screen.bottom - r.height()).max(screen.top);
    DesktopRect {
        left,
        top,
        right: left + r.width(),
        bottom: top + r.height(),
    }
}

fn grown(r: DesktopRect, by: i32) -> DesktopRect {
    DesktopRect {
        left: r.left - by,
        top: r.top - by,
        right: r.right + by,
        bottom: r.bottom + by,
    }
}

impl Bar {
    fn px(self, n: i32) -> i32 {
        at(self.dpi, n)
    }

    pub fn at(mut self, origin: Point) -> Self {
        let (w, h) = (self.rect.width(), self.rect.height());
        let moved = DesktopRect {
            left: origin.x,
            top: origin.y,
            right: origin.x + w,
            bottom: origin.y + h,
        };
        self.rect = inside(moved, self.monitor.rect);
        self.above = self.rect.bottom + self.px(GAP + SUB) > self.monitor.rect.bottom;
        self
    }

    /// A pane beside `of`, on the side that is asked for if it fits there.
    fn beside(self, of: DesktopRect, left: i32, (w, h): (i32, i32), above: bool) -> DesktopRect {
        let screen = self.monitor.rect;
        let gap = self.px(GAP);
        let (over, under) = (of.top - gap - h, of.bottom + gap);
        let fits = |top: i32| top >= screen.top && top + h <= screen.bottom;
        let order = if above { [over, under] } else { [under, over] };
        let top = order.into_iter().find(|&t| fits(t)).unwrap_or(order[0]);
        let r = DesktopRect {
            left,
            top,
            right: left + w,
            bottom: top + h,
        };
        inside(r, screen)
    }

    fn sub_rect(self) -> Option<DesktopRect> {
        let w = self.px(width(sub_row(self.sub?)));
        let left = self.rect.left + self.px(tools());
        Some(self.beside(self.rect, left, (w, self.px(SUB)), self.above))
    }

    /// Both rows together.
    fn rows(self) -> DesktopRect {
        self.sub_rect().map_or(self.rect, |s| DesktopRect {
            left: self.rect.left.min(s.left),
            top: self.rect.top.min(s.top),
            right: self.rect.right.max(s.right),
            bottom: self.rect.bottom.max(s.bottom),
        })
    }

    fn palette_rect(self) -> Option<DesktopRect> {
        let button = self
            .sub_slots()
            .find(|(b, _)| self.palette && *b == Button::Color)?
            .1;
        let size = (self.px(PALETTE.0), self.px(PALETTE.1));
        let left = button.left - self.px(12);
        Some(self.beside(self.rows(), left, size, self.above))
    }

    fn mask(self) -> bool {
        self.sub.is_some_and(|s| s.mask)
    }

    /// The name of the button under the pointer, on the far side of its row.
    fn tip(self) -> Option<(&'static str, DesktopRect)> {
        let button = self.hover.filter(|_| !self.palette)?;
        let text = button.name(self.mask());
        let (_, slot) = slots(self).into_iter().find(|(b, _)| *b == button)?;
        // Wide enough for every one of them in the font it is written in.
        let em: i32 = text
            .chars()
            .map(|c| if c.is_ascii() { 8 } else { 14 })
            .sum();
        let size = (self.px(em + 20), self.px(TIP));
        let left = slot.left.midpoint(slot.right) - size.0 / 2;
        let main = slot.top == self.rect.top;
        let of = if main && self.sub.is_none() {
            self.rect
        } else {
            self.rows()
        };
        (!text.is_empty()).then(|| (text, self.beside(of, left, size, main != self.above)))
    }

    fn panes(self) -> impl Iterator<Item = DesktopRect> {
        [self.palette_rect(), self.sub_rect(), Some(self.rect)]
            .into_iter()
            .flatten()
    }

    /// Everything that is painted, with the shadows.
    pub fn area(self) -> DesktopRect {
        let tip = self.tip().map(|(_, r)| r);
        let all = self.panes().chain(tip).reduce(|a, b| DesktopRect {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        });
        let all = grown(all.unwrap_or(self.rect), self.px(SHADOW) + 1);
        all.intersection(self.monitor.rect).unwrap_or(self.rect)
    }

    fn main_pieces(self) -> impl Iterator<Item = (Piece, DesktopRect)> {
        lay(self.rect, self.dpi, main_row(self.recovery))
    }

    fn main_slots(self) -> impl Iterator<Item = (Button, DesktopRect)> {
        self.main_pieces().filter_map(button_of)
    }

    fn sub_pieces(self) -> impl Iterator<Item = (Piece, DesktopRect)> {
        let row = self.sub_rect().zip(self.sub);
        row.into_iter()
            .flat_map(move |(r, sub)| lay(r, self.dpi, sub_row(sub)))
    }

    fn sub_slots(self) -> impl Iterator<Item = (Button, DesktopRect)> {
        self.sub_pieces().filter_map(button_of)
    }

    fn palette_slots(self) -> Vec<(Button, DesktopRect)> {
        let Some(r) = self.palette_rect() else {
            return Vec::new();
        };
        color_slots((r.left, r.top), self.dpi)
    }

    fn slot(self, button: Button) -> Option<DesktopRect> {
        let mut slots = slots(self).into_iter();
        slots.find(|(b, _)| *b == button).map(|(_, r)| r)
    }

    fn track(self) -> Option<(i32, i32)> {
        let slot = self.slot(Button::Size)?;
        Some((slot.left + self.px(TRACK.0), slot.left + self.px(TRACK.1)))
    }

    /// The size for a pointer at this place of the control.
    pub fn size_at(self, x: i32) -> Option<Thickness> {
        Some(size_at(self.mask(), self.track()?, x))
    }

    fn knob(self, size: Thickness) -> Option<i32> {
        Some(knob(self.mask(), self.track()?, size))
    }

    /// Where in one of the fields of the palette a point is, from 0 to 1.
    pub fn place_in(self, button: Button, p: Point) -> Option<(f32, f32)> {
        Some(place_in(self.slot(button)?, p))
    }

    /// Blank glass moves the whole bar.
    pub fn grips(self, p: Point) -> bool {
        self.panes().any(|r| r.contains(p)) && hit(self, p).is_none()
    }

    #[cfg(test)]
    pub fn grip(self) -> Point {
        let r = self
            .main_pieces()
            .find(|(piece, _)| *piece == Piece::Grip)
            .unwrap()
            .1;
        Point {
            x: r.left.midpoint(r.right),
            y: r.top.midpoint(r.bottom),
        }
    }
}

fn button_of((piece, r): (Piece, DesktopRect)) -> Option<(Button, DesktopRect)> {
    match piece {
        Piece::Button(b) => Some((b, r)),
        _ => None,
    }
}

/// The least and the most of a size.
fn sizes(mask: bool) -> (i32, i32) {
    let least = if mask {
        Thickness::MEDIUM
    } else {
        Thickness::MIN
    };
    let of = |t| i32::from(u8::from(t));
    (of(least), of(Thickness::MAX))
}

/// What to call a size. Redactions start at the least one that is safe.
pub(crate) fn number(mask: bool, size: Thickness) -> i32 {
    i32::from(u8::from(size)) - sizes(mask).0 + 1
}

/// The size for a pointer at this place of a track.
pub(crate) fn size_at(mask: bool, (from, to): (i32, i32), x: i32) -> Thickness {
    let (lo, hi) = sizes(mask);
    let along = (x.clamp(from, to) - from) * (hi - lo);
    Thickness::clamped(lo + (along + (to - from) / 2) / (to - from))
}

pub(crate) fn knob(mask: bool, (from, to): (i32, i32), size: Thickness) -> i32 {
    let (lo, hi) = sizes(mask);
    let n = i32::from(u8::from(size)).clamp(lo, hi);
    from + (to - from) * (n - lo) / (hi - lo)
}

/// Where in it a point is, from 0 to 1.
pub(crate) fn place_in(r: DesktopRect, p: Point) -> (f32, f32) {
    let part =
        |p: i32, lo: i32, hi: i32| (p.clamp(lo, hi - 1) - lo) as f32 / (hi - 1 - lo).max(1) as f32;
    (part(p.x, r.left, r.right), part(p.y, r.top, r.bottom))
}

/// What there is to choose a colour with, in a pane that begins here.
pub(crate) fn color_slots((left, top): (i32, i32), dpi: u32) -> Vec<(Button, DesktopRect)> {
    let part = |x, y, w, h| DesktopRect {
        left: left + at(dpi, x),
        top: top + at(dpi, y),
        right: left + at(dpi, x + w),
        bottom: top + at(dpi, y + h),
    };
    let mut slots = vec![
        (Button::Shade, part(12, 12, 208, 132)),
        (Button::Hue, part(12, 154, 208, 16)),
    ];
    slots.extend(
        (0..)
            .zip(Color::PALETTE)
            .map(|(i, color)| (Button::Swatch(color), part(12 + 35 * i, 180, 33, 32))),
    );
    slots.push((Button::More, part(112, 218, 108, 30)));
    slots
}

/// What the bar shows of a session.
struct Shown<'a> {
    session: &'a AnnotateSession,
    pressed: Option<Button>,
    enabled: &'a dyn Fn(Button) -> bool,
    hsv: Hsv,
}

pub(crate) fn color_now(session: &AnnotateSession) -> Color {
    let style = session.style().and_then(|s| s.color);
    style.unwrap_or(session.prefs().color)
}

/// As on the palette. More than one of these can stand for a colour.
pub(crate) fn hsv_now(session: &AnnotateSession, kept: Hsv) -> Hsv {
    let Color { r, g, b } = color_now(session);
    if to_rgb(kept) == [r, g, b] {
        kept
    } else {
        to_hsv([r, g, b])
    }
}

/// The colour for a pointer at this place of one of the two fields.
pub(crate) fn picked(button: Button, (x, y): (f32, f32), now: Hsv) -> (Hsv, Color) {
    let [h, s, v] = now;
    let hsv = match button {
        // The last one would be red again.
        Button::Hue => [x.min(0.999), s, v],
        _ => [h, x, 1. - y],
    };
    let [r, g, b] = to_rgb(hsv);
    (hsv, Color { r, g, b })
}

/// What a control that follows the pointer makes of a place.
pub(super) enum Slid {
    Size(Thickness),
    Color(Hsv, Color),
}

pub(super) fn slide(bar: Bar, button: Button, at: Point, now: Hsv) -> Option<Slid> {
    if button == Button::Size {
        return bar.size_at(at.x).map(Slid::Size);
    }
    let (hsv, color) = picked(button, bar.place_in(button, at)?, now);
    Some(Slid::Color(hsv, color))
}

pub(super) fn for_purpose(
    layout: &Layout,
    selection: DesktopRect,
    recovery: bool,
    purpose: Purpose,
) -> Option<Bar> {
    if !matches!(purpose, Purpose::Capture(_)) {
        return None;
    }
    // Measure on the monitor chosen by Layout, including when the anchor is in a gap.
    let monitor = layout.place(selection, Item::Toolbar, |_| (1, 1))?.monitor;
    let screen = monitor.rect;
    let w = width(main_row(recovery));
    let rows = MAIN + GAP + SUB;
    let fit = |size: i32, n: i32| (i64::from(size) * 96 / i64::from(n)) as u32;
    let dpi = monitor
        .dpi
        .min(fit(screen.width(), w))
        .min(fit(screen.height(), rows + 8))
        .max(1);
    let gap = at(dpi, 8);
    let size = (at(dpi, w).max(1), at(dpi, rows).max(1) + gap);
    // Room for both rows, so that the second one never moves the first.
    let mut r = layout.place(selection, Item::Toolbar, |_| size)?.rect;
    let above = r.top < selection.bottom;
    if above {
        r.bottom -= gap;
    } else {
        r.top += gap;
    }
    // Both controls can go above a narrow selection. Stack them if space
    // allows, or move the bar to the inside edge.
    if let Some(label) =
        frame::dimensions(layout, selection).filter(|label| label.rect.intersection(r).is_some())
    {
        let height = r.height();
        let over = label.rect.top - height;
        let inside = selection.bottom.min(screen.bottom) - height - gap;
        let below = label.rect.bottom + gap;
        r.top = [over, inside, below, screen.top, screen.bottom - height]
            .into_iter()
            .find(|&y| {
                y >= screen.top
                    && y + height <= screen.bottom
                    && (y + height <= label.rect.top || y >= label.rect.bottom)
            })
            .unwrap_or(r.top);
        r.bottom = r.top + height;
    }
    if r.intersection(selection).is_some() {
        // Over the picture: away from the edge, with room for a name below.
        let up = at(dpi, TIP + 2 * GAP) - gap;
        if r.top - up >= screen.top && r.bottom >= screen.bottom - gap {
            (r.top, r.bottom) = (r.top - up, r.bottom - up);
        }
    }
    let main = at(dpi, MAIN).max(1);
    let rect = if above {
        DesktopRect {
            top: r.bottom - main,
            ..r
        }
    } else {
        DesktopRect {
            bottom: r.top + main,
            ..r
        }
    };
    Some(Bar {
        rect,
        monitor,
        dpi,
        recovery,
        above,
        sub: None,
        palette: false,
        hover: None,
    })
}

/// Main row, second row, palette.
pub(super) fn slots(p: Bar) -> Vec<(Button, DesktopRect)> {
    p.main_slots()
        .chain(p.sub_slots())
        .chain(p.palette_slots())
        .collect()
}

/// The gaps between the panes belong to the picture behind them.
pub(super) fn hit(p: Bar, at: Point) -> Option<Button> {
    let over = |pane: Option<DesktopRect>| pane.is_some_and(|r| r.contains(at));
    let slots: Vec<_> = if over(p.palette_rect()) {
        p.palette_slots()
    } else if over(p.sub_rect()) {
        p.sub_slots().collect()
    } else {
        p.main_slots().collect()
    };
    let slot = slots.into_iter().find(|(_, r)| r.contains(at));
    slot.map(|(button, _)| button)
}
