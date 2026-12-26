//! The bar at the bottom of the input window. At its left end what the window is showing, which opens a menu: the
//! launcher's mark, or the open plug-in's icon and name. At its right end what Enter does, and what opens the menu of all
//! that can be done, each with its keys. The same bar is under the results and under every plug-in's panel.

use ft_common::placement::LAUNCHER_SURFACE;
use gpui::{
    div, img, prelude::*, px, AnyElement, App, ClickEvent, Div, ElementId, Hsla, ImageSource,
    SharedString, Stateful, Window,
};

use crate::bar::MARGIN;
use crate::glass;
use crate::picture::Picture;
use crate::theme::Theme;

/// The bar's height, in logical units.
pub const HEIGHT: f32 = LAUNCHER_SURFACE.footer_height_dip as f32;
/// What takes the pointer in it: its height, the space inside it left and right, and how much nearer to the window's side
/// than everything else it is, so that what is in it stands where the rest does.
const PART: f32 = 28.0;
const PAD: f32 = 8.0;
const GAP: f32 = 6.0;
const FONT: f32 = 13.0;
/// A key's cap: an outline, since the bar is the one raised layer a text may lie on (`docs/09-glass`).
const CAP: f32 = 20.0;
const CAP_FONT: f32 = 11.0;
const CAP_RADIUS: f32 = 5.0;
/// What is between two parts.
pub(crate) const BETWEEN: f32 = 2.0;
/// The plug-in's icon.
const ICON: f32 = 18.0;
/// The two lines of the launcher's mark, their thickness and how far apart they are.
const MARK: (f32, f32) = (15.0, 9.0);
const MARK_LINE: f32 = 2.0;
const MARK_GAP: f32 = 4.0;

/// What the bar shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Footer {
    /// The open plug-in's name and icon; `None` for the launcher's own mark.
    pub plugin: Option<(String, Option<Picture>)>,
    /// What Enter does with what is selected. Not used while a panel with actions shows: its own are there then.
    pub enter: Option<String>,
    /// What is selected has a menu.
    pub more: bool,
    /// Esc closes the panel that shows; said where the panel has no actions.
    pub back: bool,
    /// Keys and what they do, after what the window is showing.
    pub says: Option<(String, String)>,
}

/// `keys` as caps, `Ctrl+Enter` as two.
fn caps(keys: &str, t: &Theme) -> impl Iterator<Item = Div> {
    let t = *t;
    let keys: Vec<String> = keys
        .split('+')
        .map(|k| {
            if k == "Enter" {
                "\u{21B5}".into()
            } else {
                k.to_string()
            }
        })
        .collect();
    keys.into_iter().map(move |key| {
        div()
            .flex_none()
            .h(px(CAP))
            .min_w(px(CAP))
            .px(px(5.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(CAP_RADIUS))
            .border_1()
            .border_color(t.line)
            .text_size(px(CAP_FONT))
            .text_color(t.secondary)
            .child(SharedString::from(key))
    })
}

/// A part of the bar: what it does and its keys. Without `clicked` it is off.
pub(crate) fn part(
    name: impl Into<ElementId>,
    label: &str,
    keys: &str,
    colour: Hsla,
    t: &Theme,
    clicked: Option<impl Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
) -> Stateful<Div> {
    let theme = *t;
    let label: String = label
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    div()
        .id(name)
        .relative()
        .min_w_0()
        .h(px(PART))
        .px(px(PAD))
        .flex()
        .items_center()
        .gap(px(GAP))
        .rounded(px(glass::ROW_RADIUS))
        .text_size(px(FONT))
        .text_color(colour)
        .whitespace_nowrap()
        .when_some(clicked, |d, clicked| {
            d.cursor_pointer()
                .hover(move |s| glass::lit(s, &theme, theme.hover))
                .on_click(clicked)
        })
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .child(SharedString::from(label)),
        )
        .children(caps(keys, t))
}

/// The line between two parts.
pub(crate) fn between(t: &Theme) -> Div {
    div()
        .flex_none()
        .w(px(1.0))
        .h(px(16.0))
        .mx(px(2.0))
        .bg(t.line)
}

/// The left end, which opens the menu of the window or of the plug-in.
fn mark(footer: &Footer, t: &Theme, scale: f32, clicked: impl Fn() + 'static) -> Stateful<Div> {
    let theme = *t;
    let shape = div()
        .id("ft-footer-menu")
        .debug_selector(|| "ft-footer-menu".into())
        .flex_none()
        .max_w(px(260.0))
        .h(px(PART))
        .px(px(PAD))
        .flex()
        .items_center()
        .gap(px(GAP))
        .rounded(px(glass::ROW_RADIUS))
        .cursor_pointer()
        .hover(move |s| glass::lit(s, &theme, theme.hover))
        .on_click(move |_, _, _| clicked());
    let Some((name, icon)) = &footer.plugin else {
        let line = |wide: f32| {
            div()
                .w(px(wide))
                .h(px(MARK_LINE))
                .rounded_full()
                .bg(t.secondary)
        };
        return shape.child(
            div()
                .flex()
                .flex_col()
                .gap(px(MARK_GAP))
                .child(line(MARK.0))
                .child(line(MARK.1)),
        );
    };
    shape
        .children(icon.as_ref().map(|p| {
            img(ImageSource::Render(
                p.drawn_at((ICON * scale).round() as u32).0,
            ))
            .size(px(ICON))
            .flex_none()
            .rounded(px(4.0))
        }))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(px(FONT))
                .text_color(t.text)
                .child(SharedString::from(name.clone())),
        )
}

/// The bar, `right` at its right end. `radius`: of the window's corners.
pub(crate) fn draw(
    footer: &Footer,
    right: Vec<AnyElement>,
    t: &Theme,
    scale: f32,
    radius: f32,
    menu: impl Fn() + 'static,
) -> Div {
    div()
        .debug_selector(|| "ft-footer".into())
        .relative()
        .w_full()
        .h(px(HEIGHT))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(PAD))
        .px(px(MARGIN - PAD))
        .rounded_b(px(radius))
        .when(!t.high_contrast, |d| d.bg(t.raised))
        .child(glass::hairline(t, 0.0).top_0())
        .child(mark(footer, t, scale, menu))
        .children(footer.says.as_ref().map(|(keys, does)| part("ft-footer-says", does, keys, t.secondary.into(), t, None::<fn(&ClickEvent, &mut Window, &mut App)>)))
        .child(div().flex_1())
        .child(
            div()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(BETWEEN))
                .children(right),
        )
}
