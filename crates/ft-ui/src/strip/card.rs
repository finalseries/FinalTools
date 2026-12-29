//! What a gauge says while the pointer is on it, one thing under another ([`GaugeCard`]): a small window under the input
//! row, which lies over what is there and reaches past the input window's end where that is low. The pointer goes through
//! it.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use ft_plugin_core::protocol::{GaugeCard, GaugeLine};
use gpui::{div, ease_out_quint, img, prelude::*, px, Animation, AnimationExt, Context, Div, FontWeight, ImageSource, Render, SharedString, Task, Window};

use super::{one_line, StripEvent, StripHost};
use crate::gauge::{self, Gauge};
use crate::glass::{self, Backdrop};
use crate::theme::{Theme, UI_FONT};

pub const CARD_WIDTH: f32 = 264.0;
const PAD: f32 = 14.0;
const ICON: f32 = 24.0;
const TITLE: f32 = 18.0;
const SMALL: f32 = 15.0;
/// Between the head, the lines and the foot.
const GAP: f32 = 11.0;
const NAME: f32 = 18.0;
const BAR: f32 = 4.0;
const OFF_BAR: f32 = 4.0;
/// The most of a line that is the value's, which leaves the name some.
const RIGHT: f32 = 150.0;
const FOOT_FONT: f32 = 11.5;
/// How long what it says takes to come, and how far from.
const COMES: Duration = Duration::from_millis(160);
const COMES_FROM: f32 = 4.0;
/// A window hears nothing of a pointer that is on none of its own: while it is there the host is asked this often.
const LOOK: Duration = Duration::from_millis(100);

/// The gauge the pointer is on, and since when.
#[derive(Clone, Debug, PartialEq)]
pub struct Says {
    pub gauge: Gauge,
    pub since: Instant,
    /// How many of [`Gauge::others`] there is room for over it.
    pub others: usize,
}

fn head_height(c: &GaugeCard) -> f32 {
    if c.subtitle.is_empty() { ICON } else { TITLE + SMALL }
}

fn line_height(l: &GaugeLine) -> f32 {
    NAME + if l.ring.is_some() { OFF_BAR + BAR } else { 0.0 } + if l.note.is_empty() { 0.0 } else { 3.0 + SMALL }
}

/// No less than `text` is wide in letters of this size.
pub(super) fn most_wide(text: &str, font: f32) -> f32 {
    let wide = |c: char| match c {
        'm' | 'w' => 1.0,
        'a'..='z' | '0'..='9' | ' ' | ':' | '.' | ',' => 0.62,
        // Pictures are the widest there are.
        '\u{2600}'..='\u{27BF}' | '\u{1F000}'.. => 1.5,
        _ => 1.0,
    };
    text.chars().map(wide).sum::<f32>() * font
}

/// How many lines there is room for in the foot, one or two. It is one only where the text is sure to fit.
fn foot_lines(text: &str) -> usize {
    if most_wide(text, FOOT_FONT) > CARD_WIDTH - 2.0 * PAD { 2 } else { 1 }
}

/// How high the window is for `card`, in logical units.
pub fn card_height(card: &GaugeCard) -> f32 {
    let lines: f32 = card.lines.iter().map(|l| GAP + line_height(l)).sum();
    let foot = if card.foot.is_empty() { 0.0 } else { 2.0 * GAP - 2.0 + 1.0 + foot_lines(&card.foot) as f32 * SMALL };
    2.0 * PAD + head_height(card) + lines + foot
}

pub struct CardWindow {
    host: Rc<dyn StripHost>,
    rounded: Rc<Cell<bool>>,
    backdrop: Backdrop,
    /// The showing that is drawn; the number tells one from the next.
    showing: (usize, Option<Instant>),
    look: Option<Task<()>>,
}

impl CardWindow {
    pub(super) fn new(host: Rc<dyn StripHost>, rounded: Rc<Cell<bool>>) -> CardWindow {
        CardWindow { host, rounded, backdrop: Backdrop::default(), showing: (0, None), look: None }
    }

    /// Asks the host again and again whether the pointer is still there, until nothing is to be said.
    fn look_on(&mut self, cx: &mut Context<Self>) {
        if self.look.is_some() {
            return;
        }
        self.look = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(LOOK).await;
            let on = this.update(cx, |this, _| {
                let on = this.host.says().is_some();
                match on {
                    true => this.host.event(StripEvent::Looked),
                    false => this.look = None,
                }
                on
            });
            if !on.unwrap_or(false) {
                return;
            }
        }));
    }
}

fn line(l: &GaugeLine, t: &Theme) -> Div {
    let bar = l.ring.as_ref().map(|r| div().mt(px(OFF_BAR)).h(px(BAR)).w_full().child(gauge::bar(gauge::Part::of(r, t), t)));
    div()
        .debug_selector(|| "ft-gauge-line".into())
        .mt(px(GAP))
        .h(px(line_height(l)))
        .flex_none()
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(NAME))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(one_line(l.left.clone()).text_size(px(12.5)).text_color(t.secondary))
                .child(one_line(l.right.clone()).debug_selector(|| "ft-gauge-right".into()).flex_none().max_w(px(RIGHT)).text_size(px(13.0)).font_weight(FontWeight::SEMIBOLD)),
        )
        .children(bar)
        .when(!l.note.is_empty(), |d| d.child(one_line(l.note.clone()).mt(px(3.0)).h(px(SMALL)).line_height(px(SMALL)).text_size(px(11.0)).text_color(t.secondary)))
}

fn says(g: &Gauge, c: &GaugeCard, t: &Theme, scale: f32) -> Div {
    let icon = g.icon.as_ref().map(|p| {
        let p = p.drawn_at((ICON * scale).round() as u32);
        img(ImageSource::Render(p.0)).flex_none().size(px(ICON))
    });
    let head = div().h(px(head_height(c))).flex_none().flex().items_center().gap(px(10.0)).children(icon).child(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(one_line(c.title.clone()).h(px(TITLE)).line_height(px(TITLE)).text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD))
            .when(!c.subtitle.is_empty(), |d| d.child(one_line(c.subtitle.clone()).h(px(SMALL)).line_height(px(SMALL)).text_size(px(11.0)).text_color(t.secondary))),
    );
    let foot = (!c.foot.is_empty()).then(|| {
        let glows = g.glow.map(|g| gauge::colour(if g.step > 2 { ft_plugin_core::protocol::Level::Error } else { ft_plugin_core::protocol::Level::Warning }, t));
        let colour = glows.or(g.halo.map(|level| crate::glow::halo_colour(level, t))).unwrap_or(t.secondary.into());
        div()
            .debug_selector(|| "ft-gauge-foot".into())
            .mt(px(GAP))
            .flex_none()
            .border_t_1()
            .border_color(t.line)
            .pt(px(GAP - 2.0))
            .text_size(px(FOOT_FONT))
            .line_height(px(SMALL))
            .text_color(colour)
            .child(div().w_full().line_clamp(2).child(SharedString::from(c.foot.clone())))
    });
    div().size_full().p(px(PAD)).flex().flex_col().child(head).children(c.lines.iter().map(|l| line(l, t))).children(foot)
}

impl Render for CardWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::of(cx);
        self.backdrop.follow(&t, window);
        let root = div().relative().size_full().overflow_hidden().font_family(UI_FONT).text_color(t.text).child(glass::ground(&t));
        let Some(Says { gauge, since, .. }) = self.host.says() else { return root };
        let Some(card) = &gauge.card else { return root };
        if self.showing.1 != Some(since) {
            self.showing = (self.showing.0 + 1, Some(since));
        }
        self.look_on(cx);
        let says = div().debug_selector(|| "ft-gauge-card".into()).absolute().left_0().size_full().child(says(&gauge, card, &t, window.scale_factor()));
        let says = match self.host.still() {
            true => says.top_0().into_any_element(),
            false => {
                let comes = Animation::new(COMES).with_easing(ease_out_quint());
                says.with_animation(("ft-gauge-comes", self.showing.0), comes, |d, k| d.top(px(-COMES_FROM * (1.0 - k))).opacity(k)).into_any_element()
            }
        };
        root.child(says).child(glass::rim(&t, glass::window_radius(self.rounded.get())))
    }
}
