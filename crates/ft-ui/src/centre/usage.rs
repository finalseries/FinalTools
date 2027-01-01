//! What 运行状态 draws of its own (04-preferences' REQ-461, REQ-463): whether all is well, what the program and its plug-ins use
//! with the last minute of it, and where something stands between normal and unhealthy.

use ft_plugin_core::protocol::Level;

use super::shop::cut;
use super::*;
use crate::gauge;

const PAD: f32 = 14.0;
/// How high the minute is drawn, and the least a bar shows of a use that is none.
const COURSE: f32 = 84.0;
const LEAST: f32 = 2.0;
/// The bar of the shares, and the one with the three zones.
const SHARES: f32 = 12.0;
const ZONES: f32 = 10.0;
/// Between two parts of a bar.
const APART: f32 = 2.0;
const KNOB: f32 = 16.0;
/// A colour's mark beside what it stands for.
const MARK: f32 = 8.0;

/// Whether a thing is well, in a sentence.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Verdict {
    /// None where that cannot be said now.
    pub level: Option<Level>,
    pub title: String,
    pub note: String,
}

/// The part one thing has in what all of them use.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Share {
    /// Which of the colours is its own, as long as the page shows; none is for the rest together.
    pub colour: Option<usize>,
    pub name: String,
    pub value: String,
    /// In thousandths of all.
    pub part: u32,
}

/// How many colours there are for [`Share::colour`].
pub const COLOURS: usize = 7;

/// What is used at a moment, and over the last minute.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// A bar of the minute is chosen: [`Event::Choose`]. The arrows go from one to the next.
    pub id: Id,
    /// What is measured: a choice of a few ([`Event::Choose`] of its own number).
    pub kinds: Option<(Id, Vec<String>, usize)>,
    pub total: String,
    pub note: String,
    pub shares: Vec<Share>,
    /// How many bars there is room for; those there are stand at the end, the newest last, in thousandths of the highest. One
    /// without a number could not be read.
    pub room: usize,
    pub bars: Vec<Option<u32>>,
    pub chosen: Option<usize>,
    /// What is shown while none is chosen was read after the last bar: it stands behind that one, and choosing the one behind leads
    /// back to it.
    pub is_past: bool,
    /// What the highest one is, and which moment is shown.
    pub peak: String,
    pub when: String,
    /// Back to what is now.
    pub back: Option<Button>,
}

/// Where something stands between normal, high and unhealthy.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Zones {
    /// From nothing to three times the limit, in thousandths, and which of the three that is: a border is not told from just past it
    /// in thousandths. None where it is not known or not judged now.
    pub at: Option<(u32, usize)>,
    pub names: [String; 3],
    /// Under the two borders: the limit, and twice that.
    pub borders: [String; 2],
}

/// The colour of one thing among others. They are told apart with any kind of sight, next to each other in this order.
fn of_share(colour: Option<usize>, t: &Theme) -> Hsla {
    const LIGHT: [u32; COLOURS] = [0x257de0, 0xf47230, 0x00b894, 0xf2a600, 0xee7fac, 0x008a17, 0x6a4ce2];
    const DARK: [u32; COLOURS] = [0x338ced, 0xe76624, 0x00a888, 0xd28e05, 0xe24d8b, 0x0aac23, 0x9887ef];
    match colour {
        Some(k) if k < COLOURS => gpui::rgb(if t.dark { DARK[k] } else { LIGHT[k] }).into(),
        _ => Hsla::from(t.secondary).opacity(0.55),
    }
}

/// The glyph that says the same as the colour of `level`.
fn glyph_of(level: Option<Level>) -> &'static str {
    match level {
        // CheckMark, Important, Cancel, More.
        Some(Level::Info) => "\u{E73E}",
        Some(Level::Warning) => "\u{E8C9}",
        Some(Level::Error) => "\u{E711}",
        None => "\u{E712}",
    }
}

fn level_colour(level: Option<Level>, t: &Theme) -> Hsla {
    level.map_or(t.secondary.into(), |l| gauge::colour(l, t))
}

/// How something stands: a small mark before what says so.
pub(super) fn mark(level: Option<Level>, t: &Theme) -> Div {
    div().flex_none().size(px(MARK)).rounded_full().map(|d| if level.is_some() { d.bg(level_colour(level, t)) } else { d.border_1().border_color(t.secondary) })
}

fn card(look: &Look) -> Div {
    div().w_full().p(px(PAD)).flex().flex_col().gap(px(12.0)).rounded(px(glass::CARD_RADIUS)).raised(&look.t)
}

/// A part of a bar `high` units high, which is round where the bar ends.
fn ends(d: Div, first: bool, last: bool, high: f32) -> Div {
    d.when(first, |d| d.rounded_l(px(high / 2.0))).when(last, |d| d.rounded_r(px(high / 2.0)))
}

fn small(text: &str, t: &Theme) -> Div {
    div().text_size(px(NOTE)).line_height(px(NOTE_LINE)).text_color(t.secondary).child(shared(text))
}

impl Centre {
    pub(super) fn verdict(&self, v: &Verdict, look: &Look) -> AnyElement {
        let t = look.t;
        let colour = level_colour(v.level, &t);
        let sign = div().flex_none().size(px(34.0)).rounded_full().flex().items_center().justify_center().border_2().border_color(colour).child(Self::glyph(glyph_of(v.level), 14.0).text_color(colour));
        let note = (!v.note.is_empty()).then(|| small(&v.note, &t));
        card(look)
            .debug_selector(|| "ft-verdict".into())
            .flex_row()
            .items_center()
            .child(sign)
            .child(div().flex_1().min_w_0().child(div().text_size(px(17.0)).line_height(px(24.0)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(shared(&v.title))).children(note))
            .into_any_element()
    }

    pub(super) fn usage(&mut self, u: &Usage, look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let kinds = u.kinds.as_ref().map(|(id, names, chosen)| self.segments(*id, names, Some(*chosen), false, look));
        let head = div()
            .w_full()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().debug_selector(|| "ft-usage-total".into()).text_size(px(28.0)).line_height(px(36.0)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(shared(&u.total)))
                    .child(small(&u.note, &t)),
            )
            .children(kinds.map(|k| div().flex_none().child(k)));
        let all: u32 = u.shares.iter().map(|s| s.part).sum();
        let shares = (!u.shares.is_empty()).then(|| {
            let last = u.shares.iter().filter(|s| s.part > 0).count().saturating_sub(1);
            let parts = u.shares.iter().filter(|s| s.part > 0).enumerate().map(|(i, s)| ends(div(), i == 0, i == last, SHARES).h_full().min_w(px(3.0)).flex_basis(px(0.0)).bg(of_share(s.colour, &t)).map(|mut d| {
                d.style().flex_grow = Some(s.part as f32 / all.max(1) as f32);
                d
            }));
            let named = u.shares.iter().map(|s| {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(div().flex_none().size(px(MARK)).rounded(px(2.0)).bg(of_share(s.colour, &t)))
                    .child(div().text_color(t.text).child(shared(&s.name)))
                    .child(div().text_color(t.secondary).child(shared(&s.value)))
            });
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(div().debug_selector(|| "ft-usage-shares".into()).w_full().h(px(SHARES)).flex().flex_row().gap(px(APART)).children(parts))
                .child(div().w_full().flex().flex_row().flex_wrap().gap_x(px(16.0)).gap_y(px(4.0)).text_size(px(NOTE)).line_height(px(NOTE_LINE)).children(named))
        });
        let back = u.back.as_ref().map(|b| div().flex_none().children(self.buttons_as(std::slice::from_ref(b), Kind::Small, look, window, cx)));
        let foot = div().w_full().h(px(CARD_BUTTON)).flex().flex_row().items_center().gap(px(8.0)).child(div().flex_1().min_w_0().child(cut(&u.when).text_size(px(NOTE)).line_height(px(NOTE_LINE)).text_color(t.secondary))).children(back);
        card(look).debug_selector(|| "ft-usage".into()).child(head).children(shares).child(self.minute(u, look)).child(foot).into_any_element()
    }

    /// The last minute, a bar for each reading.
    fn minute(&self, u: &Usage, look: &Look) -> AnyElement {
        let t = look.t;
        let (id, count, chosen) = (u.id, u.bars.len(), u.chosen);
        let empty = u.room.saturating_sub(count);
        let plain = (0..empty).map(|_| div().flex_1().h_full().flex().items_end().child(div().w_full().h(px(LEAST)).rounded(px(1.0)).bg(t.blank)).into_any_element());
        let bars = u.bars.iter().enumerate().map(|(i, high)| {
            let host = self.host.clone();
            let lit = chosen.is_none_or(|c| c == i);
            let (high, colour) = match high {
                Some(h) => ((COURSE * *h as f32 / 1000.0).max(LEAST), look.accent),
                None => (LEAST, t.blank),
            };
            // The whole height is pressed, not only the bar.
            div()
                .id(("ft-minute", i))
                .debug_selector(move || format!("ft-minute-{id}-{i}"))
                .flex_1()
                .h_full()
                .flex()
                .items_end()
                .rounded(px(3.0))
                .cursor_pointer()
                .hover(|s| glass::lit(s, &t, look.hover))
                .on_click(move |_, _, _| host.event(Event::Choose(id, i)))
                .child(div().w_full().h(px(high)).rounded_t(px(3.0)).bg(if lit { colour } else { colour.opacity(0.38) }))
                .into_any_element()
        });
        let host = self.host.clone();
        let accent = look.accent;
        let now = if u.is_past { count } else { count.saturating_sub(1) };
        let drawn = div()
            .id(("ft-minute-all", id as usize))
            .debug_selector(move || format!("ft-item-{id}"))
            .tab_index(0)
            .w_full()
            .h(px(COURSE + 4.0))
            .p(px(1.0))
            .border_1()
            .border_color(gpui::transparent_black())
            .rounded(px(6.0))
            .focus_visible(move |s| s.border_color(accent))
            .on_key_down(move |event: &KeyDownEvent, _, cx| {
                if event.keystroke.modifiers.modified() || count == 0 {
                    return;
                }
                let at = chosen.unwrap_or(now);
                let to = match event.keystroke.key.as_str() {
                    "left" => at.saturating_sub(1),
                    "right" => (at + 1).min(now),
                    "home" => 0,
                    "end" => now,
                    _ => return,
                };
                cx.stop_propagation();
                host.event(Event::Choose(id, to));
            })
            .flex()
            .flex_row()
            .items_end()
            .gap(px(APART))
            .children(plain.chain(bars));
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(small(&u.peak, &t))
            .child(drawn)
            .child(div().w_full().h(px(1.0)).bg(t.line))
            .into_any_element()
    }

    pub(super) fn zones(&self, z: &Zones, look: &Look) -> AnyElement {
        let t = look.t;
        let colours = [Level::Info, Level::Warning, Level::Error].map(|l| gauge::colour(l, &t));
        let third = |d: Div| d.flex_1().min_w_0();
        let bar = colours.iter().enumerate().map(|(i, c)| ends(third(div()), i == 0, i == 2, ZONES).h_full().bg(c.opacity(if z.at.is_some() { 0.85 } else { 0.3 })));
        let names = z.names.iter().map(|n| third(div()).text_center().child(cut(n)));
        let knob = z.at.map(|at| {
            let (at, zone) = (at.0.min(1000) as f32 / 1000.0, at.1.min(2));
            div()
                .debug_selector(|| "ft-zones-at".into())
                .absolute()
                .top(px((ZONES - KNOB) / 2.0))
                .left(relative(at))
                .ml(px(-KNOB / 2.0))
                .size(px(KNOB))
                .rounded_full()
                .border_2()
                .border_color(t.background)
                .bg(colours[zone])
        });
        let border = |at: f32, text: &str| div().absolute().top_0().left(relative(at)).ml(px(-60.0)).w(px(120.0)).text_center().child(shared(text));
        let words = |d: Div| d.w_full().text_size(px(NOTE)).line_height(px(NOTE_LINE)).text_color(t.secondary);
        card(look)
            .debug_selector(|| "ft-zones".into())
            .gap(px(6.0))
            .child(words(div()).flex().flex_row().children(names))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(ZONES))
                    .my(px(3.0))
                    .child(div().size_full().flex().flex_row().gap(px(APART)).children(bar))
                    .children(knob),
            )
            .child(words(div()).relative().h(px(NOTE_LINE)).child(border(1.0 / 3.0, &z.borders[0])).child(border(2.0 / 3.0, &z.borders[1])))
            .into_any_element()
    }
}
