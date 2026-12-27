use super::{
    blend, coverage, Canvas, Color, GlyphMask, LocalPoint, Notice, TextRasterizer, Thickness,
};
use std::fmt::Write;

impl GlyphMask {
    fn checked(self) -> Result<Self, Notice> {
        if (self.width as usize).checked_mul(self.height as usize) != Some(self.alpha.len()) {
            return Err(Notice::CaptureFailed);
        }
        Ok(self)
    }
}

impl Canvas<'_> {
    fn stamp(&mut self, x: i64, y: i64, mask: &GlyphMask, color: Color) {
        let left = x.max(0);
        let right = (x + i64::from(mask.width)).min(self.width.into());
        if left >= right {
            return;
        }
        for row in y.max(0)..(y + i64::from(mask.height)).min(self.height.into()) {
            let offset = (row - y) as usize * mask.width as usize + (left - x) as usize;
            for (dst, &a) in self
                .span(row, left, right)
                .iter_mut()
                .zip(&mask.alpha[offset..])
            {
                blend(dst, color, a);
            }
        }
    }

    pub(super) fn text(
        &mut self,
        origin: LocalPoint,
        text: &str,
        color: Color,
        font: u32,
        raster: &dyn TextRasterizer,
    ) -> Result<(), Notice> {
        let (x, y) = (i64::from(origin.x), i64::from(origin.y));
        let available =
            |size: u32, pos: i64| (i64::from(size) - pos).clamp(0, u32::MAX.into()) as u32;
        let (w, h) = (available(self.width, x), available(self.height, y));
        if w > 0 && h > 0 {
            let mask = raster.rasterize(text, font, w, h)?.checked()?;
            self.stamp(x, y, &mask, color);
        }
        Ok(())
    }

    pub(super) fn number(
        &mut self,
        center: LocalPoint,
        value: u32,
        color: Color,
        thickness: Thickness,
        raster: &dyn TextRasterizer,
    ) -> Result<(), Notice> {
        let font = thickness.badge_font_px();
        let diameter = thickness.badge_diameter_px();
        let mut label = String::new();
        label
            .try_reserve_exact(10)
            .map_err(|_| Notice::OutOfMemory)?;
        write!(label, "{value}").map_err(|_| Notice::CaptureFailed)?;
        let digits = label.len() as u32;
        let mask = raster
            .rasterize(&label, font, diameter.max(font * digits), diameter)?
            .checked()?;
        let luma = 299 * u32::from(color.r) + 587 * u32::from(color.g) + 114 * u32::from(color.b);
        let ink = if luma > 160_000 {
            Color::BLACK
        } else {
            Color::WHITE
        };
        let (cx, cy) = (i64::from(center.x), i64::from(center.y));
        let r = i64::from(diameter / 2);
        // Keep the usual one- and two-digit badges round. Add room for
        // the measured label and a margin at the round ends of longer ones.
        let extra = if digits > 2 {
            i64::from(
                mask.width
                    .saturating_add(font / 2)
                    .saturating_sub(diameter)
                    .max(font / 2)
                    .div_ceil(2),
            )
        } else {
            0
        };
        let left = (cx - r - extra).max(0);
        for y in (cy - r).max(0)..(cy + r).min(self.height.into()) {
            for (x, pixel) in (left..).zip(self.span(y, left, cx + r + extra)) {
                let dx = ((x - cx) as f64 + 0.5).abs() - extra as f64;
                let dy = (y - cy) as f64 + 0.5;
                let d = dx.max(0.).hypot(dy) - r as f64;
                blend(pixel, ink, coverage(d));
                blend(pixel, color, coverage(d + 1.5));
            }
        }
        self.stamp(
            cx - i64::from(mask.width / 2),
            cy - i64::from(mask.height / 2),
            &mask,
            ink,
        );
        Ok(())
    }
}
