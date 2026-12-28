//! The toolbar as glass over the frozen picture, or as plates over the live
//! screen. Everything is painted into one private buffer, so no half-painted
//! state reaches the screen.
use super::*;
use crate::{annotate_win::gdi_text, scroll::bar::rounded};
use ft_common::{tr, trf};
use ft_screenshot::{
    annotate::GlyphMask,
    glass::{icon, to_rgb, Canvas, Icon, Rect, Rgb, ACCENT, WHITE},
};

const DANGER: Rgb = [214, 48, 49];

/// What does not change between two frames.
#[derive(Default)]
pub(crate) struct Cache {
    /// The picture behind the panes, and the two rows of glass over it.
    behind: Vec<u8>,
    glass: Vec<u8>,
    of: Option<(DesktopRect, [Option<DesktopRect>; 2])>,
    out: Vec<u8>,
    texts: Vec<(String, u32, GlyphMask)>,
}

struct Brush<'a> {
    canvas: Canvas<'a>,
    texts: &'a mut Vec<(String, u32, GlyphMask)>,
    /// Of the buffer on the desktop.
    origin: Point,
    scale: f32,
}

impl Brush<'_> {
    fn rect(&self, r: DesktopRect) -> Rect {
        Rect::new(
            (r.left - self.origin.x) as f32,
            (r.top - self.origin.y) as f32,
            r.width() as f32,
            r.height() as f32,
        )
    }

    /// A square of this many logical pixels in the middle of a slot.
    fn square(&self, r: DesktopRect, side: f32) -> Rect {
        let ((x, y), side) = (self.rect(r).center(), side * self.scale);
        Rect::new(x - side / 2., y - side / 2., side, side)
    }

    /// Centred between these edges, by the line height of the font.
    fn text(
        &mut self,
        r: Rect,
        text: &str,
        size: f32,
        bold: bool,
        alpha: f32,
    ) -> Result<(), Notice> {
        let px = ((size * self.scale + 0.5) as u32).max(1);
        let key = 2 * px + u32::from(bold);
        let known = |t: &(String, u32, GlyphMask)| t.1 == key && t.0 == text;
        let at = match self.texts.iter().position(known) {
            Some(at) => at,
            None => {
                // Every size and every colour code that was shown adds one.
                if self.texts.len() >= 64 {
                    self.texts.clear();
                }
                let mask = gdi_text::label(text, px, bold)?;
                self.texts.push((text.to_owned(), key, mask));
                self.texts.len() - 1
            }
        };
        let mask = &self.texts[at].2;
        let (x, y) = r.center();
        self.canvas.text(
            (x - mask.width as f32 / 2.).round() as i32,
            (y - mask.height as f32 / 2.).round() as i32,
            mask,
            WHITE,
            alpha,
        );
        Ok(())
    }
}

fn icon_of(button: Button) -> Option<Icon> {
    Some(match button {
        Button::Pointer => Icon::Move,
        Button::Tool(tool) => match tool {
            Tool::Rect => Icon::Rectangle,
            Tool::Ellipse => Icon::Ellipse,
            Tool::Arrow => Icon::Arrow,
            Tool::Line => Icon::Line,
            Tool::Freehand => Icon::Pen,
            Tool::Text => Icon::Text,
            Tool::Number => Icon::Number,
            Tool::Mosaic => Icon::Mosaic,
            Tool::Blur => Icon::Blur,
        },
        Button::Undo => Icon::Undo,
        Button::Redo => Icon::Redo,
        Button::Scroll => Icon::Scroll,
        Button::Record => Icon::Record,
        Button::Recognize => Icon::Recognize,
        Button::Output(Selection::Pin) => Icon::Pin,
        Button::Output(_) => Icon::Save,
        Button::SaveAs => Icon::SaveAs,
        Button::Cancel | Button::LayerDelete | Button::Clear => Icon::Trash,
        Button::LayerUp => Icon::Up,
        Button::LayerDown => Icon::Down,
        _ => return None,
    })
}

fn rgb(Color { r, g, b }: Color) -> Rgb {
    [r, g, b]
}

impl Bar {
    /// Everything in `area`, over the pixels that are there.
    fn draw(
        self,
        cache: &mut Cache,
        area: DesktopRect,
        behind: impl FnOnce(&mut Vec<u8>) -> Result<(), Notice>,
        shown: &Shown,
    ) -> Result<(), Notice> {
        let (w, h) = (area.width() as usize, area.height() as usize);
        let scale = self.dpi as f32 / 96.;
        cache.out.clear();
        behind(&mut cache.out)?;
        let key = (area, [Some(self.rect), self.sub_rect()]);
        let origin = Point {
            x: area.left,
            y: area.top,
        };
        let room = |buf: &mut Vec<u8>, n: usize| {
            buf.clear();
            buf.try_reserve_exact(n).map_err(|_| Notice::OutOfMemory)
        };
        if cache.of != Some(key) || cache.behind != cache.out {
            cache.of = None;
            room(&mut cache.behind, cache.out.len())?;
            cache.behind.extend_from_slice(&cache.out);
            let mut canvas = Canvas::new(w, h, &mut cache.out).ok_or(Notice::CaptureFailed)?;
            for pane in key.1.into_iter().flatten() {
                let r = Rect::new(
                    (pane.left - origin.x) as f32,
                    (pane.top - origin.y) as f32,
                    pane.width() as f32,
                    pane.height() as f32,
                );
                canvas.pane(r, r.h / 2., scale);
            }
            room(&mut cache.glass, cache.out.len())?;
            cache.glass.extend_from_slice(&cache.out);
            cache.of = Some(key);
        } else {
            cache.out.copy_from_slice(&cache.glass);
        }
        let mut brush = Brush {
            canvas: Canvas::new(w, h, &mut cache.out).ok_or(Notice::CaptureFailed)?,
            texts: &mut cache.texts,
            origin,
            scale,
        };
        for (piece, r) in self.main_pieces().chain(self.sub_pieces()) {
            self.piece(&mut brush, piece, r, shown)?;
        }
        self.palette(&mut brush, shown)?;
        if let Some((text, r)) = self.tip() {
            let r = brush.rect(r);
            brush.canvas.pane(r, 9. * scale, scale);
            brush.text(r, text, 13., false, 1.)?;
        }
        Ok(())
    }

    fn piece(
        self,
        brush: &mut Brush,
        piece: Piece,
        r: DesktopRect,
        shown: &Shown,
    ) -> Result<(), Notice> {
        let s = brush.scale;
        match piece {
            Piece::Space => (),
            Piece::Rule => {
                let (x, y) = brush.rect(r).center();
                let rule = Rect::new(x.floor(), y - 11. * s, s.round().max(1.), 22. * s);
                brush.canvas.fill(rule, 0., WHITE, 0.18);
            }
            Piece::Grip => {
                let (x, y) = brush.rect(r).center();
                for dx in [-3., 3.] {
                    for dy in [-6., 0., 6.] {
                        let dot =
                            Rect::new(x + (dx - 1.4) * s, y + (dy - 1.4) * s, 2.8 * s, 2.8 * s);
                        brush.canvas.fill(dot, 9., WHITE, 0.5);
                    }
                }
            }
            Piece::Layer => {
                let session = shown.session;
                let at = session.selected().map_or(0, |at| at + 1);
                let text = trf!("图层 {at}/{}", "Layer {at}/{}", session.active_count());
                let r = brush.rect(r);
                brush.text(r, &text, 13., false, 0.85)?;
            }
            Piece::Button(button) => self.button(brush, button, r, shown)?,
        }
        Ok(())
    }

    fn button(
        self,
        brush: &mut Brush,
        button: Button,
        r: DesktopRect,
        shown: &Shown,
    ) -> Result<(), Notice> {
        let s = brush.scale;
        let enabled = (shown.enabled)(button);
        let down = shown.pressed == Some(button);
        let hover = enabled && (down || self.hover == Some(button));
        let session = shown.session;
        if matches!(button, Button::Output(Selection::Copy) | Button::End) {
            let side = brush.rect(r);
            let pill = Rect::new(side.x, side.y + (side.h - 36. * s) / 2., side.w, 36. * s);
            let radius = pill.h / 2.;
            brush.canvas.button(pill, radius, ACCENT, s);
            if down {
                brush.canvas.fill(pill, radius, [0; 3], 0.2);
            } else if hover {
                brush.canvas.outline(pill, radius, 1.6 * s, WHITE, 0.75);
            }
            let alpha = if enabled { 1. } else { 0.5 };
            if button == Button::End {
                return brush.text(pill, tr!("结束标注", "Done"), 14., true, alpha);
            }
            let camera = Rect::new(pill.x + 12. * s, pill.y + 8. * s, 20. * s, 20. * s);
            icon(&mut brush.canvas, Icon::Camera, camera, WHITE, alpha);
            let text = Rect::new(pill.x + 34. * s, pill.y, pill.w - 46. * s, pill.h);
            return brush.text(text, "Capture", 15., true, alpha);
        }
        if button == Button::Size {
            let Some((style, knob)) =
                (session.style()).and_then(|style| Some((style, self.knob(style.size)?)))
            else {
                return Ok(());
            };
            let y = brush.rect(r).center().1;
            let x = |n: i32| (r.left + self.px(n) - brush.origin.x) as f32;
            let knob = (knob - brush.origin.x) as f32;
            let dot =
                |x: f32, radius: f32| Rect::new(x - radius, y - radius, 2. * radius, 2. * radius);
            let (from, to) = (x(TRACK.0), x(TRACK.1));
            let track = |x0: f32, x1: f32| Rect::new(x0, y - 2. * s, x1 - x0, 4. * s);
            brush.canvas.fill(dot(x(10), 2. * s), 99., WHITE, 0.7);
            brush.canvas.fill(track(from, to), 99., WHITE, 0.24);
            brush.canvas.fill(track(from, knob), 99., WHITE, 0.85);
            brush.canvas.fill(dot(x(164), 6. * s), 99., WHITE, 0.7);
            let radius = if hover { 8.5 } else { 7.5 };
            brush.canvas.knob((knob, y), radius * s, None, s);
            let text = Rect::new(x(174), y - 10. * s, 30. * s, 20. * s);
            let number = self.number(style.size).to_string();
            return brush.text(text, &number, 13., true, 1.);
        }
        if button == Button::Color {
            let r = brush.rect(r);
            let pill = Rect::new(r.x + 2. * s, r.y + 7. * s, r.w - 4. * s, r.h - 14. * s);
            let fill = if hover || self.palette { 0.24 } else { 0.1 };
            brush.canvas.fill(pill, pill.h / 2., WHITE, fill);
            let color = shown.color();
            let at = (pill.x + pill.h / 2., pill.center().1);
            brush.canvas.knob(at, 10. * s, Some(rgb(color)), s);
            let side = 14. * s;
            let arrow = Rect::new(pill.x + 31. * s, pill.center().1 - side / 2., side, side);
            icon(&mut brush.canvas, Icon::Chevron, arrow, WHITE, 0.9);
            return Ok(());
        }
        let Some(which) = icon_of(button) else {
            return Ok(());
        };
        let tool = session.selected_tool();
        let selected = match button {
            Button::Tool(t) => tool == Some(t),
            Button::Pointer => tool.is_none(),
            _ => false,
        };
        let back = brush.square(r, 34.);
        let danger = matches!(button, Button::Cancel | Button::LayerDelete | Button::Clear);
        if selected {
            brush.canvas.button(back, 10. * s, ACCENT, s);
        }
        if hover {
            let (color, alpha) = match (danger, down) {
                (true, false) => (DANGER, 0.95),
                (true, true) => (DANGER, 0.7),
                (_, false) => (WHITE, 0.16),
                (_, true) => (WHITE, 0.28),
            };
            brush.canvas.fill(back, 10. * s, color, alpha);
        }
        let at = brush.square(r, 20.);
        icon(
            &mut brush.canvas,
            which,
            at,
            WHITE,
            if enabled { 1. } else { 0.35 },
        );
        Ok(())
    }

    fn palette(self, brush: &mut Brush, shown: &Shown) -> Result<(), Notice> {
        let Some(pane) = self.palette_rect() else {
            return Ok(());
        };
        let s = brush.scale;
        let pane = brush.rect(pane);
        brush.canvas.pane(pane, 18. * s, s);
        let hsv = shown.hsv;
        let color = shown.color();
        for (button, slot) in self.palette_slots() {
            let r = brush.rect(slot);
            match button {
                Button::Shade => {
                    let field = |x, y| to_rgb([hsv[0], x, 1. - y]);
                    brush.canvas.field(r, 9. * s, field);
                    let at = (r.x + hsv[1] * r.w, r.y + (1. - hsv[2]) * r.h);
                    brush.canvas.knob(at, 7.5 * s, Some(rgb(color)), s);
                }
                Button::Hue => {
                    let strip = r.inset(2. * s);
                    brush.canvas.field(strip, 99., |x, _| to_rgb([x, 1., 1.]));
                    let at = (r.x + hsv[0] * r.w, r.center().1);
                    let hue = to_rgb([hsv[0], 1., 1.]);
                    brush.canvas.knob(at, 8. * s, Some(hue), s);
                }
                Button::Swatch(swatch) => {
                    let (x, y) = r.center();
                    let ring =
                        |radius: f32| Rect::new(x - radius, y - radius, 2. * radius, 2. * radius);
                    brush.canvas.fill(ring(11. * s), 99., rgb(swatch), 1.);
                    brush.canvas.outline(ring(11. * s), 99., s, WHITE, 0.45);
                    if swatch == color || self.hover == Some(button) {
                        let alpha = if swatch == color { 1. } else { 0.5 };
                        brush
                            .canvas
                            .outline(ring(14.5 * s), 99., 1.8 * s, WHITE, alpha);
                    }
                }
                Button::More => {
                    let hover = self.hover == Some(button);
                    let fill = if hover { 0.24 } else { 0.12 };
                    brush.canvas.fill(r, r.h / 2., WHITE, fill);
                    brush.text(r, tr!("更多颜色…", "More Colors…"), 13., false, 1.)?;
                }
                _ => (),
            }
        }
        let Color { r, g, b } = color;
        let text = Rect::new(pane.x + 12. * s, pane.y + 218. * s, 92. * s, 30. * s);
        brush.text(text, &format!("#{r:02X}{g:02X}{b:02X}"), 14., true, 1.)
    }
}

/// What lies behind the plates: not the screen, for that changes.
const BEHIND: [u8; 4] = [38, 27, 22, 255];

/// The bar over a live screen, as premultiplied pixels of a window. Nothing of
/// it is outside of the plates.
pub(crate) fn plates(
    cache: &mut Cache,
    bar: Bar,
    shown: &Shown,
) -> Result<(DesktopRect, Vec<u8>), Notice> {
    let area = bar.area();
    let (w, h) = (area.width() as usize, area.height() as usize);
    let behind = |out: &mut Vec<u8>| {
        out.try_reserve_exact(w * h * 4)
            .map_err(|_| Notice::OutOfMemory)?;
        out.extend(std::iter::repeat_n(BEHIND, w * h).flatten());
        Ok(())
    };
    bar.draw(cache, area, behind, shown)?;
    let mut out = vec![0; w * h * 4];
    let tip = bar.tip().map(|(_, r)| r);
    let half = |r: DesktopRect| r.height() as f32 / 2.;
    let panes = [
        (Some(bar.rect), half(bar.rect)),
        (bar.sub_rect(), bar.sub_rect().map_or(0., half)),
        (bar.palette_rect(), 18. * bar.dpi as f32 / 96.),
        (tip, 9. * bar.dpi as f32 / 96.),
    ];
    for (pane, radius) in panes {
        let Some(pane) = pane.and_then(|r| r.intersection(area)) else {
            continue;
        };
        let wide = pane.width() as usize * 4;
        let row = |y: i32| ((y - area.top) as usize * w + (pane.left - area.left) as usize) * 4;
        let mut plate = Vec::new();
        for y in pane.top..pane.bottom {
            plate.extend_from_slice(&cache.out[row(y)..][..wide]);
        }
        let size = (pane.width() as usize, pane.height() as usize);
        rounded(&mut plate, size, radius)?;
        for (y, from) in (pane.top..).zip(plate.chunks(wide)) {
            out[row(y)..][..wide].copy_from_slice(from);
        }
    }
    Ok((area, out))
}

/// Paint before the frozen picture, then keep that off this area.
// https://learn.microsoft.com/windows/win32/api/wingdi/nf-wingdi-setdibitstodevice
pub(in crate::overlay) fn paint(
    dc: HDC,
    bar: Bar,
    frame: &Frame,
    overlay: &Overlay<impl Background>,
) -> bool {
    let area = bar.area();
    let mut cache = overlay.glass.borrow_mut();
    let cache = &mut *cache;
    let session = overlay.annotate.borrow();
    let shown = Shown {
        session: &session,
        pressed: overlay.pressed.get(),
        enabled: &|button| overlay.enabled(button),
        hsv: overlay.hsv_now(),
    };
    if bar
        .draw(cache, area, |out| frame.copy(area, out), &shown)
        .is_err()
    {
        return false;
    }
    let (w, h) = (area.width(), area.height());
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let r = frame::local(area, bar.monitor.rect);
    // SAFETY: the buffer holds exactly w * h pixels of four bytes.
    unsafe {
        SetDIBitsToDevice(
            dc,
            r.left,
            r.top,
            w as u32,
            h as u32,
            0,
            0,
            0,
            h as u32,
            cache.out.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
        ) != 0
            && ExcludeClipRect(dc, r.left, r.top, r.right, r.bottom) != RGN_ERROR
    }
}
