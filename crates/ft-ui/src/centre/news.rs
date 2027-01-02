//! What is new, as the store shows it: one large card of several at a time with the row of them all under it, the same
//! cards small and side by side, what goes together, and the parts of the page that tells what a feature changed.
//!
//! A card has two colours of its own, the same in the light theme and the dark one. Under high contrast it has the
//! system's, and its picture stands beside the words instead of running out under them.
//!
//! The large card goes on to the next by itself ([`Turns`]) while nobody is at it. Pictures of cards come and go as they
//! do, so each leaves GPUI's atlas once it is not drawn any more.

use std::cell::Cell as Kept;
use std::collections::HashSet;
use std::time::{Duration, Instant};

use gpui::{img, linear_color_stop, linear_gradient, ImageSource, Img, MouseMoveEvent, ObjectFit, Task};

use super::goods::{columns, Heads};
use super::*;
use crate::pace::{Move, Moves};

/// The large card, how round it is, and the most of it its picture takes, which has this shape.
const HIGH: f32 = 300.0;
const ROUND: f32 = 18.0;
const COVER: (f32, f32) = (414.0, 300.0);
/// The part of its width over which the picture comes out of the card's colour.
const FADE: f32 = 0.15;
/// In a narrow window the picture is over the words, which have at least so much room: a card with fewer of them is as
/// high as the others.
const OVER: f32 = 190.0;
const WORDS: f32 = 206.0;
/// The card that opens a page.
const OPENS: f32 = 270.0;
/// Between two large cards on their way.
const APART: f32 = 14.0;
/// How long each stays, and how long the next takes to come.
const STAYS: Duration = Duration::from_secs(5);
const COMES: Duration = Duration::from_millis(420);
/// The title: where it fits on two lines, and where it is long.
const TITLE: (f32, f32) = (27.0, 34.0);
const TITLE_LONG: (f32, f32) = (22.0, 28.0);
const FACE: f32 = 40.0;
/// One of the row of icons, its picture, and the mark of what is new on it.
const SPOT: f32 = 38.0;
const SPOT_ICON: f32 = 30.0;
/// The picture of a small card, and the icon beside it.
const SMALL_HIGH: f32 = 172.0;
const SMALL_ICON: f32 = 60.0;
/// What goes together: the least height of the card and how round it is, the icons after its words, and the most of them.
const SET: f32 = 64.0;
const SET_ROUND: f32 = 14.0;
const SET_ICON: f32 = 28.0;
const SET_ICONS: usize = 5;
/// The picture beside what is told.
const SHOWN: (f32, f32) = (TOLD_SHAPE.0 as f32, TOLD_SHAPE.1 as f32);
/// The shape of the picture of a [`Told`].
pub const TOLD_SHAPE: (u32, u32) = (372, 210);
/// The one key of the large card: the keyboard stays on it whichever it is.
pub(super) const BOARD: &str = "board";

/// A picture and the colours around it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cover {
    pub picture: Option<Picture>,
    pub ground: [u8; 3],
    pub ink: [u8; 3],
}

/// Something new, on a card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tale {
    /// What tells it from the others.
    pub key: String,
    pub cover: Cover,
    /// What kind of new it is, and whether it is the kind its icon has a mark for.
    pub mark: String,
    pub fresh: bool,
    /// Beside that.
    pub when: String,
    /// A title of two clauses has them on a line each: what is left of a `，` ends with it.
    pub title: String,
    /// Under it, one of the two.
    pub line: String,
    pub points: Vec<String>,
    pub picture: Option<Picture>,
    pub name: String,
    pub end: Option<Act>,
    /// What a press leads to, after the button.
    pub more: String,
}

/// Large cards of which one shows, and the row of their icons. A press on the card is [`Event::Select`], on its button
/// [`Event::Press`]; going to another, by its icon, by the arrows or by itself, is [`Event::Choose`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Board {
    pub id: Id,
    pub tales: Vec<Tale>,
    pub shown: usize,
    /// At the end of the row: what leads to all of them.
    pub all: Option<Button>,
}

/// Things that go together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Together {
    pub key: String,
    pub title: String,
    pub line: String,
    pub ground: [u8; 3],
    pub ink: [u8; 3],
    pub pictures: Vec<Option<Picture>>,
}

/// One thing that is told, with a picture of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Told {
    pub title: String,
    pub text: String,
    /// The picture there is or is to come.
    pub shown: Option<Option<Picture>>,
}

/// The large card in hand.
#[derive(Default)]
pub(super) struct Turns {
    /// The one that shows, by its key, and how often another has come.
    shown: Option<String>,
    times: usize,
    /// The one it came after, by its key, from which side it comes, and when that began.
    came: Option<(String, bool, Instant)>,
    /// Until the next comes.
    waits: Option<Task<()>>,
    /// The keyboard is on it or on the row under it, wherever there.
    within: Option<FocusHandle>,
    /// The pointer is on the page.
    over: bool,
    /// The window had the pointer when it was last on the move: that it left is told by the window alone, no event comes.
    inside: bool,
    /// Where it was last drawn.
    place: Rc<Kept<Bounds<Pixels>>>,
}

/// The pictures of cards, each as it was made for its box, by what it was made of and the box's size: those drawn now, and
/// those of the frame before. No others are kept.
#[derive(Default)]
pub(super) struct Covers {
    now: HashMap<(ImageId, u32, u32), Picture>,
    before: HashMap<(ImageId, u32, u32), Picture>,
    /// The small cards in sight, as the host was told.
    seen: Rc<RefCell<HashSet<(Id, usize)>>>,
    /// The small cards there are in this frame.
    there: HashSet<(Id, usize)>,
}

impl Covers {
    /// The picture that fills a box of this size.
    fn drawn(&mut self, picture: &Picture, (wide, high): (f32, f32), scale: f32) -> Img {
        let (w, h) = ((wide * scale).round() as u32, (high * scale).round() as u32);
        let key = (picture.0.id, w, h);
        let made = self.now.entry(key).or_insert_with(|| self.before.get(&key).cloned().unwrap_or_else(|| picture.filling(w, h)));
        img(ImageSource::Render(made.0.clone()))
    }

    /// The frame is made: what was drawn before and is not now leaves the atlas. The small cards that were in sight and are
    /// no longer there at all.
    pub(super) fn finish_frame(&mut self, window: &mut Window) -> Vec<(Id, usize)> {
        for picture in std::mem::replace(&mut self.before, std::mem::take(&mut self.now)).into_values() {
            if !self.before.values().any(|p| *p == picture) {
                let _ = window.drop_image(picture.0);
            }
        }
        let there = std::mem::take(&mut self.there);
        self.seen.borrow_mut().extract_if(|card| !there.contains(card)).collect()
    }

    /// The page is another: its cards are seen anew.
    pub(super) fn page_turned(&mut self) {
        self.seen = Rc::default();
    }
}

impl Turns {
    /// The page is another: the card that shows when it comes back was there all along.
    pub(super) fn page_turned(&mut self) {
        (self.shown, self.came, self.waits) = (None, None, None);
    }
}

fn colour([r, g, b]: [u8; 3]) -> gpui::Rgba {
    gpui::rgb(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b))
}

/// The colours on a ground of its own: everything drawn with them is in its ink.
fn on(look: &Look, ground: [u8; 3], ink: [u8; 3]) -> Look {
    if look.t.high_contrast {
        return *look;
    }
    let (ground, ink) = (colour(ground), colour(ink));
    let part = |much: f32| Hsla::from(ink).opacity(much);
    let t = Theme {
        background: ground,
        text: ink,
        secondary: part(0.84).into(),
        mark: ink,
        selected_background: ink,
        selected_text: ground,
        disabled: part(0.6).into(),
        raised: part(0.16),
        hover: part(0.10),
        raised_hover: part(0.24),
        edge: part(0.20),
        glint: gpui::transparent_black(),
        line: part(0.24),
        blank: part(0.18),
        accent: (ink.into(), ink.into()),
        ..look.t
    };
    Look::of(t)
}

/// The card's own colour, or under high contrast an outline.
fn ground(d: Div, look: &Look) -> Div {
    let t = look.t;
    d.bg(t.background).text_color(t.text).when(t.high_contrast, |d| d.border_1().border_color(t.edge))
}

/// Whether the card at `to` comes from the right after the one at `from`, of `many`.
fn forward(from: usize, to: usize, many: usize) -> bool {
    let back_round = many > 2 && from == 0 && to == many - 1;
    (from + 1) % many == to || (to > from && !back_round)
}

/// The lines a title has when each clause has one.
fn clauses(title: &str) -> Vec<&str> {
    title.split_inclusive('，').collect()
}

/// The largest the title may be for its clauses to stand on two lines so wide.
fn title_size(title: &str, wide: f32) -> (f32, f32) {
    // A little room: a line does not break within a word.
    let lines: f32 = clauses(title).iter().map(|c| (about_wide(c) * TITLE.0 / FONT * 1.08 / wide).ceil()).sum();
    if lines <= 2.0 { TITLE } else { TITLE_LONG }
}

impl Centre {
    /// The mark and what is beside it.
    fn mark(tale: &Tale, name: bool, look: &Look) -> Div {
        let t = look.t;
        let after = if name { &tale.name } else { &tale.when };
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .text_size(px(NOTE))
            .line_height(px(NOTE_LINE))
            .child(div().flex_none().px(px(8.0)).rounded_full().bg(t.blank).when(t.high_contrast, |d| d.border_1().border_color(t.edge)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(shared(&tale.mark)))
            .child(shop::cut(after).text_color(t.secondary))
    }

    fn points(points: &[String], look: &Look) -> Div {
        let t = look.t;
        // CheckMark.
        let made = points.iter().map(|p| div().w_full().flex().flex_row().items_start().gap(px(8.0)).child(Self::glyph("\u{E73E}", 11.0).flex_none().line_height(px(LINE)).text_color(t.secondary)).child(div().flex_1().min_w_0().child(shared(p))));
        div().w_full().flex().flex_col().gap(px(2.0)).children(made)
    }

    /// The picture on a card `wide` and `high`, at its right, out of the card's colour. `round` are the corners of the card it
    /// lies in.
    fn cover(&mut self, cover: &Cover, (wide, high): (f32, f32), fades: bool, look: &Look, scale: f32) -> Div {
        let picture = cover.picture.as_ref().map(|p| self.covers.drawn(p, (wide, high), scale).size_full().object_fit(ObjectFit::Cover));
        let from = Hsla::from(look.t.background);
        let fade = (fades && !look.t.high_contrast && picture.is_some()).then(|| div().absolute().left_0().top_0().h_full().w(relative(FADE)).bg(linear_gradient(90.0, linear_color_stop(from, 0.0), linear_color_stop(from.opacity(0.0), 1.0))));
        div().relative().flex_none().w(px(wide)).h(px(high)).children(picture.map(|p| p.rounded_r(px(ROUND - 1.0)).when(!fades, |p| p.rounded_t(px(ROUND - 1.0)).rounded_b(px(0.0))))).children(fade)
    }

    /// A large card as it is drawn: its picture at the right of its words, or over them where there is no room for both.
    /// `act` is its button. One that `opens` a page says its line whatever else it has.
    fn large(&mut self, tale: &Tale, wide: f32, opens: bool, act: Option<AnyElement>, look: &Look, scale: f32) -> Div {
        let t = look.t;
        let beside = columns(wide) > 1;
        let high = if opens { OPENS } else { HIGH };
        let cover = (COVER.0 * high / COVER.1).min(wide * 0.6);
        let room = if beside { wide - cover - 26.0 } else { wide - 44.0 };
        let size = title_size(&tale.title, room);
        let title = clauses(&tale.title).into_iter().map(|c| div().child(shared(c)));
        let foot = (!opens).then(|| {
            div()
                .w_full()
                .mt_auto()
                .pt(px(12.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(shop::tile(tale.picture.as_ref(), FACE, look, scale))
                .child(shop::cut(&tale.name).font_weight(FontWeight::SEMIBOLD))
                .children(act)
                .children((!tale.more.is_empty()).then(|| {
                    // ChevronRight.
                    div().flex_none().flex().flex_row().items_center().gap(px(4.0)).text_size(px(NOTE)).line_height(px(NOTE_LINE)).whitespace_nowrap().child(shared(&tale.more)).child(Self::glyph("\u{E76C}", 9.0))
                }))
        });
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .map(|d| if beside { d.pl(px(26.0)).py(px(22.0)) } else { d.px(px(22.0)).py(px(16.0)).when(!opens, |d| d.min_h(px(WORDS))) })
            .child(Self::mark(tale, false, look))
            .child(div().w_full().mt(px(6.0)).text_size(px(size.0)).line_height(px(size.1)).font_weight(FontWeight::BOLD).children(title))
            .child(div().w_full().mt(px(8.0)).text_color(t.secondary).map(|d| if tale.points.is_empty() || opens { d.text_size(px(14.0)).line_height(px(21.0)).child(shared(&tale.line)) } else { d.child(Self::points(&tale.points, look)) }))
            .children(foot);
        let base = ground(div(), look).relative().w(px(wide)).flex_none().rounded(px(ROUND)).overflow_hidden().flex();
        if beside {
            base.flex_row().items_start().min_h(px(high)).child(words.min_h(px(high))).child(self.cover(&tale.cover, (cover, high), true, look, scale))
        } else {
            base.flex_col().child(self.cover(&tale.cover, (wide, OVER), false, look, scale)).child(words)
        }
    }

    /// The card that says what a page is about.
    pub(super) fn opening(&mut self, tale: &Tale, look: &Look, window: &Window) -> AnyElement {
        let look = on(look, tale.cover.ground, tale.cover.ink);
        let wide = self.page_wide(window);
        self.large(tale, wide, true, None, &look, window.scale_factor()).debug_selector(|| "ft-opening".into()).into_any_element()
    }

    /// The card that shows, sliding in after the one before, and the row of them all.
    pub(super) fn board(&mut self, board: &Board, look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let id = board.id;
        let all = board.all.as_ref().map(|b| self.leads_on(b, look, cx));
        let many = board.tales.len();
        let at = board.shown.min(many.saturating_sub(1));
        let Some(tale) = board.tales.get(at) else {
            self.turns.waits = None;
            return div().w_full().flex().flex_row().justify_end().children(all).into_any_element();
        };
        let (wide, scale) = (self.page_wide(window), window.scale_factor());
        self.turned(board, at, window, cx);
        let head = self.heads_of(id, std::iter::once(BOARD), cx)[0].1.clone();
        let on_card = on(look, tale.cover.ground, tale.cover.ink);
        let act = tale.end.as_ref().map(|a| self.act(id, at, &Act { strong: a.sign.is_none(), ..a.clone() }, on_card.t.text, &on_card));
        let card = self.large(tale, wide, false, act, &on_card, scale);
        let (host, for_keys, view, ring) = (self.host.clone(), self.host.clone(), cx.entity(), look.accent);
        let card = pressable(("ft-board", id as usize), look, move |_| host.event(Event::Select(id, at)))
            .debug_selector(move || format!("ft-board-{id}"))
            .track_focus(&head)
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "left" if many > 1 => for_keys.event(Event::Choose(id, (at + many - 1) % many)),
                    "right" if many > 1 => for_keys.event(Event::Choose(id, (at + 1) % many)),
                    "up" => Self::beyond(&view, id, false, window, cx),
                    "down" => Self::beyond(&view, id, true, window, cx),
                    _ => return,
                }
                cx.stop_propagation();
            })
            .relative()
            .rounded(px(ROUND))
            .child(card)
            // Over the picture, which would cover a border of the card itself.
            .child(div().absolute().inset_0().rounded(px(ROUND)).border_2().border_color(gpui::transparent_black()).when(head.is_focused(window) && window.last_input_was_keyboard(), |d| d.border_color(ring)));
        // By its key: another list may have come meanwhile.
        let came = self.turns.came.as_ref().and_then(|(from, forward, _)| Some((board.tales.iter().find(|t| t.key == *from)?, *forward)));
        let gone = came.map(|(was, forward)| {
            let look = on(look, was.cover.ground, was.cover.ink);
            // Nothing on it can be pressed any more.
            let act = was.end.as_ref().map(|a| Self::still(a, &look));
            (self.large(was, wide, false, act, &look, scale), forward)
        });
        let stage = match gone {
            None => card.into_any_element(),
            Some((was, forward)) => {
                let far = if forward { wide + APART } else { -wide - APART };
                // One over the other: the height is that of the one that stays.
                let goes = div().absolute().top_0().left_0().child(was);
                div()
                    .relative()
                    .w_full()
                    .overflow_hidden()
                    .child(goes.moves(("ft-board-goes", self.turns.times), Move::once(COMES).eased(), move |d, k| d.left(px(-far * k))))
                    .child(div().relative().w_full().child(card).moves(("ft-board-comes", self.turns.times), Move::once(COMES).eased(), move |d, k| d.left(px(far * (1.0 - k)))))
                    .into_any_element()
            }
        };
        let within = self.turns.within.get_or_insert_with(|| cx.focus_handle()).clone();
        let place = self.turns.place.clone();
        let followed = self.follow.as_ref().is_some_and(|(of, _)| *of == id);
        // A single card is the one that shows.
        let spots = (many > 1).then(|| {
            let spots: Vec<AnyElement> = board.tales.iter().enumerate().map(|(i, tale)| self.spot(id, i, tale, i == at, look, scale)).collect();
            div().flex_1().min_w_0().flex().flex_row().flex_wrap().gap(px(4.0)).children(spots)
        });
        div()
            .track_focus(&within)
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(canvas(move |at: Bounds<Pixels>, _, _| place.set(at), |_, (), _, _| {}).absolute().top_0().left_0().w_full().h(px(HIGH)))
            .children(followed.then(|| into_sight(&self.scroll)))
            .child(stage)
            .child(div().w_full().flex().flex_row().items_center().gap(px(10.0)).children(spots).child(div().flex_none().ml_auto().children(all)))
            .into_any_element()
    }

    /// The button of a card that is on its way out.
    fn still(act: &Act, look: &Look) -> AnyElement {
        let t = look.t;
        div()
            .flex_none()
            .h(px(CARD_BUTTON))
            .px(px(13.0))
            .flex()
            .items_center()
            .rounded_full()
            .text_size(px(NOTE))
            .when(act.sign.is_none(), |d| d.bg(t.selected_background).text_color(t.selected_text))
            .child(shared(&act.label))
            .into_any_element()
    }

    /// The icon of card `i` in the row.
    fn spot(&self, id: Id, i: usize, tale: &Tale, shown: bool, look: &Look, scale: f32) -> AnyElement {
        let t = look.t;
        let host = self.host.clone();
        let dot = || div().absolute().right(px(-1.0)).top(px(-1.0)).size(px(10.0)).rounded_full().border_2().border_color(t.background).bg(t.mark);
        pressable(("ft-spot", i), look, move |_| host.event(Event::Choose(id, i)))
            .debug_selector(move || format!("ft-spot-{id}-{i}"))
            .relative()
            .flex_none()
            .size(px(SPOT))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(11.0))
            .border_2()
            .border_color(if shown { t.mark.into() } else { gpui::transparent_black() })
            .when(!shown, |d| d.hover(|s| glass::lit(s, &t, look.hover)))
            .child(div().when(!shown, |d| d.opacity(0.62)).child(shop::tile(tale.picture.as_ref(), SPOT_ICON, look, scale)))
            .children(tale.fresh.then(dot))
            .into_any_element()
    }

    /// Which card shows, and from where it came, as `board` has it now; and the next one waits.
    fn turned(&mut self, board: &Board, at: usize, window: &Window, cx: &mut Context<Self>) {
        self.look_for_pointer(window, cx);
        let (now, many) = (cx.background_executor().now(), board.tales.len());
        let key = &board.tales[at].key;
        if let Some(was) = self.turns.shown.replace(key.clone()).filter(|was| was != key) {
            let from = board.tales.iter().position(|t| t.key == was).filter(|_| !cx.reduce_motion());
            self.turns.came = from.map(|from| (was, forward(from, at, many), now));
            self.turns.times += 1;
            // It stays as long as the others.
            self.turns.waits = None;
        }
        // The one that is out of sight is not drawn any more.
        self.turns.came = self.turns.came.take().filter(|(_, _, began)| now.saturating_duration_since(*began) < COMES);
        if self.turns.waits.is_none() && many > 1 && window.is_window_active() && !cx.reduce_motion() {
            self.wait(window, cx);
        }
    }

    fn wait(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.turns.waits = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(STAYS).await;
            let _ = this.update_in(cx, |this, window, cx| this.go_on(window, cx));
        }));
    }

    /// The card stayed its time: the next one's turn, unless somebody is at it or nobody can see it. Of a window that is not in
    /// front it goes on once it is again.
    fn go_on(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.turns.waits = None;
        let scene = self.host.scene();
        let board = scene.items.iter().find_map(|i| if let Item::Board(board) = i { Some(board) } else { None });
        let Some(board) = board.filter(|b| scene.page == self.page && b.tales.len() > 1) else { return };
        if !window.is_window_active() || cx.reduce_motion() {
            return;
        }
        let (seen, place) = (self.scroll.bounds(), self.turns.place.get());
        let in_sight = seen.contains(&place.center());
        let at_it = self.turns.over || self.turns.within.as_ref().is_some_and(|f| f.contains_focused(window, cx));
        if in_sight && !at_it && scene.sheet.is_none() {
            // As it is drawn: a list that became shorter shows its last.
            let (many, at) = (board.tales.len(), board.shown.min(board.tales.len() - 1));
            self.host.event(Event::Choose(board.id, (at + 1) % many));
        }
        self.wait(window, cx);
    }

    /// The pointer may have gone from the page straight out of the window, which is drawn anew then.
    fn look_for_pointer(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.turns.inside && !window.is_window_hovered() {
            self.hovered(false, window, cx);
        }
    }

    /// Laid over the page: whether the pointer is there, over whatever part of it.
    pub(super) fn pointer(cx: &Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        canvas(
            |_, _, _| {},
            move |page: Bounds<Pixels>, (), window, _| {
                window.on_mouse_event(move |event: &MouseMoveEvent, _, window, cx| view.update(cx, |this, cx| this.hovered(page.contains(&event.position), window, cx)));
            },
        )
        .absolute()
        .inset_0()
    }

    /// The pointer came to the page or left it: the card that shows then stays its whole time.
    fn hovered(&mut self, over: bool, window: &Window, cx: &mut Context<Self>) {
        self.turns.inside = window.is_window_hovered();
        if std::mem::replace(&mut self.turns.over, over) && !over && self.turns.waits.is_some() {
            self.wait(window, cx);
        }
    }

    /// Small cards, side by side where there is room.
    pub(super) fn tales(&mut self, id: Id, title: &str, tales: &[Tale], look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        const BETWEEN: f32 = 18.0;
        let all = self.page_wide(window);
        let (columns, scale) = (columns(all), window.scale_factor());
        let wide = (all - BETWEEN * (columns - 1) as f32) / columns as f32;
        let title = self.part_title(title, None, look, cx);
        let heads = self.heads_of(id, tales.iter().map(|t| t.key.as_str()), cx);
        let many = Rc::new(vec![tales.len()]);
        let mut lines = Vec::new();
        for (k, line) in tales.chunks(columns).enumerate() {
            let made: Vec<AnyElement> = line.iter().enumerate().map(|(c, tale)| self.small(id, k * columns + c, tale, wide, &heads, (&many, columns), look, scale, cx)).collect();
            let rest = (line.len()..columns).map(|_| div().flex_1().min_w_0());
            lines.push(div().w_full().flex().flex_row().items_start().gap(px(BETWEEN)).children(made).children(rest));
        }
        // The names of its cards are its own.
        div().id(("ft-tales", id as usize)).debug_selector(move || format!("ft-item-{id}")).w_full().flex().flex_col().gap(px(10.0)).children(title).child(div().w_full().flex().flex_col().gap(px(20.0)).children(lines)).into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn small(&mut self, id: Id, i: usize, tale: &Tale, wide: f32, heads: &Heads, (many, columns): (&Rc<Vec<usize>>, usize), look: &Look, scale: f32, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let on_card = on(look, tale.cover.ground, tale.cover.ink);
        let host = self.host.clone();
        let cover = self.cover(&tale.cover, (SMALL_HIGH * COVER.0 / COVER.1, SMALL_HIGH), true, &on_card, scale);
        let beside = div().flex_1().min_w_0().h_full().flex().items_center().justify_center().child(shop::tile(tale.picture.as_ref(), SMALL_ICON, &on_card, scale));
        self.covers.there.insert((id, i));
        let (seen, scroll, told) = (self.covers.seen.clone(), self.scroll.clone(), self.host.clone());
        let looked_at = canvas(
            move |at: Bounds<Pixels>, _, _| {
                let view = scroll.bounds();
                // Half a page ahead, so that it is there when it is scrolled to.
                let ahead = view.size.height / 2.0;
                let sees = view.size.height > px(0.0) && at.bottom() > view.top() - ahead && at.top() < view.bottom() + ahead;
                let changed = if sees { seen.borrow_mut().insert((id, i)) } else { seen.borrow_mut().remove(&(id, i)) };
                if changed {
                    told.event(Event::Seen(id, i, sees));
                }
            },
            |_, (), _, _| {},
        );
        let picture = ground(div(), &on_card).relative().w_full().h(px(SMALL_HIGH)).rounded(px(ROUND)).overflow_hidden().flex().flex_row().child(looked_at.absolute().inset_0()).child(beside).child(cover);
        let words = if tale.points.is_empty() { div().child(shared(&tale.line)) } else { Self::points(&tale.points, look) };
        let head = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.0))
            .child(div().flex_1().min_w_0().text_size(px(15.0)).line_height(px(21.0)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(shared(&tale.title)))
            .children(tale.end.as_ref().map(|act| self.act(id, i, act, t.mark, look)));
        let followed = self.follow.as_ref().is_some_and(|(of, key)| *of == id && *key == tale.key);
        pressable(("ft-tale", i), look, move |_| host.event(Event::Select(id, i)))
            .debug_selector(move || format!("ft-tale-{id}-{i}"))
            .track_focus(&heads[i].1)
            .on_key_down(Self::walks(id, i, many, columns, heads, cx))
            .relative()
            .flex_none()
            .w(px(wide + 12.0))
            .m(px(-6.0))
            .p(px(5.0))
            .rounded(px(ROUND + 5.0))
            .border_1()
            .border_color(gpui::transparent_black())
            .hover(|s| glass::lit(s, &t, look.hover))
            .children(followed.then(|| into_sight(&self.scroll)))
            .child(picture)
            .child(div().w_full().px(px(4.0)).pt(px(10.0)).pb(px(4.0)).flex().flex_col().gap(px(5.0)).child(Self::mark(tale, true, look)).child(head).child(div().text_color(t.secondary).child(words)))
            .into_any_element()
    }

    /// What goes together, each a low card that leads to it: the words, and the icons after them. Where there are more
    /// than fit, the last place says how many.
    pub(super) fn sets(&mut self, id: Id, sets: &[Together], look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        const BETWEEN: f32 = 14.0;
        let all = self.page_wide(window);
        let (columns, scale) = (columns(all), window.scale_factor());
        let heads = self.heads_of(id, sets.iter().map(|s| s.key.as_str()), cx);
        let many = Rc::new(vec![sets.len()]);
        let mut made = sets.iter().enumerate().map(|(i, set)| {
            let on_card = on(look, set.ground, set.ink);
            let t = on_card.t;
            let host = self.host.clone();
            let (drawn, rest) = icons_drawn(set.pictures.len());
            let icons = set.pictures.iter().take(drawn).map(|p| shop::tile(p.as_ref(), SET_ICON, &on_card, scale));
            let rest = (rest > 0).then(|| div().w(px(SET_ICON)).flex_none().text_center().text_size(px(12.0)).text_color(t.secondary).child(format!("+{rest}")));
            let followed = self.follow.as_ref().is_some_and(|(of, key)| *of == id && *key == set.key);
            pressable(("ft-set", i), &on_card, move |_| host.event(Event::Select(id, i)))
                .debug_selector(move || format!("ft-set-{id}-{i}"))
                .track_focus(&heads[i].1)
                .on_key_down(Self::walks(id, i, &many, columns, &heads, cx))
                .relative()
                .flex_1()
                .min_w_0()
                .min_h(px(SET))
                .px(px(16.0))
                .py(px(10.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .rounded(px(SET_ROUND))
                .bg(t.background)
                .text_color(t.text)
                .border_2()
                .border_color(if t.high_contrast { t.edge } else { gpui::transparent_black() })
                .children(followed.then(|| into_sight(&self.scroll)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().w_full().text_size(px(15.0)).line_height(px(21.0)).font_weight(FontWeight::BOLD).child(shared(&set.title)))
                        .child(div().w_full().text_size(px(12.0)).line_height(px(17.0)).text_color(t.secondary).child(shared(&set.line))),
                )
                .child(div().debug_selector(move || format!("ft-set-icons-{id}-{i}")).flex_none().flex().flex_row().items_center().gap(px(4.0)).children(icons).children(rest))
                .into_any_element()
        });
        let mut lines = Vec::new();
        for k in 0..sets.len().div_ceil(columns) {
            let line: Vec<AnyElement> = made.by_ref().take(columns).collect();
            let rest = (line.len()..columns).map(|_| div().flex_1().min_w_0());
            lines.push(div().id(("ft-set-line", k)).w_full().flex().flex_row().gap(px(BETWEEN)).children(line).children(rest));
        }
        drop(made);
        div().debug_selector(move || format!("ft-item-{id}")).w_full().flex().flex_col().gap(px(10.0)).children(lines).into_any_element()
    }

    /// The name of a page, and a few words beside it.
    pub(super) fn page_name(title: &str, note: &str, look: &Look) -> AnyElement {
        let note = (!note.is_empty()).then(|| div().text_color(look.t.secondary).child(shared(note)));
        div().w_full().child(div().w_full().text_size(px(24.0)).line_height(px(32.0)).font_weight(FontWeight::BOLD).text_color(look.t.text).child(shared(title))).children(note).into_any_element()
    }

    /// How it was and how it is, each a name and a text.
    pub(super) fn change(&self, [was, is]: &[(String, String); 2], look: &Look, window: &Window) -> AnyElement {
        let t = look.t;
        let beside = columns(self.page_wide(window)) > 1;
        let card = |(name, text): &(String, String), now: bool| {
            div()
                .debug_selector(move || format!("ft-change-{}", usize::from(now)))
                .flex_1()
                .min_w_0()
                .px(px(CARD_PAD))
                .py(px(12.0))
                .rounded(px(glass::CARD_RADIUS))
                .raised(&t)
                .when(now, |d| d.border_color(t.mark))
                .child(div().text_size(px(NOTE)).line_height(px(NOTE_LINE)).font_weight(FontWeight::SEMIBOLD).text_color(if now { t.mark } else { t.secondary }).child(shared(name)))
                .child(div().mt(px(2.0)).child(shared(text)))
        };
        // ChevronRight, or ChevronDown.
        let arrow = Self::glyph(if beside { "\u{E76C}" } else { "\u{E70D}" }, 12.0).flex_none().text_color(t.secondary);
        div().w_full().flex().map(|d| if beside { d.flex_row() } else { d.flex_col() }).gap(px(12.0)).map(|d| if beside { d.child(card(was, false)).child(div().flex().items_center().child(arrow)) } else { d.child(card(was, false)).child(div().w_full().flex().justify_center().child(arrow)) }).child(card(is, true)).into_any_element()
    }

    /// What there is to tell, one after the other, each beside its picture or over it.
    pub(super) fn told(&mut self, title: &str, all: &[Told], look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let (wide, scale) = (self.page_wide(window), window.scale_factor());
        let beside = columns(wide) > 1;
        let title = self.part_title(title, None, look, cx);
        let w = if beside { SHOWN.0.min(wide / 2.0) } else { wide };
        let h = w * SHOWN.1 / SHOWN.0;
        let made: Vec<Div> = all
            .iter()
            .enumerate()
            .map(|(i, one)| {
                let words = div()
                    .map(|d| if beside { d.flex_1().min_w_0() } else { d.w_full() })
                    .child(div().text_size(px(16.0)).line_height(px(23.0)).font_weight(FontWeight::SEMIBOLD).child(shared(&one.title)))
                    .child(div().mt(px(4.0)).text_size(px(14.0)).line_height(px(23.0)).text_color(t.secondary).child(shared(&one.text)));
                let shown = one.shown.as_ref().map(|p| {
                    let p = p.as_ref().map(|p| self.covers.drawn(p, (w, h), scale).size_full().rounded(px(glass::CARD_RADIUS - 1.0)).object_fit(ObjectFit::Cover));
                    div().debug_selector(move || format!("ft-told-shot-{i}")).flex_none().w(px(w)).h(px(h)).rounded(px(glass::CARD_RADIUS)).border_1().border_color(t.line).bg(t.blank).children(p)
                });
                div().debug_selector(move || format!("ft-told-{i}")).relative().w_full().py(px(18.0)).when(i == 0, |d| d.pt(px(14.0))).when(i > 0, |d| d.child(glass::hairline(&t, 0.0).top_0())).flex().map(|d| if beside { d.flex_row().items_center().gap(px(28.0)) } else { d.flex_col().gap(px(12.0)) }).child(words).children(shown)
            })
            .collect();
        div().w_full().children(title).children(made).into_any_element()
    }

    /// What to do, in its order.
    pub(super) fn steps(&mut self, title: &str, steps: &[String], look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let beside = columns(self.page_wide(window)) > 1;
        let title = self.part_title(title, None, look, cx);
        let made = steps.iter().enumerate().map(|(i, step)| {
            let number = div().flex_none().text_size(px(19.0)).line_height(px(26.0)).font_weight(FontWeight::BOLD).text_color(t.mark).child(shared(&(i + 1).to_string()));
            div()
                .debug_selector(move || format!("ft-step-{i}"))
                .map(|d| if beside { d.flex_1().min_w_0().flex_col().gap(px(2.0)) } else { d.w_full().flex_row().items_center().gap(px(12.0)) })
                .flex()
                .px(px(CARD_PAD))
                .py(px(12.0))
                .rounded(px(glass::CARD_RADIUS))
                .raised(&t)
                .child(number)
                .child(div().min_w_0().when(!beside, |d| d.flex_1()).child(shared(step)))
        });
        div().w_full().flex().flex_col().gap(px(8.0)).children(title).child(div().w_full().flex().map(|d| if beside { d.flex_row() } else { d.flex_col() }).gap(px(12.0)).children(made)).into_any_element()
    }
}

/// Of so many icons on a card of what goes together, those drawn, and how many are only counted.
fn icons_drawn(of: usize) -> (usize, usize) {
    let drawn = if of > SET_ICONS { SET_ICONS - 1 } else { of };
    (drawn, of - drawn)
}

#[cfg(test)]
mod tests;
