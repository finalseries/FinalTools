//! What is typed for a plug-in that takes line breaks ([`Scene::takes_lines`]): the box grows with its lines, and a long text
//! that is pasted stands under them as a card, by itself and out of the way of what the person writes about it. A press puts
//! it in the box, to be read and changed; its × takes it away. The plug-in is told all of it as one text.

use ft_common::{tr, trf};
use gpui::{Div, ScrollHandle, Stateful};

use super::*;
use crate::glass::Glassy;

/// The box shows this many lines, and scrolls for more.
pub(super) const MOST_LINES: usize = 6;
pub(super) const LINE: f32 = 28.0;
/// The row of cards under the box.
pub(super) const ROW: f32 = 36.0;
const CARD: f32 = 26.0;
const CARDS: usize = 6;
/// All that is told is at most so long, in bytes: with what JSON adds to it, it fits in one message to the plug-in.
const MOST: usize = 400_000;

/// What is in the box besides what is typed in it.
#[derive(Default)]
pub(super) struct Cards {
    all: Vec<String>,
    /// More did not fit: what is said of it.
    refused: Option<&'static str>,
    scroll: ScrollHandle,
}

/// What a card with `text` says.
fn label(text: &str) -> String {
    let n = text.chars().filter(|c| !c.is_whitespace()).count();
    trf!(zh: ("粘贴的文字 · {} 字", counted(n)), en: ("Pasted text · {} {}", counted(n), if n == 1 { "character" } else { "characters" }))
}

/// `12,345`.
fn counted(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

impl Cards {
    pub(super) fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub(super) fn shows(&self) -> bool {
        self.refused.is_some() || !self.all.is_empty()
    }

    pub(super) fn clear(&mut self) {
        *self = Cards::default();
    }

    pub(super) fn settle(&mut self) {
        self.refused = None;
    }

    /// Keeps `text`, unless that is too much with what is `typed`.
    pub(super) fn add(&mut self, text: String, typed: &str) {
        if !self.hold(vec![text], typed) {
            self.refused = Some(tr!("太长了，没有放进来。", "This text is too long, so it wasn’t added."));
        }
    }

    /// Keeps all of `texts` that are in the box, or leaves them there where that is too much with what is `typed`. Whether there
    /// are more cards now.
    pub(super) fn hold(&mut self, texts: Vec<String>, typed: &str) -> bool {
        self.refused = None;
        if texts.is_empty() {
            return false;
        }
        let long = self.all.iter().chain(&texts).map(String::len).sum::<usize>() + typed.len();
        if long > MOST || self.all.len() + texts.len() > CARDS {
            self.refused = Some(tr!("太长了，收不成卡片，留在输入框里。", "This text is too long for a card, so it stays in the input box."));
            return false;
        }
        self.all.extend(texts);
        self.scroll.scroll_to_item(self.all.len() - 1);
        true
    }

    pub(super) fn pop(&mut self) -> bool {
        self.all.pop().is_some()
    }

    fn take(&mut self, i: usize) -> Option<String> {
        (i < self.all.len()).then(|| self.all.remove(i))
    }

    /// All of it: what was pasted, and what is typed about it.
    pub(super) fn with(&self, typed: &str) -> String {
        let typed = Some(typed).filter(|t| self.all.is_empty() || !t.trim().is_empty());
        self.all.iter().map(String::as_str).chain(typed).collect::<Vec<_>>().join("\n\n")
    }
}

/// The box while it had one line, and what was pasted there with more: where it is, and as it was.
#[derive(Default)]
pub(super) struct Pasted {
    pub text: String,
    pub parts: Vec<crate::text_field::Broken>,
}

impl Pasted {
    /// `text` with the line breaks back in what was pasted, where it is what the box has.
    pub(super) fn restore(&self, text: &str) -> String {
        if text == self.text { self.whole().0 } else { text.to_string() }
    }

    /// The text with all of its line breaks, and where in it is what was pasted, from its start on.
    fn whole(&self) -> (String, Vec<Range<usize>>) {
        let mut parts: Vec<_> = self.parts.iter().collect();
        parts.sort_by_key(|(at, _)| at.start);
        let (mut out, mut done) = (String::new(), 0);
        let mut places = Vec::new();
        for (at, was) in parts {
            out.push_str(&self.text[done..at.start]);
            places.push(out.len()..out.len() + was.len());
            out.push_str(was);
            done = at.end;
        }
        out.push_str(&self.text[done..]);
        (out, places)
    }

    /// The long ones of these that are in `text`, and what else is, unless that is long itself.
    pub(super) fn split(&self, text: &str) -> (Vec<String>, String) {
        let (whole, places) = self.whole();
        // A plug-in is given its text without the keyword and without the blanks at the ends.
        let end = whole.trim_end().len();
        let from = end.checked_sub(text.len()).filter(|from| whole.get(*from..end) == Some(text));
        let (mut long, mut rest, mut done) = (Vec::new(), String::new(), 0);
        for at in places {
            let Some(from) = from else { break };
            let was = whole[at.clone()].trim_matches('\n').trim_end();
            // One that begins the text may have lost its own blanks, and nothing else.
            let lost = at.start < from && !whole[at.start..from.min(at.end)].trim().is_empty();
            if lost || at.end <= from || !crate::text_field::is_long(was) {
                continue;
            }
            rest.push_str(&text[done..at.start.saturating_sub(from)]);
            done = (at.end - from).min(text.len());
            long.push(was.to_string());
        }
        rest.push_str(&text[done..]);
        if !long.is_empty() {
            rest = rest.trim().to_string();
        }
        if crate::text_field::is_long(&rest) {
            long.push(std::mem::take(&mut rest));
        }
        (long, rest)
    }
}

impl InputWindow {
    /// What the plug-in is told: the cards, and what is typed.
    pub(super) fn whole_text(&self, cx: &App) -> String {
        self.cards.with(&self.field.read(cx).committed())
    }

    /// The text is another by the person's hand, or for what they did.
    pub(super) fn text_is(&mut self, text: String) {
        if *self.shared.text.borrow() != text {
            self.entered = false;
            self.shared.acted.set(false);
            self.shared.switched.set(false);
            *self.shared.text.borrow_mut() = text.clone();
            self.host.event(InputEvent::TextChanged(text));
        }
    }

    /// The box has lines from here on, or one.
    pub(super) fn take_lines(&mut self, lines: bool, cx: &mut Context<Self>) {
        if self.field.read(cx).has_lines() == lines {
            return;
        }
        self.field.update(cx, |f, cx| f.set_lines(lines, cx));
        if lines {
            // What was pasted before the plug-in was opened.
            let pasted = std::mem::take(&mut *self.shared.pasted.borrow_mut());
            let (long, rest) = pasted.split(self.field.read(cx).text());
            if self.cards.hold(long, &rest) {
                self.field.update(cx, |f, cx| f.set_text(&rest, cx));
                let entered = self.entered;
                self.text_is(self.whole_text(cx));
                self.entered = entered;
            }
        } else {
            self.cards.clear();
        }
        cx.notify();
    }

    /// The question went: the box is empty for the next, unless that is being typed already.
    pub(super) fn empty_box(&mut self, cx: &mut Context<Self>) {
        if !self.entered && !self.shared.acted.get() || self.field.read(cx).composing() {
            return;
        }
        self.cards.clear();
        self.field.update(cx, |f, cx| f.set_text("", cx));
        self.text_is(String::new());
    }

    fn open_card(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.cards.take(i) {
            self.field.update(cx, |f, cx| f.put_in(&text, cx));
            // The field told of it, or it had no text of its own to tell of.
            self.text_is(self.whole_text(cx));
        }
        window.focus(&self.field.focus_handle(cx), cx);
        cx.notify();
    }

    /// The row of cards.
    pub(super) fn cards(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let card = |(i, text): (usize, &String)| -> Stateful<Div> {
            let label = label(text);
            let theme = *t;
            let open = cx.listener(move |this, _: &gpui::ClickEvent, window, cx| this.open_card(i, window, cx));
            let close = cx.listener(move |this, _: &gpui::ClickEvent, window, cx| {
                this.cards.take(i);
                this.text_is(this.whole_text(cx));
                window.focus(&this.field.focus_handle(cx), cx);
                cx.notify();
            });
            div()
                .id(("ft-card", i))
                .debug_selector(move || format!("ft-card-{i}"))
                .flex_none()
                .h(px(CARD))
                .flex()
                .items_center()
                .rounded(px(glass::ROW_RADIUS))
                .raised(t)
                .text_size(px(SMALL_FONT))
                .text_color(t.text)
                .whitespace_nowrap()
                .child(
                    div()
                        .id(("ft-card-open", i))
                        .h_full()
                        .pl(px(10.0))
                        .pr(px(6.0))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .cursor_pointer()
                        .on_click(open)
                        // Page.
                        .child(div().font_family(GLYPH_FONT).text_color(t.secondary).child("\u{E7C3}"))
                        .child(SharedString::from(label)),
                )
                .child(
                    div()
                        .id(("ft-card-close", i))
                        .debug_selector(move || format!("ft-card-close-{i}"))
                        .h_full()
                        .w(px(24.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(glass::ROW_RADIUS))
                        .cursor_pointer()
                        .hover(move |s| glass::lit(s, &theme, theme.hover))
                        .font_family(GLYPH_FONT)
                        .text_size(px(9.0))
                        .on_click(close)
                        .child("\u{E711}"),
                )
        };
        let cards: Vec<_> = self.cards.all.iter().enumerate().map(card).collect();
        let refused = self.cards.refused.map(|says| div().flex_none().text_size(px(SMALL_FONT)).text_color(t.warning).child(says));
        let cards = div().id("ft-cards").min_w_0().h_full().flex().items_center().gap(px(GAP)).overflow_x_scroll().track_scroll(&self.cards.scroll).children(cards);
        div().w_full().h(px(ROW)).flex_none().flex().items_center().gap(px(GAP)).occlude().child(cards).children(refused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_told_is_what_was_pasted_and_then_what_is_typed() {
        let mut cards = Cards::default();
        assert_eq!(cards.with("a\nb"), "a\nb");
        cards.add("一".into(), "");
        cards.add("二".into(), "");
        assert_eq!((cards.with("问题"), cards.with(" ")), ("一\n\n二\n\n问题".into(), "一\n\n二".into()));
        cards.add("x".repeat(MOST), "");
        assert!(cards.refused.is_some() && cards.all.len() == 2);
        // Several that were in the box already: all of them, or they stay there.
        assert!(!cards.hold(Vec::new(), "") && cards.refused.is_none(), "there is nothing to say of none");
        assert!(!cards.hold(vec!["x".into(); CARDS - 1], "") && cards.all.len() == 2 && cards.refused.is_some());
        assert!(cards.hold(vec!["x".into(); CARDS - 2], "") && cards.all.len() == CARDS && cards.refused.is_none());
        let mut none = Cards::default();
        assert!(!none.hold(vec!["x".into(); CARDS + 1], "") && none.shows(), "said where there is no card too");
        assert_eq!([0, 999, 1_240, 1_234_567].map(counted), ["0", "999", "1,240", "1,234,567"]);
    }

    #[test]
    fn a_card_says_how_much_it_holds() {
        let long = "字 ".repeat(1_240);
        assert_eq!((label("\n一"), label(&long)), ("粘贴的文字 · 1 字".into(), "粘贴的文字 · 1,240 字".into()));
        ft_common::lang::with(ft_common::lang::Lang::En, || {
            assert_eq!((label("\na"), label(&long)), ("Pasted text · 1 character".into(), "Pasted text · 1,240 characters".into()));
        });
    }

    #[test]
    fn what_was_pasted_in_one_line_gets_its_breaks_back() {
        let at = |text: &str, parts: &[(Range<usize>, &str)]| Pasted { text: text.into(), parts: parts.iter().map(|(at, was)| (at.clone(), was.to_string())).collect() };
        // Where it was pasted, not where the same was typed; and the later one first in the box.
        let pasted = at("ai a b c d a b", &[(11..14, "a\nb"), (5..8, "\tb\nc")]);
        assert_eq!(pasted.restore("ai a b c d a b"), "ai a \tb\nc d a\nb");
        assert_eq!(pasted.restore("别的"), "别的");
        let long: String = (0..12).map(|i| format!("    {i}\n")).collect();
        let is = format!("看看 {}", long.replace('\n', " "));
        let pasted = at(&is, &[("看看 ".len()..is.len(), &long)]);
        assert_eq!(pasted.split(pasted.restore(&is).trim()), (vec![long.trim_end().to_string()], "看看".into()));
        // Its own blanks go with it, and those around it stay.
        let is = format!("ai 前 {}后", long.replace('\n', " "));
        let pasted = at(&is, &[("ai 前 ".len()..is.len() - "后".len(), &long)]);
        assert_eq!(pasted.split(&pasted.restore(&is)[3..]), (vec![long.trim_end().to_string()], "前 后".into()));
        // Alone it lost the blanks before its first line, and has them again.
        let is = format!("ai {}", long.replace('\n', " "));
        let pasted = at(&is, &[(3..is.len(), &long)]);
        assert_eq!(pasted.split(long.trim()), (vec![long.trim_end().to_string()], String::new()));
        // The later one stands first and begins as the other does: each is whole, in the order they are read.
        let more = format!("{long}还有\n");
        let is = format!("ai {}{}", more.replace('\n', " "), long.replace('\n', " "));
        let pasted = at(&is, &[(3 + more.len()..is.len(), &long), (3..3 + more.len(), &more)]);
        assert_eq!(pasted.split(pasted.restore(&is)[3..].trim()), (vec![more.trim_end().to_string(), long.trim_end().to_string()], String::new()));
        // It came from somewhere else, or was written before.
        assert_eq!(Pasted::default().split(&long), (vec![long.clone()], String::new()));
        assert_eq!(Pasted::default().split("短"), (Vec::new(), "短".into()));
    }
}
