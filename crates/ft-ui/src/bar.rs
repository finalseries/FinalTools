//! The row at the top of the input window and of the management centre: the brand logo, a capsule that says what is open
//! (with a × that leaves it) and the text box. One drawing for both, so the centre reads as the input window grown
//! larger.

use ft_common::placement::LAUNCHER_SURFACE;
use gpui::{div, img, prelude::*, px, relative, App, Div, Entity, ImageSource, SharedString, Stateful, WindowControlArea};

use crate::glass::Glassy;
use crate::picture::Picture;
use crate::text_field::TextField;
use crate::theme::{Theme, GLYPH_FONT};

/// The row's height, in logical units, and the space left and right of what lies in it.
pub const HEIGHT: f32 = LAUNCHER_SURFACE.input_height_dip as f32;
pub const MARGIN: f32 = 16.0;
/// The brand logo's side, and the gap after it and after the chip.
pub const LOGO: f32 = 28.0;
pub(crate) const GAP: f32 = 8.0;
/// The box: its height and font.
const FIELD_HEIGHT: f32 = 32.0;
pub(crate) const FIELD_FONT: f32 = 18.0;
/// The chip: its widest box, the space inside it left and right of its label, and its label's font.
pub(crate) const CHIP_MAX: f32 = 160.0;
const CHIP_PAD: f32 = 8.0;
const CHIP_FONT: f32 = 12.0;
/// The widest hint that says what a key does. One that names an icon has half the row.
pub(crate) const HINT_MAX: f32 = 200.0;
/// The part of the hint that what tells a name from another may take.
pub(crate) const HINT_DETAIL: f32 = 0.8;
/// The × of a chip: the width of the box that takes the click, and its glyph in [`GLYPH_FONT`].
const CHIP_CLOSE: f32 = 24.0;
const CLOSE_GLYPH: &str = "\u{E711}";
const CLOSE_SIZE: f32 = 10.0;
const CLOSE_MARK: f32 = 18.0;

/// The row, empty: outside what is put in it, it moves the window (REQ-11). In the input window what is free of text in the box does
/// so too ([`TextField::moves_window`]). `more`: how much higher it is than one line of the
/// box takes; what stands beside the box stays at the first.
pub(crate) fn row(more: f32) -> Div {
    div()
        .relative()
        .w_full()
        .h(px(HEIGHT + more))
        .pb(px(more))
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .pl(px(MARGIN))
        .pr(px(MARGIN))
        .child(div().absolute().top_0().left_0().size_full().window_control_area(WindowControlArea::Drag))
}

pub(crate) fn logo(picture: &Picture, clicked: impl Fn() + 'static) -> Stateful<Div> {
    div()
        .id("ft-logo")
        .debug_selector(|| "ft-logo".into())
        .flex_none()
        .mr(px(GAP))
        .occlude()
        .cursor_pointer()
        .on_click(move |_, _, _| clicked())
        .child(img(ImageSource::Render(picture.0.clone())).size(px(LOGO)))
}

/// The × at the end of a chip.
fn close(t: &Theme, clicked: impl Fn() + 'static) -> Stateful<Div> {
    let (fill, on_fill) = (t.selected_background, t.selected_text);
    div()
        .id("ft-chip-close")
        .group("ft-chip-close")
        .debug_selector(|| "ft-chip-close".into())
        .flex_none()
        .w(px(CHIP_CLOSE))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .on_click(move |_, _, _| clicked())
        // The whole end of the capsule takes the click; what shows it is a circle inside that end.
        .child(
            div()
                .size(px(CLOSE_MARK))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .font_family(GLYPH_FONT)
                .text_size(px(CLOSE_SIZE))
                .group_hover("ft-chip-close", move |s| s.bg(fill).text_color(on_fill))
                .child(CLOSE_GLYPH),
        )
}

/// The capsule that says what is open or attached; `closed` puts the × in it. `leaves`: the next Backspace takes it away.
pub(crate) fn chip(t: &Theme, label: &str, leaves: bool, closed: Option<impl Fn() + 'static>) -> Div {
    let close = closed.map(|act| close(t, act));
    div()
        .flex_none()
        .mr(px(GAP))
        .occlude()
        .h(px(FIELD_HEIGHT - 8.0))
        .max_w(px(CHIP_MAX))
        .pl(px(CHIP_PAD))
        .when(close.is_none(), |c| c.pr(px(CHIP_PAD)))
        .flex()
        .items_center()
        .rounded_full()
        .raised(t)
        .text_size(px(CHIP_FONT))
        .text_color(t.text)
        .when(leaves, |d| d.debug_selector(|| "ft-chip-leaves".into()).bg(t.selected_background).text_color(t.selected_text))
        .whitespace_nowrap()
        .overflow_hidden()
        .child(div().min_w_0().overflow_hidden().child(SharedString::from(label.to_string())))
        .children(close)
}

/// A key and what it does with the typed text or what it opens, at the end of the row; no key for what only the pointer
/// is on. `detail` tells it from another that looks the same: it keeps its room, and the name is cut for it.
pub(crate) fn hint(t: &Theme, key: &'static str, does: &str, detail: Option<&str>, widest: f32) -> Div {
    div()
        .debug_selector(|| "ft-hint".into())
        .flex_none()
        .ml(px(GAP))
        .max_w(px(widest))
        .flex()
        .items_center()
        .gap(px(4.0))
        .text_size(px(CHIP_FONT))
        .text_color(t.secondary)
        .whitespace_nowrap()
        .overflow_hidden()
        .when(!key.is_empty(), |d| d.child(div().flex_none().text_color(t.text).child(key)))
        .child(div().min_w_0().overflow_hidden().text_ellipsis().child(SharedString::from(does.to_string())))
        .children(detail.map(|d| {
            let text = SharedString::from(d.to_string());
            div().debug_selector(|| "ft-hint-detail".into()).flex_none().max_w(relative(HINT_DETAIL)).overflow_hidden().text_ellipsis().child(text)
        }))
}

/// The capsule that leads back to where it says: all of it takes the click.
pub(crate) fn back_chip(t: &Theme, label: &str, clicked: impl Fn() + 'static) -> Stateful<Div> {
    let accent = t.selected_background;
    let hover = t.raised_hover;
    div()
        .id("ft-chip-back")
        .debug_selector(|| "ft-chip-back".into())
        .tab_index(0)
        .flex_none()
        .mr(px(GAP))
        .occlude()
        .cursor_pointer()
        .h(px(FIELD_HEIGHT - 8.0))
        .max_w(px(CHIP_MAX))
        .px(px(CHIP_PAD))
        .flex()
        .items_center()
        .gap(px(5.0))
        .rounded_full()
        .raised(t)
        .focus_visible(move |s| s.border_color(accent))
        .hover(|s| crate::glass::lit(s, t, hover))
        .text_size(px(CHIP_FONT))
        .text_color(t.text)
        .whitespace_nowrap()
        .overflow_hidden()
        .on_click(move |_, _, _| clicked())
        // ChevronLeft.
        .child(div().flex_none().font_family(GLYPH_FONT).text_size(px(8.0)).child("\u{E76B}"))
        .child(div().min_w_0().overflow_hidden().child(SharedString::from(label.to_string())))
}

/// The box, in the room the rest of the row leaves: `lines` high, with `under` below it.
pub(crate) fn field(t: &Theme, field: &Entity<TextField>, lines: usize, under: Option<Div>, cx: &mut App) -> Div {
    if field.read(cx).has_lines() {
        let line = FIELD_HEIGHT - 4.0;
        let bar = TextField::bar(field, t, cx);
        let words = div().relative().w_full().h(px(line * lines as f32)).flex_none().child(TextField::element(field, t.field(), cx)).children(bar);
        let all = div().absolute().top(px(2.0)).left_0().w_full().flex().flex_col().text_size(px(FIELD_FONT)).line_height(px(line)).child(words).children(under);
        return div().relative().flex_1().min_w_0().h(px(FIELD_HEIGHT)).occlude().child(all);
    }
    div()
        .flex_1()
        .min_w_0()
        .h(px(FIELD_HEIGHT))
        .flex()
        .items_center()
        .occlude()
        .text_size(px(FIELD_FONT))
        .line_height(px(FIELD_HEIGHT - 4.0))
        .child(TextField::element(field, t.field(), cx))
}
