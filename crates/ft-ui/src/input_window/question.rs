//! A question the program has for the person, in the room of two result lines over the bar: what it is about, and a button for
//! each answer. It takes no key and marks nothing, so what is typed and what Enter does stay as they are (14's REQ-1409).

use gpui::{div, prelude::*, px, Div, ElementId, FontWeight, SharedString, Stateful};

use super::{InputEvent, LINE_HEIGHT};
use crate::bar::MARGIN;
use crate::glass;
use crate::theme::Theme;

/// How many result lines' room it has.
pub const LINES: usize = 2;
pub(super) const HEIGHT: f32 = LINES as f32 * LINE_HEIGHT;
const TITLE: (f32, f32) = (13.0, 18.0);
const NOTE: (f32, f32) = (12.0, 16.0);
const NOTE_LINES: usize = 3;
pub(super) const BUTTON: f32 = 28.0;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Question {
    pub title: String,
    pub note: String,
    /// The last answer could not be taken: why, in the title's place. The note stays, for another try.
    pub failed: Option<String>,
    /// From left to right, the one that is proposed last. A press on one is [`InputEvent::Answered`] with its place.
    pub answers: Vec<String>,
}

/// A button for an answer; the one that is proposed is in the accent.
pub(super) fn button(id: impl Into<ElementId>, label: &str, proposed: bool, t: &Theme) -> Stateful<Div> {
    let theme = *t;
    div()
        .id(id)
        .flex_none()
        .h(px(BUTTON))
        .px(px(10.0))
        .flex()
        .items_center()
        .rounded_full()
        .border_1()
        .text_size(px(NOTE.0))
        .whitespace_nowrap()
        .cursor_pointer()
        .map(|d| match proposed {
            true => d.border_color(t.selected_background).bg(t.selected_background).text_color(t.selected_text).font_weight(FontWeight::SEMIBOLD),
            false => d.border_color(t.edge).text_color(t.text).hover(move |s| glass::lit(s, &theme, theme.hover)),
        })
        .child(SharedString::from(label.to_string()))
}

pub(super) fn draw(q: &Question, t: &Theme, answered: impl Fn(InputEvent) + Clone + 'static) -> Div {
    let last = q.answers.len().saturating_sub(1);
    let answers = q.answers.iter().enumerate().map(|(k, label)| {
        let answered = answered.clone();
        button(("ft-answer", k), label, k == last, t)
            .debug_selector(move || format!("ft-answer/{k}"))
            .on_click(move |_, _, _| answered(InputEvent::Answered(k)))
    });
    let (title, colour) = q.failed.as_ref().map_or((&q.title, t.text), |f| (f, t.warning));
    div()
        .debug_selector(|| "ft-question".into())
        .relative()
        .w_full()
        .h(px(HEIGHT))
        .flex_none()
        .overflow_hidden()
        .flex()
        .items_center()
        .gap(px(14.0))
        .px(px(MARGIN))
        .child(glass::hairline(t, MARGIN).top_0())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().w_full().overflow_hidden().text_ellipsis().whitespace_nowrap().text_size(px(TITLE.0)).line_height(px(TITLE.1)).font_weight(FontWeight::SEMIBOLD).text_color(colour).child(SharedString::from(title.clone())))
                .child(div().debug_selector(|| "ft-question-note".into()).w_full().line_clamp(NOTE_LINES).text_size(px(NOTE.0)).line_height(px(NOTE.1)).text_color(t.secondary).child(SharedString::from(q.note.clone()))),
        )
        .child(div().flex_none().flex().items_center().gap(px(6.0)).children(answers))
}
