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
pub(super) use paint::paint;
pub(crate) use paint::{plates, Cache};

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
    /// 全部清除 and 結束標注, only while a film is made.
    Clear,
    End,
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
    fn live_name(self, mask: bool) -> &'static str {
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
            Button::End => tr!(
                "结束标注，标注会留着",
                "Finish annotating and keep the annotations"
            ),
            Button::Pointer => tr!("选择与移动", "Select and move"),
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
            Button::Scroll => tr!("长截图", "Scrolling screenshot"),
            Button::Record => tr!("录屏", "Record screen"),
            Button::Recognize => tr!("识别文字", "Recognize text"),
            Button::Output(Selection::Copy) => {
                tr!("复制到剪贴板 Enter", "Copy to clipboard (Enter)")
            }
            Button::Output(Selection::Pin) => tr!("贴图", "Pin"),
            Button::Output(_) => tr!("保存", "Save"),
            Button::SaveAs => tr!("另存为…", "Save as…"),
            Button::Cancel => tr!("放弃截图 Esc", "Discard screenshot (Esc)"),
            Button::Size if mask => tr!("强度", "Strength"),
            Button::Size => tr!("粗细", "Thickness"),
            Button::Color => tr!("颜色", "Color"),
            Button::LayerUp => tr!("上移一层", "Move layer up"),
            Button::LayerDown => tr!("下移一层", "Move layer down"),
            Button::LayerDelete => tr!("删除图层 Delete", "Delete layer (Delete)"),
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
const PALETTE: (i32, i32) = (232, 258);
/// How far shadows and the light of the glass reach.
const SHADOW: i32 = 20;
/// The track in the size control, from its left edge.
const TRACK: (i32, i32) = (24, 146);

fn at(dpi: u32, n: i32) -> i32 {
    (dpi as i32 * n + 48) / 96
}

/// What the main row is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    /// A screenshot. After an image could not be saved there is one more way.
    Capture { recovery: bool },
    /// 標注列, over the live screen while a film is made (SC-REQ-1120).
    Film,
}

fn main_row(row: Row) -> impl Iterator<Item = (Piece, i32)> {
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
    let copy = [
        (Piece::Space, 8),
        (Piece::Button(Button::Output(Selection::Copy)), 112),
    ];
    let film = row == Row::Film;
    let outputs = [
        Button::Scroll,
        Button::Record,
        Button::Recognize,
        Button::Output(Selection::Pin),
        Button::Output(Selection::Save),
    ];
    let recovery = row == Row::Capture { recovery: true };
    let more = outputs
        .into_iter()
        .chain(recovery.then_some(Button::SaveAs));
    // The way back to the picture itself ends the row, away from the tools
    // that draw.
    let end = [button(Button::Cancel), rule, button(Button::Pointer)];
    let live = [
        button(Button::Clear),
        rule,
        button(Button::Pointer),
        (Piece::Space, 8),
        (Piece::Button(Button::End), 96),
    ];
    copy.into_iter()
        .filter(move |_| !film)
        .chain([(Piece::Space, 8), (Piece::Grip, 14), (Piece::Space, 8)])
        .chain(tools.map(button))
        .chain([rule, button(Button::Undo), button(Button::Redo), rule])
        .chain(more.filter(move |_| !film).map(button))
        .chain((!film).then_some(rule))
        .chain(end.into_iter().filter(move |_| !film))
        .chain(live.into_iter().filter(move |_| film))
        .chain([(Piece::Space, 8)])
}

/// The first tool, and with it the second row, start here.
fn tools(row: Row) -> i32 {
    let before = |(piece, _): &(Piece, i32)| !matches!(piece, Piece::Button(Button::Tool(_)));
    width(main_row(row).take_while(before))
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
pub(crate) struct Sub {
    pub mask: bool,
    pub layer: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bar {
    /// The main row.
    pub rect: DesktopRect,
    pub monitor: Monitor,
    /// That of the monitor, or less where the row would not fit.
    dpi: u32,
    row: Row,
    /// The second row is above the main one.
    above: bool,
    /// The bar of the recording, which nothing of this may cover.
    pub avoid: Option<DesktopRect>,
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

    /// A pane beside `of`, on the side that is asked for if it fits there. If it
    /// fits on neither, it goes to the other side of what is to be avoided.
    fn beside(self, of: DesktopRect, left: i32, (w, h): (i32, i32), above: bool) -> DesktopRect {
        let screen = self.monitor.rect;
        let gap = self.px(GAP);
        let (over, under) = (of.top - gap - h, of.bottom + gap);
        let placed = |top: i32| {
            let r = DesktopRect {
                left,
                top,
                right: left + w,
                bottom: top + h,
            };
            inside(r, screen)
        };
        let fits = |top: &i32| {
            let r = placed(*top);
            let mut taken = self.avoid.into_iter().chain([of]);
            r.top == *top && taken.all(|taken| r.intersection(taken).is_none())
        };
        let order = if above { [over, under] } else { [under, over] };
        let past = self.avoid.map(|r| [r.top - gap - h, r.bottom + gap]);
        let mut tops = order.into_iter().chain(past.into_iter().flatten());
        placed(tops.find(fits).unwrap_or(order[0]))
    }

    fn sub_rect(self) -> Option<DesktopRect> {
        let w = self.px(width(sub_row(self.sub?)));
        let left = self.rect.left + self.px(tools(self.row));
        Some(self.beside(self.rect, left, (w, self.px(SUB)), self.above))
    }

    /// Both rows together.
    pub fn rows(self) -> DesktopRect {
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
        let text = match self.row {
            Row::Film => button.live_name(self.mask()),
            Row::Capture { .. } => button.name(self.mask()),
        };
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

    /// The panes and the name of a button.
    #[cfg(test)]
    pub fn plates_at(self) -> Vec<DesktopRect> {
        self.panes().chain(self.tip().map(|(_, r)| r)).collect()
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
        lay(self.rect, self.dpi, main_row(self.row))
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
        let part = |x, y, w, h| DesktopRect {
            left: r.left + self.px(x),
            top: r.top + self.px(y),
            right: r.left + self.px(x + w),
            bottom: r.top + self.px(y + h),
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

    fn slot(self, button: Button) -> Option<DesktopRect> {
        let mut slots = slots(self).into_iter();
        slots.find(|(b, _)| *b == button).map(|(_, r)| r)
    }

    fn sizes(self) -> (i32, i32) {
        let least = if self.mask() {
            Thickness::MEDIUM
        } else {
            Thickness::MIN
        };
        let of = |t| i32::from(u8::from(t));
        (of(least), of(Thickness::MAX))
    }

    fn track(self) -> Option<(i32, i32)> {
        let slot = self.slot(Button::Size)?;
        Some((slot.left + self.px(TRACK.0), slot.left + self.px(TRACK.1)))
    }

    /// What to call a size. Redactions start at the least one that is safe.
    fn number(self, size: Thickness) -> i32 {
        i32::from(u8::from(size)) - self.sizes().0 + 1
    }

    /// The size for a pointer at this place of the control.
    pub fn size_at(self, x: i32) -> Option<Thickness> {
        let ((lo, hi), (from, to)) = (self.sizes(), self.track()?);
        let along = (x.clamp(from, to) - from) * (hi - lo);
        Some(Thickness::clamped(
            lo + (along + (to - from) / 2) / (to - from),
        ))
    }

    fn knob(self, size: Thickness) -> Option<i32> {
        let ((lo, hi), (from, to)) = (self.sizes(), self.track()?);
        let n = i32::from(u8::from(size)).clamp(lo, hi);
        Some(from + (to - from) * (n - lo) / (hi - lo))
    }

    /// Where in one of the fields of the palette a point is, from 0 to 1.
    pub fn place_in(self, button: Button, p: Point) -> Option<(f32, f32)> {
        let r = self.slot(button)?;
        let part = |p: i32, lo: i32, hi: i32| {
            (p.clamp(lo, hi - 1) - lo) as f32 / (hi - 1 - lo).max(1) as f32
        };
        Some((part(p.x, r.left, r.right), part(p.y, r.top, r.bottom)))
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

/// Less than that of the monitor where the rows would not fit.
fn fitting(monitor: Monitor, row: Row) -> u32 {
    let fit = |size: i32, n: i32| (i64::from(size) * 96 / i64::from(n)) as u32;
    let screen = monitor.rect;
    monitor
        .dpi
        .min(fit(screen.width(), width(main_row(row))))
        .min(fit(screen.height(), MAIN + GAP + SUB + 8))
        .max(1)
}

/// What the bar needs next to the one of the recording, with the second row and
/// the gaps before both.
pub(crate) fn room_for_film(monitor: Monitor) -> i32 {
    let dpi = fitting(monitor, Row::Film);
    at(dpi, GAP) + at(dpi, MAIN) + at(dpi, GAP) + at(dpi, SUB)
}

/// The bar for a region that is filmed, next to the bar of the recording,
/// `other`. In the region only if there is no room beside it (SC-REQ-1111), or
/// if the user has put the other one there.
pub(crate) fn for_film(monitor: Monitor, region: DesktopRect, other: DesktopRect) -> Bar {
    let row = Row::Film;
    let dpi = fitting(monitor, row);
    let (screen, gap) = (monitor.rect, at(dpi, GAP));
    let (w, main) = (at(dpi, width(main_row(row))), at(dpi, MAIN));
    // With the second row, which can be on either side.
    let h = main + gap + at(dpi, SUB);
    let left = other.left.midpoint(other.right) - w / 2;
    let left = left.min(screen.right - w).max(screen.left);
    let placed = |top: i32| DesktopRect {
        left,
        top,
        right: left + w,
        bottom: top + h,
    };
    let edge = 2 * gap;
    let (over, under) = (other.top - gap - h, other.bottom + gap);
    let middle = |r: DesktopRect| r.top.midpoint(r.bottom);
    let apart = other.intersection(region).is_none();
    // Away from the region, or to its middle if the other one is in it.
    let next = if (middle(other) < middle(region)) == apart {
        [over, under]
    } else {
        [under, over]
    };
    let clear = |r: &DesktopRect| !apart || r.intersection(region).is_none();
    let fits = |r: &DesktopRect| {
        r.intersection(screen) == Some(*r) && r.intersection(grown(other, gap / 2)).is_none()
    };
    let beside = [next[0], next[1], region.bottom + gap, region.top - gap - h];
    let within = [
        next[0],
        next[1],
        region.top + edge,
        region.bottom - edge - h,
    ];
    let mut all = beside.map(placed).into_iter().filter(clear);
    let r = all.find(fits);
    let r = r.or_else(|| within.map(placed).into_iter().find(fits));
    let r = r.unwrap_or(placed(screen.top));
    // The second row is on the far side of the other bar.
    let above = r.bottom <= other.top;
    let top = if above { r.bottom - main } else { r.top };
    Bar {
        rect: DesktopRect {
            top,
            bottom: top + main,
            ..r
        },
        monitor,
        dpi,
        row,
        above,
        avoid: Some(other),
        sub: None,
        palette: false,
        hover: None,
    }
}

/// What the bar shows of a session.
pub(crate) struct Shown<'a> {
    pub session: &'a AnnotateSession,
    pub pressed: Option<Button>,
    pub enabled: &'a dyn Fn(Button) -> bool,
    pub hsv: Hsv,
}

impl Shown<'_> {
    fn color(&self) -> Color {
        color_now(self.session)
    }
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

/// What a control that follows the pointer makes of a place.
pub(crate) enum Slid {
    Size(Thickness),
    Color(Hsv, Color),
}

pub(crate) fn slide(bar: Bar, button: Button, at: Point, now: Hsv) -> Option<Slid> {
    if button == Button::Size {
        return bar.size_at(at.x).map(Slid::Size);
    }
    let (x, y) = bar.place_in(button, at)?;
    let [h, s, v] = now;
    let hsv = match button {
        // The last one would be red again.
        Button::Hue => [x.min(0.999), s, v],
        _ => [h, x, 1. - y],
    };
    let [r, g, b] = to_rgb(hsv);
    Some(Slid::Color(hsv, Color { r, g, b }))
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
    let row = Row::Capture { recovery };
    let w = width(main_row(row));
    let rows = MAIN + GAP + SUB;
    let dpi = fitting(monitor, row);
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
        row,
        above,
        avoid: None,
        sub: None,
        palette: false,
        hover: None,
    })
}

/// Main row, second row, palette.
pub(crate) fn slots(p: Bar) -> Vec<(Button, DesktopRect)> {
    p.main_slots()
        .chain(p.sub_slots())
        .chain(p.palette_slots())
        .collect()
}

/// The gaps between the panes belong to the picture behind them.
pub(crate) fn hit(p: Bar, at: Point) -> Option<Button> {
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
