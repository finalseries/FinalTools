//! Bars that follow the pointer, keyed by their stable id.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    canvas, div, prelude::*, px, relative, App, Bounds, DispatchPhase, Div, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels,
};

use crate::glass;
use crate::theme::Theme;

/// How high the box that takes the pointer is, the bar in it, and the knob on it.
const BOX: f32 = 11.0;
const BAR: f32 = 4.0;
const KNOB: f32 = 10.0;

/// Told where the bar is put, from 0 to 1, and whether it was let go there.
type Told = Rc<dyn Fn(f32, bool, &mut App)>;

struct Held {
    of: String,
    part: f32,
    told: Told,
}

/// The bars of one window, by name, and the one that is held.
#[derive(Clone, Default)]
pub(super) struct Slides {
    frames: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    held: Rc<RefCell<Option<Held>>>,
}

impl Slides {
    /// Where bar `name` is held, if it is.
    pub(super) fn held(&self, name: &str) -> Option<f32> {
        self.held.borrow().as_ref().filter(|h| h.of == name).map(|h| h.part)
    }

    #[cfg(test)]
    pub(super) fn names(&self) -> Vec<String> {
        self.frames.borrow().keys().cloned().collect()
    }

    pub(crate) fn dragging(&self) -> bool {
        self.held.borrow().is_some()
    }

    pub(crate) fn keep(&self, valid: impl Fn(&str) -> bool) {
        self.held.borrow_mut().take_if(|h| !valid(&h.of));
    }

    /// The window's bars are about to be drawn: those of before that do not come again are forgotten.
    pub(super) fn drawn_anew(&self) {
        self.frames.borrow_mut().clear();
    }

    fn part(&self, name: &str, x: Pixels) -> Option<f32> {
        let frames = self.frames.borrow();
        let b = frames.get(name)?;
        Some(((x - b.left()) / b.size.width.max(px(1.0))).clamp(0.0, 1.0))
    }

    /// Bar `name`, filled with `colour` as far as `part`. `told` hears of each place it is dragged to.
    pub(super) fn bar(&self, name: &str, part: f32, moves: bool, colour: Hsla, t: &Theme, told: impl Fn(f32, bool, &mut App) + 'static) -> Div {
        let part = self.held(name).unwrap_or(part).clamp(0.0, 1.0);
        let (frames, of) = (self.frames.clone(), name.to_string());
        let track = div()
            .relative()
            .w_full()
            .h(px(BAR))
            .rounded_full()
            .bg(t.blank)
            // The bar's track is the blank colour, which high contrast has as an outline alone.
            .when(t.high_contrast, |d| d.border_1().border_color(t.edge))
            .child(div().h_full().w(relative(part)).rounded_full().bg(colour));
        let knob =
            moves.then(|| glass::knob(KNOB, t.text.into(), t).absolute().top(px((BOX - KNOB) / 2.0)).left(relative(part)).ml(px(-KNOB / 2.0)));
        let bar = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(BOX))
            .flex()
            .items_center()
            .child(canvas(move |b, _, _| _ = frames.borrow_mut().insert(of.clone(), b), |_, _, _, _| ()).absolute().size_full())
            .child(track)
            .children(knob);
        if !moves {
            return bar;
        }
        let (slides, of, told) = (self.clone(), name.to_string(), Rc::new(told) as Told);
        // An occluding hit box would tell the enclosing hover view that the pointer left it.
        bar.cursor_pointer().on_mouse_down(MouseButton::Left, move |e, _, cx| {
            cx.stop_propagation();
            let Some(part) = slides.part(&of, e.position.x) else { return };
            *slides.held.borrow_mut() = Some(Held { of: of.clone(), part, told: told.clone() });
            told(part, false, cx);
        })
    }

    /// An invisible element that goes on with a held bar, wherever in or out of the window the pointer is.
    pub(super) fn follows(&self) -> impl IntoElement {
        let slides = self.clone();
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let of = slides.clone();
                window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                    // The release before it went elsewhere.
                    if phase == DispatchPhase::Capture {
                        of.let_go(None, cx);
                    }
                });
                let of = slides.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    if e.pressed_button == Some(MouseButton::Left) {
                        of.dragged(e.position.x, cx);
                    } else {
                        of.let_go(None, cx);
                    }
                });
                let of = slides.clone();
                window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                        of.let_go(Some(e.position.x), cx);
                    }
                });
            },
        )
        .absolute()
    }

    fn dragged(&self, x: Pixels, cx: &mut App) {
        let told = {
            let mut held = self.held.borrow_mut();
            let Some(h) = held.as_mut() else { return };
            let Some(part) = self.part(&h.of, x).filter(|p| *p != h.part) else { return };
            h.part = part;
            (h.told.clone(), part)
        };
        (told.0)(told.1, false, cx);
    }

    /// The button is up, at `x` when that is known.
    fn let_go(&self, x: Option<Pixels>, cx: &mut App) {
        let Some(h) = self.held.borrow_mut().take() else { return };
        let part = x.and_then(|x| self.part(&h.of, x)).unwrap_or(h.part);
        (h.told)(part, true, cx);
    }
}
