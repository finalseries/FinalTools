//! The glass every window is drawn in (docs/09-glass): the see-through ground with its light, the bright edge, and
//! the shapes that lie on it. The windows compose these and choose no colour of their own.
//!
//! Two rules keep a text readable over anything (REQ-413; the arithmetic is `ft_prefs_core::glass`):
//!
//! - Under a text lie the ground, then at most one [`Glassy::raised`], then at most one hover, in that order.
//! - Light and shade that are not in that sum (the gradients of [`ground`] and [`Glassy::accented`]) go only the way
//!   that helps the text: lighter under dark text, darker under light text. A drop shadow goes under opaque shapes only, since it would show
//!   through a see-through one.

use std::cell::Cell;

use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, BoxShadow, Div, Hsla, Styled, Window,
    WindowBackgroundAppearance,
};

use crate::theme::Theme;

/// The corners of a window: what the system rounds a borderless window's own to.
const WINDOW_RADIUS: f32 = 8.0;
/// The corners of a card or a list, and of a row marked inside one or on the window's ground.
pub(crate) const CARD_RADIUS: f32 = 12.0;
pub(crate) const ROW_RADIUS: f32 = 9.0;
/// How far a marked row stands off the edges of the line it marks.
pub(crate) const ROW_INSET: f32 = 6.0;
pub(crate) const ROW_GAP: f32 = 1.0;

/// Whether the native window lets what is behind it through, kept in step with the theme.
#[derive(Default)]
pub(crate) struct Backdrop(Cell<Option<bool>>);

/// The corners of a borderless window's edge, by whether the system rounds the window's own.
pub(crate) fn window_radius(rounded: bool) -> f32 {
    if rounded {
        WINDOW_RADIUS
    } else {
        0.0
    }
}

impl Backdrop {
    /// Tells the system when the theme's material changed; called as each frame is drawn.
    pub(crate) fn follow(&self, t: &Theme, window: &Window) {
        if self.0.replace(Some(t.glass)) != Some(t.glass) {
            let_through(t, window);
        }
    }
}

/// A shape under the pointer: `layer` is what the theme lays there. Under high contrast nothing is laid under a text, and
/// a line of the system's highlight inside the shape's edge says it instead.
pub(crate) fn lit<S: Styled>(shape: S, t: &Theme, layer: Hsla) -> S {
    if t.high_contrast {
        shape.shadow(vec![BoxShadow::new(
            px(0.0),
            px(0.0),
            t.selected_background.into(),
        )
        .spread_radius(px(1.0))
        .inset()])
    } else {
        shape.bg(layer)
    }
}

/// Has the system blur what is behind the window, or hide it, as the theme says.
pub(crate) fn let_through(t: &Theme, window: &Window) {
    window.set_background_appearance(if t.glass {
        WindowBackgroundAppearance::Blurred
    } else {
        WindowBackgroundAppearance::Opaque
    });
}

/// A window's ground, to be its first child: the tint over what is behind, and the light that falls on it from above.
pub(crate) fn ground(t: &Theme) -> Div {
    let whole = || div().absolute().top_0().left_0().size_full();
    whole().bg(t.ground).when(!t.high_contrast, |d| {
        d.child(whole().bg(linear_gradient(
            180.0,
            linear_color_stop(t.light.0, 0.0),
            linear_color_stop(t.light.1, 1.0),
        )))
    })
}

/// A window's edge, to be its last child: it is drawn over the window's parts and takes no room from them. The top
/// catches the light, the bottom a little of it.
pub(crate) fn rim(t: &Theme, radius: f32) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .rounded(px(radius))
        .border_1()
        .border_color(t.edge)
        .when(!t.high_contrast, |d| {
            d.shadow(vec![
                inner_line(1.0, t.glint),
                inner_line(-1.0, t.glint.opacity(0.35)),
            ])
        })
}

/// A line of light just inside a shape's border, along its top (`y` above 0) or its bottom.
fn inner_line(y: f32, colour: Hsla) -> BoxShadow {
    BoxShadow::new(px(0.0), px(y), colour).inset()
}

/// A hairline between two parts of a window, `inset` units short of each side; it takes no room.
pub(crate) fn hairline(t: &Theme, inset: f32) -> Div {
    div()
        .absolute()
        .left(px(inset))
        .right(px(inset))
        .h(px(1.0))
        .bg(t.line)
}

/// The mark of a selected row, behind the row's own content: a pill of the accent, inset from the row's box. The
/// row's box stays what takes the pointer.
pub(crate) fn row_mark(t: &Theme) -> Div {
    row_box().accented(t)
}

/// The shape behind a row's content, by itself: where the mark lies, and the light under the pointer.
pub(crate) fn row_box() -> Div {
    div()
        .absolute()
        .left(px(ROW_INSET))
        .right(px(ROW_INSET))
        .top(px(ROW_GAP))
        .bottom(px(ROW_GAP))
        .rounded(px(ROW_RADIUS))
}

/// What a person drags along a track: white and round over every colour, with an edge and a shadow that hold it off a light
/// ground too. High contrast has no white of its own there, so it is `plain` then.
pub(crate) fn knob(wide: f32, plain: Hsla, t: &Theme) -> Div {
    let knob = div().size(px(wide)).rounded_full();
    if t.high_contrast {
        return knob.bg(plain);
    }
    let (edge, near, far) = if t.dark { (0.45, 0.50, 0.40) } else { (0.20, 0.22, 0.20) };
    let shade = |strong: f32| gpui::black().opacity(strong);
    knob.bg(gpui::white()).shadow(vec![
        BoxShadow::new(px(0.0), px(0.0), shade(edge)).spread_radius(px(0.75)),
        BoxShadow::new(px(0.0), px(0.5), shade(near)).blur_radius(px(1.0)),
        BoxShadow::new(px(0.0), px(2.0), shade(far)).blur_radius(px(5.0)),
    ])
}

/// The accent with the light on it.
pub(crate) fn accent_fill(t: &Theme) -> gpui::Background {
    linear_gradient(
        180.0,
        linear_color_stop(t.accent.0, 0.0),
        linear_color_stop(t.accent.1, 1.0),
    )
}

/// The materials of the shapes on a window's ground.
pub(crate) trait Glassy: Styled + FluentBuilder + Sized {
    /// A thicker piece of glass: a control, a field, a card.
    fn raised(self, t: &Theme) -> Self {
        self.bg(t.raised)
            .border_1()
            .border_color(t.edge)
            .when(!t.high_contrast, |d| {
                d.shadow(vec![inner_line(1.0, t.glint)])
            })
    }

    /// Glass filled with the accent: what is selected or on. Opaque, so its text's contrast is the palette's.
    fn accented(self, t: &Theme) -> Self {
        let accent = Hsla::from(t.selected_background);
        self.bg(accent_fill(t))
            .border_1()
            .border_color(accent)
            .when(!t.high_contrast, |d| {
                d.shadow(vec![
                    BoxShadow::new(px(0.0), px(1.0), t.shadow).blur_radius(px(3.0)),
                    inner_line(1.0, gpui::white().opacity(0.28)),
                ])
            })
    }
}

impl<T: Styled + FluentBuilder> Glassy for T {}
