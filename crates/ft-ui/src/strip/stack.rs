//! The others with the same icon as the gauge the pointer is on ([`GaugeOther`]): a small window over the input row, in which
//! their rings stand over that gauge's own, the nearest first, each with what it is beside it. The pointer goes through it.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use ft_common::trf;
use ft_plugin_core::protocol::GaugeOther;
use gpui::{div, prelude::*, px, Animation, AnimationExt, AnyElement, Context, Div, FontWeight, Hsla, Render, SharedString, Task, Window};

use super::{most_wide, one_line, Says, StripHost, CARD_WIDTH};
use crate::gauge::{self, Gauge};
use crate::glass::{self, Backdrop};
use crate::glow;
use crate::theme::{Theme, UI_FONT};

/// From the window's right edge to the rings, over and under them, and between two.
const RIGHT: f32 = 9.0;
const PAD: f32 = 10.0;
const GAP: f32 = 12.0;
const EACH: f32 = gauge::SIDE + GAP;
const LEFT: f32 = 14.0;
/// Between the words and the rings: a badge stands out to the left of those.
const APART: f32 = 14.0;
const TITLE_FONT: f32 = 12.5;
const NOTE_FONT: f32 = 11.0;
/// The line that says how many had no room.
const MORE: f32 = 18.0;
/// How long one takes to come up, how far from, and how much later than the one under it.
const COMES: f32 = 0.26;
const COMES_FROM: f32 = 14.0;
const LATER: f32 = 0.035;

/// From the middle of the gauge to the window's right edge, in logical units.
pub const STACK_RIGHT: f32 = gauge::SIDE / 2.0 + RIGHT;

/// How high the window is with `seen` of `all`.
pub fn stack_height(seen: usize, all: usize) -> f32 {
    2.0 * PAD + seen as f32 * EACH - GAP + if seen < all { MORE } else { 0.0 }
}

/// How many of `all` a window at most `room` high shows.
pub fn stack_fits(all: usize, room: f32) -> usize {
    (0..=all).rev().find(|&n| n == 0 || stack_height(n, all) <= room).unwrap_or(0)
}

/// How wide it is with these, whose words are cut off where they are longer than any card's.
pub fn stack_width(others: &[GaugeOther]) -> f32 {
    let words = others.iter().map(|o| most_wide(&o.title, TITLE_FONT).max(most_wide(&o.note, NOTE_FONT))).fold(0.0, f32::max);
    (LEFT + words.ceil() + APART + gauge::SIDE + RIGHT).clamp(CARD_WIDTH / 2.0, CARD_WIDTH)
}

pub struct StackWindow {
    host: Rc<dyn StripHost>,
    rounded: Rc<Cell<bool>>,
    backdrop: Backdrop,
    /// The showing that is drawn; the number tells one from the next.
    showing: (usize, Option<Instant>),
    /// The next picture of what glows is on its way.
    next: Option<Task<()>>,
}

impl StackWindow {
    pub(super) fn new(host: Rc<dyn StripHost>, rounded: Rc<Cell<bool>>) -> StackWindow {
        StackWindow { host, rounded, backdrop: Backdrop::default(), showing: (0, None), next: None }
    }

    /// Draws again after `pace`, once.
    fn glow_on(&mut self, pace: Duration, cx: &mut Context<Self>) {
        if self.next.is_none() {
            self.next = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(pace).await;
                let _ = this.update(cx, |this, cx| {
                    this.next = None;
                    cx.notify();
                });
            }));
        }
    }
}

/// The colour of what is said of one that glows or has a halo.
fn note_colour(o: &GaugeOther, t: &Theme) -> Hsla {
    match (o.glow, o.halo) {
        (Some(g), _) => glow::colour(g.step, t),
        (None, Some(level)) => glow::halo_colour(level, t),
        (None, None) => t.secondary.into(),
    }
}

fn one(gauge: &Gauge, o: &GaugeOther, t: &Theme, scale: f32, still: bool) -> Div {
    let asks = o.glow.is_some() || o.halo.is_some();
    let note = (!o.note.is_empty()).then(|| one_line(o.note.clone()).h(px(15.0)).line_height(px(15.0)).text_size(px(NOTE_FONT)).text_color(note_colour(o, t)).when(asks, |d| d.font_weight(FontWeight::SEMIBOLD)));
    let words = div().flex_1().min_w_0().flex().flex_col().items_end().child(one_line(o.title.clone()).max_w_full().h(px(17.0)).line_height(px(17.0)).text_size(px(TITLE_FONT)).font_weight(FontWeight::SEMIBOLD)).children(note.map(|n| n.max_w_full()));
    div().relative().h(px(gauge::SIDE)).flex_none().w_full().flex().items_center().gap(px(APART)).child(words).child(gauge::draw_other(gauge, o, t, scale, still))
}

impl Render for StackWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::of(cx);
        self.backdrop.follow(&t, window);
        let root = div().relative().size_full().overflow_hidden().font_family(UI_FONT).text_color(t.text).child(glass::ground(&t));
        let Some(Says { gauge, since, others: seen }) = self.host.says().filter(|s| s.others > 0) else { return root };
        if self.showing.1 != Some(since) {
            self.showing = (self.showing.0 + 1, Some(since));
        }
        let (still, scale) = (self.host.still(), window.scale_factor());
        let (all, others) = (gauge.others.len(), &gauge.others[..seen.min(gauge.others.len())]);
        if let Some(pace) = others.iter().filter_map(|o| glow::pace(o.glow, still).or(glow::halo_pace(o.halo, still))).min() {
            self.glow_on(pace, cx);
        }
        let each = others.iter().enumerate().rev().map(|(k, o)| -> AnyElement {
            let one = one(&gauge, o, &t, scale, still).debug_selector(move || format!("ft-gauge-other-{k}"));
            if still {
                return one.into_any_element();
            }
            let (later, lasts) = (LATER * k as f32, COMES + LATER * k as f32);
            let comes = move |d: Div, gone: f32| {
                let there = 1.0 - (1.0 - ((gone * lasts - later) / COMES).clamp(0.0, 1.0)).powi(3);
                d.top(px(COMES_FROM * (1.0 - there))).opacity(there)
            };
            one.with_animation(SharedString::from(format!("ft-gauge-other-{}-{k}", self.showing.0)), Animation::new(Duration::from_secs_f32(lasts)), comes).into_any_element()
        });
        let left = all - others.len();
        let more = (left > 0).then(|| div().h(px(MORE)).flex_none().text_size(px(NOTE_FONT)).line_height(px(15.0)).text_color(t.secondary).flex().justify_end().child(one_line(trf!("还有 {left} 个，点开面板看", "{left} more in the panel"))));
        let list = div().debug_selector(|| "ft-gauge-stack".into()).absolute().top_0().left_0().size_full().pl(px(LEFT)).pr(px(RIGHT)).py(px(PAD)).flex().flex_col().children(more).child(div().w_full().flex().flex_col().gap(px(GAP)).children(each));
        root.child(list).child(glass::rim(&t, glass::window_radius(self.rounded.get())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_many_are_seen_as_there_is_room_for() {
        assert_eq!(stack_fits(3, stack_height(3, 3)), 3);
        assert_eq!(stack_fits(3, stack_height(3, 3) - 1.0), 2);
        assert_eq!(stack_fits(3, stack_height(1, 3)), 1);
        assert_eq!((stack_fits(3, 40.0), stack_fits(0, 900.0)), (0, 0));
        let of = |title: &str| GaugeOther { title: title.into(), ..GaugeOther::default() };
        assert_eq!(stack_width(&[of("x")]), CARD_WIDTH / 2.0);
        assert_eq!(stack_width(&[of("x"), of(&"很长".repeat(30))]), CARD_WIDTH);
    }
}
