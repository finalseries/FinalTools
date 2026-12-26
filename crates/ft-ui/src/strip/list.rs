//! What the strip's capsule opens: what else there is to choose, each with its amount and with what can be done with it.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use ft_plugin_core::strip::{Act, Choice, Item, STEPS};
use gpui::{div, prelude::*, px, App, Context, Div, FontWeight, Hsla, Render, ScrollHandle, SharedString, Window};

use super::slide::Slides;
use super::{glyph, one_line, StripEvent, StripHost};
use crate::glass::{self, Backdrop, Glassy};
use crate::listing;
use crate::theme::{Theme, GLYPH_FONT, UI_FONT};

pub const LIST_WIDTH: f32 = 324.0;
const PAD: f32 = 8.0;
const TITLE: f32 = 26.0;
const ITEM: f32 = 44.0;
const AMOUNT: f32 = 22.0;
const GAP: f32 = 4.0;
/// The widest a button is: two of them leave room for the title.
const BUTTON: f32 = 104.0;
/// It scrolls from this height on.
const MOST: f32 = 340.0;

fn item_height(i: &Item) -> f32 {
    ITEM + if i.amount.is_some() { AMOUNT } else { 0.0 }
}

/// How high the list is with these, in logical units.
pub fn list_height(c: &Choice) -> f32 {
    let items: f32 = c.items.iter().map(|i| item_height(i) + GAP).sum();
    let title = if c.title.is_empty() { 0.0 } else { TITLE };
    (2.0 * PAD + title + items - GAP).clamp(2.0 * PAD + ITEM, MOST)
}

pub struct ListWindow {
    host: Rc<dyn StripHost>,
    rounded: Rc<Cell<bool>>,
    slides: Slides,
    /// The amounts let go of on the strip that came then: they stay until the plug-in says how it is.
    set: (Option<Instant>, HashMap<String, u16>),
    scroll: ScrollHandle,
    backdrop: Backdrop,
}

impl ListWindow {
    pub(super) fn new(host: Rc<dyn StripHost>, rounded: Rc<Cell<bool>>) -> ListWindow {
        ListWindow { host, rounded, slides: Slides::default(), set: Default::default(), scroll: ScrollHandle::new(), backdrop: Backdrop::default() }
    }

    #[cfg(test)]
    pub(super) fn bars(&self) -> Vec<String> {
        self.slides.names()
    }

    fn item(&self, i: &Item, plugin: &str, came: Instant, colour: Hsla, t: &Theme, cx: &mut Context<Self>) -> Div {
        let mark = i.on.then(|| {
            let check = glyph(ft_plugin_core::strip::Icon::Check);
            div().flex_none().font_family(GLYPH_FONT).text_size(px(11.0)).text_color(t.mark).child(check)
        });
        let buttons = i.buttons.iter().map(|b| {
            let name = format!("ft-strip-{}-{}", i.id, b.id);
            let (host, plugin, act) = (self.host.clone(), plugin.to_string(), Act::ItemPressed { item: i.id.clone(), button: b.id.clone() });
            div()
                .id(SharedString::from(name.clone()))
                .debug_selector(move || name)
                .flex_none()
                .max_w(px(BUTTON))
                .h(px(24.0))
                .px(px(9.0))
                .flex()
                .items_center()
                .rounded_full()
                .raised(t)
                .text_size(px(11.5))
                .cursor_pointer()
                .hover(|s| glass::lit(s, t, t.raised_hover))
                .on_click(move |_, _, _| host.event(StripEvent::Did { plugin: plugin.clone(), act: act.clone() }))
                .child(one_line(b.label.clone()))
        });
        let head = div()
            .h(px(ITEM))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().flex().items_center().gap(px(6.0)).child(one_line(i.title.clone()).text_size(px(13.0)).when(i.on, |d| d.font_weight(FontWeight::SEMIBOLD))).children(mark))
                    .when(!i.detail.is_empty(), |d| d.child(one_line(i.detail.clone()).text_size(px(11.0)).text_color(t.secondary))),
            )
            .children(buttons);
        let amount = i.amount.as_ref().map(|a| {
            let value = self.set.1.get(&i.id).copied().unwrap_or(a.value);
            let (view, host, plugin, id) = (cx.entity().downgrade(), self.host.clone(), plugin.to_string(), i.id.clone());
            let told = move |part: f32, done: bool, cx: &mut App| {
                let value = (part * f32::from(STEPS)).round() as u16;
                let _ = view.update(cx, |this, cx| {
                    if this.set.0 != Some(came) {
                        this.set = (Some(came), HashMap::new());
                    }
                    this.set.1.insert(id.clone(), value);
                    cx.notify();
                });
                host.event(StripEvent::Did { plugin: plugin.clone(), act: Act::ItemSet { item: id.clone(), value, done } });
            };
            let name = format!("ft-strip-amount-{}", i.id);
            let bar = self.slides.bar(&i.id, f32::from(value) / f32::from(STEPS), true, colour, t, told).debug_selector(move || name);
            let says = (!a.text.is_empty()).then(|| div().flex_none().min_w(px(40.0)).flex().justify_end().text_size(px(11.0)).text_color(t.secondary).child(SharedString::from(a.text.clone())));
            div().h(px(AMOUNT - 8.0)).flex_none().flex().items_center().gap(px(10.0)).child(bar).children(says)
        });
        div().h(px(item_height(i))).flex_none().px(px(10.0)).flex().flex_col().rounded(px(glass::ROW_RADIUS)).when(i.on, |d| d.raised(t)).child(head).children(amount)
    }
}

impl Render for ListWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::of(cx);
        self.backdrop.follow(&t, window);
        let root = div().relative().size_full().font_family(UI_FONT).text_color(t.text).child(glass::ground(&t));
        let Some(shown) = self.host.shown() else { return root };
        self.slides.drawn_anew();
        let strip = shown.strip.clone();
        let Some(choice) = strip.choice.as_ref() else { return root };
        if self.set.0.is_some_and(|came| came != shown.came) && choice.items.iter().all(|i| self.slides.held(&i.id).is_none()) {
            self.set = Default::default();
        }
        let items: Vec<_> = choice.items.iter().map(|i| self.item(i, &shown.plugin, shown.came, shown.colour(&t), &t, cx)).collect();
        let title = (!choice.title.is_empty())
            .then(|| div().h(px(TITLE)).flex_none().px(px(10.0)).flex().items_center().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(t.secondary).child(SharedString::from(choice.title.clone())));
        let list = div().id("ft-strip-list").debug_selector(|| "ft-strip-list".into()).size_full().overflow_y_scroll().track_scroll(&self.scroll).flex().flex_col().gap(px(GAP)).children(items);
        root.child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .p(px(PAD))
                .flex()
                .flex_col()
                .children(title)
                .child(div().relative().flex_1().min_h_0().child(list).child(listing::bar_of_scroll(self.scroll.clone(), &t))),
        )
        .child(self.slides.follows())
        .child(glass::rim(&t, glass::window_radius(self.rounded.get())))
    }
}
