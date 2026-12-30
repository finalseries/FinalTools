//! Thumbnails (REQ-261): the picture scaled down to [`thumb_size`], its aspect kept.
//!
//! A picture no larger than the thumbnail size is its own thumbnail, pixel for pixel. A larger one is reduced by
//! averaging, for every thumbnail pixel, the block of source pixels it covers. Colours are averaged weighted by
//! their alpha, so a fully transparent pixel lends no colour to its neighbours; alpha is the plain average.

use ft_clip_core::content::{Alpha, ImageBody};
use ft_clip_core::session::layout::fit;
use ft_clip_core::store::blob::thumb_size;

use super::{Unavailable, READ_CHUNK};

/// The thumbnail of `image`.
pub fn thumbnail(image: &ImageBody) -> ImageBody {
    let (tw, th) = thumb_size(image.width(), image.height());
    scaled(image, tw, th)
}

/// `image` reduced to `tw` × `th` pixels the same way, each no larger than the picture's own side: the preview
/// pane's picture, scaled before it reaches the renderer (REQ-263, plan 1.6).
pub fn scaled(image: &ImageBody, tw: u32, th: u32) -> ImageBody {
    let (w, h) = (image.width(), image.height());
    let (tw, th) = (tw.clamp(1, w), th.clamp(1, h));
    if (tw, th) == (w, h) {
        return image.clone();
    }
    let src = image.pixels();
    let stride = w as usize * 4;
    let mut out = Vec::with_capacity(tw as usize * th as usize * 4);
    for ty in 0..th {
        let (y0, y1) = span(ty, th, h);
        for tx in 0..tw {
            let (x0, x1) = span(tx, tw, w);
            let mut sum = Sum::default();
            for y in y0..y1 {
                let row = &src[y as usize * stride..];
                sum.add(&row[x0 as usize * 4..x1 as usize * 4]);
            }
            out.extend_from_slice(&sum.pixel(x1 - x0, y1 - y0));
        }
    }
    // The size is the thumbnail's own and the alpha is already computed, so the constructor cannot refuse it.
    ImageBody::new(tw, th, out, Alpha::Declared).unwrap_or_else(|| image.clone())
}

/// The same blocks as `scaled`, visited in file order. The caller has verified the size and fills each
/// buffer exactly, so a block may straddle reads but a BGRA pixel never does.
pub(super) fn read_scaled(
    w: u32,
    h: u32,
    pane: (u32, u32),
    mut read: impl FnMut(&mut [u8]) -> Result<(), Unavailable>,
) -> Result<ImageBody, Unavailable> {
    let (tw, th) = fit(w, h, pane.0, pane.1);
    let mut left = w as usize * h as usize * 4;
    let mut out = Vec::new();
    out.try_reserve_exact(tw as usize * th as usize * 4).map_err(|_| Unavailable)?;
    if (tw, th) == (w, h) {
        out.resize(left, 0);
        read(&mut out)?;
        return ImageBody::new(w, h, out, Alpha::Declared).ok_or(Unavailable);
    }

    let mut buf = vec![0; READ_CHUNK.min(left)];
    let mut data: &[u8] = &[];
    // Keep just one output row of sums. A wide input row can span many buffers.
    let mut columns = Vec::new();
    columns.try_reserve_exact(tw as usize).map_err(|_| Unavailable)?;
    for x in 0..tw {
        let (start, end) = span(x, tw, w);
        columns.push((end - start, Sum::default()));
    }
    for ty in 0..th {
        let (y0, y1) = span(ty, th, h);
        for _ in y0..y1 {
            for (width, sum) in &mut columns {
                let mut need = *width as usize * 4;
                while need > 0 {
                    if data.is_empty() {
                        let n = left.min(buf.len());
                        read(&mut buf[..n])?;
                        data = &buf[..n];
                        left -= n;
                    }
                    let take = need.min(data.len());
                    sum.add(&data[..take]);
                    data = &data[take..];
                    need -= take;
                }
            }
        }
        for (width, sum) in &mut columns {
            out.extend_from_slice(&sum.pixel(*width, y1 - y0));
            *sum = Sum::default();
        }
    }
    ImageBody::new(tw, th, out, Alpha::Declared).ok_or(Unavailable)
}

#[derive(Default)]
struct Sum([u64; 4]);

impl Sum {
    fn add(&mut self, pixels: &[u8]) {
        let [b, g, r, a] = &mut self.0;
        for p in pixels.chunks_exact(4) {
            let alpha = u64::from(p[3]);
            *b += u64::from(p[0]) * alpha;
            *g += u64::from(p[1]) * alpha;
            *r += u64::from(p[2]) * alpha;
            *a += alpha;
        }
    }

    fn pixel(&self, width: u32, height: u32) -> [u8; 4] {
        let [b, g, r, a] = self.0;
        let count = u64::from(width) * u64::from(height);
        let colour = |c: u64| (c + a / 2).checked_div(a).unwrap_or(0) as u8;
        [colour(b), colour(g), colour(r), ((a + count / 2) / count) as u8]
    }
}

/// The source pixels `[start, end)` that thumbnail pixel `i` of `n` covers along a side of `len` pixels; never
/// empty, since `n <= len`.
fn span(i: u32, n: u32, len: u32) -> (u32, u32) {
    let at = |k: u32| (u64::from(k) * u64::from(len) / u64::from(n)) as u32;
    let (start, end) = (at(i), at(i + 1));
    (start, end.max(start + 1))
}

#[test]
fn a_wide_row_is_read_in_bounded_pieces_even_for_one_output_pixel() {
    let width = 2 * READ_CHUNK as u32 + 1;
    let mut read = 0;
    let shown = read_scaled(width, 1, (1, 1), |buf| {
        assert!(buf.len() <= READ_CHUNK);
        read += buf.len();
        buf.fill(255);
        Ok(())
    }).unwrap();
    assert_eq!(read, width as usize * 4);
    assert_eq!(shown.pixels(), &[255; 4]);
}
