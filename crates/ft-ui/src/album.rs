//! The pictures of a note, ready to be drawn (`specs/11-notes.md`, REQ-1119, REQ-1122): read and made to size on another
//! thread, one after the other, and forgotten when many others were looked at since.
//!
//! A picture is made exactly as large as it is drawn, in pixels of the screen, so the graphics card has nothing to scale.
//! It is cut into tiles, because a long screenshot is higher than a texture can be.

use std::collections::HashMap;
use std::sync::Arc;

use ft_notes_core::note::Picture;
use gpui::{point, px, size, Bounds, Context, Corners, Pixels, Size, Window};
use image::imageops::{resize, FilterType};
use image::RgbaImage;

/// Gives the pixels of a picture's copy, upright, or `None` when the copy is missing or damaged. It takes its time, so it
/// is only called on other threads.
pub type PictureLoader = Arc<dyn Fn(&Picture) -> Option<RgbaImage> + Send + Sync>;

/// The most pixels of a tile on either side.
const TILE: u32 = 2048;
/// What the pictures that are not in sight may take together with those that are, in bytes.
const BUDGET: usize = 96 * 1024 * 1024;

/// Pixels of the screen.
pub(crate) type Dots = Size<u32>;

/// A picture in the size it is drawn in.
pub(crate) struct Sheet {
    size: Dots,
    tiles: Vec<Tile>,
}

struct Tile {
    x: u32,
    y: u32,
    picture: crate::picture::Picture,
}

impl Sheet {
    fn new(mut image: RgbaImage, to: Dots) -> Option<Sheet> {
        if to.width == 0 || to.height == 0 {
            return None;
        }
        let scaled = image.dimensions() != (to.width, to.height);
        for pixel in image.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
            if scaled {
                // What lies under no paint has a colour too, which must not run into its neighbours.
                let alpha = u32::from(pixel[3]);
                for part in &mut pixel[..3] {
                    *part = ((u32::from(*part) * alpha + 127) / 255) as u8;
                }
            }
        }
        if scaled {
            image = resize(&image, to.width, to.height, FilterType::Triangle);
        }
        let mut tiles = Vec::new();
        for y in (0..to.height).step_by(TILE as usize) {
            for x in (0..to.width).step_by(TILE as usize) {
                let (wide, high) = (TILE.min(to.width - x), TILE.min(to.height - y));
                let mut pixels = Vec::with_capacity(wide as usize * high as usize * 4);
                for row in y..y + high {
                    let start = (row as usize * to.width as usize + x as usize) * 4;
                    pixels.extend_from_slice(&image.as_raw()[start..start + wide as usize * 4]);
                }
                let make = match scaled {
                    true => crate::picture::Picture::from_premultiplied_bgra,
                    false => crate::picture::Picture::from_straight_bgra,
                };
                let picture = make(wide, high, &pixels)?;
                tiles.push(Tile { x, y, picture });
            }
        }
        Some(Sheet { size: to, tiles })
    }

    fn bytes(&self) -> usize {
        self.size.width as usize * self.size.height as usize * 4
    }

    /// Paints what is in sight of it, over all of `space`.
    pub(crate) fn paint(&self, space: Bounds<Pixels>, window: &mut Window) {
        let origin = window.pixel_snap_point(space.origin);
        let wide = space.size.width / self.size.width as f32;
        let high = space.size.height / self.size.height as f32;
        let sight = window.content_mask().bounds;
        for Tile { x, y, picture } in &self.tiles {
            let (width, height) = picture.size();
            let place = Bounds::new(
                origin + point(wide * *x as f32, high * *y as f32),
                size(wide * width as f32, high * height as f32),
            );
            if place.intersects(&sight) {
                let corners = Corners::default();
                let _ = window.paint_image(place, place, corners, picture.0.clone(), 0, false);
            }
        }
    }
}

/// What there is to draw of a picture.
pub(crate) enum Shown {
    /// It is being read.
    Waiting,
    /// REQ-1122.
    Missing,
    /// It may still have another size than the one asked for, which is being made then.
    Ready(Arc<Sheet>),
}

struct Kept {
    /// `None`: there is no copy, or a damaged one.
    sheet: Option<Arc<Sheet>>,
    /// The copy may have changed since: it is read once more when this is shown.
    doubted: bool,
    /// The last frame that showed it.
    seen: u64,
}

#[derive(Default)]
pub(crate) struct Album {
    /// By all that is said of a picture: a note that was tampered with may say two things of one copy.
    kept: HashMap<Picture, Kept>,
    /// The first one that this frame shows and has not in the right size. The others come with the frames after it.
    wanted: Option<(Picture, Dots)>,
    making: bool,
    /// What is being made may have been put back since it was looked for.
    doubtful: bool,
    frame: u64,
}

impl Album {
    /// A frame begins.
    pub(crate) fn begin(&mut self) {
        self.frame += 1;
        self.wanted = None;
    }

    /// `size`: what it is drawn in.
    pub(crate) fn show(&mut self, picture: &Picture, size: Dots) -> Shown {
        let Some(kept) = self.kept.get_mut(picture) else {
            self.wanted.get_or_insert((*picture, size));
            return Shown::Waiting;
        };
        kept.seen = self.frame;
        let Some(sheet) = &kept.sheet else {
            return Shown::Missing;
        };
        if sheet.size != size || kept.doubted {
            self.wanted.get_or_insert((*picture, size));
        }
        Shown::Ready(sheet.clone())
    }

    pub(crate) fn is_missing(&self, picture: &Picture) -> bool {
        let kept = self.kept.get(picture);
        kept.is_some_and(|kept| kept.sheet.is_none())
    }

    /// Looks again for what was missing, if it is one of `which`: it may have been put in once more.
    pub(crate) fn look_again(&mut self, which: impl Fn(&Picture) -> bool) {
        self.kept
            .retain(|picture, kept| kept.sheet.is_some() || !which(picture));
        self.doubtful = self.making;
    }

    /// Another note is shown: every copy is read once more, as it may be gone or damaged by now. Until then the pictures
    /// that there are stay in sight.
    pub(crate) fn look_at_all_again(&mut self) {
        self.look_again(|_| true);
        for kept in self.kept.values_mut() {
            kept.doubted = true;
        }
    }

    /// Takes in what was made.
    fn take(&mut self, picture: &Picture, sheet: Option<Sheet>) {
        self.making = false;
        let doubtful = std::mem::take(&mut self.doubtful);
        if sheet.is_none() && doubtful {
            return;
        }
        let kept = Kept {
            sheet: sheet.map(Arc::new),
            doubted: doubtful,
            seen: self.frame,
        };
        self.kept.insert(*picture, kept);
    }

    /// Also when nothing new comes: what was in sight is not any more. GPUI takes a picture off the graphics card when nobody has it any more.
    fn forget_old(&mut self) {
        let bytes = |kept: &Kept| kept.sheet.as_ref().map_or(0, |sheet| sheet.bytes());
        let mut all: usize = self.kept.values().map(bytes).sum();
        while all > BUDGET {
            // That one is missing takes no room, and has to be known for the space it is given.
            let old = |kept: &Kept| kept.sheet.is_some() && kept.seen < self.frame;
            let old = self.kept.iter().filter(|(_, k)| old(k));
            let Some(oldest) = old.min_by_key(|(_, k)| k.seen).map(|(d, _)| *d) else {
                return;
            };
            all -= self.kept.remove(&oldest).as_ref().map_or(0, bytes);
        }
    }
}

/// Makes the first picture that the frame has asked for and that is not there, unless one is being made. `album` finds the
/// album in the view, which is drawn again when the picture is there.
pub(crate) fn make_next<V: 'static>(
    view: &mut V,
    album: fn(&mut V) -> &mut Album,
    loader: impl FnOnce() -> PictureLoader,
    cx: &mut Context<V>,
) {
    let own = album(view);
    own.forget_old();
    if own.making {
        return;
    }
    let Some((picture, size)) = own.wanted.take() else {
        return;
    };
    own.making = true;
    let loader = loader();
    let made = cx.background_executor().spawn(async move {
        let image = loader(&picture)?;
        // SAFE-1106: the size it says decides how much memory is taken.
        let true_size = image.dimensions() == (picture.width, picture.height);
        true_size.then(|| Sheet::new(image, size)).flatten()
    });
    cx.spawn(async move |view, cx| {
        let sheet = made.await;
        let _ = view.update(cx, |view, cx| {
            album(view).take(&picture, sheet);
            cx.notify();
        });
    })
    .detach();
}

/// The whole pixels of the screen in a length of the window. A length that is a number of them, but for the last digit of
/// the division that made it, is that number.
pub(crate) fn dots_in(length: Pixels, scale: f32) -> u32 {
    (f32::from(length) * scale + 0.01).floor().max(1.0) as u32
}

/// How large a picture is drawn: one pixel of it for one of the screen, but no wider than `width` (REQ-1119).
pub(crate) fn fitted(picture: &Picture, width: Pixels, scale: f32) -> Dots {
    let (own_width, own_height) = (picture.width.max(1), picture.height.max(1));
    let width = own_width.min(dots_in(width, scale));
    let height = f64::from(own_height) * f64::from(width) / f64::from(own_width);
    size(width, height.round().max(1.0) as u32)
}

/// The same in units of the window.
pub(crate) fn in_units(dots: Dots, scale: f32) -> Size<Pixels> {
    size(
        px(dots.width as f32 / scale),
        px(dots.height as f32 / scale),
    )
}

#[cfg(test)]
mod tests {
    use ft_notes_core::note::{Digest, Format};
    use image::Rgba;

    use super::*;

    fn picture(n: u8, width: u32, height: u32) -> Picture {
        Picture {
            sha256: Digest([n; 32]),
            format: Format::Png,
            width,
            height,
        }
    }

    fn pixel(sheet: &Sheet, x: u32, y: u32) -> [u8; 4] {
        let inside = |t: &&Tile| {
            let (width, height) = t.picture.size();
            (t.x..t.x + width).contains(&x) && (t.y..t.y + height).contains(&y)
        };
        let tile = sheet.tiles.iter().find(inside).unwrap();
        let at = ((y - tile.y) * tile.picture.size().0 + x - tile.x) as usize * 4;
        let bytes = tile.picture.0.as_bytes(0).unwrap();
        bytes[at..at + 4].try_into().unwrap()
    }

    /// REQ-1119.
    #[test]
    fn a_picture_is_never_larger_than_it_is() {
        let fit = |width, height, space: f32, scale| {
            let dots = fitted(&picture(1, width, height), px(space), scale);
            (dots.width, dots.height)
        };
        assert_eq!(fit(30, 20, 100.0, 1.0), (30, 20));
        assert_eq!(fit(300, 200, 100.0, 1.0), (100, 67));
        assert_eq!(fit(300, 200, 100.0, 1.5), (150, 100));
        assert_eq!(fit(300, 200, 100.5, 1.25), (125, 83));
        assert_eq!(fit(5000, 1, 100.0, 1.0), (100, 1));
        assert_eq!(fit(1, 5000, 0.0, 1.0), (1, 5000));
    }

    #[test]
    fn a_long_picture_is_in_tiles_and_no_pixel_is_lost() {
        let of = |x: u32, y: u32| Rgba([x as u8, y as u8, (y >> 8) as u8, 200]);
        let image = RgbaImage::from_fn(TILE + 3, 2 * TILE + 1, of);
        let sheet = Sheet::new(image, size(TILE + 3, 2 * TILE + 1)).unwrap();
        assert_eq!(sheet.tiles.len(), 6);
        for (x, y) in [
            (0, 0),
            (TILE - 1, TILE - 1),
            (TILE, TILE),
            (TILE + 2, 2 * TILE),
        ] {
            let [red, green, blue, alpha] = of(x, y).0;
            assert_eq!(pixel(&sheet, x, y), [blue, green, red, alpha]);
        }
    }

    #[test]
    fn made_smaller_every_pixel_counts_and_what_is_not_seen_does_not() {
        let of = |x, y| match (x + y) % 2 {
            0 => Rgba([250, 100, 50, 255]),
            _ => Rgba([0, 0, 0, 0]),
        };
        let sheet = Sheet::new(RgbaImage::from_fn(64, 64, of), size(8, 8)).unwrap();
        let [blue, green, red, alpha] = pixel(&sheet, 4, 4);
        assert!((110..146).contains(&alpha), "{alpha}");
        for (is, was) in [(red, 250u8), (green, 100), (blue, 50)] {
            assert!(is.abs_diff(was) < 6, "{is} {was}");
        }
    }

    /// The largest picture there can be, made as wide as a note. It prints how long that takes, without the reading.
    /// `cargo test --release -p ft-ui making_a_large_picture -- --ignored --nocapture`
    #[test]
    #[ignore = "measures"]
    fn making_a_large_picture() {
        for (width, height) in [(4096, 4096), (1024, 16384)] {
            for wide in [700, 1050, 1024] {
                let to = fitted(&picture(1, width, height), px(wide as f32), 1.0);
                let image = RgbaImage::new(width, height);
                let began = std::time::Instant::now();
                Sheet::new(image, to).unwrap();
                println!("{width} x {height} as {to:?}: {:?}", began.elapsed());
            }
        }
    }

    #[test]
    fn the_pictures_seen_longest_ago_are_forgotten() {
        let side = 2048;
        let one = side as usize * side as usize * 4;
        let fits = BUDGET / one;
        let mut album = Album::default();
        let empty = || Sheet {
            size: size(side, side),
            tiles: vec![],
        };
        for n in 0..=fits as u8 {
            album.begin();
            assert!(matches!(
                album.show(&picture(n, side, side), size(side, side)),
                Shown::Waiting
            ));
            // The first one is in sight all the time.
            album.show(&picture(0, side, side), size(side, side));
            album.take(&picture(n, side, side), Some(empty()));
            album.forget_old();
        }
        assert!(album.kept.contains_key(&picture(0, side, side)));
        assert!(!album.kept.contains_key(&picture(1, side, side)));
        assert_eq!(album.kept.len(), fits);

        // More than there is room for, while all of it is in sight.
        let all = 0..fits as u8 + 3;
        let missing = picture(200, 4, 3);
        album.take(&missing, None);
        album.begin();
        for n in all {
            album.take(&picture(n, side, side), Some(empty()));
        }
        album.forget_old();
        assert_eq!(album.kept.len(), fits + 3 + 1);
        album.begin();
        album.forget_old();
        assert_eq!(album.kept.len(), fits + 1);
        assert!(album.is_missing(&missing));
    }

    #[test]
    fn what_was_put_back_is_looked_for_again() {
        let mut album = Album::default();
        let (one, two) = (picture(1, 4, 4), picture(2, 4, 4));
        album.take(&one, None);
        assert!(album.is_missing(&one));
        album.making = true;
        album.look_again(|p| *p == two);
        assert!(album.is_missing(&one));
        album.look_again(|p| *p == one);
        assert!(!album.is_missing(&one));
        // It was read before that.
        album.take(&two, None);
        assert!(!album.is_missing(&two));
        album.take(&two, None);
        assert!(album.is_missing(&two));
    }

    #[test]
    fn every_copy_is_read_once_more_for_another_note() {
        let (one, small) = (picture(1, 4, 4), size(4, 4));
        let sheet = || Sheet::new(RgbaImage::new(4, 4), small);
        let mut album = Album::default();
        let wanted = |album: &mut Album| {
            album.begin();
            assert!(matches!(album.show(&one, small), Shown::Ready(_)));
            album.wanted.is_some()
        };
        album.take(&one, sheet());
        assert!(!wanted(&mut album));
        album.look_at_all_again();
        assert!(wanted(&mut album), "and it stays in sight");
        // The note changes once more while it is read.
        album.making = true;
        album.look_at_all_again();
        album.take(&one, sheet());
        assert!(wanted(&mut album));
        album.take(&one, sheet());
        assert!(!wanted(&mut album));
        album.look_at_all_again();
        album.take(&one, None);
        assert!(album.is_missing(&one));
    }
}
