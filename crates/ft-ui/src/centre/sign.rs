//! Buttons that are a drawn sign in a circle: what one does is said by a small label that comes up over it
//! under a resting pointer.
//! The signs are drawn here, with round ends and one weight, for the system's icon font has them thinner than the texts
//! beside them.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{anchored, canvas, Anchor, AnyView, LineCap, LineJoin, PathBuilder, PathStyle, StrokeOptions};

use crate::pace::{Move, Moves};
use super::*;

/// What a button does, drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    /// Brings something here: an arrow down to a line.
    Get,
    /// Brings the newer one: two arrows round a circle.
    Renew,
    /// Is doing it: a part of a ring that goes round.
    Busy,
    /// So much of it is done, in hundredths: the ring closes from its top.
    Part(u8),
}

/// The signs are drawn on a square of this side, with a line this wide.
pub(crate) const GRID: f32 = 16.0;
pub(crate) const WEIGHT: f32 = 1.6;
/// The radius of [`Sign::Renew`]'s circle, how far each of its arrows goes round, and how long an arrow's barbs are.
const ROUND: f32 = 5.6;
const SWEEP: f32 = 132.0;
const BARB: f32 = 3.1;
/// The ring's radius, how much of it goes round, and how long once round takes.
const RING: f32 = 6.2;
const PART: f32 = 100.0;
pub(crate) const TURN: Duration = Duration::from_millis(900);
/// How long the pointer rests before the label comes up, and how long that takes.
const RESTS: Duration = Duration::from_millis(350);
const COMES: Duration = Duration::from_millis(140);
/// How far the label is over its button. With its height it fits between the buttons of two rows of the store.
const OVER: f32 = 4.0;
/// How far it stays from the window's sides.
const ASIDE: f32 = 8.0;

/// Lines drawn together, each through its points.
pub(crate) type Lines = Vec<Vec<(f32, f32)>>;

/// The place `degrees` round the grid's middle, clockwise from its right.
fn on_circle(radius: f32, degrees: f32) -> (f32, f32) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    (GRID / 2.0 + radius * cos, GRID / 2.0 + radius * sin)
}

/// A part of a circle, in lines too short to be seen as such.
pub(crate) fn arc(radius: f32, from: f32, sweep: f32) -> Vec<(f32, f32)> {
    let steps = (sweep / 6.0).ceil() as usize;
    (0..=steps).map(|k| on_circle(radius, from + sweep * k as f32 / steps as f32)).collect()
}

/// One arrow of [`Sign::Renew`], `turned` degrees round.
pub(crate) fn arrow_round(turned: f32) -> Lines {
    let from = 204.0 + turned;
    let end = from + SWEEP;
    let tip = on_circle(ROUND, end);
    // Back along the circle from its tip, to either side.
    let barb = |aside: f32| {
        let (sin, cos) = (end - 90.0 + aside).to_radians().sin_cos();
        (tip.0 + BARB * cos, tip.1 + BARB * sin)
    };
    vec![arc(ROUND, from, SWEEP), vec![barb(-50.0), tip, barb(38.0)]]
}

/// Draws `lines` of the grid, `weight` wide on it, on the square of `side` units at `origin`.
pub(crate) fn stroke(lines: Lines, weight: f32, origin: Point<Pixels>, side: f32, colour: Hsla, window: &mut Window) {
    let scale = side / GRID;
    let style = StrokeOptions { line_width: weight * scale, line_cap: LineCap::Round, line_join: LineJoin::Round, ..StrokeOptions::default() };
    let mut path = PathBuilder::default().with_style(PathStyle::Stroke(style));
    for line in lines {
        for (k, (x, y)) in line.into_iter().enumerate() {
            let to = origin + point(px(x * scale), px(y * scale));
            if k == 0 { path.move_to(to) } else { path.line_to(to) }
        }
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, colour);
    }
}

impl Sign {
    /// The sign in the colour of the text around it, `side` units wide.
    pub(super) fn drawn(self, side: f32, t: &Theme) -> AnyElement {
        let track = t.blank;
        let ring = move |gone: f32| {
            canvas(|_, _, _| (), move |bounds, _, window, _| {
                stroke(vec![arc(RING, 0.0, 360.0)], WEIGHT, bounds.origin, side, track, window);
                let colour = window.text_style().color;
                stroke(vec![arc(RING, gone * 360.0 - 90.0, PART)], WEIGHT, bounds.origin, side, colour, window);
            })
            .size(px(side))
        };
        let lines = match self {
            Sign::Get => vec![vec![(8.0, 2.4), (8.0, 10.6)], vec![(4.6, 7.4), (8.0, 10.8), (11.4, 7.4)], vec![(3.4, 13.8), (12.6, 13.8)]],
            Sign::Renew => [0.0, 180.0].into_iter().flat_map(arrow_round).collect(),
            Sign::Part(done) => {
                return canvas(|_, _, _| (), move |bounds, _, window, _| {
                    stroke(vec![arc(RING, 0.0, 360.0)], WEIGHT, bounds.origin, side, track, window);
                    let colour = window.text_style().color;
                    stroke(vec![arc(RING, -90.0, f32::from(done.clamp(1, 100)) * 3.6)], WEIGHT, bounds.origin, side, colour, window);
                })
                .size(px(side))
                .into_any_element();
            }
            Sign::Busy => return div().size(px(side)).moves("ft-sign-busy", Move::again(TURN), move |d, gone| d.child(ring(gone))).into_any_element(),
        };
        canvas(|_, _, _| (), move |bounds, _, window, _| {
            let colour = window.text_style().color;
            stroke(lines, WEIGHT, bounds.origin, side, colour, window);
        })
        .size(px(side))
        .into_any_element()
    }
}

/// The label over the middle of its button, whose place is told by the button as it is drawn.
struct Tip {
    label: SharedString,
    button: Rc<Cell<Bounds<Pixels>>>,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::of(cx);
        let label = div()
            .debug_selector(|| "ft-tip".to_string())
            .px(px(9.0))
            .py(px(2.0))
            .rounded(px(7.0))
            // Opaque: it lies over texts.
            .bg(t.background)
            .border_1()
            .border_color(t.edge)
            .shadow(vec![BoxShadow::new(px(0.0), px(4.0), t.shadow).blur_radius(px(14.0))])
            .font_family(UI_FONT)
            .text_size(px(SMALL))
            .line_height(px(16.0))
            .text_color(t.text)
            .whitespace_nowrap()
            .child(self.label.clone())
            .moves("ft-tip", Move::once(COMES).eased(), |d, gone| d.opacity(gone));
        anchored().anchor(Anchor::BottomCenter).attach(self.button.get(), Anchor::TopCenter).offset(point(px(0.0), px(-OVER))).snap_to_window_with_margin(px(ASIDE)).child(label)
    }
}

/// Says what the button it lies in does once the pointer rests on it. It goes by its label, so one that does another thing
/// from now on does not keep the label it had.
#[derive(IntoElement)]
pub(crate) struct Told(pub(crate) SharedString);

impl RenderOnce for Told {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let label = self.0;
        // One place for as long as the button is drawn: a label that is up follows it when the list is scrolled.
        let button = window.use_keyed_state(label.clone(), cx, |_, _| Rc::new(Cell::new(Bounds::default()))).read(cx).clone();
        let place = canvas({ let button = button.clone(); move |bounds, _, _| button.set(bounds) }, |_, _, _, _| ()).size_full();
        div().id(label.clone()).absolute().inset_0().child(place).tooltip_show_delay(RESTS).tooltip(move |_, cx| -> AnyView { cx.new(|_| Tip { label: label.clone(), button: button.clone() }).into() })
    }
}

/// A button that is `sign` in a circle `side` units wide, and `label` over it once a pointer rests on it. Glass with the sign
/// in the accent, and filled with it under the pointer; `strong` is filled from the start. One that is busy has no circle:
/// its ring is one.
pub(super) fn button(name: (&'static str, usize), (sign, label): (Sign, Option<&str>), side: f32, (strong, enabled): (bool, bool), look: &Look, act: impl Fn(&mut App) + 'static) -> Stateful<Div> {
    let t = look.t;
    let base = |d: Stateful<Div>| d.relative().children(label.map(|label| Told(shared(label)))).flex_none().size(px(side)).flex().items_center().justify_center().rounded_full();
    if matches!(sign, Sign::Busy | Sign::Part(_)) {
        return base(div().id(name)).text_color(t.mark).child(sign.drawn((side * 0.72).round(), &t));
    }
    let drawn = sign.drawn((side * 0.5).round(), &t);
    if !enabled {
        return base(div().id(name)).border_1().border_color(t.line).text_color(t.disabled).child(drawn);
    }
    let made = base(option(name, look, strong, act)).active(|s| s.opacity(0.72));
    let made = if strong {
        Centre::strong(made, look)
    } else {
        let (accent, on_accent) = (look.accent, look.on_accent);
        made.raised(&t).text_color(t.mark).hover(move |s| s.bg(glass::accent_fill(&t)).border_color(accent).text_color(on_accent))
    };
    made.child(drawn)
}
