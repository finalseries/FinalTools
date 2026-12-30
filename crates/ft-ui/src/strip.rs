//! The strip over the input window (`docs/08-plugins/panel.md`, section 5): a window of its own, which never takes the
//! keyboard, with what one background plug-in has going on, and the list that its capsule opens ([`list`]). What it shows is
//! asked of the host, and what the person does is told to it.

mod card;
mod cue;
mod glide;
mod list;
mod stack;

use ft_common::tr;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ft_common::placement::LAUNCHER_SURFACE;
use ft_plugin_core::strip::{Act, Strip};
#[cfg(test)]
use ft_plugin_core::strip::{Button, Icon};
use gpui::{
    div, hsla, linear_color_stop, linear_gradient, point, prelude::*, px, size, AnyElement, App,
    AsyncApp, Bounds, Context, Hsla, Render, SharedString, Task, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions,
};

use crate::pace::{Move, Moves};
use crate::glass::{self, Backdrop};
use crate::picture::Picture;
use crate::theme::{Theme, UI_FONT};

#[cfg(test)]
use crate::blocks::clock;
use crate::blocks::{glyph, one_line, Event, Local, Quiet, Scene};
use crate::slide::Slides;
pub(crate) use cue::finds;
pub(crate) use glide::{glides, Glide};

/// The colour of words that are not sung yet.
pub(crate) fn unsung(t: &Theme) -> Hsla {
    if t.high_contrast {
        t.secondary.into()
    } else {
        Hsla::from(t.text).opacity(0.36)
    }
}

pub use card::{card_height, Says, CARD_WIDTH};
use card::most_wide;
use ft_plugin_core::blocks::{Click, STEPS};
pub use list::{list_height, LIST_WIDTH};
pub use stack::{stack_fits, stack_height, stack_width, STACK_RIGHT};

/// Its height, and the gap to the input window under it, in logical units.
const INITIAL_HEIGHT: f32 = 72.0;
pub const GAP: f32 = 8.0;
/// How far the list hangs from the strip's top and from its right edge.
pub const LIST_TOP: f32 = 48.0;
pub const LIST_RIGHT: f32 = 12.0;

#[cfg(test)]
const BUTTON: f32 = 28.;
const LINE: f32 = 18.;
const SMALL: f32 = 12.;
const EXPAND_ID: &str = "ft-strip expand";
/// How long the second line takes to change, and how far the next one comes from.
const CHANGE: Duration = Duration::from_millis(280);
const COMES_FROM: f32 = 9.0;
/// The progress is drawn again this often while it moves.
const TICK: Duration = Duration::from_millis(500);

/// What a plug-in shows on its strip.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub plugin: String,
    /// The one it sent, or the plug-in's own icon.
    pub picture: Option<Picture>,
    pub images: Arc<[Option<Picture>]>,
    /// The colour of the picture it sent ([`Picture::tint`]), which its bars and a breath of its ground have.
    pub tint: Option<(f32, f32)>,
    pub strip: Arc<Strip>,
    /// When it was sent: its progress is counted from then.
    pub came: Instant,
}

/// A picture's colour, as light or dark as it takes to be seen.
pub(crate) fn tinted((h, s): (f32, f32), t: &Theme) -> Hsla {
    hsla(h, s.clamp(0.35, 0.75), if t.dark { 0.66 } else { 0.42 }, 1.0)
}

impl Shown {
    /// The colour of its bars: the picture's, as light or dark as it takes to be seen.
    fn colour(&self, t: &Theme) -> Hsla {
        match self.tint.filter(|_| !t.high_contrast) {
            Some(tint) => tinted(tint, t),
            None => t.selected_background.into(),
        }
    }

    /// Where the progress is at `now`, in milliseconds.
    fn at(&self, now: Instant) -> u32 {
        self.strip.clock().map_or(0, |p| {
            let gone = if p.moves { now.saturating_duration_since(self.came).as_millis().min(u128::from(u32::MAX)) as u32 } else { 0 };
            let at = p.at.saturating_add(gone);
            if p.of > 0 {
                at.min(p.of)
            } else {
                at
            }
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StripEvent {
    /// The plug-in is to be opened.
    Opened(String),
    /// The capsule was pressed: its list is to come, or to go.
    ListToggled,
    /// A frame drawn while the strip comes or goes ([`StripHost::folds`]) is on the screen: time for the next.
    Frame,
    /// What a gauge says is there a while longer: is the pointer still on it?
    Looked,
    Did {
        plugin: String,
        act: Act,
    },
}

pub trait StripHost {
    fn visible(&self) -> bool {
        true
    }
    fn shown(&self) -> Option<Shown>;
    /// The list stands under the strip.
    fn list_open(&self) -> bool;
    /// How much of the strip is there while it comes out of the input window or goes into it.
    fn folds(&self) -> Option<f32> {
        None
    }
    /// The gauge of the input row that the pointer is on, with what it says.
    fn says(&self) -> Option<Says> {
        None
    }
    /// The system does not animate what is inside windows.
    fn still(&self) -> bool;
    fn event(&self, event: StripEvent);
}

/// The host's hold on one of the windows. Main thread only.
pub struct Handle<V: 'static> {
    window: WindowHandle<V>,
    cx: AsyncApp,
    hwnd: isize,
    rounded: Rc<Cell<bool>>,
}

impl<V> Clone for Handle<V> {
    fn clone(&self) -> Handle<V> {
        Handle { window: self.window, cx: self.cx.clone(), hwnd: self.hwnd, rounded: self.rounded.clone() }
    }
}

impl<V: Render> Handle<V> {
    /// The native window, for the host's placing, showing and hiding.
    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    /// Whether the system rounds the native window's corners: the edge drawn inside it goes along.
    pub fn set_rounded(&self, rounded: bool) {
        self.rounded.set(rounded);
        self.refresh();
    }

    /// Draws the window again. Safe from anywhere on the main thread, as `InputHandle::refresh` is.
    pub fn refresh(&self) {
        self.change(|_, _, cx| cx.notify());
    }

    fn change(&self, update: fn(&mut V, &mut Window, &mut Context<V>)) {
        let window = self.window;
        let apply = move |cx: &mut AsyncApp| window.update(cx, update).is_ok();
        let mut cx = self.cx.clone();
        if !apply(&mut cx) {
            self.cx
                .spawn(async move |cx| {
                    apply(cx);
                })
                .detach();
        }
    }
}

impl Handle<StripWindow> {
    /// Cancel the clock and release the atlas entries even if there are no more frames.
    pub fn hidden(&self) {
        self.change(|view, window, _| {
            if !view.host.visible() {
                view.suspend(window);
            }
        });
    }
}

pub type StripHandle = Handle<StripWindow>;
pub type ListHandle = Handle<list::ListWindow>;
pub type CardHandle = Handle<card::CardWindow>;
pub type StackHandle = Handle<stack::StackWindow>;

/// Makes the strip's window, hidden. `ready` gets it from outside GPUI's state, a moment later.
pub fn open(cx: &mut App, host: Rc<dyn StripHost>, ready: impl FnOnce(gpui::Result<StripHandle>) + 'static) {
    make(cx, size(px(LAUNCHER_SURFACE.width_dip as f32), px(INITIAL_HEIGHT)), ready, move |rounded, _| StripWindow::new(host, rounded));
}

/// Makes the list's window, hidden.
pub fn open_list(cx: &mut App, host: Rc<dyn StripHost>, ready: impl FnOnce(gpui::Result<ListHandle>) + 'static) {
    make(cx, size(px(LIST_WIDTH), px(INITIAL_HEIGHT)), ready, move |rounded, _| list::ListWindow::new(host, rounded));
}

/// Makes the window of what a gauge says, hidden.
pub fn open_card(cx: &mut App, host: Rc<dyn StripHost>, ready: impl FnOnce(gpui::Result<CardHandle>) + 'static) {
    make(cx, size(px(CARD_WIDTH), px(INITIAL_HEIGHT)), ready, move |rounded, _| card::CardWindow::new(host, rounded));
}

/// Makes the window of those that stand over a gauge, hidden.
pub fn open_stack(cx: &mut App, host: Rc<dyn StripHost>, ready: impl FnOnce(gpui::Result<StackHandle>) + 'static) {
    make(cx, size(px(CARD_WIDTH), px(INITIAL_HEIGHT)), ready, move |rounded, _| stack::StackWindow::new(host, rounded));
}

/// A way into GPUI for a host that is outside it.
pub fn from_outside(cx: &AsyncApp, act: impl FnOnce(&mut App) + 'static) {
    cx.spawn(async move |cx| cx.update(act)).detach();
}

fn make<V: Render>(
    cx: &mut App,
    size: gpui::Size<gpui::Pixels>,
    ready: impl FnOnce(gpui::Result<Handle<V>>) + 'static,
    view: impl FnOnce(Rc<Cell<bool>>, &mut Context<V>) -> V + 'static,
) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.0), px(0.0)), size))),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        ..crate::pace::options()
    };
    let rounded = Rc::new(Cell::new(false));
    let of_view = rounded.clone();
    let opening = cx.open_window(options, move |_, cx| cx.new(|cx| view(of_view, cx)));
    cx.spawn(async move |cx| {
        let opened = opening.await.and_then(|window| {
            let hwnd = window.update(cx, |_, window, _| crate::native::hwnd(window))?;
            let hwnd = hwnd.ok_or_else(|| gpui::private::anyhow::anyhow!("the window has no native handle"))?;
            Ok(Handle { window, cx: cx.clone(), hwnd, rounded })
        });
        ready(opened);
    })
    .detach();
}

pub struct StripWindow {
    host: Rc<dyn StripHost>,
    rounded: Rc<Cell<bool>>,
    slides: Slides,
    local: Local,
    received: std::sync::Weak<Strip>,
    translated: Option<Rc<ft_plugin_core::blocks::Layout>>,
    /// The progress was put elsewhere, on the strip that came then: it goes on from there until the plug-in says more.
    sought: Option<(Instant, u32, Instant)>,
    /// The second line, and the one it took the place of. The number tells a change of them from the next.
    line: (usize, SharedString, Option<SharedString>),
    /// When that was, on a quiet strip.
    turned: Option<Instant>,
    /// Where the line that is due stands on a quiet strip.
    cue: cue::Cue,
    /// How far that line has gone along its place.
    follows: glide::Follows,
    /// How that line was drawn last, and the one before it.
    glides: [Option<Glide>; 2],
    /// The button under the pointer: what it does is said as it is called now.
    over: Option<SharedString>,
    /// When it is drawn next by itself, and the timer until then. A sooner one takes its place, and that ends it.
    due: Option<(Instant, Task<()>)>,
    /// The next frame of a picture that moves.
    again: crate::pace::Again,
    /// What the progress is of. Of another one nothing is held or put elsewhere any more.
    about: About,
    backdrop: Backdrop,
}

/// The plug-in, the title and what stands beside it, and the length.
type About = (String, String, String, u32);

fn about(shown: &Shown) -> About {
    let s = &shown.strip;
    (shown.plugin.clone(), s.title.clone(), s.detail.clone(), s.progress.map_or(0, |p| p.of))
}

impl StripWindow {
    fn new(host: Rc<dyn StripHost>, rounded: Rc<Cell<bool>>) -> StripWindow {
        StripWindow {
            host,
            rounded,
            slides: Slides::default(),
            local: Local::default(),
            received: Default::default(),
            translated: None,
            sought: None,
            line: Default::default(),
            turned: None,
            cue: Default::default(),
            follows: Default::default(),
            glides: Default::default(),
            over: None,
            due: None,
            again: Default::default(),
            about: Default::default(),
            backdrop: Backdrop::default(),
        }
    }

    fn finish_frame(&mut self, window: &mut Window) {
        self.local.finish_frame(|p| {
            let _ = window.drop_image(p.0);
        });
    }

    fn suspend(&mut self, window: &mut Window) {
        self.over = None;
        self.due = None;
        self.cue = Default::default();
        self.reset_layout(window);
    }

    fn reset_layout(&mut self, window: &mut Window) {
        // An empty frame retires every image of the previous one.
        self.finish_frame(window);
        self.slides.keep(|_| false);
        self.local.renew();
        self.received = Default::default();
        self.translated = None;
    }

    /// Another line has come to where this one was.
    fn turn_line(&mut self, text: SharedString, glide: Option<Glide>) {
        if self.line.1 != text {
            let was = std::mem::replace(&mut self.line.1, text);
            self.line.0 += 1;
            self.line.2 = Some(was).filter(|w| !w.is_empty());
            self.glides[1] = self.glides[0].map(Glide::stopped);
        }
        self.glides[0] = glide;
    }

    /// Draws once more in a moment. A hidden window is not drawn, so nothing goes on there.
    fn tick(&mut self, after: Duration, cx: &mut Context<Self>) {
        let at = cx.background_executor().now() + after;
        if self.due.as_ref().is_some_and(|due| due.0 <= at) {
            return;
        }
        let timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            let _ = this.update(cx, |this, cx| {
                this.due = None;
                if this.host.visible() {
                    cx.notify();
                }
            });
        });
        self.due = Some((at, timer));
    }

    /// Where the progress is: where the person holds it, or put it, or as the plug-in has it.
    fn at(&self, shown: &Shown, now: Instant) -> u32 {
        let of = shown.strip.clock().map_or(0, |p| p.of);
        if let Some(part) = self.slides.held("") {
            return (part * of as f32).round() as u32;
        }
        match self.sought {
            Some((came, at, then)) if came == shown.came => {
                let moves = shown.strip.clock().is_some_and(|p| p.moves);
                let gone = if moves { now.saturating_duration_since(then).as_millis() as u32 } else { 0 };
                at.saturating_add(gone).min(of)
            }
            _ => shown.at(now),
        }
    }

    /// The second line, which changes by going up.
    fn second(&mut self, text: SharedString, glide: Option<Glide>, still: bool, t: &Theme) -> AnyElement {
        self.turn_line(text, glide);
        let went = self.glides[1];
        let line = |text: &SharedString, glide| {
            let line = match glide {
                Some(glide) => div().child(glides(text.clone(), glide, unsung(t))),
                None => one_line(text.clone()),
            };
            line.absolute().left_0().w_full().h(px(LINE)).line_height(px(LINE)).text_size(px(12.5)).text_color(t.text)
        };
        let (n, now, was) = &self.line;
        let all = div().debug_selector(|| "ft-strip-line".into()).relative().flex_1().min_w_0().h(px(LINE)).overflow_hidden();
        if still || *n <= 1 {
            return all.child(line(now, glide).top_0()).into_any_element();
        }
        let change = || Move::once(CHANGE).eased();
        let goes = was
            .as_ref()
            .map(|was| line(was, went).moves(("ft-strip-goes", *n), change(), |d, k| d.top(px(-COMES_FROM * k)).opacity(1.0 - k)));
        all.children(goes)
            .child(line(now, glide).moves(("ft-strip-comes", *n), change(), |d, k| d.top(px(COMES_FROM * (1.0 - k))).opacity(k)))
            .into_any_element()
    }
}

impl Render for StripWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::of(cx);
        self.backdrop.follow(&t, window);
        let root = div().relative().size_full().font_family(UI_FONT).text_color(t.text).child(glass::ground(&t));
        let Some(shown) = self.host.shown().filter(|_| self.host.visible()) else {
            self.suspend(window);
            // What the pointer was on is not there in this frame. If it is again, that is told.
            self.local = Local::default();
            return root;
        };
        self.slides.drawn_anew();
        let about = about(&shown);
        if self.about != about {
            self.reset_layout(window);
            self.about = about.clone();
            self.sought = None;
            self.follows = Default::default();
        }
        let strip = &shown.strip;
        let legacy = strip.layout.is_none();
        // Translate an old snapshot once, not on every frame of a drag.
        let fresh = !std::ptr::eq(self.received.as_ptr(), Arc::as_ptr(strip));
        if fresh {
            self.translated = legacy.then(|| Rc::new(strip.blocks().into_owned()));
        }
        let translated = self.translated.clone();
        let tree = strip.layout.as_deref().or(translated.as_deref()).expect("a layout or the translated fields");
        if fresh {
            self.local.refresh(tree, &self.slides);
            self.received = Arc::downgrade(strip);
            self.due = None;
        }
        let now = cx.background_executor().now();
        let at = self.at(&shown, now);
        let reset = self.local.expire(tree, now, self.slides.dragging());
        let still = self.host.still();
        let sung = tree.lines.partition_point(|l| l.at <= at);
        let glide = sung.checked_sub(1).map(|k| {
            let to = tree.lines.get(sung).map_or(tree.progress.map_or(0, |p| p.of), |l| l.at);
            let held = self.slides.held("").is_some();
            // At the end nothing goes on, whatever the line has still to come.
            let moves = !held && tree.progress.is_some_and(|p| p.moves && (p.of == 0 || at < p.of));
            self.follows.glide((tree.lines[k].at, to), at, held, moves, still, now).with(&tree.lines[k].sung)
        });
        let wakes = sung.checked_sub(1).and_then(|k| glide?.wakes(&tree.lines[k].sung));
        let (mut quiet, mut words) = (None, None);
        if legacy && strip.quiet {
            let over = self.local.over(&self.slides, self.host.list_open());
            let (k, goes_on) = self.cue.turn(over, still, now);
            if goes_on {
                crate::pace::frame(window);
            }
            let due = strip.lines.partition_point(|l| l.at <= at);
            // Its letters are counted where it is known when each is sung.
            let own = |l: &ft_plugin_core::blocks::Line| if l.sung.is_empty() || l.text.trim().is_empty() { l.text.trim().to_string() } else { l.text.clone() };
            let says = |k: Option<usize>| k.and_then(|k| strip.lines.get(k)).map(own).unwrap_or_default();
            let turn = self.line.0;
            self.turn_line(says(due.checked_sub(1)).into(), glide);
            if self.line.0 != turn {
                self.turned = Some(now);
            }
            let goes = !still && self.turned.is_some_and(|then| now.saturating_duration_since(then) < CHANGE);
            let (n, now, was) = self.line.clone();
            // What this line means is more use than the one after it.
            let under = due.checked_sub(1).map(|k| strip.lines[k].under.trim()).filter(|u| !u.is_empty());
            let next = under.map_or_else(|| says(Some(due)).trim().to_string(), String::from).into();
            let all = cue::Words { n, now, was, goes, next, glide: glide.unwrap_or_default(), went: self.glides[1].unwrap_or_default() };
            quiet = Some(Quiet { over, seen: self.cue.others(k), room: all.room(window), slot: self.cue.slot.clone() });
            words = Some((all, k));
        }
        let mut second = legacy.then(|| {
            let says = self.over.as_ref().and_then(|over| {
                let button = strip
                    .buttons
                    .iter()
                    .find(|b| over.strip_prefix("ft-strip-") == Some(b.id.as_str()))
                    .map(|b| SharedString::from(b.label.clone()));
                button.or_else(|| (over == EXPAND_ID).then(|| tr!("展开", "Show More").into()))
            });
            if let Some(says) = says {
                words = None;
                one_line(says).flex_1().h(px(LINE)).line_height(px(LINE)).text_size(px(SMALL)).text_color(t.secondary).into_any_element()
            } else if quiet.is_some() {
                self.over = None;
                let text = if self.line.1.is_empty() { strip.text.clone() } else { String::new() };
                one_line(text).flex_1().h(px(LINE)).line_height(px(LINE)).text_size(px(12.5)).into_any_element()
            } else {
                self.over = None;
                self.second(strip.line_at(at).1.to_string().into(), glide, still, &t)
            }
        });
        let view = cx.entity().downgrade();
        let progress_of = tree.progress.map(|p| p.of);
        let send = Rc::new(move |event: Event, cx: &mut App| {
            let now = cx.background_executor().now();
            let _ = view.update(cx, |this, cx| {
                let Some(current) = this.host.shown().filter(|s| self::about(s) == about) else { return };
                let tell = |act| this.host.event(StripEvent::Did { plugin: current.plugin.clone(), act });
                match event {
                    Event::Hover(id, on) => {
                        if on {
                            this.over = Some(id.into());
                        } else if this.over.as_deref() == Some(&id) {
                            this.over = None;
                        }
                    }
                    Event::Click(Click::Toggle(key)) => {
                        if let Some(tree) = &current.strip.layout {
                            this.local.toggle(key, tree);
                        }
                    }
                    Event::Click(Click::List) => this.host.event(StripEvent::ListToggled),
                    Event::Click(Click::Open) => this.host.event(StripEvent::Opened(current.plugin)),
                    Event::Click(Click::Press(button)) => tell(Act::Pressed { button }),
                    Event::Seek(at, done) => {
                        // The host can receive a different clock before we draw its first frame.
                        if done && current.strip.clock().map(|p| p.of) == progress_of && current.strip.offers(&Act::Sought { at }) {
                            this.sought = Some((current.came, at, now));
                            this.follows = Default::default();
                            tell(Act::Sought { at });
                        }
                    }
                    Event::Slider(item, value, done) => {
                        this.local.values.insert(item.clone(), value.min(STEPS));
                        tell(Act::ItemSet { item, value, done });
                    }
                }
                cx.notify();
            });
        });
        let accent = shown.colour(&t);
        let cover = [shown.picture.clone()];
        let mut scene = Scene {
            tree,
            local: &mut self.local,
            slides: &self.slides,
            images: if legacy { &cover } else { &shown.images },
            scale: window.scale_factor(),
            theme: &t,
            accent,
            at,
            send,
            list_open: self.host.list_open(),
            second: second.take(),
            legacy,
            quiet,
            glide: glide.unwrap_or_default(),
            fade: None,
            serial: 0,
            bar_visible: false,
            lines_visible: false,
            still,
            moves: None,
        };
        let content = scene.node(&tree.root, false, false);
        let edge = scene.edge();
        let mut next = reset;
        if let Some(after) = scene.moves {
            self.again.after(after, window, cx);
        }
        if let Some(p) = tree.progress.filter(|p| p.moves && (p.of == 0 || at < p.of) && self.slides.held("").is_none()) {
            let line = tree
                .lines
                .get(tree.lines.partition_point(|l| l.at <= at))
                .filter(|l| scene.lines_visible && (p.of == 0 || l.at <= p.of))
                .map(|l| Duration::from_millis((l.at - at).into()));
            next = next.into_iter().chain(line).chain(wakes).chain(scene.bar_visible.then_some(TICK)).min();
        }
        self.finish_frame(window);
        if let Some(after) = next {
            self.tick(after, cx);
        } else {
            self.due = None;
        }
        let wash = shown.tint.filter(|_| !t.high_contrast).map(|_| {
            div().absolute().size_full().bg(linear_gradient(
                90.,
                linear_color_stop(accent.opacity(0.10), 0.),
                linear_color_stop(accent.opacity(0.02), 1.),
            ))
        });
        let folds = self.host.folds();
        if folds.is_some() {
            let host = self.host.clone();
            crate::pace::next(window, move || host.event(StripEvent::Frame));
        }
        let body = div()
            .id("layout")
            .absolute()
            .bottom_0()
            .left_0()
            .w_full()
            .h(px(strip.height() as f32))
            .overflow_hidden()
            .opacity(folds.unwrap_or(1.))
            .flex()
            .flex_col()
            .on_hover(cx.listener(|this, on: &bool, _, cx| {
                this.local.pointer(*on, cx.background_executor().now());
                if !on {
                    // A button that goes with the pointer does not tell that it was left.
                    this.over = None;
                }
                cx.notify();
            }))
            .child(content)
            .children(words.map(|(words, k)| words.draw(k, &self.cue.slot, still, accent, &t, window)))
            .children(edge);
        root.overflow_hidden()
            .children(wash)
            .child(body)
            .child(self.slides.follows())
            .child(glass::rim(&t, glass::window_radius(self.rounded.get())))
    }
}

#[cfg(test)]
mod tests;
