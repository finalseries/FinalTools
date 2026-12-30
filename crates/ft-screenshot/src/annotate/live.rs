//! Marks over a picture that keeps changing. What a mark looks like is worked
//! out once, and laid over each new picture. A redaction is worked out from the
//! picture that is there, every time.
use super::{
    apply_mark, blend, opaque,
    shapes::{rectangle_spans, segment_pixels},
    Color, LocalPoint, LocalRect, Mark, Notice, Pixel, TextRasterizer,
};
use ft_shot_core::annotate::Measure;

fn grown(r: LocalRect, by: u32) -> LocalRect {
    LocalRect {
        left: r.left.saturating_sub_unsigned(by),
        top: r.top.saturating_sub_unsigned(by),
        right: r.right.saturating_add_unsigned(by),
        bottom: r.bottom.saturating_add_unsigned(by),
    }
}

fn filled(pixel: Pixel, count: usize) -> Result<Vec<u8>, Notice> {
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(count * 4)
        .map_err(|_| Notice::OutOfMemory)?;
    pixels.extend(std::iter::repeat_n(pixel, count).flatten());
    Ok(pixels)
}

/// Pixels side by side that are not empty.
struct Run {
    x: i32,
    y: i32,
    pixels: std::ops::Range<usize>,
}

/// Something that was drawn, without what is below it.
pub struct Drawn {
    area: LocalRect,
    runs: Vec<Run>,
    /// Premultiplied.
    pixels: Vec<Pixel>,
}

impl Drawn {
    /// A single segment blends each pixel once. White would add exactly
    /// 255 - alpha to each channel, so we already know the two-pass opacity.
    fn segment(
        area: LocalRect,
        start: LocalPoint,
        end: LocalPoint,
        color: Color,
        stroke: u32,
        arrow: bool,
    ) -> Result<Self, Notice> {
        let mut pixels = Vec::new();
        let mut runs: Vec<Run> = Vec::new();
        let size = (area.width(), area.height());
        segment_pixels(size, start, end, stroke, arrow).try_for_each(|(x, y, alpha)| {
            if alpha == 0 {
                return Ok(());
            }
            let (x, y) = (area.left + x as i32, area.top + y as i32);
            let at = pixels.len();
            if let Some(run) = runs
                .last_mut()
                .filter(|run| run.y == y && run.x + run.pixels.len() as i32 == x)
            {
                run.pixels.end += 1;
            } else {
                runs.try_reserve(1).map_err(|_| Notice::OutOfMemory)?;
                runs.push(Run {
                    x,
                    y,
                    pixels: at..at + 1,
                });
            }
            let mut pixel = [0; 4];
            blend(&mut pixel, color, alpha);
            pixel[3] = alpha;
            pixels.try_reserve(1).map_err(|_| Notice::OutOfMemory)?;
            pixels.push(pixel);
            Ok(())
        })?;
        Ok(Self { area, runs, pixels })
    }

    /// Rectangle strokes are opaque, so the canvas spans are already the runs.
    fn rectangle(
        area: LocalRect,
        bounds: LocalRect,
        color: Color,
        stroke: u32,
    ) -> Result<Self, Notice> {
        let mut runs = Vec::new();
        let mut pixels = Vec::new();
        for (y, left, right) in rectangle_spans(bounds, area.width(), area.height(), stroke) {
            let len = (right - left) as usize;
            let start = pixels.len();
            runs.try_reserve(1).map_err(|_| Notice::OutOfMemory)?;
            pixels.try_reserve(len).map_err(|_| Notice::OutOfMemory)?;
            pixels.resize(start + len, opaque(color));
            runs.push(Run {
                x: area.left + left,
                y: area.top + y,
                pixels: start..pixels.len(),
            });
        }
        Ok(Self { area, runs, pixels })
    }

    /// `draw` gets an opaque picture of the area, twice. How much of a pixel
    /// shows through is what is left between black and white.
    pub fn of(
        area: LocalRect,
        mut draw: impl FnMut(&mut [u8]) -> Result<(), Notice>,
    ) -> Result<Self, Notice> {
        let (w, h) = (area.width() as usize, area.height() as usize);
        let mut dark = filled([0, 0, 0, 255], w * h)?;
        draw(&mut dark)?;
        let mut light = filled([255; 4], w * h)?;
        draw(&mut light)?;
        let (dark, light) = (dark.as_chunks::<4>().0, light.as_chunks::<4>().0);
        let mut this = Self {
            area,
            runs: Vec::new(),
            pixels: Vec::new(),
        };
        for (y, (dark, light)) in (area.top..).zip(dark.chunks(w).zip(light.chunks(w))) {
            let mut open = false;
            for (x, (d, l)) in (area.left..).zip(dark.iter().zip(light)) {
                let empty = d[..3] == [0; 3] && l[..3] == [255; 3];
                if empty {
                    open = false;
                    continue;
                }
                let covered = (0..3).map(|c| (255 - l[c].saturating_sub(d[c])).max(d[c]));
                let at = this.pixels.len();
                this.pixels
                    .try_reserve(1)
                    .map_err(|_| Notice::OutOfMemory)?;
                this.pixels
                    .push([d[0], d[1], d[2], covered.max().unwrap_or(255)]);
                if !std::mem::replace(&mut open, true) {
                    this.runs.push(Run {
                        x,
                        y,
                        pixels: at..at,
                    });
                }
                if let Some(run) = this.runs.last_mut() {
                    run.pixels.end = at + 1;
                }
            }
        }
        Ok(this)
    }

    pub fn area(&self) -> LocalRect {
        self.area
    }

    /// Over the pixels of `area`, which are opaque or premultiplied.
    pub fn lay(&self, out: &mut [u8], area: LocalRect) {
        let (out, width) = (out.as_chunks_mut::<4>().0, area.width() as usize);
        for run in &self.runs {
            if !(area.top..area.bottom).contains(&run.y) {
                continue;
            }
            let from = run.x.max(area.left);
            let to = (run.x + run.pixels.len() as i32).min(area.right);
            if from >= to {
                continue;
            }
            let count = (to - from) as usize;
            let over = &self.pixels[run.pixels.start + (from - run.x) as usize..][..count];
            let row = (run.y - area.top) as usize * width + (from - area.left) as usize;
            for (under, over) in out[row..][..count].iter_mut().zip(over) {
                lay(under, *over);
            }
        }
    }
}

fn lay(under: &mut Pixel, over: Pixel) {
    if over[3] == 255 {
        *under = over;
        return;
    }
    let left = u16::from(255 - over[3]);
    for (under, over) in under.iter_mut().zip(over) {
        *under = over.saturating_add(((u16::from(*under) * left + 127) / 255) as u8);
    }
}

/// Premultiplied pixels of `at` over the opaque ones of `area`. `strength` is
/// how much of them there is, of 255.
pub fn lay_picture(out: &mut [u8], area: LocalRect, at: LocalRect, pixels: &[u8], strength: u8) {
    let (out, pixels) = (out.as_chunks_mut::<4>().0, pixels.as_chunks::<4>().0);
    let (left, right) = (at.left.max(area.left), at.right.min(area.right));
    if left >= right {
        return;
    }
    let count = (right - left) as usize;
    for y in at.top.max(area.top)..at.bottom.min(area.bottom) {
        let from = (y - at.top) as usize * at.width() as usize + (left - at.left) as usize;
        let to = (y - area.top) as usize * area.width() as usize + (left - area.left) as usize;
        for (under, over) in out[to..][..count].iter_mut().zip(&pixels[from..][..count]) {
            if over[3] != 0 {
                let part = |c: u8| ((u16::from(c) * u16::from(strength) + 127) / 255) as u8;
                lay(under, over.map(part));
            }
        }
    }
}

/// All that a mark can touch. None if that is outside of the picture.
fn reach(mark: &Mark, (width, height): (u32, u32), measure: Measure) -> Option<LocalRect> {
    let by = match mark {
        Mark::Arrow { stroke, .. } => (2 * stroke).max(9) + 2,
        Mark::Line { stroke, .. } | Mark::Freehand { stroke, .. } => stroke / 2 + 3,
        // Long numbers make a badge wider.
        Mark::Number {
            value, thickness, ..
        } => (value.checked_ilog10().unwrap_or(0) + 1) * thickness.badge_font_px(),
        _ => 0,
    };
    grown(mark.bounds(measure), by).clip(width, height)
}

enum Layer {
    /// None: nothing of it is in the picture.
    Drawn(Option<Drawn>),
    Masked(LocalRect),
}

/// The layers over a picture of one size.
pub struct Stack {
    size: (u32, u32),
    layers: Vec<(Mark, Layer)>,
}

impl Stack {
    pub fn new(size: (u32, u32)) -> Self {
        Self {
            size,
            layers: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    /// These from now on. After an error it is still as it was.
    pub fn set(
        &mut self,
        marks: &[Mark],
        text: &dyn TextRasterizer,
        measure: Measure,
    ) -> Result<(), Notice> {
        let mut kept: Vec<Option<usize>> = Vec::new();
        let mut new = Vec::new();
        for mark in marks {
            let known = |(at, (old, _)): (usize, &(Mark, Layer))| {
                (old == mark && !kept.contains(&Some(at))).then_some(at)
            };
            let at = self.layers.iter().enumerate().find_map(known);
            new.push(match at {
                Some(_) => None,
                None => Some(self.layer(mark, text, measure)?),
            });
            kept.push(at);
        }
        // Nothing can fail any more.
        let old = std::mem::take(&mut self.layers);
        let mut old: Vec<_> = old.into_iter().map(|(_, layer)| Some(layer)).collect();
        for ((mark, at), new) in marks.iter().zip(kept).zip(new) {
            let layer = new.or_else(|| old[at?].take());
            self.layers.extend(layer.map(|layer| (mark.clone(), layer)));
        }
        Ok(())
    }

    fn layer(
        &self,
        mark: &Mark,
        text: &dyn TextRasterizer,
        measure: Measure,
    ) -> Result<Layer, Notice> {
        let Some(area) = reach(mark, self.size, measure) else {
            return Ok(Layer::Drawn(None));
        };
        if mark.is_mask() {
            return Ok(Layer::Masked(area));
        }
        let here = mark.moved(-area.left, -area.top);
        let (w, h) = (area.width(), area.height());
        let drawn = match here {
            Mark::Rect {
                bounds,
                color,
                stroke,
            } => Drawn::rectangle(area, bounds, color, stroke)?,
            Mark::Arrow {
                start,
                end,
                color,
                stroke,
            } => Drawn::segment(area, start, end, color, stroke, true)?,
            // Axis-aligned lines use integer bands instead of capsules.
            Mark::Line {
                start,
                end,
                color,
                stroke,
            } if start.x != end.x && start.y != end.y => {
                Drawn::segment(area, start, end, color, stroke, false)?
            }
            _ => Drawn::of(area, |pixels| apply_mark(w, h, pixels, &here, text))?,
        };
        Ok(Layer::Drawn(Some(drawn)))
    }

    /// Everything over an opaque picture of `area`. That holds all the
    /// redactions there are.
    fn paint_in(&self, picture: &mut [u8], area: LocalRect) -> Result<(), Notice> {
        for (mark, layer) in &self.layers {
            match layer {
                Layer::Drawn(None) => (),
                Layer::Drawn(Some(drawn)) => drawn.lay(picture, area),
                Layer::Masked(_) => {
                    let here = mark.moved(-area.left, -area.top);
                    apply_mark(area.width(), area.height(), picture, &here, &NoText)?;
                }
            }
        }
        Ok(())
    }

    fn whole(&self) -> LocalRect {
        LocalRect {
            left: 0,
            top: 0,
            right: self.size.0 as i32,
            bottom: self.size.1 as i32,
        }
    }

    /// Everything over a whole opaque picture. After an error it can be without
    /// a redaction, and is not to be used.
    pub fn paint(&self, picture: &mut [u8]) -> Result<(), Notice> {
        self.paint_in(picture, self.whole())
    }

    fn masks(&self) -> impl Iterator<Item = LocalRect> + '_ {
        self.layers.iter().filter_map(|(_, layer)| match layer {
            Layer::Masked(area) => Some(*area),
            Layer::Drawn(_) => None,
        })
    }

    pub fn has_masks(&self) -> bool {
        self.masks().next().is_some()
    }

    /// The part of the picture that anything of it is in.
    pub fn bounds(&self) -> Option<LocalRect> {
        let areas = self.layers.iter().filter_map(|(_, layer)| match layer {
            Layer::Drawn(drawn) => drawn.as_ref().map(|d| d.area),
            Layer::Masked(area) => Some(*area),
        });
        areas.reduce(LocalRect::union)
    }

    /// A window over the picture: the marks alone, and where a redaction is, what
    /// comes of the picture `under` it. Both are of `area`, which holds the
    /// [`Self::bounds`]. Premultiplied.
    pub fn over(&self, area: LocalRect, under: Option<&[u8]>) -> Result<Vec<u8>, Notice> {
        let (width, height) = (area.width() as usize, area.height() as usize);
        let mut out = filled([0; 4], width * height)?;
        for (_, layer) in &self.layers {
            if let Layer::Drawn(Some(drawn)) = layer {
                drawn.lay(&mut out, area);
            }
        }
        let Some(under) = under.filter(|_| self.has_masks()) else {
            return Ok(out);
        };
        let mut picture = Vec::new();
        picture
            .try_reserve_exact(under.len())
            .map_err(|_| Notice::OutOfMemory)?;
        picture.extend_from_slice(under);
        self.paint_in(&mut picture, area)?;
        let (from, to) = (picture.as_chunks::<4>().0, out.as_chunks_mut::<4>().0);
        for mask in self.masks() {
            let left = (mask.left - area.left) as usize;
            for y in mask.top..mask.bottom {
                let row = (y - area.top) as usize * width + left;
                let count = mask.width() as usize;
                for (to, from) in to[row..][..count].iter_mut().zip(&from[row..]) {
                    *to = [from[0], from[1], from[2], 255];
                }
            }
        }
        Ok(out)
    }
}

/// For redactions, which have none.
struct NoText;
impl TextRasterizer for NoText {
    fn rasterize(&self, _: &str, _: u32, _: u32, _: u32) -> Result<super::GlyphMask, Notice> {
        Err(Notice::CaptureFailed)
    }
}
