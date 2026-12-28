//! A large panel that is a talk ([`ft_plugin_core::ui::Chat`]). The whole window is in the colours of the one that is asked
//! ([`sky`]). At the side are the talks, under the names of their groups; beside them, before anything is asked, the signs of
//! all who can be, the chosen one large in the middle; then its name and model at the top, the others small at the right, and
//! what was asked and answered, the newest question brought to the top of what is seen.
//!
//! The parts are the tree's own components, drawn another way: what the person does to them is told as it is in any other
//! panel, and the keys are theirs as they are there. A tree that is no talk, a panel that is not large and an older program
//! draw them as they are.

use ft_common::tr;
use std::time::Duration;

use ft_plugin_core::ui::{Chat, ChatFace};
use gpui::{Anchor, Div, Stateful};

use super::*;
use crate::footer;
use crate::theme::GLYPH_FONT;

mod sky;

use sky::{eased, Mood, Place, Sky};

/// The width of the talks at the side, how high each of them is, and its sign.
const SIDE: f32 = 236.0;
const LINE: f32 = 36.0;
const LINE_SIGN: f32 = 16.0;
/// What stands left and right of the talk.
const BESIDE: f32 = 72.0;
/// The row over it with the name and the signs.
const HEAD: f32 = 52.0;
const HEAD_SIGN: f32 = 22.0;
const HEAD_STEP: f32 = 40.0;
/// Before anything is asked: the chosen sign, the others, how far the first of them is from it and each from the next, and
/// where they stand.
const SIGN: f32 = 76.0;
const OTHER_SIGN: f32 = 34.0;
const OTHER_FROM: f32 = 132.0;
const OTHER_STEP: f32 = 92.0;
/// The first of the others is never so near that it is on the chosen one.
const NEAREST: f32 = (SIGN + OTHER_SIGN) / 2.0 + 5.0;
const SIGN_AT: f32 = 168.0;
const NAME_AT: f32 = 236.0;
/// How wide what is under the name may be.
const NOTES: f32 = 520.0;
const PILL: f32 = 28.0;
/// The words of the talk.
pub(super) const TALK_FONT: f32 = 15.0;
pub(super) const TALK_LINE: f32 = 26.0;
const ASKED_LINE: f32 = 23.0;
/// A question longer than this is cut short until it is pressed.
const SHORT_LINES: usize = 6;
const SHORT_CHARS: usize = 280;
/// How long new words take to come up, a name to slide in, and a talk to be scrolled to its last question.
const WORDS: f32 = 0.35;
const NAME: f32 = 0.42;
const GLIDE: f32 = 0.42;
const COMES: f32 = 0.28;
const EDIT: &str = "\u{E70F}";
const CHEVRON: &str = "\u{E70D}";

/// A number on its way to another as if by a spring.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spring {
    is: f32,
    speed: f32,
}

impl Spring {
    fn at(is: f32) -> Spring {
        Spring { is, speed: 0.0 }
    }

    fn go(&mut self, to: f32, dt: f32) {
        for _ in 0..4 {
            let step = dt / 4.0;
            self.speed += (210.0 * (to - self.is) - 21.0 * self.speed) * step;
            self.is += self.speed * step;
        }
        if (to - self.is).abs() < 0.002 * to.abs().max(1.0) && self.speed.abs() < 0.5 {
            *self = Spring::at(to);
        }
    }
}

/// Where a sign is in the part beside the talks, how large, how much of it is seen, and how far it is turned.
#[derive(Clone, Copy)]
struct Sign {
    x: Spring,
    y: Spring,
    size: Spring,
    seen: Spring,
    turn: Spring,
}

/// What of an answer came just now: the bytes of its last block from each place on, and when.
#[derive(Default)]
struct Fresh {
    blocks: usize,
    long: usize,
    parts: Vec<(usize, Instant)>,
}

/// The last question is to come to the top of what is seen, once a frame has drawn it.
struct ToTop {
    question: String,
    smooth: bool,
    drawn: bool,
}

/// The state of a talk across frames.
#[derive(Default)]
pub(super) struct Talk {
    sky: Option<Sky>,
    /// Nothing of the sky moves.
    calm: bool,
    who: String,
    /// The last thing pressed was a talk at the side: its colours come up and do not go over the window.
    by_row: bool,
    signs: HashMap<String, Sign>,
    /// How wide the part they are in was.
    wide: f32,
    /// The signs as they were drawn turned, to be let go of.
    turned: Vec<Arc<RenderImage>>,
    named: Option<(Instant, f32)>,
    /// The column that is seen, its last question, and since when it is.
    view: Option<(String, Option<String>, Instant)>,
    taken: u32,
    /// The long questions that are shown whole.
    whole: HashSet<String>,
    fresh: HashMap<String, Fresh>,
    to_top: Option<ToTop>,
    glide: Option<(f32, f32, Instant, f32)>,
    /// The controls that do not scroll with the talk.
    pub(super) fixed: HashSet<String>,
    /// The last frame's time.
    last: Option<Instant>,
    moving: bool,
}

/// The input window around the panel: its size, and how high what is over the panel is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Around {
    pub wide: f32,
    pub high: f32,
    pub top: f32,
}

impl Around {
    fn beside(&self, aside: bool) -> (f32, f32) {
        let left = if aside { SIDE } else { 0.0 };
        (left, (self.wide - left).max(1.0))
    }

    fn under(&self) -> f32 {
        (self.high - self.top - footer::HEIGHT).max(1.0)
    }
}

/// The talk a panel is, where it is drawn as one.
pub(crate) fn talk_of(scene: &PanelScene) -> Option<&Chat> {
    scene.room?;
    scene.tree.chat()
}

fn options<'a>(tree: &'a Tree, id: &str) -> Option<(&'a [RowButton], &'a str, bool)> {
    match &tree.find(id)?.kind {
        Kind::Choice { options, chosen, enabled, .. } | Kind::Select { options, chosen, enabled, .. } => Some((options, chosen, *enabled)),
        _ => None,
    }
}

fn text_of<'a>(tree: &'a Tree, id: &str) -> &'a str {
    match tree.find(id).map(|n| &n.kind) {
        Some(Kind::Text { text, .. }) => text,
        _ => "",
    }
}

/// The first of a long question, or none for one that is not.
fn cut_short(question: &str) -> Option<String> {
    let question = question.trim_end();
    let mut end = question.char_indices().nth(SHORT_CHARS).map(|(i, _)| i);
    if let Some((i, _)) = question.match_indices('\n').nth(SHORT_LINES - 1) {
        end = Some(end.map_or(i, |e| e.min(i)));
    }
    end.map(|end| format!("{}…", question[..end].trim_end()))
}

/// The text of a block of an answer in which words come one after the other.
fn words_of(block: &Block) -> Option<usize> {
    match block {
        Block::Heading { spans, .. } | Block::Paragraph(spans) | Block::Item { spans, .. } | Block::Quote(spans) => Some(spans.iter().map(|s| s.text.len()).sum()),
        _ => None,
    }
}

impl Fresh {
    fn see(&mut self, blocks: &[Block], now: Instant) {
        let long = blocks.last().and_then(words_of).unwrap_or(0);
        if blocks.len() != self.blocks || long < self.long {
            self.parts = if blocks.len() > self.blocks { vec![(0, now)] } else { Vec::new() };
        } else if long > self.long {
            self.parts.push((self.long, now));
        }
        (self.blocks, self.long) = (blocks.len(), long);
        // One that is all there is kept while a newer one is not, to say where that begins.
        while self.parts.len() > 1 && seen(self.parts[1].1, now) >= 1.0 {
            self.parts.remove(0);
        }
        if self.parts.len() > 24 {
            self.parts.remove(0);
        }
    }

    /// From which byte of the last block on how much is seen.
    fn fades(&self, now: Instant) -> Vec<(usize, f32)> {
        let fades: Vec<_> = self.parts.iter().map(|(from, came)| (*from, seen(*came, now))).collect();
        if fades.iter().all(|f| f.1 >= 1.0) { Vec::new() } else { fades }
    }
}

fn seen(came: Instant, now: Instant) -> f32 {
    (now.saturating_duration_since(came).as_secs_f32() / WORDS).min(1.0)
}

impl Talk {
    /// Something was pressed that may bring another's talk: whether it was a row at the side.
    pub(super) fn pressed(&mut self, row: bool) {
        self.by_row = row;
    }

    /// The panel closes.
    pub(super) fn clear(&mut self, window: &mut Window) {
        for image in self.turned.drain(..) {
            let _ = window.drop_image(image);
        }
        *self = Talk::default();
    }

    /// Where the signs go: `n` of them, `at` the chosen one, in a part this wide.
    fn place(i: usize, at: usize, n: usize, begins: bool, wide: f32) -> (f32, f32, f32, f32) {
        if !begins {
            let x = wide - BESIDE - HEAD_SIGN / 2.0 - (n - 1 - i) as f32 * HEAD_STEP;
            return (x, HEAD / 2.0, HEAD_SIGN, if i == at { 1.0 } else { 0.42 });
        }
        let off = i as f32 - at as f32;
        // Closer together where the farthest of them would be out of the window.
        let after = at.max(n - 1 - at).saturating_sub(1) as f32;
        let room = (wide / 2.0 - OTHER_SIGN).max(0.0);
        let near = (room / (OTHER_FROM + after * OTHER_STEP)).min(1.0);
        let from = (OTHER_FROM * near).max(NEAREST);
        let step = if after > 0.0 { ((room - from) / after).clamp(0.0, OTHER_STEP) } else { 0.0 };
        let x = if off == 0.0 { 0.0 } else { off.signum() * (from + (off.abs() - 1.0) * step) };
        let (size, seen) = if off == 0.0 { (SIGN, 1.0) } else { (OTHER_SIGN, if off.abs() < 1.5 { 0.62 } else { 0.4 }) };
        (wide / 2.0 + x, SIGN_AT, size, seen)
    }
}

impl Panel {
    /// The talk that is drawn moves for as long as this says.
    pub(crate) fn talk_pace(&self, still: bool) -> Option<Duration> {
        let sky = self.talk.sky.as_ref()?;
        if self.talk.moving && !still {
            return Some(Duration::ZERO);
        }
        sky.pace(Instant::now(), still || self.talk.calm)
    }

    /// The person is there.
    pub(crate) fn touch(&mut self) {
        if let Some(sky) = &mut self.talk.sky {
            sky.touch(Instant::now());
        }
    }

    /// Brings the state in line with a tree that is a talk. Whether the question in the input box was taken.
    pub(crate) fn sync_talk(&mut self, scene: &PanelScene, around: Around, still: bool, t: &Theme, window: &mut Window) -> bool {
        let Some(chat) = talk_of(scene) else {
            if self.talk.sky.is_some() {
                self.talk.clear(window);
            }
            return false;
        };
        let now = Instant::now();
        self.around = around;
        let Some((all, chosen, _)) = options(&scene.tree, &chat.who) else { return false };
        let index = |id: &str| all.iter().position(|o| o.id == id);
        let at = index(chosen).unwrap_or(0);
        let mood = Mood::of(&chat.faces[at].colours);
        let aside = side(scene);
        let main = aside.map_or(&scene.tree.root, |(_, column)| column);
        let (left, wide) = around.beside(aside.is_some());
        let talk = &mut self.talk;
        let first = talk.sky.is_none();
        // With the system's few colours there is no sky to see, and nothing of it moves.
        talk.calm = still || t.high_contrast;
        let calm = talk.calm;
        let sky = talk.sky.get_or_insert_with(|| Sky::new(mood, now));
        let way = match index(&talk.who) {
            Some(was) if was < at => 1.0,
            Some(was) if was > at => -1.0,
            _ => 0.0,
        };
        if all[at].id != talk.who {
            sky.turn(mood, if talk.by_row { 0.0 } else { way }, now, calm);
            if !first && !still {
                talk.named = Some((now, way));
                if let Some(sign) = talk.signs.get_mut(&all[at].id) {
                    sign.turn.is = -way * 120.0;
                }
            }
            talk.who = all[at].id.clone();
        } else {
            sky.turn(mood, 0.0, now, calm);
        }
        sky.set_busy(chat.busy, now);
        let taken = chat.taken > talk.taken;
        if taken {
            sky.open(Place { wide: around.wide, high: around.high, middle: (left + wide / 2.0, around.top + SIGN_AT) }, now, calm);
            talk.by_row = false;
        }
        talk.taken = chat.taken;
        // Another talk, or another question in this one: the last one is what the person wants to see.
        let last = chat.turns.last().map(|t| t.question.clone());
        let was = talk.view.take();
        let same = was.as_ref().is_some_and(|(id, ..)| *id == main.id);
        let asked = same && was.as_ref().is_some_and(|(_, q, _)| *q != last);
        if !same || asked {
            // The first question of a talk that just began has the whole height already.
            let smooth = asked && !still && chat.turns.len() > 1;
            talk.glide = None;
            talk.to_top = last.clone().map(|question| ToTop { question, smooth, drawn: false });
            if !same {
                talk.whole.clear();
                talk.fresh.clear();
            }
        }
        let since = was.filter(|_| same && !(asked && chat.turns.len() == 1)).map_or(now, |(.., since)| since);
        talk.view = Some((main.id.clone(), last, since));
        // The answer that is being written.
        let live: Vec<&String> = chat.turns.last().filter(|_| chat.busy).into_iter().flat_map(|t| &t.answer).collect();
        for id in &live {
            if let Some(blocks) = self.documents.get(*id) {
                talk.fresh.entry((*id).clone()).or_default().see(blocks, now);
            }
        }
        talk.fresh.retain(|id, fresh| live.contains(&id) || fresh.parts.iter().any(|(_, came)| seen(*came, now) < 1.0));
        taken
    }

    /// From which byte of the last block of document `id` on how much is seen, while its words come.
    pub(super) fn fades(&self, id: &str) -> Vec<(usize, f32)> {
        self.talk.fresh.get(id).map_or_else(Vec::new, |f| f.fades(Instant::now()))
    }

    /// What is under everything in the window of a talk.
    pub(crate) fn sky(&mut self, scene: &PanelScene, t: &Theme) -> Option<AnyElement> {
        let chat = talk_of(scene)?;
        let around = self.around;
        let aside = side(scene).is_some();
        let (left, wide) = around.beside(aside);
        let place = Place { wide: around.wide, high: around.high, middle: (left + wide / 2.0, around.top + SIGN_AT) };
        let now = Instant::now();
        let glow = self.talk.signs.get(&self.talk.who).filter(|_| chat.begins).map(|s| (left + s.x.is, around.top + s.y.is + f32::from(self.scroll.offset().y)));
        let calm = self.talk.calm;
        let sky = self.talk.sky.as_mut()?;
        if t.high_contrast {
            sky.rest();
            return None;
        }
        let ground = sky.picture(place, glow, now, calm);
        let edge = sky.around(place);
        let (line, veil) = (t.line, gpui::white().opacity(0.42));
        Some(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                        ground.into_iter().for_each(|s| s.paint(bounds.origin, window));
                        if aside {
                            let at = |x: f32, wide: f32| Bounds::new(bounds.origin + gpui::point(px(x), px(around.top)), gpui::size(px(wide), px(around.under())));
                            window.paint_quad(gpui::fill(at(0.0, SIDE), veil));
                            window.paint_quad(gpui::fill(at(SIDE - 1.0, 1.0), line));
                        }
                        edge.into_iter().for_each(|s| s.paint(bounds.origin, window));
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element(),
        )
    }

    /// The panel of a talk.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn talk(&mut self, scene: &PanelScene, host: &Rc<dyn InputHost>, look: &Look, window: &mut Window, cx: &mut Context<InputWindow>, animate: &mut bool) -> Option<AnyElement> {
        let chat = talk_of(scene)?;
        let now = Instant::now();
        let look = Look { talk: true, ..*look };
        let t = look.t;
        let (list, main) = side(scene).map_or((None, &scene.tree.root), |(list, column)| (Some(list), column));
        let (_, wide) = self.around.beside(list.is_some());
        let high = self.around.under();
        let dt = self.talk.last.replace(now).map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f32()).min(0.05);
        self.talk.moving = false;
        let beside = list.map(|list| {
            let Kind::List { rows } = &list.kind else { unreachable!("a list is at the side") };
            self.talks(&list.id, rows, chat, scene, host, &look, window, cx)
        });
        // What the turns, the head and the talk itself have is not drawn again.
        let mut named: HashSet<&str> = [chat.who.as_str(), chat.model.as_str()].into();
        for turn in &chat.turns {
            named.insert(&turn.question);
            named.extend(turn.answer.iter().map(String::as_str));
        }
        let children: &[Node] = if let Kind::Column { children } = &main.kind { children } else { std::slice::from_ref(main) };
        let rest: Vec<&Node> = in_place(children).filter(|c| !named.contains(c.id.as_str()) && !matches!(c.kind, Kind::Chat(_))).collect();
        let below = !chat.begins && !chat.turns.is_empty();
        let mut fixed = vec![chat.who.clone(), chat.model.clone()];
        if below {
            rest.iter().for_each(|n| collect_focusable(n, &mut fixed));
        }
        self.talk.fixed = fixed.into_iter().collect();
        let notes: Vec<AnyElement> = rest.into_iter().map(|c| self.node(c, scene, host, &look, window, cx, animate)).collect();
        let hidden = self.scroll_to_question(now, window);
        let comes = self.talk.view.as_ref().map_or(1.0, |(.., since)| (now.saturating_duration_since(*since).as_secs_f32() / COMES).min(1.0));
        let comes = if look.still { 1.0 } else { eased(comes) };
        self.talk.moving |= comes < 1.0;
        let shown = if hidden { 0.0 } else { comes };
        let page = div().id("ft-plugin-tree").w_full().flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.scroll).flex().flex_col();
        let mut faces = self.faces(chat, scene, host, &look, wide, dt, window, cx);
        let body = if chat.begins {
            let name = self.begins(chat, scene, host, &look, now, window, cx);
            let notes = div().w_full().max_w(px(NOTES)).px(px(MARGIN)).pt(px(16.0)).pb(px(PAD)).flex().flex_col().gap(px(GAP)).text_center().children(notes);
            div().size_full().flex().flex_col().child(page.relative().items_center().children(faces.drain(..)).child(div().flex_none().h(px(NAME_AT))).child(name).child(notes))
        } else {
            let room = (high - HEAD).max(1.0);
            let last = chat.turns.len().wrapping_sub(1);
            let turns: Vec<AnyElement> = chat
                .turns
                .iter()
                .enumerate()
                .map(|(i, turn)| {
                    let answer: Vec<AnyElement> = turn.answer.iter().filter_map(|id| scene.tree.find(id)).map(|n| self.node(n, scene, host, &look, window, cx, animate)).collect();
                    let asked = (!turn.question.is_empty()).then(|| self.question(&turn.question, text_of(&scene.tree, &turn.question), &look, cx));
                    div()
                        .w_full()
                        .flex_none()
                        // The last one fills what is seen, so that its question can be at the top.
                        .when(i == last, |d| d.min_h(px((room - if below && !notes.is_empty() { 64.0 } else { 16.0 }).max(0.0))))
                        .pb(px(22.0))
                        .flex()
                        .flex_col()
                        .children(asked)
                        .child(div().w_full().flex().flex_col().gap(px(10.0)).children(answer))
                        .into_any_element()
                })
                .collect();
            let (inside, strip) = if below { (Vec::new(), notes) } else { (notes, Vec::new()) };
            let strip = (!strip.is_empty()).then(|| div().w_full().flex_none().px(px(BESIDE)).py(px(9.0)).flex().flex_col().gap(px(4.0)).children(strip));
            let head = self.head(chat, scene, host, &look, window, cx);
            let page = page.px(px(BESIDE)).pt(px(4.0)).children(turns).children((!inside.is_empty()).then(|| div().w_full().pb(px(PAD)).flex().flex_col().gap(px(GAP)).children(inside)));
            div().size_full().flex().flex_col().child(head).child(page.opacity(shown)).children(strip)
        };
        // Over the talk they stay where they are; before it they go with the name under them.
        let main = div().relative().flex_1().min_w_0().h_full().child(body).child(listing::bar_of_scroll(self.scroll.clone(), &t)).children(faces);
        Some(div().flex_1().min_h_0().w_full().flex().flex_row().children(beside).child(main).into_any_element())
    }

    /// Brings the last question to the top of what is seen. Whether the talk is not to be seen in this frame, since it is not
    /// where it goes yet.
    fn scroll_to_question(&mut self, now: Instant, window: &Window) -> bool {
        let talk = &mut self.talk;
        if let Some((from, to, began, put)) = talk.glide {
            let mut offset = self.scroll.offset();
            // The wheel took it elsewhere.
            if (f32::from(offset.y) - put).abs() > 1.0 {
                talk.glide = None;
            } else {
                let part = (now.saturating_duration_since(began).as_secs_f32() / GLIDE).min(1.0);
                let y = from + (to - from) * eased(part);
                offset.y = px(y);
                self.scroll.set_offset(offset);
                talk.glide = (part < 1.0).then_some((from, to, began, y));
                talk.moving = true;
            }
        }
        let Some(go) = &mut talk.to_top else { return false };
        let smooth = go.smooth;
        if !std::mem::replace(&mut go.drawn, true) {
            talk.moving = true;
            window.request_animation_frame();
            return !smooth;
        }
        let place = self.drawn.borrow().get(&go.question).copied();
        talk.to_top = None;
        let Some(place) = place else { return false };
        let view = self.scroll.bounds();
        let mut offset = self.scroll.offset();
        let to = (offset.y - (place.top() - view.top()) + px(4.0)).min(px(0.0)).max(-self.scroll.max_offset().y);
        if smooth {
            talk.glide = Some((f32::from(offset.y), f32::from(to), now, f32::from(offset.y)));
            talk.moving = true;
        } else {
            offset.y = to;
            self.scroll.set_offset(offset);
        }
        false
    }

    /// What was asked, in the person's own bubble.
    fn question(&self, id: &str, text: &str, look: &Look, cx: &mut Context<InputWindow>) -> AnyElement {
        let t = look.t;
        let short = cut_short(text);
        let whole = self.talk.whole.contains(id);
        let shown = short.clone().filter(|_| !whole).unwrap_or_else(|| text.to_string());
        let more = short.is_some().then(|| {
            let of = id.to_string();
            div()
                .id(ElementId::Name(SharedString::from(format!("ft-plugin-whole-{id}"))))
                .relative()
                .child(recorder(self.drawn.clone(), format!("{id}/whole")))
                .mt(px(4.0))
                .text_size(px(BODY_FONT))
                .line_height(px(BODY_LINE))
                .text_color(t.mark)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    let whole = &mut this.panel.talk.whole;
                    if !whole.remove(&of) {
                        whole.insert(of.clone());
                    }
                    cx.notify();
                }))
                .child(if whole { tr!("收起", "Show Less") } else { tr!("展开", "Show More") })
        });
        let bubble = div()
            .relative()
            .child(recorder(self.drawn.clone(), id.to_string()))
            .max_w(relative(0.78))
            .min_w_0()
            .px(px(16.0))
            .py(px(10.0))
            .rounded(px(18.0))
            .bg(t.raised_hover)
            .when(t.high_contrast, |d| d.border_1().border_color(t.edge))
            .text_size(px(TALK_FONT))
            .line_height(px(ASKED_LINE))
            .text_color(t.text)
            .child(SharedString::from(shown))
            .children(more);
        div().w_full().flex_none().pt(px(6.0)).pb(px(18.0)).flex().justify_end().child(bubble).into_any_element()
    }

    /// The name of the one that is chosen and its model, under the signs.
    #[allow(clippy::too_many_arguments)]
    fn begins(&mut self, chat: &Chat, scene: &PanelScene, host: &Rc<dyn InputHost>, look: &Look, now: Instant, window: &Window, cx: &mut Context<InputWindow>) -> AnyElement {
        let (come, way) = self.talk.named.map_or((1.0, 0.0), |(since, way)| ((now.saturating_duration_since(since).as_secs_f32() / NAME).min(1.0), way));
        if come < 1.0 {
            self.talk.moving = true;
        }
        let come = eased(come);
        let name = div().text_size(px(34.0)).line_height(px(44.0)).font_weight(FontWeight::SEMIBOLD).text_color(look.t.text).child(self.name_of(chat, scene));
        div()
            .relative()
            .flex_none()
            .left(px(way * 46.0 * (1.0 - come)))
            .opacity(come)
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.0))
            .child(name)
            .children(self.pill(chat, scene, host, look, window, cx))
            .into_any_element()
    }

    fn name_of(&self, chat: &Chat, scene: &PanelScene) -> SharedString {
        let name = options(&scene.tree, &chat.who).and_then(|(all, chosen, _)| all.iter().find(|o| o.id == chosen).or(all.first()));
        name.map_or(SharedString::default(), |o| one_line(&o.label))
    }

    /// The row over a talk; the signs at its right end are drawn by themselves.
    fn head(&self, chat: &Chat, scene: &PanelScene, host: &Rc<dyn InputHost>, look: &Look, window: &Window, cx: &mut Context<InputWindow>) -> Div {
        let name = div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().text_size(px(17.0)).font_weight(FontWeight::SEMIBOLD).text_color(look.t.text).child(self.name_of(chat, scene));
        div().flex_none().w_full().h(px(HEAD)).pl(px(BESIDE)).pr(px(BESIDE + chat.faces.len() as f32 * HEAD_STEP)).flex().items_center().gap(px(10.0)).child(name).children(self.pill(chat, scene, host, look, window, cx))
    }

    /// The model: a select as a small capsule.
    fn pill(&self, chat: &Chat, scene: &PanelScene, host: &Rc<dyn InputHost>, look: &Look, window: &Window, cx: &mut Context<InputWindow>) -> Option<Stateful<Div>> {
        let t = look.t;
        let id = chat.model.as_str();
        let Kind::Select { options, chosen, placeholder, enabled, .. } = &scene.tree.find(id)?.kind else { return None };
        let now = options.iter().find(|o| o.id == *chosen).map_or(placeholder, |o| &o.label);
        let handle = self.handles.get(id).cloned();
        let focused = handle.as_ref().is_some_and(|h| h.is_focused(window)) || self.menu_of() == Some(id);
        let menu = self.menu(id, Anchor::TopLeft, px(200.0), &scene.tree, host, look, window, cx);
        let mut shape = div()
            .id(ElementId::Name(SharedString::from(format!("ft-plugin-select-{id}"))))
            .relative()
            .child(recorder(self.drawn.clone(), format!("{id}/box")))
            .min_w_0()
            .max_w(px(320.0))
            .h(px(PILL))
            .px(px(13.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .rounded_full()
            .bg(t.raised)
            .border_1()
            .border_color(if focused || t.high_contrast { look.accent } else { gpui::transparent_black() })
            .text_size(px(BODY_FONT))
            .text_color(if *enabled { t.text } else { t.disabled })
            .whitespace_nowrap()
            .child(div().min_w_0().overflow_hidden().text_ellipsis().child(one_line(now)))
            .child(div().flex_none().font_family(GLYPH_FONT).text_size(px(9.0)).child(CHEVRON))
            .children(menu.map(|m| div().absolute().left_0().top(px(PILL + 4.0)).child(m)));
        if let Some(h) = &handle {
            shape = shape.track_focus(h);
        }
        if *enabled {
            let (tree, id) = (scene.tree.clone(), id.to_string());
            shape = shape.cursor_pointer().hover(|s| glass::lit(s, &t, look.raised_hover)).on_click(cx.listener(move |this, _, window, cx| {
                this.panel.open_menu(&id, &tree, window, cx);
                cx.notify();
            }));
        }
        Some(shape)
    }

    /// The signs of all who can be asked, each where it is on its way.
    #[allow(clippy::too_many_arguments)]
    fn faces(&mut self, chat: &Chat, scene: &PanelScene, host: &Rc<dyn InputHost>, look: &Look, wide: f32, dt: f32, window: &mut Window, cx: &mut Context<InputWindow>) -> Vec<AnyElement> {
        let t = look.t;
        let Some((all, chosen, enabled)) = options(&scene.tree, &chat.who) else { return Vec::new() };
        let at = all.iter().position(|o| o.id == chosen).unwrap_or(0);
        let handle = self.handles.get(&chat.who).cloned();
        let focused = handle.as_ref().is_some_and(|h| h.is_focused(window));
        for image in std::mem::take(&mut self.talk.turned) {
            let _ = window.drop_image(image);
        }
        self.talk.signs.retain(|id, _| all.iter().any(|o| o.id == *id));
        let scale = window.scale_factor();
        // The window goes to its size as the panel opens: they are where they belong in it, and do not run after it.
        let resized = std::mem::replace(&mut self.talk.wide, wide) != wide;
        let mut out = Vec::new();
        for (i, (option, face)) in all.iter().zip(&chat.faces).enumerate() {
            let (x, y, size, seen) = Talk::place(i, at, all.len(), chat.begins, wide);
            let there = Sign { x: Spring::at(x), y: Spring::at(y), size: Spring::at(size), seen: Spring::at(seen), turn: Spring::at(0.0) };
            let sign = self.talk.signs.entry(option.id.clone()).or_insert(there);
            if look.still {
                *sign = there;
            } else if resized {
                sign.x = there.x;
            }
            for (spring, to) in [(&mut sign.x, x), (&mut sign.y, y), (&mut sign.size, size), (&mut sign.seen, seen), (&mut sign.turn, 0.0)] {
                spring.go(to, dt);
                self.talk.moving |= spring.is != to;
            }
            let sign = *sign;
            let (size, seen) = (sign.size.is.max(8.0), sign.seen.is.clamp(0.0, 1.0));
            let picture = self.sign(face, scene, size, sign.turn.is, scale);
            // Never smaller to the pointer than a finger's width of it.
            let room = size.max(34.0);
            let (told, who, id) = (host.clone(), chat.who.clone(), option.id.clone());
            let marked = i == at;
            let ring = focused && marked;
            out.push(
                div()
                    .id(ElementId::NamedInteger(SharedString::from(format!("ft-plugin-choice-{}", chat.who)), i as u64))
                    .absolute()
                    .left(px(sign.x.is - room / 2.0))
                    .top(px(sign.y.is - room / 2.0))
                    .size(px(room))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_2()
                    .border_color(if ring { look.accent } else { gpui::transparent_black() })
                    // The signs are for a light ground; a letter is in the window's own colours.
                    .when(t.high_contrast && picture.is_some(), |d| d.bg(gpui::white()))
                    .child(recorder(self.drawn.clone(), format!("{}/{}/sign", chat.who, option.id)))
                    .when(enabled && !marked, |d| {
                        d.cursor_pointer().on_click(cx.listener(move |this, _, window, cx| {
                            this.panel.talk.pressed(false);
                            window.focus(&this.panel.box_focus, cx);
                            told.event(InputEvent::Panel(PanelEvent::Component(ui::Event::Chosen { id: who.clone(), option: id.clone() })));
                            cx.notify();
                        }))
                    })
                    .child(match picture {
                        Some(picture) => img(ImageSource::Render(picture)).size(px(size)).flex_none().object_fit(ObjectFit::Contain).opacity(if t.high_contrast { 1.0 } else { seen }).into_any_element(),
                        // Its first letter until the picture is here.
                        None => div().text_size(px(size * 0.6)).text_color(t.text).child(SharedString::from(option.label.chars().next().map(String::from).unwrap_or_default())).into_any_element(),
                    })
                    .into_any_element(),
            );
        }
        if let Some(h) = handle {
            // What has the focus where the signs are.
            out.push(div().id("ft-plugin-choice-focus").absolute().top_0().left_0().size(px(1.0)).track_focus(&h).into_any_element());
        }
        out
    }

    /// The picture of a sign for a box this wide, turned by so many degrees.
    fn sign(&mut self, face: &ChatFace, scene: &PanelScene, size: f32, turn: f32, scale: f32) -> Option<Arc<RenderImage>> {
        let wanted = face.picture?;
        let picture = &scene.pictures.iter().find(|(k, _)| *k == wanted)?.1;
        // Of a few sizes, not of each on the way from one to another.
        let side = [LINE_SIGN, HEAD_SIGN, OTHER_SIGN].into_iter().find(|s| size <= s + 1.0).unwrap_or(SIGN);
        let picture = picture.drawn_at((side * scale).round() as u32);
        if turn.abs() < 0.5 {
            return Some(picture.0);
        }
        let turned = picture.turned(turn.to_radians()).unwrap_or(picture).0;
        self.talk.turned.push(turned.clone());
        Some(turned)
    }

    /// The talks at the side.
    #[allow(clippy::too_many_arguments)]
    fn talks(&mut self, id: &str, rows: &[ListRow], chat: &Chat, scene: &PanelScene, host: &Rc<dyn InputHost>, look: &Look, window: &mut Window, cx: &mut Context<InputWindow>) -> AnyElement {
        let handle = self.handles.get(id).cloned();
        let focused = handle.as_ref().is_some_and(|h| h.is_focused(window));
        // Each line is a row or the name over some.
        let mut lines: Vec<Result<usize, SharedString>> = Vec::new();
        let mut slots = Vec::with_capacity(rows.len());
        for (i, row) in rows.iter().enumerate() {
            lines.extend(chat.groups.iter().filter(|g| g.from == row.id).map(|g| Err(one_line(&g.label))));
            slots.push(lines.len());
            lines.push(Ok(i));
        }
        let Some(state) = self.lists.get_mut(id) else { return div().into_any_element() };
        let selected = state.row.as_ref().and_then(|r| rows.iter().position(|x| &x.id == r));
        if state.shown != selected {
            state.shown = selected;
            if let Some(i) = selected {
                state.scroll.scroll_to_item(slots[i], ScrollStrategy::Nearest);
            }
        }
        state.slots = Some((slots, LINE));
        let scroll = state.scroll.clone();
        let look = *look;
        let t = look.t;
        let scale = window.scale_factor();
        let (view, host, list) = (cx.entity(), host.clone(), id.to_string());
        let (rows, drawn): (Rc<Vec<ListRow>>, _) = (Rc::new(rows.to_vec()), self.drawn.clone());
        let pictures: Rc<Vec<(ui::Picture, Picture)>> = Rc::new(scene.pictures.clone());
        let (open, waiting): (String, HashSet<String>) = (chat.open.clone(), chat.waiting.iter().cloned().collect());
        let beat = if look.still { 1.0 } else { 0.62 + 0.38 * (self.started.elapsed().as_secs_f32() * 4.0).sin() };
        let body = uniform_list(ElementId::Name(SharedString::from(format!("ft-plugin-list-{id}"))), lines.len(), move |range, _, _| {
            let line = |k: usize| {
                let base = div().relative().w_full().h(px(LINE)).flex().items_center().px(px(10.0)).whitespace_nowrap();
                let i = match lines.get(k)? {
                    Ok(i) => *i,
                    Err(name) => return Some(base.items_end().pb(px(6.0)).text_size(px(SMALL_FONT)).font_weight(FontWeight::SEMIBOLD).text_color(t.secondary).child(name.clone()).into_any_element()),
                };
                let row = rows.get(i)?;
                let (at, now) = (focused && selected == Some(i), row.id == open);
                let colour: Hsla = if at { t.selected_text.into() } else { t.text.into() };
                let sign = row.icon.and_then(|k| pictures.iter().find(|(x, _)| *x == k)).map(|(_, p)| p.drawn_at((LINE_SIGN * scale).round() as u32));
                let sign = match sign {
                    // On white, since it is for a light ground.
                    Some(p) => div().when(at || t.high_contrast, |d| d.rounded_full().bg(gpui::white())).child(img(ImageSource::Render(p.0)).size(px(LINE_SIGN))),
                    None if row.icon.is_none() => div().font_family(GLYPH_FONT).text_size(px(14.0)).text_color(colour).child(EDIT),
                    None => div().size(px(LINE_SIGN)),
                };
                let (view, host, list, id) = (view.clone(), host.clone(), list.clone(), row.id.clone());
                let shape = div().absolute().top(px(1.0)).bottom(px(1.0)).left_0().right_0().rounded(px(glass::ROW_RADIUS));
                Some(
                    base.id(ElementId::NamedInteger("ft-plugin-talk".into(), k as u64))
                        .child(recorder(drawn.clone(), format!("{list}/{id}")))
                        .cursor_pointer()
                        .gap(px(10.0))
                        .rounded(px(glass::ROW_RADIUS))
                        .map(|d| match (at, now) {
                            (true, _) => d.child(shape.accented(&t)),
                            (false, true) => d.child(shape.bg(t.raised_hover).when(t.high_contrast, |s| s.border_1().border_color(t.edge))),
                            (false, false) => d.hover(|s| glass::lit(s, &t, look.hover)),
                        })
                        .on_click(move |_, window, cx| {
                            let (list, row) = (list.clone(), id.clone());
                            view.update(cx, |this, cx| {
                                this.panel.talk.pressed(true);
                                this.panel.choose_row(&list, &row, None, window, cx);
                                // It changed what is beside it, and what is typed next is for that.
                                window.focus(&this.panel.box_focus, cx);
                                cx.notify();
                            });
                            host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::RowClicked { list, row })));
                        })
                        .child(div().relative().flex_none().w(px(LINE_SIGN)).flex().justify_center().child(sign))
                        .child(div().relative().flex_1().min_w_0().overflow_hidden().text_ellipsis().text_size(px(BODY_FONT)).text_color(colour).when(now, |d| d.font_weight(FontWeight::SEMIBOLD)).child(one_line(&row.title)))
                        .children(waiting.contains(&row.id).then(|| div().relative().flex_none().size(px(7.0)).rounded_full().bg(colour.opacity(beat))))
                        .into_any_element(),
                )
            };
            range.filter_map(line).collect()
        })
        .track_scroll(&scroll)
        .size_full();
        let scrolled = scroll.0.borrow().base_handle.clone();
        let mut frame = div().id(ElementId::Name(SharedString::from(format!("ft-plugin-list-frame-{id}")))).relative().size_full().child(body).child(listing::bar_of_scroll(scrolled, &t));
        if let Some(h) = &handle {
            frame = frame.track_focus(h);
        }
        div()
            .flex_none()
            .w(px(SIDE))
            .h_full()
            .p(px(8.0))
            .when(t.high_contrast, |d| d.border_r_1().border_color(t.edge))
            .child(div().relative().size_full().child(recorder(self.drawn.clone(), id.to_string())).child(frame))
            .into_any_element()
    }

    /// An answer is waited for: three dots that rise one after the other.
    pub(super) fn dots(&self, look: &Look) -> AnyElement {
        let time = self.started.elapsed().as_secs_f32();
        let dot = |k: usize| {
            let up = if look.still { 0.5 } else { 0.5 + 0.5 * (time * 5.2 - k as f32 * 0.9).sin() };
            div().size(px(8.0)).rounded_full().bg(Hsla::from(look.t.text).opacity(0.3 + 0.6 * up)).relative().top(px(-3.0 * up))
        };
        div().h(px(TALK_LINE)).flex().items_center().gap(px(6.0)).children((0..3).map(dot)).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_question_is_cut_at_a_line_or_after_some_characters() {
        assert_eq!(cut_short("短"), None);
        assert_eq!(cut_short(&"字".repeat(SHORT_CHARS)), None);
        for more in [1, 1_000] {
            assert_eq!(cut_short(&"字".repeat(SHORT_CHARS + more)).unwrap().chars().count(), SHORT_CHARS + 1);
        }
        let lines: Vec<String> = (0..20).map(|i| format!("第 {i} 行")).collect();
        assert_eq!(cut_short(&lines.join("\n")).unwrap(), format!("{}…", lines[..SHORT_LINES].join("\n")));
        assert_eq!(cut_short(&lines[..=SHORT_LINES].join("\n")).unwrap(), format!("{}…", lines[..SHORT_LINES].join("\n")));
        assert_eq!(cut_short(&(lines[..SHORT_LINES].join("\n") + "\n")), None);
    }

    /// The one chosen is in the middle and the largest; in a talk each has its own place whoever is chosen.
    #[test]
    fn the_signs_have_their_places() {
        for at in 0..4 {
            let all: Vec<_> = (0..4).map(|i| Talk::place(i, at, 4, true, 744.0)).collect();
            assert_eq!((all[at].0, all[at].2, all[at].3), (372.0, SIGN, 1.0));
            assert!(all.windows(2).all(|w| w[1].0 - w[0].0 >= OTHER_STEP), "{all:?}");
            // The window is as narrow as the screen: all of them are in it, and none on another.
            for wide in [564.0, 480.0] {
                let all: Vec<_> = (0..4).map(|i| Talk::place(i, at, 4, true, wide)).collect();
                assert!(all.iter().all(|s| s.0 - 17.0 >= 0.0 && s.0 + 17.0 <= wide), "{all:?}");
                assert!(all.windows(2).all(|w| w[1].0 - w[0].0 >= (w[0].2 + w[1].2) / 2.0), "{all:?}");
            }
            let small: Vec<_> = (0..4).map(|i| Talk::place(i, at, 4, false, 744.0).0).collect();
            assert_eq!(small[3], 744.0 - BESIDE - HEAD_SIGN / 2.0);
            assert_eq!(small[0], small[3] - 3.0 * HEAD_STEP);
        }
    }

    #[test]
    fn a_spring_gets_there_and_stops() {
        let mut spring = Spring::at(0.0);
        let mut most = 0.0f32;
        for _ in 0..200 {
            spring.go(100.0, 0.016);
            most = most.max(spring.is);
        }
        assert_eq!(spring, Spring::at(100.0));
        assert!((100.0..115.0).contains(&most), "a little past it and back: {most}");
        let mut late = Spring::at(0.0);
        (0..100).for_each(|_| late.go(1.0, 0.05));
        assert!((late.is - 1.0).abs() < 0.01, "slow frames too");
    }

    #[test]
    fn only_the_words_that_came_last_come_up() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let mut fresh = Fresh::default();
        fresh.see(&document::parse("天空"), at(0));
        assert_eq!(fresh.fades(at(0)), [(0, 0.0)]);
        fresh.see(&document::parse("天空是蓝的"), at(175));
        assert_eq!(fresh.fades(at(175)), [(0, 0.5), (6, 0.0)]);
        assert_eq!(fresh.fades(at(400)).iter().map(|f| f.0).collect::<Vec<_>>(), [0, 6]);
        fresh.see(&document::parse("天空是蓝的\n\n因为"), at(500));
        assert_eq!(fresh.fades(at(500)), [(0, 0.0)], "another block");
        assert!(fresh.fades(at(900)).is_empty());
        fresh.see(&document::parse("天空"), at(1_000));
        assert!(fresh.fades(at(1_000)).is_empty(), "less than there was");
    }
}
