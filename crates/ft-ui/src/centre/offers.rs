//! A choice whose options each say what they are for and what they cost: a card with a row for each, all of it to be
//! read without a press.

use super::*;

const DOT: f32 = 16.0;

/// One option of an [`Item::Offers`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Offer {
    pub label: String,
    /// A word beside the label that sets it apart from the others, such as 推荐; empty for the rest.
    pub mark: String,
    /// What it costs, at the row's end.
    pub cost: String,
    /// What it does. It wraps.
    pub text: String,
}

impl Centre {
    pub(super) fn offers(&self, id: Id, offers: &[Offer], selected: Option<usize>, enabled: bool, look: &Look) -> AnyElement {
        let t = look.t;
        let made = offers.iter().enumerate().map(|(i, o)| {
            let (host, chosen) = (self.host.clone(), selected == Some(i));
            let named = ("ft-offer", (id as usize) << 8 | i);
            let first = if enabled { t.text } else { t.disabled };
            let small = |text: &str| div().text_size(px(NOTE)).line_height(px(NOTE_LINE)).child(shared(text));
            let dot = div()
                .size(px(DOT))
                .mt(px(2.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_1()
                .map(|d| match (chosen, enabled) {
                    (true, true) => d.accented(&t).border_color(look.accent).child(div().size(px(6.0)).rounded_full().bg(look.on_accent)),
                    (true, false) => d.border_color(t.disabled).child(div().size(px(6.0)).rounded_full().bg(t.disabled)),
                    (false, _) => d.border_color(t.edge),
                });
            let mark = (!o.mark.is_empty()).then(|| small(&o.mark).flex_none().px(px(7.0)).rounded_full().border_1().border_color(t.edge).text_color(t.secondary));
            let head = div()
                .w_full()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_x(px(8.0))
                .child(div().text_color(first).when(chosen, |d| d.font_weight(FontWeight::SEMIBOLD)).child(shared(&o.label)))
                .children(mark)
                .children((!o.cost.is_empty()).then(|| small(&o.cost).ml_auto().text_color(t.secondary)));
            // Room for the keyboard's border around it, outside the card's text edge.
            let row = if enabled { pressable(named, look, move |_| host.event(Event::Choose(id, i))).hover(|s| glass::lit(s, &t, look.hover)) } else { div().id(named) }
                .debug_selector(move || format!("ft-option-{id}-{i}"))
                .w_full()
                .px(px(CARD_PAD - 5.0))
                .py(px(8.0))
                .flex()
                .flex_row()
                .gap(px(10.0))
                .rounded(px(glass::ROW_RADIUS))
                .border_1()
                .border_color(gpui::transparent_black())
                .child(dot)
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.0)).child(head).child(small(&o.text).w_full().text_color(t.secondary)));
            div().relative().w_full().px(px(4.0)).py(px(2.0)).when(i > 0, |d| d.child(glass::hairline(&t, CARD_PAD).top_0())).child(row)
        });
        div().debug_selector(move || format!("ft-item-{id}")).w_full().flex().flex_col().py(px(2.0)).rounded(px(glass::CARD_RADIUS)).raised(&t).children(made).into_any_element()
    }
}
