//! A picture that moves, of a plug-in's own (`docs/08-plugins/native.md`, section 3): drawn as far as the time all of them go
//! by has come. The first frame alone stands there where nothing moves and under high contrast.

use std::sync::LazyLock;
use std::time::{Duration, Instant};

use gpui::{canvas, point, px, size, Bounds, Canvas, Corners, Pixels, Window};

use crate::picture::Picture;
use crate::theme::Theme;

static BEGAN: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Its frames ([`Picture::moving`]), others for the dark theme, and how many go by in a second.
#[derive(Clone, Debug, PartialEq)]
pub struct Moving {
    pub light: Picture,
    pub dark: Option<Picture>,
    pub fps: u8,
}

/// Which of `count` frames is seen after `gone`.
fn frame(gone: Duration, count: usize, fps: u8) -> usize {
    (gone.as_millis() * u128::from(fps) / 1_000 % count.max(1) as u128) as usize
}

impl Moving {
    /// Those for this theme.
    pub(crate) fn picture(&self, t: &Theme) -> &Picture {
        self.dark.as_ref().filter(|_| t.dark).unwrap_or(&self.light)
    }

    /// Between two frames, or none where it stands still.
    pub(crate) fn pace(&self, still: bool, t: &Theme) -> Option<Duration> {
        (!still && !t.high_contrast).then(|| Duration::from_millis(1_000 / u64::from(self.fps.max(1))))
    }

    /// As large as its box lets it be, in the middle of that.
    pub(crate) fn draw(&self, still: bool, t: &Theme) -> Canvas<()> {
        let picture = self.picture(t).clone();
        let k = if self.pace(still, t).is_some() { frame(BEGAN.elapsed(), picture.0.frame_count(), self.fps) } else { 0 };
        canvas(|_, _, _| (), move |bounds, _, window, _| paint(&picture, k, bounds, window))
    }
}

fn paint(picture: &Picture, k: usize, bounds: Bounds<Pixels>, window: &mut Window) {
    let (w, h) = picture.size();
    let place = contained((w as f32, h as f32), bounds);
    let _ = window.paint_image(place, place, Corners::default(), picture.0.clone(), k, false);
}

fn contained((w, h): (f32, f32), bounds: Bounds<Pixels>) -> Bounds<Pixels> {
    let (wide, high) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let k = (wide / w.max(1.0)).min(high / h.max(1.0));
    let (w, h) = (w * k, h * k);
    Bounds::new(bounds.origin + point(px((wide - w) / 2.0), px((high - h) / 2.0)), size(px(w), px(h)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_go_by_in_time_and_over_again() {
        let at = |ms| frame(Duration::from_millis(ms), 4, 10);
        assert_eq!([0, 99, 100, 399, 400, 4_050].map(at), [0, 0, 1, 3, 0, 0]);
    }

    #[test]
    fn it_keeps_its_shape_in_the_middle_of_its_box() {
        let bounds = Bounds::new(point(px(10.0), px(20.0)), size(px(100.0), px(40.0)));
        assert_eq!(contained((96.0, 96.0), bounds), Bounds::new(point(px(40.0), px(20.0)), size(px(40.0), px(40.0))));
        assert_eq!(contained((200.0, 20.0), bounds), Bounds::new(point(px(10.0), px(35.0)), size(px(100.0), px(10.0))));
    }

    #[test]
    fn it_stands_still_where_nothing_moves() {
        let picture = Picture::from_premultiplied_bgra(1, 1, &[255; 4]).unwrap();
        let dark = Picture::from_premultiplied_bgra(1, 1, &[0, 0, 0, 255]).unwrap();
        let moving = Moving { light: picture.clone(), dark: Some(dark.clone()), fps: 20 };
        let light_theme = crate::theme::tests_theme();
        let dark_theme = Theme { dark: true, ..light_theme };
        assert_eq!((moving.picture(&light_theme), moving.picture(&dark_theme)), (&picture, &dark));
        assert_eq!(moving.pace(false, &light_theme), Some(Duration::from_millis(50)));
        assert_eq!(moving.pace(true, &light_theme), None);
        assert_eq!(moving.pace(false, &Theme { high_contrast: true, ..light_theme }), None);
    }
}
