//! An option that says what it is for and what it costs, all of it to be read without a press.

use super::*;

const DOT: f32 = 16.0;

/// One option of a [`Set::Offers`].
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
    /// What stands on an option's line: the mark of the one chosen, what the option is called, and what is to be known of it.
    pub(super) fn offer(o: &Offer, chosen: bool, off: bool, look: &Look) -> [AnyElement; 2] {
        let t = look.t;
        let small = |text: &str| div().text_size(px(NOTE)).line_height(px(NOTE_LINE)).child(shared(text));
        let bead = |colour: Hsla| div().size(px(6.0)).rounded_full().bg(colour);
        let dot = div()
            .size(px(DOT))
            .mt(px(2.0))
            .self_start()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .map(|d| match (chosen, off) {
                (true, false) => d.accented(&t).border_color(look.accent).child(bead(look.on_accent)),
                (true, true) => d.border_color(t.disabled).child(bead(t.disabled.into())),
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
            .child(div().text_color(if off { t.disabled } else { t.text }).when(chosen, |d| d.font_weight(FontWeight::SEMIBOLD)).child(shared(&o.label)))
            .children(mark)
            .children((!o.cost.is_empty()).then(|| small(&o.cost).ml_auto().text_color(t.secondary)));
        let says = (!o.text.is_empty()).then(|| small(&o.text).w_full().text_color(t.secondary));
        [dot.into_any_element(), div().flex_1().min_w_0().flex().flex_col().gap(px(1.0)).child(head).children(says).into_any_element()]
    }
}
