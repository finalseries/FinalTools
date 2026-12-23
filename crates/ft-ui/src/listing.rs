//! What the windows' lists share: the bar that says where a list is, how far the wheel moves the two whose place is the
//! host's to decide (the input window's results and the history), and when a row under the pointer lights up.

use std::cell::Cell;

use gpui::{
    canvas, div, fill, point, prelude::*, px, size, Bounds, Div, Hsla, ListState, Pixels, Point,
    ScrollDelta, ScrollHandle,
};

use crate::glass;
use crate::theme::Theme;

/// The bar: its width, how far it stands off the window's edge (inside the gap beside a marked row, so that it never
/// lies on one), and the least it shrinks to.
const BAR_WIDTH: f32 = 3.0;
const BAR_RIGHT: f32 = 1.5;
const BAR_LEAST: f32 = 24.0;
/// How far the bar of a part that scrolls by itself stays off the part's top and bottom, clear of a card's corners.
const BAR_INSET: f32 = 6.0;
/// The name a row and its light find each other by.
const ROW: &str = "ft-row";

/// Which rows of a list are on the screen: `shown` of `total`, from row `top` on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extent {
    pub top: usize,
    pub shown: usize,
    pub total: usize,
}

impl Extent {
    /// There are rows that are not on the screen.
    pub(crate) fn scrolls(self) -> bool {
        self.shown > 0 && self.total > self.shown
    }

    fn bar(self, track: f32) -> (f32, f32) {
        bar_on(
            track,
            self.shown as f32 / self.total as f32,
            self.top as f32 / (self.total - self.shown) as f32,
        )
    }
}

/// Where the bar starts and how long it is on a track of this length: `share` is the part of the whole that shows,
/// `past` how much of the way to the end is behind.
fn bar_on(track: f32, share: f32, past: f32) -> (f32, f32) {
    let long = (track * share).max(BAR_LEAST).min(track);
    ((track - long) * past.clamp(0.0, 1.0), long)
}

/// The bar tells more than it is looked at: fainter than any text, but for a high contrast theme, which has no
/// in-between.
fn bar_colour(t: &Theme) -> Hsla {
    let own = Hsla::from(t.secondary);
    if t.high_contrast {
        own
    } else {
        own.opacity(0.5)
    }
}

/// The bar beside a list whose first row starts at `from` and whose rows on the screen are `track` high together;
/// `None` when every row shows. It says where the list is and takes no press.
pub(crate) fn bar(extent: Extent, from: f32, track: f32, t: &Theme) -> Option<Div> {
    extent.scrolls().then(|| {
        let (at, long) = extent.bar(track);
        div()
            .debug_selector(|| "ft-bar".into())
            .absolute()
            .top(px(from + at))
            .right(px(BAR_RIGHT))
            .w(px(BAR_WIDTH))
            .h(px(long))
            .rounded_full()
            .bg(bar_colour(t))
    })
}

/// A part of a window that GPUI scrolls: where it is drawn, how far it is scrolled down, and how far it can be.
pub(crate) type Place = (Bounds<Pixels>, Pixels, Pixels);

/// The box of the bar of such a part; `None` when all of it shows.
fn bar_in((view, down, most): Place) -> Option<Bounds<Pixels>> {
    let (tall, track) = (
        f32::from(view.size.height),
        f32::from(view.size.height) - 2.0 * BAR_INSET,
    );
    // Half a unit is the rounding of a layout, not something to scroll to.
    if f32::from(most) < 0.5 || track < BAR_LEAST {
        return None;
    }
    let (at, long) = bar_on(
        track,
        tall / (tall + f32::from(most)),
        f32::from(down) / f32::from(most),
    );
    let corner = point(
        view.right() - px(BAR_RIGHT + BAR_WIDTH),
        view.top() + px(BAR_INSET + at),
    );
    Some(Bounds::new(corner, size(px(BAR_WIDTH), px(long))))
}

/// Draws the bar of what `place` reads when the frame is painted, when the part was laid out and is where it is drawn.
/// To be added after the part, beside it or around it: it takes no room and no press.
pub(crate) fn bar_of(place: impl Fn() -> Place + 'static, t: &Theme) -> impl IntoElement {
    let colour = bar_colour(t);
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            if let Some(bar) = bar_in(place()) {
                window.paint_quad(fill(bar, colour).corner_radii(px(BAR_WIDTH / 2.0)));
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The bar of a part scrolled by `handle`.
pub(crate) fn bar_of_scroll(handle: ScrollHandle, t: &Theme) -> impl IntoElement {
    bar_of(
        move || (handle.bounds(), -handle.offset().y, handle.max_offset().y),
        t,
    )
}

/// The bar of a list of lines of different heights.
pub(crate) fn bar_of_lines(state: ListState, t: &Theme) -> impl IntoElement {
    bar_of(
        move || {
            (
                state.viewport_bounds(),
                -state.scroll_px_offset_for_scrollbar().y,
                state.max_offset_for_scrollbar().y,
            )
        },
        t,
    )
}

/// Turns what the wheel tells into whole rows: a touch pad tells parts of a row, which add up here.
#[derive(Default)]
pub(crate) struct Wheel(Cell<f32>);

impl Wheel {
    /// The window comes up: a part of a row turned in an earlier showing does not count in this one.
    pub(crate) fn comes_up(&self) {
        self.0.set(0.0);
    }

    /// The rows to move by, down when above 0, for rows `row` high: a screen of `page` rows at the most, which is also
    /// what a wheel set to turn whole screens comes to.
    pub(crate) fn rows(&self, delta: ScrollDelta, row: f32, page: usize) -> i32 {
        let by = match delta {
            ScrollDelta::Lines(d) => -d.y,
            ScrollDelta::Pixels(d) => -f32::from(d.y) / row,
        };
        if by == 0.0 || !by.is_finite() {
            return 0;
        }
        let kept = self.0.get();
        // What was left over from going the other way is dropped: the list turns at once.
        let kept = if kept * by < 0.0 { 0.0 } else { kept };
        let page = page.max(1) as f32;
        let sum = (kept + by).clamp(-page, page);
        self.0.set(sum.fract());
        sum.trunc() as i32
    }
}

/// Whether the pointer was moved since the window came up, and since the person last used the keyboard. A row under a
/// pointer at rest must not light up beside the highlighted one that Enter takes: the person did not point at it, the
/// window came up there or its rows changed under it. GPUI holds hovers back after a key press of its own, but not
/// after what an input method commits, nor once the system tells the same place again.
#[derive(Default)]
pub(crate) struct Pointer {
    last: Cell<Option<Point<Pixels>>>,
    moved: Cell<bool>,
}

impl Pointer {
    /// The window comes up: wherever the pointer is, it was not put there for this showing.
    pub(crate) fn comes_up(&self) {
        self.last.set(None);
        self.moved.set(false);
    }

    /// The person typed or pressed a key: the pointer counts as at rest where it is. True when a row could be lit.
    pub(crate) fn rest(&self) -> bool {
        self.moved.replace(false)
    }

    /// The system tells the pointer is at `p`, which it also does for a pointer that did not move. True when this is
    /// the first move since the rest.
    pub(crate) fn at(&self, p: Point<Pixels>) -> bool {
        let last = self.last.replace(Some(p));
        last.is_some_and(|l| l != p) && !self.moved.replace(true)
    }

    pub(crate) fn moved(&self) -> bool {
        self.moved.get()
    }
}

/// A row that lights up under the pointer, drawn behind the row's own content where the mark of the selected row
/// would be. It is to be called before the row's content is added.
pub(crate) fn lights_up(row: Div, t: &Theme) -> Div {
    let t = *t;
    row.group(ROW)
        .child(glass::row_box().group_hover(ROW, move |s| glass::lit(s, &t, t.hover)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::point;

    fn lines(y: f32) -> ScrollDelta {
        ScrollDelta::Lines(point(0.0, y))
    }

    #[test]
    fn the_wheel_adds_parts_of_a_row_up() {
        let w = Wheel::default();
        assert_eq!(w.rows(lines(-3.0), 44.0, 9), 3);
        assert_eq!(w.rows(lines(3.0), 44.0, 9), -3);
        assert_eq!(
            [
                w.rows(lines(-0.4), 44.0, 9),
                w.rows(lines(-0.4), 44.0, 9),
                w.rows(lines(-0.4), 44.0, 9)
            ],
            [0, 0, 1]
        );
        // The other way at once: the 0.2 left over does not count against it.
        assert_eq!(w.rows(lines(1.0), 44.0, 9), -1);
        assert_eq!(
            w.rows(ScrollDelta::Pixels(point(px(0.0), px(-88.0))), 44.0, 9),
            2
        );
        // Sideways moves nothing.
        assert_eq!(w.rows(ScrollDelta::Lines(point(5.0, 0.0)), 44.0, 9), 0);
    }

    #[test]
    fn a_wheel_set_to_whole_screens_moves_one() {
        let w = Wheel::default();
        assert_eq!(w.rows(lines(-(u32::MAX as f32)), 44.0, 9), 9);
        assert_eq!(w.rows(lines(u32::MAX as f32), 44.0, 9), -9);
        assert_eq!(w.rows(lines(f32::NAN), 44.0, 9), 0);
    }

    #[test]
    fn the_bar_runs_from_the_start_of_the_track_to_its_end() {
        let e = |top| Extent {
            top,
            shown: 9,
            total: 18,
        };
        assert_eq!(e(0).bar(400.0), (0.0, 200.0));
        assert_eq!(e(9).bar(400.0), (200.0, 200.0));
        let (at, long) = Extent {
            top: 1991,
            shown: 9,
            total: 2000,
        }
        .bar(396.0);
        assert_eq!((at, long), (372.0, 24.0));
        assert!(!Extent {
            top: 0,
            shown: 9,
            total: 9
        }
        .scrolls());
        assert!(!Extent::default().scrolls());
    }

    #[test]
    fn a_part_that_scrolls_has_its_bar_inside_its_right_edge() {
        let view = Bounds::new(point(px(100.0), px(50.0)), size(px(300.0), px(212.0)));
        let bar = |down: f32| bar_in((view, px(down), px(212.0)));
        let top = bar(0.0).expect("a bar");
        assert_eq!(
            (top.origin.y, top.size.height),
            (px(56.0), px(100.0)),
            "half shows"
        );
        assert!(top.right() < view.right() && top.left() > view.left());
        assert_eq!(bar(212.0).expect("a bar").bottom(), px(256.0), "at the end");
        assert_eq!(bar(999.0), bar(212.0), "never past it");
        assert_eq!(bar_in((view, px(0.0), px(0.2))), None, "all of it shows");
        assert_eq!(
            bar_in((Bounds::default(), px(0.0), px(50.0))),
            None,
            "not drawn yet"
        );
    }

    #[test]
    fn a_pointer_at_rest_has_not_moved() {
        let (p, q) = (point(px(10.0), px(10.0)), point(px(11.0), px(10.0)));
        let pointer = Pointer::default();
        assert!(!pointer.at(p) && !pointer.at(p) && !pointer.moved());
        assert!(pointer.at(q) && pointer.moved());
        assert!(!pointer.at(p), "told once");
        pointer.comes_up();
        assert!(
            !pointer.at(q) && !pointer.moved(),
            "the next showing starts over"
        );
    }

    #[test]
    fn a_key_puts_the_pointer_at_rest_until_it_moves_again() {
        let (p, q) = (point(px(10.0), px(10.0)), point(px(11.0), px(10.0)));
        let pointer = Pointer::default();
        assert!(!pointer.rest(), "nothing was lit");
        pointer.at(p);
        assert!(pointer.at(q));
        assert!(pointer.rest() && !pointer.moved());
        assert!(
            !pointer.at(q) && !pointer.moved(),
            "the same place told again is no move"
        );
        assert!(pointer.at(p) && pointer.moved());
    }

    #[test]
    fn a_part_of_a_row_does_not_outlive_the_showing() {
        let w = Wheel::default();
        assert_eq!(w.rows(lines(-0.75), 44.0, 9), 0);
        w.comes_up();
        assert_eq!(w.rows(lines(-0.25), 44.0, 9), 0);
        assert_eq!(w.rows(lines(-0.75), 44.0, 9), 1);
    }
}
