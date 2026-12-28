//! The line of the words that is due, on a quiet strip: large on the right at rest, with the next one under it, and small
//! under the title while the pointer is there. It slides from the one place to the other.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    canvas, div, ease_out_quint, prelude::*, px, Animation, AnimationExt, Bounds, Div, FontWeight, Hsla, Pixels, SharedString, TextRun, Window,
};

use super::{glides, unsung, Glide, CHANGE, COMES_FROM};
use crate::blocks::one_line;
use crate::theme::Theme;

const SLIDES: Duration = Duration::from_millis(300);
/// Where the row over the bar begins and how high it is, and the strip's right edge.
const TOP: f32 = 10.;
const ROW: f32 = 38.;
const RIGHT: f32 = 12.;
/// Font, height of the line: at rest, under the pointer, of the next line.
const LARGE: (f32, f32) = (16., 21.);
const SMALL: (f32, f32) = (13., 18.);
const NEXT: (f32, f32) = (12., 17.);
/// The part of the strip that the words may take at rest.
const MOST: f32 = 0.52;

pub(super) type Slot = Rc<Cell<Option<Bounds<Pixels>>>>;

/// From 0, at rest, to 1, under the pointer. Turned on its way it goes back from where it is.
#[derive(Default)]
pub(super) struct Cue {
    over: bool,
    from: f32,
    began: Option<Instant>,
    pub slot: Slot,
}

impl Cue {
    pub fn at(&self, now: Instant) -> f32 {
        let to = if self.over { 1. } else { 0. };
        let gone = self.began.map_or(1., |b| (now.saturating_duration_since(b).as_secs_f32() / SLIDES.as_secs_f32()).min(1.));
        to + (self.from - to) * (1. - gone).powi(3)
    }

    /// Where it is now, and whether it goes on.
    pub fn turn(&mut self, over: bool, still: bool, now: Instant) -> (f32, bool) {
        if over != self.over {
            (self.from, self.over, self.began) = (self.at(now), over, Some(now));
        }
        self.began.take_if(|b| still || now.saturating_duration_since(*b) >= SLIDES);
        (self.at(now), self.began.is_some())
    }

    /// How much is to be seen of what is there under the pointer only, or at rest only: the line is out of its way first.
    pub fn others(&self, k: f32) -> f32 {
        let part = if self.over { (k - 0.6) / 0.35 } else { (0.6 - k) / 0.5 };
        part.clamp(0., 1.)
    }
}

/// What is to be drawn: which change of the line this is, the line, the one before it and the next.
pub(super) struct Words {
    pub n: usize,
    pub now: SharedString,
    pub was: Option<SharedString>,
    /// The one before still goes, and keeps its room.
    pub goes: bool,
    /// The next one, or what this one means.
    pub next: SharedString,
    pub glide: Glide,
    /// Of the one before.
    pub went: Glide,
}

fn width(text: &SharedString, font: f32, weight: FontWeight, window: &Window) -> f32 {
    let style = gpui::Font { weight, ..gpui::font(crate::theme::UI_FONT) };
    let run = TextRun { len: text.len(), font: style, color: gpui::black(), background_color: None, underline: None, strikethrough: None };
    f32::from(window.text_system().shape_line(text.clone(), px(font), &[run], None).width()).ceil() + 1.
}

impl Words {
    /// The room they take at rest.
    pub fn room(&self, window: &Window) -> f32 {
        let most = f32::from(window.viewport_size().width) * MOST;
        let was = self.was.as_ref().filter(|_| self.goes).map_or(0., |was| self.wide(was, window));
        self.wide(&self.now, window).max(width(&self.next, NEXT.0, FontWeight::NORMAL, window)).max(was).min(most)
    }

    fn wide(&self, text: &SharedString, window: &Window) -> f32 {
        width(text, LARGE.0, FontWeight::SEMIBOLD, window)
    }

    pub fn draw(self, k: f32, slot: &Slot, still: bool, colour: Hsla, t: &Theme, window: &Window) -> Div {
        let right = f32::from(window.viewport_size().width) - RIGHT;
        let most = f32::from(window.viewport_size().width) * MOST;
        let small = slot.get().map_or((74., 220.), |b| (f32::from(b.left()), f32::from(b.size.width)));
        let to = |a: f32, b: f32| a + (b - a) * k;
        let alone = |high: f32| TOP + (ROW - high) / 2.;
        let top = if self.next.is_empty() { alone(LARGE.1) } else { TOP };
        let line = |text: &SharedString, glide| {
            let wide = self.wide(text, window).min(most);
            div()
                .child(glides(text.clone(), glide, unsung(t)))
                .absolute()
                .left(px(to(right - wide, small.0)))
                .top(px(to(top, TOP + 20.)))
                .w(px(to(wide, small.1)))
                .h(px(to(LARGE.1, SMALL.1)))
                .line_height(px(to(LARGE.1, SMALL.1)))
                .text_size(px(to(LARGE.0, SMALL.0)))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colour)
        };
        let next = |text: &SharedString| {
            let wide = width(text, NEXT.0, FontWeight::NORMAL, window).min(most);
            one_line(text.clone())
                .absolute()
                .left(px(right - wide))
                .top(px(if self.now.is_empty() { alone(NEXT.1) } else { TOP + LARGE.1 }))
                .w(px(wide))
                .h(px(NEXT.1))
                .line_height(px(NEXT.1))
                .text_size(px(NEXT.0))
                .text_color(t.secondary)
        };
        // Gone before the first of the buttons is there.
        let seen = (1. - 3. * k).max(0.);
        let all = div().absolute().size_full();
        if still || self.n <= 1 {
            return all
                .when(!self.now.is_empty(), |d| d.child(line(&self.now, self.glide).debug_selector(|| "ft-strip-cue".into())))
                .when(seen > 0. && !self.next.is_empty(), |d| d.child(next(&self.next).opacity(seen).debug_selector(|| "ft-strip-cue-next".into())));
        }
        let change = || Animation::new(CHANGE).with_easing(ease_out_quint());
        let goes = self.was.as_ref().filter(|w| !w.is_empty());
        all.children(goes.map(|w| line(w, self.went).with_animation(("cue-goes", self.n), change(), |d, k| d.mt(px(-COMES_FROM * k)).opacity(1. - k))))
            .when(!self.now.is_empty(), |d| {
                let now = line(&self.now, self.glide).debug_selector(|| "ft-strip-cue".into());
                d.child(now.with_animation(("cue-comes", self.n), change(), |d, k| d.mt(px(COMES_FROM * (1. - k))).opacity(k)))
            })
            .when(seen > 0. && !self.next.is_empty(), |d| {
                let next = next(&self.next).debug_selector(|| "ft-strip-cue-next".into());
                d.child(next.with_animation(("cue-next", self.n), change(), move |d, k| d.mt(px(COMES_FROM * (1. - k))).opacity(k * seen)))
            })
    }
}

/// Finds out where the small line goes. Where that is not what it was, it is drawn once more.
pub(crate) fn finds(slot: Rc<Cell<Option<Bounds<Pixels>>>>) -> impl IntoElement {
    canvas(
        move |b, window, _| {
            if slot.replace(Some(b)) != Some(b) {
                window.on_next_frame(|window, _| window.refresh());
            }
        },
        |_, _, _, _| (),
    )
    .absolute()
    .size_full()
}
