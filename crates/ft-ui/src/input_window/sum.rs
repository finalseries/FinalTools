//! What a sum comes to, in a card of its own over three result lines (03's REQ-345): the sum on the left, the result on the right,
//! each on a tile of its own that says which it is, and `=` or `≈` over the gap between them. Where the two do not fit, their texts
//! get smaller, and then the sum is cut short. In a window narrower than the usual one the result goes on over further rows before
//! it would lose anything.

use ft_common::tr;
use gpui::{div, prelude::*, px, AnyElement, Div, FontWeight, Hsla, SharedString};

use super::LINE_HEIGHT;
use crate::glass::Glassy;
use crate::theme::Theme;

const HEIGHT: f32 = 3.0 * LINE_HEIGHT;
/// How far the tiles stand off the lines above and below them, off the sides of the window, and off each other.
const OFF: f32 = 6.0;
const SIDE: f32 = 8.0;
const GAP: f32 = 8.0;
const RADIUS: f32 = 16.0;
/// The room at both sides of a tile's text.
const PAD: f32 = 18.0;
/// The round shape `=` stands in, and its size.
const SIGN: (f32, f32) = (28.0, 15.0);
/// What a tile is, in its corner: its size, the height of its row, and how far it is from the left and from the bottom.
const LABEL: (f32, f32, f32, f32) = (12.0, 16.0, 16.0, 10.0);
/// The sizes of the result and of the sum, from the one they have where there is room to the smallest.
const RESULT: (f32, f32) = (32.0, 13.0);
const SUM: (f32, f32) = (20.0, 13.0);
/// The result gets no smaller than this before it takes room from the sum, which keeps the first of `LEAST`, or the second where
/// the result is not whole beside that.
const TAKES_FROM: f32 = 20.0;
const LEAST: [f32; 2] = [140.0, 48.0];
/// How much higher a row of text is than its size.
const LEADING: f32 = 10.0;
/// The same for a result on more than one row.
const TIGHT: f32 = 3.0;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SumCard {
    pub selected: bool,
    /// As it was typed, without an `=` of its own.
    pub sum: String,
    pub result: String,
    pub rounded: bool,
}

/// One of the two texts of the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Sum,
    Result,
}

/// The size of the text and the room it has, for the sum and for the result.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Laid {
    sum: (f32, f32),
    result: (f32, f32),
    /// The result goes on over more than one row.
    rows: bool,
}

/// The part of the width that is no text's.
const AROUND: f32 = 2.0 * SIDE + GAP + 4.0 * PAD;

/// `wide` says how wide a text is at a size.
fn lay(width: f32, wide: impl Fn(Part, f32) -> f32) -> Laid {
    let inner = (width - AROUND).max(0.0);
    let half = inner / 2.0;
    let largest = |part: Part, (from, to): (f32, f32), room: f32| {
        let steps = (from - to) as u32;
        (0..=steps).map(|k| from - k as f32).find(|size| wide(part, *size) <= room)
    };
    let beside = |(least, from): (f32, f32)| {
        let most = (inner - least).max(half);
        largest(Part::Result, (from, RESULT.1), most).map(|size| (size, wide(Part::Result, size).max(half)))
    };
    let one_row = largest(Part::Result, (RESULT.0, TAKES_FROM), half).map(|size| (size, half)).or_else(|| [(LEAST[0], TAKES_FROM), (LEAST[1], RESULT.1)].into_iter().find_map(beside));
    let result = one_row.unwrap_or((RESULT.1, (inner - LEAST[1]).max(half)));
    let room = inner - result.1;
    Laid { sum: (largest(Part::Sum, SUM, room).unwrap_or(SUM.1), room), result, rows: one_row.is_none() }
}

fn text(says: &str, (size, room): (f32, f32), name: &'static str) -> Div {
    div()
        .debug_selector(move || name.into())
        .w(px(room))
        .flex_none()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_center()
        .text_size(px(size))
        .line_height(px(size + LEADING))
        .child(SharedString::from(says.to_string()))
}

/// A tile with this text in its middle and what it is in its corner.
fn tile(says: Div, room: f32, label: (&'static str, &'static str), colour: Hsla) -> Div {
    let (size, high, left, bottom) = LABEL;
    let name = div()
        .debug_selector(move || label.1.into())
        .absolute()
        .left(px(left))
        .right(px(left))
        .bottom(px(bottom))
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap()
        .text_size(px(size))
        .line_height(px(high))
        .text_color(colour)
        .child(label.0);
    div().relative().w(px(room + 2.0 * PAD)).h_full().flex_none().rounded(px(RADIUS)).flex().items_center().justify_center().child(says).child(name)
}

/// The card in a window `width` wide, for the first of its lines in sight, which `above` more of them are over. `lights` as for the
/// other lines.
pub(super) fn draw(card: &SumCard, above: usize, width: f32, t: &Theme, lights: bool, wide: impl Fn(Part, f32) -> f32) -> AnyElement {
    let laid = lay(width, wide);
    // The system's colours have no thin layers: there the tiles have borders, and the selected result the selection's colours.
    let picked = t.high_contrast && card.selected;
    let dress = |d: Div, deep: bool| {
        d.when(t.high_contrast, |d| d.border_1().border_color(t.edge))
            .when(!t.high_contrast, |d| d.bg(if deep { t.raised_hover } else { t.raised }))
            .when(lights && !t.high_contrast, |d| d.group_hover("ft-sum", |s| s.bg(t.raised_hover)))
    };
    let result = text(&card.result, laid.result, "ft-sum-result")
        .font_weight(FontWeight::SEMIBOLD)
        .when(laid.rows, |d| d.whitespace_normal().line_height(px(laid.result.0 + TIGHT)));
    let own = if picked { t.selected_text } else { t.text };
    let shape = div()
        .debug_selector(|| "ft-sum".into())
        .group("ft-sum")
        .absolute()
        .left(px(SIDE))
        .right(px(SIDE))
        .top(px(OFF - above as f32 * LINE_HEIGHT))
        .h(px(HEIGHT - 2.0 * OFF))
        .flex()
        .gap(px(GAP))
        .child(dress(tile(text(&card.sum, laid.sum, "ft-sum-text").text_ellipsis(), laid.sum.1, (tr!("算式", "Expression"), "ft-sum-left"), t.secondary.into()), false).text_color(t.text))
        .child(
            dress(tile(result, laid.result.1, (tr!("答案", "Result"), "ft-sum-right"), if picked { t.selected_text } else { t.secondary }.into()), card.selected)
                .when(picked, |d| d.accented(t))
                .text_color(own),
        )
        .child(
            div()
                .debug_selector(|| "ft-sum-sign".into())
                .absolute()
                .left(px(laid.sum.1 + 2.0 * PAD + (GAP - SIGN.0) / 2.0))
                .top(px((HEIGHT - 2.0 * OFF - SIGN.0) / 2.0))
                .size(px(SIGN.0))
                .rounded_full()
                .bg(t.background)
                .border_1()
                .border_color(t.line)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(SIGN.1))
                .line_height(px(SIGN.1))
                .text_color(t.secondary)
                .child(if card.rounded { "≈" } else { "=" }),
        );
    // The first line holds the whole card, which goes on over the lines under it; what is scrolled away is cut off.
    let seen = div()
        .debug_selector(|| "ft-sum-seen".into())
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(px(HEIGHT - above as f32 * LINE_HEIGHT))
        .overflow_hidden()
        .child(shape);
    div().relative().w_full().h(px(LINE_HEIGHT)).flex_none().child(seen).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: f32 = 640.0;

    /// As wide as the digits of the font are, or a little wider.
    fn laid(width: f32, sum: usize, result: usize) -> Laid {
        lay(width, |part, size| size * 0.6 * if part == Part::Sum { sum } else { result } as f32)
    }

    fn whole(l: Laid, width: f32) {
        assert_eq!(l.sum.1 + l.result.1 + AROUND, width);
    }

    #[test]
    fn short_ones_have_half_of_it_each_at_the_largest_size() {
        let l = laid(WIDTH, 8, 6);
        assert_eq!((l.sum.0, l.result.0, l.sum.1), (SUM.0, RESULT.0, l.result.1));
        whole(l, WIDTH);
    }

    /// The longest result there is (REQ-344) has 40 digits, 13 commas and a sign: it is whole, and the sum keeps its room.
    #[test]
    fn the_longest_result_is_whole_beside_a_sum_of_any_length() {
        for sum in [6, 256] {
            let l = laid(WIDTH, sum, 54);
            assert!(l.result.0 * 0.6 * 54.0 <= l.result.1 && (l.sum.1 >= LEAST[0] || l.result.0 == RESULT.1) && l.sum.1 > 120.0 && !l.rows, "{l:?}");
            whole(l, WIDTH);
        }
        for result in 1..=54 {
            let l = laid(WIDTH, 20, result);
            assert!(l.result.0 >= RESULT.1 && l.result.1 >= l.sum.1, "{l:?}");
            whole(l, WIDTH);
        }
    }

    #[test]
    fn a_long_sum_gets_smaller_and_takes_nothing_from_the_result() {
        let l = laid(WIDTH, 256, 6);
        assert_eq!((l.sum.0, l.result), (SUM.1, laid(WIDTH, 8, 6).result));
        assert!(laid(WIDTH, 30, 6).sum.0 < SUM.0 && laid(WIDTH, 30, 6).sum.0 > SUM.1);
    }

    /// The result is whole on one row, or on as many as the card is high enough for.
    #[test]
    fn a_narrow_window_has_the_whole_result() {
        for width in 320..=640 {
            for result in 1..=54 {
                let l = laid(width as f32, 256, result);
                let (needs, height) = (l.result.0 * 0.6 * result as f32, l.result.0 + TIGHT);
                // A row may end a digit early.
                let rows = (needs / (l.result.1 - l.result.0)).ceil();
                assert!(if l.rows { rows * height <= HEIGHT - 2.0 * (OFF + LABEL.1 + LABEL.3) } else { needs <= l.result.1 }, "{width}, {result}: {l:?}");
                assert!(l.sum.1 >= LEAST[1], "{width}, {result}: {l:?}");
                whole(l, width as f32);
            }
        }
        for width in [0.0, 60.0, 200.0] {
            let l = laid(width, 256, 54);
            assert!(l.sum.1 >= 0.0 && l.result.1 >= 0.0, "{width}: {l:?}");
        }
    }
}
