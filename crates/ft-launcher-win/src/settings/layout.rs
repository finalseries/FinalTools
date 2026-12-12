//! Where the settings window and its parts go, with no window: its rectangle on a monitor, the page list beside the
//! page, and a page's blocks in two columns, or one when the page is narrow (04-preferences' 平台与资源).

use windows::Win32::Foundation::RECT;

/// The client area at open, in logical pixels (Q7).
pub const CLIENT_DIP: (i32, i32) = (720, 460);
/// The smallest client area a resize may give.
pub const MIN_CLIENT_DIP: (i32, i32) = (480, 320);
/// The room kept between the window and the edge of the work area, and around the window's parts.
pub const MARGIN_DIP: i32 = 12;
/// The page list's width.
pub const LIST_WIDTH_DIP: i32 = 140;
/// The narrowest a column of a page may be: below two of them, the page is one column.
pub const COLUMN_MIN_DIP: i32 = 240;
/// Between the two columns.
pub const COLUMN_GAP_DIP: i32 = 24;
/// Between the items of one block, and between rows of blocks.
pub const ITEM_GAP_DIP: i32 = 6;
pub const BLOCK_GAP_DIP: i32 = 18;
/// Inside the page, so a focus mark at its edge is not cut.
pub const INSET_DIP: i32 = 4;

/// Logical pixels to physical ones at `dpi`, rounded to the nearest pixel as the rest of the launcher rounds.
pub fn scale(dip: i32, dpi: u32) -> i32 {
    let v = i64::from(dip) * i64::from(dpi.max(1));
    (if v >= 0 { (v + 48) / 96 } else { (v - 48) / 96 }) as i32
}

fn width(r: RECT) -> i32 {
    r.right - r.left
}

fn height(r: RECT) -> i32 {
    r.bottom - r.top
}

/// The window rectangle for a client area of [`CLIENT_DIP`] at `dpi`, centred in `work` and at most `work` less
/// [`MARGIN_DIP`] on each side. `frame` turns a client rectangle into the window rectangle that holds it.
pub fn place(work: RECT, dpi: u32, frame: impl Fn(RECT) -> RECT) -> RECT {
    let client = RECT { left: 0, top: 0, right: scale(CLIENT_DIP.0, dpi), bottom: scale(CLIENT_DIP.1, dpi) };
    let f = frame(client);
    let m = scale(MARGIN_DIP, dpi);
    let w = width(f).min((width(work) - 2 * m).max(1));
    let h = height(f).min((height(work) - 2 * m).max(1));
    let left = work.left + (width(work) - w) / 2;
    let top = work.top + (height(work) - h) / 2;
    RECT { left, top, right: left + w, bottom: top + h }
}

/// The smallest window a resize may give: a client area of [`MIN_CLIENT_DIP`], or the work area if that is smaller.
pub fn min_track(work: RECT, dpi: u32, frame: impl Fn(RECT) -> RECT) -> (i32, i32) {
    let f = frame(RECT { left: 0, top: 0, right: scale(MIN_CLIENT_DIP.0, dpi), bottom: scale(MIN_CLIENT_DIP.1, dpi) });
    (width(f).min(width(work).max(1)), height(f).min(height(work).max(1)))
}

/// Where the page list and the page go in a client area `w` by `h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Areas {
    pub list: RECT,
    pub page: RECT,
}

pub fn areas(w: i32, h: i32, dpi: u32) -> Areas {
    let m = scale(MARGIN_DIP, dpi);
    let list_w = scale(LIST_WIDTH_DIP, dpi).min((w - 2 * m).max(0));
    let bottom = (h - m).max(m);
    let list = RECT { left: m, top: m, right: m + list_w, bottom };
    let left = list.right + m;
    let page = RECT { left, top: m, right: (w - m).max(left), bottom };
    Areas { list, page }
}

/// A page's blocks placed: whether in two columns, the content's height, and each item's rectangle, block by block
/// (the left block of each pair, then its right one) and top to bottom within a block. Physical pixels, the page's
/// top left at (0, 0) before scrolling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flow {
    pub two_columns: bool,
    pub height: i32,
    pub items: Vec<RECT>,
}

/// Lays `pairs` of blocks out in a page `page_width` wide. A block is a stack of items, each a full column wide and
/// as high as given (physical pixels). Two columns side by side when two of [`COLUMN_MIN_DIP`] fit; otherwise each
/// pair's left block, then its right one, in one column.
pub fn flow(page_width: i32, dpi: u32, pairs: &[(&[i32], &[i32])]) -> Flow {
    let inset = scale(INSET_DIP, dpi);
    let gap = scale(COLUMN_GAP_DIP, dpi);
    let item_gap = scale(ITEM_GAP_DIP, dpi);
    let block_gap = scale(BLOCK_GAP_DIP, dpi);
    let room = (page_width - 2 * inset).max(1);
    let two_columns = room >= 2 * scale(COLUMN_MIN_DIP, dpi) + gap;
    let column = if two_columns { (room - gap) / 2 } else { room };
    let mut items = Vec::new();
    let place_block = |items: &mut Vec<RECT>, block: &[i32], x: i32, top: i32| -> i32 {
        let mut y = top;
        for (i, h) in block.iter().enumerate() {
            if i > 0 {
                y += item_gap;
            }
            items.push(RECT { left: x, top: y, right: x + column, bottom: y + h });
            y += h;
        }
        y - top
    };
    let mut y = inset;
    for (n, (left, right)) in pairs.iter().enumerate() {
        if n > 0 {
            y += block_gap;
        }
        if two_columns {
            let hl = place_block(&mut items, left, inset, y);
            let hr = place_block(&mut items, right, inset + column + gap, y);
            y += hl.max(hr);
        } else {
            y += place_block(&mut items, left, inset, y);
            y += block_gap;
            y += place_block(&mut items, right, inset, y);
        }
    }
    Flow { two_columns, height: y + inset, items }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame of 8 px on each side and a 31 px title bar.
    fn frame(r: RECT) -> RECT {
        RECT { left: r.left - 8, top: r.top - 31, right: r.right + 8, bottom: r.bottom + 8 }
    }

    #[test]
    fn scale_rounds_as_the_launcher_does() {
        assert_eq!(scale(720, 96), 720);
        assert_eq!(scale(720, 144), 1080);
        assert_eq!(scale(15, 144), 23, "22.5 rounds up");
        assert_eq!(scale(1, 120), 1);
        assert_eq!(scale(0, 144), 0);
        for dip in [1, 15, 26, 140, 460] {
            assert_eq!(scale(dip, 144), ft_launcher_core::placement::Dpi(144).px(dip as u32), "{dip}");
        }
    }

    #[test]
    fn place_centres_the_default_size() {
        let work = RECT { left: 0, top: 0, right: 2560, bottom: 1392 };
        let r = place(work, 144, frame);
        assert_eq!((r.right - r.left, r.bottom - r.top), (1080 + 16, 690 + 39));
        assert_eq!(r.left, (2560 - 1096) / 2);
        assert_eq!(r.top, (1392 - 729) / 2);
        let second = RECT { left: 2560, top: -200, right: 4480, bottom: 880 };
        let r = place(second, 96, frame);
        assert!(r.left >= second.left && r.right <= second.right && r.top >= second.top && r.bottom <= second.bottom, "{r:?}");
    }

    #[test]
    fn place_clips_to_a_small_work_area() {
        let work = RECT { left: 100, top: 50, right: 700, bottom: 450 };
        let r = place(work, 96, frame);
        assert_eq!(r, RECT { left: 112, top: 62, right: 688, bottom: 438 }, "the work area less 12 px on each side");
        let (w, h) = min_track(work, 96, frame);
        assert_eq!((w, h), (480 + 16, 320 + 39));
        let tiny = RECT { left: 0, top: 0, right: 300, bottom: 200 };
        assert_eq!(min_track(tiny, 96, frame), (300, 200), "never more than the work area");
    }

    #[test]
    fn the_page_sits_beside_the_list() {
        let a = areas(1080, 690, 144);
        assert_eq!(a.list, RECT { left: 18, top: 18, right: 18 + 210, bottom: 672 });
        assert_eq!(a.page, RECT { left: 246, top: 18, right: 1062, bottom: 672 });
        let narrow = areas(100, 50, 96);
        assert!(narrow.page.left <= narrow.page.right && narrow.list.top <= narrow.list.bottom, "{narrow:?}");
    }

    #[test]
    fn two_columns_when_wide_one_below() {
        let pairs: &[(&[i32], &[i32])] = &[(&[20, 100], &[20, 150]), (&[30], &[30])];
        let wide = flow(816, 144, pairs);
        assert!(wide.two_columns);
        assert_eq!(wide.items.len(), 6);
        assert_eq!(wide.items[0].top, wide.items[2].top, "the pair side by side");
        assert!(wide.items[2].left > wide.items[0].right);
        assert!(wide.items.iter().all(|r| r.right <= 816), "{wide:?}");
        let narrow = flow(400, 96, pairs);
        assert!(!narrow.two_columns, "two columns of 240 and the gap need 504 + the insets");
        assert!(narrow.items.windows(2).all(|w| w[1].top > w[0].top), "one column, top to bottom: {narrow:?}");
        assert!(narrow.height > wide.height);
        let edge = 2 * 240 + 24 + 2 * 4;
        assert!(flow(edge, 96, pairs).two_columns && !flow(edge - 1, 96, pairs).two_columns);
    }
}
