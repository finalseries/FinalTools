//! The input window in small, for a setting that changes how it looks: what each option comes to is seen before it is
//! chosen. It is drawn with shapes alone, for a text at that size could not be read.

use ft_prefs_core::palette::Shade;

use super::*;
use crate::input_window::{preview, PinLook};

const WIDE: f32 = 118.0;
const HIGH: f32 = 84.0;
const ROUND: f32 = 9.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sketch {
    /// In a light or a dark theme; with none, half in each.
    Shade(Option<Shade>),
    /// With the pinned area in this look.
    Pins(PinLook),
    /// So many units wide, beside the widest there is.
    Wide(u32),
}

/// How much smaller than it is the window is drawn for its width: the widest takes a stage's whole width.
const SMALLER: f32 = setting::STAGE_WIDE / preview::WIDEST_WINDOW;
/// Its height there, the input row's, the bar's under it, a line's, and the space around what is shown of a file.
const WIDE_HIGH: f32 = 226.0;
const WIDE_INPUT: f32 = 34.0;
const WIDE_FOOT: f32 = 20.0;
const WIDE_LINE: f32 = 26.0;
const WIDE_PAD: f32 = 8.0;
/// How long the names in it are. The narrowest has not the room for all of them.
const NAMES: [f32; 5] = [104.0, 84.0, 150.0, 68.0, 126.0];
/// How wide the picture in it is for its height: it is as wide as there is room for, so that it grows with the window.
const PICTURE: f32 = 2.15;

/// The colours of one theme: the window's ground, what stands for a text, and what lies on the ground.
#[derive(Clone, Copy)]
struct Paint {
    ground: Hsla,
    text: Hsla,
    raised: Hsla,
    accent: Hsla,
}

impl Paint {
    fn of(shade: Shade, look: &Look) -> Paint {
        let (ground, text) = match shade {
            Shade::Light => (gpui::rgb(0xfbfbfd), gpui::black()),
            Shade::Dark => (gpui::rgb(0x25282f), gpui::white()),
        };
        // The accent is made for the theme in use; in the other it is as far from the ground as it would be there.
        let accent = match shade {
            Shade::Dark if !look.t.dark => Hsla { l: look.accent.l.max(0.62), ..look.accent },
            Shade::Light if look.t.dark => Hsla { l: look.accent.l.min(0.42), ..look.accent },
            _ => look.accent,
        };
        Paint { ground: ground.into(), text: text.opacity(0.26), raised: text.opacity(0.09), accent }
    }

    /// In the system's own colours, where those are asked for.
    fn system(look: &Look) -> Paint {
        let t = look.t;
        Paint { ground: t.background.into(), text: t.text.into(), raised: gpui::transparent_black(), accent: look.accent }
    }
}

impl Sketch {
    pub(super) fn drawn(self, look: &Look) -> AnyElement {
        let t = look.t;
        let now = if t.dark { Shade::Dark } else { Shade::Light };
        let paint = |shade| if t.high_contrast { Paint::system(look) } else { Paint::of(shade, look) };
        let frame = || div().relative().flex_none().w(px(WIDE)).h(px(HIGH)).rounded(px(ROUND)).overflow_hidden().border_1().border_color(t.edge);
        // What is cut off is cut off square: the ground has the frame's corners itself.
        let round = px(ROUND - 1.0);
        match self {
            Sketch::Shade(Some(shade)) => frame().child(window(paint(shade), PinLook::Tray).rounded(round)).into_any_element(),
            Sketch::Shade(None) => frame()
                .child(window(paint(Shade::Light), PinLook::Tray).rounded(round))
                // The right half of the same window, dark.
                .child(div().absolute().top_0().right_0().w(relative(0.5)).h_full().overflow_hidden().child(div().absolute().top_0().right_0().w(px(WIDE - 2.0)).h_full().child(window(paint(Shade::Dark), PinLook::Tray).rounded_r(round))))
                .into_any_element(),
            Sketch::Pins(pins) => frame().child(window(paint(now), pins).rounded(round)).into_any_element(),
            Sketch::Wide(wide) => as_wide(wide as f32, look).into_any_element(),
        }
    }
}

/// The window `wide` units wide with a file shown in it, each part as wide as it is for that, over the outline of the widest.
pub(super) fn as_wide(wide: f32, look: &Look) -> Div {
    let t = look.t;
    let p = if t.high_contrast { Paint::system(look) } else { Paint::of(if t.dark { Shade::Dark } else { Shade::Light }, look) };
    let bar = |wide: f32, colour: Hsla| div().w(px(wide)).h(px(5.0)).rounded_full().bg(colour);
    let lines = preview::lines(wide, false);
    let line = |(i, name): (usize, f32)| {
        let marked = i == 1;
        let ink = if marked { p.ground } else { p.text };
        div()
            .w_full()
            .h(px(WIDE_LINE))
            .px(px(7.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(7.0))
            .rounded(px(6.0))
            .when(marked, |d| d.bg(p.accent))
            .child(div().flex_none().size(px(10.0)).rounded(px(3.0)).bg(ink))
            // As a name does, it ends where the line does.
            .child(bar(name, ink).min_w_0().flex_shrink(1.0))
    };
    let high = ((wide - lines) * SMALLER - 2.0 * WIDE_PAD) / PICTURE;
    let picture = div()
        .debug_selector(|| "ft-sketch-picture".into())
        .relative()
        .w_full()
        .h(px(high))
        .overflow_hidden()
        .rounded(px(6.0))
        .bg(p.accent.opacity(0.28))
        .when(t.high_contrast, |d| d.border_1().border_color(p.text))
        .child(div().absolute().top(relative(0.18)).right(relative(0.16)).size(px(22.0)).rounded_full().bg(p.ground))
        .child(div().absolute().bottom_0().left_0().w(relative(0.62)).h(relative(0.42)).rounded_tr(px(60.0)).bg(p.accent.opacity(0.55)))
        .child(div().absolute().bottom_0().right_0().w(relative(0.56)).h(relative(0.28)).rounded_tl(px(60.0)).bg(p.accent.opacity(0.85)));
    let key = |wide: f32| bar(wide, p.text).flex_none();
    let window = div()
        .debug_selector(|| "ft-sketch-window".into())
        .relative()
        .w(relative(wide / preview::WIDEST_WINDOW))
        .h_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        .rounded(px(10.0))
        .bg(p.ground)
        .border_1()
        .border_color(t.edge)
        .when(!t.high_contrast, |d| d.shadow(vec![BoxShadow::new(px(0.0), px(6.0), gpui::black().opacity(0.12)).blur_radius(px(18.0))]))
        .child(div().flex_none().h(px(WIDE_INPUT)).px(px(12.0)).flex().flex_row().items_center().gap(px(9.0)).child(div().flex_none().size(px(14.0)).rounded_full().bg(p.accent)).child(key(72.0)))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .border_t_1()
                .border_color(p.raised)
                .flex()
                .flex_row()
                .child(div().flex_none().w(relative(lines / wide)).p(px(5.0)).flex().flex_col().children(NAMES.into_iter().enumerate().map(line)))
                .child(div().flex_1().min_w_0().p(px(WIDE_PAD)).border_l_1().border_color(p.raised).flex().items_center().child(picture)),
        )
        .child(div().flex_none().h(px(WIDE_FOOT)).px(px(12.0)).flex().flex_row().items_center().justify_between().bg(p.raised).child(key(16.0)).child(key(48.0)));
    let widest = div().absolute().inset_0().rounded(px(10.0)).border_1().border_dashed().border_color(t.secondary);
    div().relative().w_full().h(px(WIDE_HIGH)).flex().justify_center().child(widest).child(window)
}

/// The input row, the pinned icons and what was used last.
fn window(p: Paint, pins: PinLook) -> Div {
    let bar = |wide: f32, colour: Hsla| div().flex_none().w(px(wide)).h(px(4.0)).rounded_full().bg(colour);
    let icon = |marked: bool| {
        let side = if marked && pins == PinLook::Focus { 17.0 } else { 12.0 };
        div().flex_none().size(px(side)).rounded(px(3.5)).bg(if marked { p.accent } else { p.text })
    };
    let icons = div().flex().flex_row().items_center().gap(px(6.0)).children((0..5).map(|i| icon(i == 0)));
    let pinned = match pins {
        PinLook::Tray => div().w_full().px(px(6.0)).py(px(5.0)).rounded(px(6.0)).bg(p.raised).child(icons),
        PinLook::Plain => div().w_full().px(px(2.0)).py(px(4.0)).child(icons),
        PinLook::Focus => div().w_full().px(px(2.0)).flex().flex_col().gap(px(3.0)).child(icons).child(bar(17.0, p.accent)),
    };
    let row = |wide: f32| div().flex_1().flex().flex_row().items_center().gap(px(5.0)).child(div().flex_none().size(px(7.0)).rounded(px(2.0)).bg(p.text)).child(bar(wide, p.text));
    let recent = match pins {
        // Two columns.
        PinLook::Plain => div().flex().flex_col().gap(px(6.0)).children((0..2).map(|i| div().flex().flex_row().gap(px(8.0)).child(row(28.0 + 6.0 * i as f32)).child(row(31.0 - 8.0 * i as f32)))),
        _ => div().flex().flex_col().gap(px(6.0)).child(row(58.0)).child(row(42.0)),
    };
    div()
        .size_full()
        .bg(p.ground)
        .px(px(9.0))
        .py(px(9.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(div().flex().flex_row().items_center().gap(px(6.0)).child(div().flex_none().size(px(8.0)).rounded_full().bg(p.accent)).child(bar(46.0, p.text)))
        .child(pinned)
        .child(div().px(px(2.0)).child(recent))
}
