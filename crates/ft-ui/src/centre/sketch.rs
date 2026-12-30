//! The input window in small, for a setting that changes how it looks: what each option comes to is seen before it is
//! chosen. It is drawn with shapes alone, for a text at that size could not be read.

use ft_prefs_core::palette::Shade;

use super::*;
use crate::input_window::PinLook;

const WIDE: f32 = 128.0;
const HIGH: f32 = 84.0;
const ROUND: f32 = 9.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sketch {
    /// In a light or a dark theme; with none, half in each.
    Shade(Option<Shade>),
    /// With the pinned area in this look.
    Pins(PinLook),
}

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
        }
    }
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
        PinLook::Plain => div().flex().flex_col().gap(px(6.0)).children((0..2).map(|i| div().flex().flex_row().gap(px(8.0)).child(row(28.0 + 6.0 * i as f32)).child(row(34.0 - 8.0 * i as f32)))),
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
