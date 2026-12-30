//! What an 外观主题 puts behind the parts of a window (04's REQ-444 to REQ-446): its background, a picture of the input
//! row's own, and the character. All of it is part of the ground ([`ground`]): it takes no room, no pointer and no key.
//!
//! The pictures are made ahead, off the window's thread ([`Picture::worn`]): at about the size they are drawn at, and put
//! through the palette's veil, after which every text can be read on any pixel of them. A window draws them under the
//! palette they were made for only; until those for a new palette come, its ground is a plain one.

use ft_common::placement::LAUNCHER_SURFACE;
use ft_plugin_core::theme::Corner;
use ft_prefs_core::glass::Veil;
use gpui::{canvas, div, point, prelude::*, px, size, App, Bounds, Corners, Div, Global, Pixels, Window};
use image::{Frame, ImageFormat, Limits, RgbaImage};

use crate::glass;
use crate::picture::{reader, Picture};
use crate::theme::Theme;

/// A window beside whose character less than this is left has none (REQ-445).
const LEAST_BESIDE: f32 = 400.0;
/// How high the input window is at its highest, to its width. The background lies in a lower one as in that one, its top
/// at the window's top: it stands still while the results come and go.
pub const TALLEST: f32 = 0.7;
/// The height the character is measured by: the results' area at its highest, and no more of a larger window's.
pub const CHARACTER_BY: f32 = (LAUNCHER_SURFACE.line_height_dip * LAUNCHER_SURFACE.max_lines) as f32;
pub const CHARACTER_BY_CENTRE: f32 = 480.0;

/// The size a picture is made for, in pixels. None is made larger than its file has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// All of this box, what is beyond it cut off: at the bottom, and as much on the left as on the right.
    Cover(u32, u32),
    /// This height, nothing cut off.
    High(u32),
    /// Whatever box, up to this width and height.
    Within(u32, u32),
}

impl Picture {
    /// A theme's picture for a window, from its file: PNG or JPEG. `solid` for one nothing may show through. `None` when
    /// the bytes are neither, or say a picture of more than `most` pixels a side.
    pub fn worn(bytes: &[u8], most: (u32, u32), fit: Fit, veil: Veil, solid: bool) -> Option<Picture> {
        let mut reader = reader(bytes).filter(|r| matches!(r.format(), Some(ImageFormat::Png | ImageFormat::Jpeg)))?;
        let mut limits = Limits::default();
        (limits.max_image_width, limits.max_image_height) = (Some(most.0), Some(most.1));
        limits.max_alloc = Some(u64::from(most.0) * u64::from(most.1) * 16);
        reader.limits(limits);
        let mut whole = reader.decode().ok()?.into_rgba8();
        let (w, h) = whole.dimensions();
        if w == 0 || h == 0 {
            return None;
        }
        // GPUI draws BGRA.
        for p in (*whole).as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        let of = |to: u32, from: u32| f64::from(to) / f64::from(from);
        let scale = match fit {
            Fit::Cover(tw, th) => of(tw, w).max(of(th, h)),
            Fit::High(th) => of(th, h),
            Fit::Within(tw, th) => of(tw, w).min(of(th, h)),
        };
        let whole = Picture::from_straight(whole);
        let whole = if scale < 1.0 {
            let to = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
            whole.shrunk(to(w), to(h))?
        } else {
            whole
        };
        let (w, h) = whole.size();
        let (left, w, h) = match fit {
            Fit::Cover(tw, th) => {
                let kept = w.min(tw.max(1));
                ((w - kept) / 2, kept, h.min(th.max(1)))
            }
            Fit::High(_) | Fit::Within(..) => (0, w, h),
        };
        whole.veiled((left, w, h), veil, solid)
    }

    pub(crate) fn from_straight(pixels: RgbaImage) -> Picture {
        Picture(std::sync::Arc::new(gpui::RenderImage::new(vec![Frame::new(pixels)])))
    }

    /// The columns from `left` and the rows from the top of this picture, as they are drawn under a text.
    fn veiled(&self, (left, width, height): (u32, u32, u32), veil: Veil, solid: bool) -> Option<Picture> {
        let all = self.0.as_bytes(0)?;
        let row = self.size().0 as usize * 4;
        let (from, long) = (left as usize * 4, width as usize * 4);
        let [r, g, b] = veil.curves();
        let ground = [veil.ground.2, veil.ground.1, veil.ground.0].map(u32::from);
        let mut out = Vec::with_capacity(long * height as usize);
        for line in all.chunks_exact(row).take(height as usize) {
            for p in line[from..from + long].as_chunks::<4>().0 {
                let c = [b[usize::from(p[0])], g[usize::from(p[1])], r[usize::from(p[2])]];
                if solid && p[3] != 255 {
                    let a = u32::from(p[3]);
                    let mix = |k: usize| ((u32::from(c[k]) * a + ground[k] * (255 - a) + 127) / 255) as u8;
                    out.extend([mix(0), mix(1), mix(2), 255]);
                } else {
                    out.extend([c[0], c[1], c[2], p[3]]);
                }
            }
        }
        Some(Picture::from_straight(RgbaImage::from_raw(width, height, out)?))
    }
}

/// The character of a theme.
#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    pub picture: Picture,
    pub corner: Corner,
    /// In parts of a hundred of the results' height.
    pub height: u8,
}

/// The pictures of one window.
#[derive(Clone, Debug, PartialEq)]
pub struct Scenery {
    /// What they were put through: they are drawn under a palette with the same one only.
    pub veil: Veil,
    pub background: Option<Picture>,
    /// Behind the input row.
    pub row: Option<Picture>,
    pub figure: Option<Figure>,
}

impl Scenery {
    fn pictures(&self) -> impl Iterator<Item = &Picture> {
        self.background.iter().chain(&self.row).chain(self.figure.as_ref().map(|f| &f.picture))
    }
}

/// The pictures of the windows that have any.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Decor {
    pub input: Option<Scenery>,
    pub history: Option<Scenery>,
    pub centre: Option<Scenery>,
}

impl Global for Decor {}

impl Decor {
    fn all(&self) -> impl Iterator<Item = &Picture> {
        [&self.input, &self.history, &self.centre].into_iter().flatten().flat_map(Scenery::pictures)
    }
}

/// Puts `decor` in force and draws every window again; `window` is the one being updated. What is not used any more
/// leaves the windows' memory.
pub(crate) fn set(cx: &mut App, window: &mut Window, decor: Decor) {
    let was = cx.try_global::<Decor>().cloned().unwrap_or_default();
    if was == decor {
        return;
    }
    for gone in was.all().filter(|p| !decor.all().any(|q| q == *p)) {
        cx.drop_image(gone.0.clone(), Some(window));
    }
    cx.set_global(decor);
    cx.refresh_windows();
}

/// Where the parts of a window are that its pictures go by, in logical units.
#[derive(Clone, Copy)]
pub(crate) struct Around {
    /// The input row's height.
    pub(crate) row: f32,
    /// The bar's under the results.
    pub(crate) foot: f32,
    /// The background's box is at least this high, to the window's width.
    pub(crate) tallest: f32,
    /// What the character's height is part of.
    pub(crate) by: f32,
    /// How wide the input row and the results are, where something stands beside them: the row's picture and the character
    /// keep to them.
    pub(crate) wide: Option<f32>,
}

/// A window's ground with what `of` the theme's lies on it, to be the window's first child. Where the theme has no
/// background for the window, the ground is the one it has without a theme (REQ-444).
pub(crate) fn ground(t: &Theme, of: impl Fn(&Decor) -> Option<&Scenery>, around: Around, cx: &App) -> Div {
    let Some(scenery) = cx.try_global::<Decor>().and_then(of).filter(|s| t.veil == Some(s.veil) && s.pictures().next().is_some()).cloned() else {
        return glass::ground(t);
    };
    let under = if scenery.background.is_some() { div().absolute().top_0().left_0().size_full().bg(t.ground) } else { glass::ground(t) };
    let draw = move |bounds: Bounds<Pixels>, (): (), window: &mut Window, _: &mut App| {
        let drawn = |window: &mut Window, clip: Bounds<Pixels>, at: Bounds<Pixels>, p: &Picture| {
            let _ = window.paint_image(clip, at, Corners::default(), p.0.clone(), 0, false);
        };
        let (wide, high) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let own = around.wide.map_or(bounds.size.width, |w| px(w.min(wide)));
        if let Some(p) = &scenery.background {
            drawn(window, bounds, covering(bounds, high.max(wide * around.tallest), p.size()), p);
        }
        if let Some(p) = &scenery.row {
            let row = Bounds::new(bounds.origin, size(own, px(around.row)));
            drawn(window, row, covering(row, around.row, p.size()), p);
        }
        if let Some(f) = &scenery.figure {
            let results = Bounds::new(bounds.origin + point(px(0.0), px(around.row)), size(own, px((high - around.row - around.foot).max(0.0))));
            if let Some(at) = standing(results, f, around.by) {
                drawn(window, results, at, &f.picture);
            }
        }
    };
    under.child(canvas(|_, _, _| (), draw).absolute().top_0().left_0().size_full())
}

/// Where a picture of `of` pixels lies to cover `boxed`, taken as `high` high, with its proportions kept: in the middle
/// from left to right, its top at the box's.
fn covering(boxed: Bounds<Pixels>, high: f32, of: (u32, u32)) -> Bounds<Pixels> {
    let wide = f32::from(boxed.size.width);
    let scale = (wide / of.0 as f32).max(high / of.1 as f32);
    let (w, h) = (of.0 as f32 * scale, of.1 as f32 * scale);
    Bounds::new(boxed.origin + point(px((wide - w) / 2.0), px(0.0)), size(px(w), px(h)))
}

/// Where the character stands: in its corner of the results, as high as it is in the window at its highest. In a lower one
/// its head shows and the rest is behind the bar, so that it does not change its size as the person types. `None` where
/// too little would be left beside it.
fn standing(results: Bounds<Pixels>, f: &Figure, by: f32) -> Option<Bounds<Pixels>> {
    let (w, h) = f.picture.size();
    let (wide, room) = (f32::from(results.size.width), f32::from(results.size.height));
    let high = by * f32::from(f.height.min(100)) / 100.0;
    let w = high * w as f32 / h as f32;
    if room <= 0.0 || wide - w < LEAST_BESIDE {
        return None;
    }
    let left = match f.corner {
        Corner::Left => 0.0,
        Corner::Right => wide - w,
    };
    Some(Bounds::new(results.origin + point(px(left), px((room - high).max(0.0))), size(px(w), px(high))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_actions_core::tools::Rgb;
    use ft_prefs_core::glass::Surface;
    use ft_prefs_core::palette::{Palette, System};
    use ft_prefs_core::prefs::{Accent, Preset, ThemeMode};
    use ft_prefs_core::skin::{Colours, Skin};

    fn palette(mode: ThemeMode) -> Palette {
        let side = Some(Colours { background: Some(Rgb(0xFF, 0xF0, 0xF5)), pictured: true, ..Colours::default() });
        let skin = Skin { light: side, dark: Some(Colours { pictured: true, ..Colours::default() }) };
        Palette::resolve_in(mode, Accent::Preset(Preset::Blue), System { dark: false, high_contrast: None, transparency: true }, Some(&skin))
    }

    fn veil(mode: ThemeMode) -> Veil {
        Surface::of(&palette(mode)).unwrap().veil.unwrap()
    }

    fn encoded(picture: &RgbaImage, format: ImageFormat) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        match format {
            ImageFormat::Jpeg => image::DynamicImage::from(picture.clone()).into_rgb8().write_to(&mut out, format).unwrap(),
            _ => picture.write_to(&mut out, format).unwrap(),
        }
        out.into_inner()
    }

    /// Black and white beside each other, colours at full strength, and all of it from clear to opaque.
    fn loud(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| {
            let on = |bit: u32| if (x >> bit) & 1 == 1 { 255 } else { 0 };
            image::Rgba([on(0), on(1), on(2), (y * 255 / (h - 1).max(1)) as u8])
        })
    }

    /// REQ-446: no pixel of what is drawn is beyond the veil's end, however the picture is scaled; and nothing shows
    /// through a background.
    #[test]
    fn every_pixel_drawn_is_one_the_texts_can_be_read_on() {
        let picture = encoded(&loud(64, 48), ImageFormat::Png);
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let veil = veil(mode);
            let ends = veil.curves().map(|c| (c[0], c[255]));
            for fit in [Fit::Cover(30, 20), Fit::Cover(64, 48), Fit::Cover(500, 20), Fit::High(17), Fit::Within(1_000, 1_000)] {
                for solid in [true, false] {
                    let made = Picture::worn(&picture, (64, 48), fit, veil, solid).unwrap();
                    for p in made.0.as_bytes(0).unwrap().as_chunks::<4>().0 {
                        for (v, (low, high)) in [p[2], p[1], p[0]].into_iter().zip(ends) {
                            assert!((low..=high).contains(&v), "{p:?} {fit:?} {mode:?}");
                        }
                        assert!(!solid || p[3] == 255, "{p:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_picture_is_made_for_its_box_and_never_larger_than_it_is() {
        let picture = encoded(&loud(80, 40), ImageFormat::Png);
        let made = |fit| Picture::worn(&picture, (80, 40), fit, veil(ThemeMode::Light), true).map(|p| p.size());
        assert_eq!(made(Fit::Cover(40, 10)), Some((40, 10)));
        assert_eq!(made(Fit::Cover(20, 20)), Some((20, 20)));
        assert_eq!(made(Fit::Cover(800, 100)), Some((80, 40)));
        assert_eq!(made(Fit::High(10)), Some((20, 10)));
        assert_eq!(made(Fit::High(100)), Some((80, 40)));
        assert_eq!(made(Fit::Within(40, 40)), Some((40, 20)));
    }

    /// PNG and JPEG only, told by the bytes; and none that says more pixels than a theme's may have.
    #[test]
    fn what_is_no_picture_of_a_theme_is_not_made() {
        let of = |bytes: &[u8], most| Picture::worn(bytes, most, Fit::High(10), veil(ThemeMode::Dark), false).is_some();
        let picture = loud(20, 10);
        let png = encoded(&picture, ImageFormat::Png);
        assert!(of(&png, (20, 10)));
        assert!(of(&encoded(&picture, ImageFormat::Jpeg), (20, 10)));
        assert!(!of(&encoded(&picture, ImageFormat::Bmp), (20, 10)));
        assert!(!of(&png, (19, 10)) && !of(&png, (20, 9)));
        assert!(!of(&png[..png.len() / 2], (20, 10)));
        assert!(!of(b"", (20, 10)));
    }

    fn at(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    /// REQ-444: the window is covered, in proportion, and the background stands still while the window grows.
    #[test]
    fn a_background_covers_the_window() {
        for of in [(1_600, 1_000), (1_000, 1_600), (640, 448), (3_000, 100)] {
            let low = covering(at(0.0, 0.0, 640.0, 128.0), 448.0, of);
            assert_eq!(low, covering(at(0.0, 0.0, 640.0, 448.0), 448.0, of));
            let (w, h) = (f32::from(low.size.width), f32::from(low.size.height));
            assert!(w >= 639.9 && h >= 447.9 && low.origin.x <= px(0.0) && low.right() >= px(639.9), "{of:?} {low:?}");
            assert!((w / h - of.0 as f32 / of.1 as f32).abs() < 0.01 * w / h, "{of:?} {low:?}");
        }
    }

    /// REQ-445: in its corner over the bar, inside the results, always as large; and only where 400 units are left.
    #[test]
    fn a_character_stands_in_its_corner() {
        let picture = Picture::from_straight(RgbaImage::new(70, 100));
        let of = |corner, height| Figure { picture: picture.clone(), corner, height };
        let results = at(0.0, 48.0, 640.0, 360.0);
        assert_eq!(standing(results, &of(Corner::Right, 50), 360.0), Some(at(514.0, 228.0, 126.0, 180.0)));
        assert_eq!(standing(results, &of(Corner::Left, 50), 360.0), Some(at(0.0, 228.0, 126.0, 180.0)));
        // Two results: its head shows.
        assert_eq!(standing(at(0.0, 48.0, 640.0, 80.0), &of(Corner::Right, 50), 360.0), Some(at(514.0, 48.0, 126.0, 180.0)));
        assert_eq!(standing(at(0.0, 48.0, 640.0, 0.0), &of(Corner::Right, 50), 360.0), None);
        assert!(standing(at(0.0, 48.0, 526.0, 360.0), &of(Corner::Right, 50), 360.0).is_some());
        assert_eq!(standing(at(0.0, 48.0, 525.0, 360.0), &of(Corner::Right, 50), 360.0), None);
    }
}
