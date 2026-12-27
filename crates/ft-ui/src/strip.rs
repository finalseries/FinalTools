//! The strip over the input window (`docs/08-plugins/panel.md`, section 5): a window of its own, which never takes the
//! keyboard, with what one background plug-in has going on, and the list that its capsule opens ([`list`]). What it shows is
//! asked of the host, and what the person does is told to it.

mod card;
mod list;
mod slide;

use ft_common::tr;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ft_common::placement::LAUNCHER_SURFACE;
use ft_plugin_core::strip::{Act, Button, Icon, Strip};
use gpui::{
    div, ease_out_quint, hsla, img, linear_color_stop, linear_gradient, point, prelude::*, px, size, Animation, AnimationExt, AnyElement, App, AsyncApp, Bounds, Context, Div, FontWeight, Hsla, ImageSource, ObjectFit, Render, SharedString,
    Stateful, StyledImage, Task, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions,
};

use crate::glass::{self, Backdrop, Glassy};
use crate::picture::Picture;
use crate::theme::{Theme, GLYPH_FONT, UI_FONT};

pub use card::{card_height, Says, CARD_WIDTH};
pub use list::{list_height, LIST_WIDTH};
use slide::Slides;

/// Its height, and the gap to the input window under it, in logical units.
pub const HEIGHT: f32 = 72.0;
pub const GAP: f32 = 8.0;
/// How far the list hangs from the strip's top and from its right edge.
pub const LIST_TOP: f32 = 48.0;
pub const LIST_RIGHT: f32 = 12.0;

const PAD: f32 = 10.0;
const PICTURE: f32 = 52.0;
const TITLE: f32 = 13.5;
const SMALL: f32 = 12.0;
const LINE: f32 = 18.0;
/// A round button, and the strong one.
const BUTTON: f32 = 28.0;
const STRONG: f32 = 32.0;
const CAPSULE: f32 = 116.0;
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
    /// The colour of the picture it sent ([`Picture::tint`]), which its bars and a breath of its ground have.
    pub tint: Option<(f32, f32)>,
    pub strip: Arc<Strip>,
    /// When it was sent: its progress is counted from then.
    pub came: Instant,
}

impl Shown {
    /// The colour of its bars: the picture's, as light or dark as it takes to be seen.
    fn colour(&self, t: &Theme) -> Hsla {
        match self.tint.filter(|_| !t.high_contrast) {
            Some((h, s)) => hsla(h, s.clamp(0.35, 0.75), if t.dark { 0.66 } else { 0.42 }, 1.0),
            None => t.selected_background.into(),
        }
    }

    /// Where the progress is at `now`, in milliseconds.
    fn at(&self, now: Instant) -> u32 {
        self.strip.progress.map_or(0, |p| {
            let gone = if p.moves { now.saturating_duration_since(self.came).as_millis().min(u128::from(u32::MAX)) as u32 } else { 0 };
            let at = p.at.saturating_add(gone);
            if p.of > 0 { at.min(p.of) } else { at }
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
    Did { plugin: String, act: Act },
}

pub trait StripHost {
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
        let window = self.window;
        let apply = move |cx: &mut AsyncApp| window.update(cx, |_, _, cx| cx.notify()).is_ok();
        let mut cx = self.cx.clone();
        if !apply(&mut cx) {
            self.cx.spawn(async move |cx| {
                apply(cx);
            })
            .detach();
        }
    }
}

pub type StripHandle = Handle<StripWindow>;
pub type ListHandle = Handle<list::ListWindow>;
pub type CardHandle = Handle<card::CardWindow>;

/// Makes the strip's window, hidden. `ready` gets it from outside GPUI's state, a moment later.
pub fn open(cx: &mut App, host: Rc<dyn StripHost>, ready: impl FnOnce(gpui::Result<StripHandle>) + 'static) {
    make(cx, size(px(LAUNCHER_SURFACE.width_dip as f32), px(HEIGHT)), ready, move |rounded, _| StripWindow::new(host, rounded));
}

/// Makes the list's window, hidden.
pub fn open_list(cx: &mut App, host: Rc<dyn StripHost>, ready: impl FnOnce(gpui::Result<ListHandle>) + 'static) {
    make(cx, size(px(LIST_WIDTH), px(HEIGHT)), ready, move |rounded, _| list::ListWindow::new(host, rounded));
}

/// Makes the window of what a gauge says, hidden.
pub fn open_card(cx: &mut App, host: Rc<dyn StripHost>, ready: impl FnOnce(gpui::Result<CardHandle>) + 'static) {
    make(cx, size(px(CARD_WIDTH), px(HEIGHT)), ready, move |rounded, _| card::CardWindow::new(host, rounded));
}

/// A way into GPUI for a host that is outside it.
pub fn from_outside(cx: &AsyncApp, act: impl FnOnce(&mut App) + 'static) {
    cx.spawn(async move |cx| cx.update(act)).detach();
}

fn make<V: Render>(cx: &mut App, size: gpui::Size<gpui::Pixels>, ready: impl FnOnce(gpui::Result<Handle<V>>) + 'static, view: impl FnOnce(Rc<Cell<bool>>, &mut Context<V>) -> V + 'static) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.0), px(0.0)), size))),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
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
    /// The progress was put elsewhere, on the strip that came then: it goes on from there until the plug-in says more.
    sought: Option<(Instant, u32, Instant)>,
    /// The second line, and the one it took the place of. The number tells a change of them from the next.
    line: (usize, SharedString, Option<SharedString>),
    /// The button under the pointer: what it does is said as it is called now.
    over: Option<SharedString>,
    /// When it is drawn next by itself, and the timer until then. A sooner one takes its place, and that ends it.
    due: Option<(Instant, Task<()>)>,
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

/// `m:ss`, or `h:mm:ss`.
fn clock(ms: u32) -> String {
    let s = ms / 1_000;
    let (h, m, s) = (s / 3_600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// The glyph in [`GLYPH_FONT`].
fn glyph(icon: Icon) -> &'static str {
    match icon {
        Icon::Play => "\u{F5B0}",
        Icon::Pause => "\u{F8AE}",
        Icon::Stop => "\u{E978}",
        Icon::Previous => "\u{F8AC}",
        Icon::Next => "\u{F8AD}",
        Icon::Close => "\u{E711}",
        Icon::Check => "\u{E73E}",
        Icon::Add => "\u{E710}",
        Icon::Dot => "\u{E915}",
    }
}

/// No plug-in's button has it: an id has no space.
const EXPAND_ID: &str = "ft-strip expand";
const EXPAND: &str = "\u{E740}";
const DOWN: &str = "\u{E70D}";

fn one_line(text: impl Into<SharedString>) -> Div {
    div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(text.into())
}

impl StripWindow {
    fn new(host: Rc<dyn StripHost>, rounded: Rc<Cell<bool>>) -> StripWindow {
        StripWindow { host, rounded, slides: Slides::default(), sought: None, line: Default::default(), over: None, due: None, about: Default::default(), backdrop: Backdrop::default() }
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
                cx.notify();
            });
        });
        self.due = Some((at, timer));
    }

    /// Where the progress is: where the person holds it, or put it, or as the plug-in has it.
    fn at(&self, shown: &Shown, now: Instant) -> u32 {
        let of = shown.strip.progress.map_or(0, |p| p.of);
        if let Some(part) = self.slides.held("") {
            return (part * of as f32).round() as u32;
        }
        match self.sought {
            Some((came, at, then)) if came == shown.came => {
                let moves = shown.strip.progress.is_some_and(|p| p.moves);
                let gone = if moves { now.saturating_duration_since(then).as_millis() as u32 } else { 0 };
                at.saturating_add(gone).min(of)
            }
            _ => shown.at(now),
        }
    }

    /// A round button that says what it does in the second line while the pointer is on it.
    fn button(&self, id: impl Into<SharedString>, icon: impl IntoElement, (side, font): (f32, f32), t: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = id.into();
        div()
            .id(id.clone())
            .flex_none()
            .size(px(side))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .font_family(GLYPH_FONT)
            .text_size(px(font))
            .text_color(t.text)
            .child(icon.into_element())
            .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                if *on {
                    this.over = Some(id.clone());
                } else if this.over.as_ref() == Some(&id) {
                    this.over = None;
                }
                cx.notify();
            }))
    }

    fn act(&self, b: &Button, plugin: &str, t: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let name = format!("ft-strip-{}", b.id);
        let of = if b.strong { (STRONG, 13.0) } else { (BUTTON, 12.0) };
        // The font's two bars are hairlines beside its other signs.
        let sign = if b.icon == Icon::Pause {
            let bar = || div().w(px(3.5)).h(px(12.0)).rounded(px(1.0)).bg(if b.strong { t.background } else { t.text });
            div().flex().gap(px(3.0)).child(bar()).child(bar()).into_any_element()
        } else {
            glyph(b.icon).into_any_element()
        };
        let (host, plugin, id, enabled, hover) = (self.host.clone(), plugin.to_string(), b.id.clone(), b.enabled, t.hover);
        self.button(name.clone(), sign, of, t, cx)
            .debug_selector(move || name)
            .when(b.strong, |d| d.bg(t.text).text_color(t.background))
            .when(!enabled, |d| if t.high_contrast { d.text_color(t.disabled) } else { d.opacity(0.35) })
            .when(enabled, |d| {
                let d = d.cursor_pointer().active(|s| s.opacity(0.7));
                let d = if b.strong { d.hover(|s| s.opacity(0.88)) } else { d.hover(|s| glass::lit(s, t, hover)) };
                d.on_click(move |_, _, _| host.event(StripEvent::Did { plugin: plugin.clone(), act: Act::Pressed { button: id.clone() } }))
            })
    }

    /// The second line, which changes by going up.
    fn second(&mut self, text: SharedString, still: bool, t: &Theme) -> AnyElement {
        if self.line.1 != text {
            let was = std::mem::replace(&mut self.line.1, text);
            self.line.0 += 1;
            self.line.2 = Some(was).filter(|w| !w.is_empty());
        }
        let line = |text: &SharedString| one_line(text.clone()).absolute().left_0().w_full().h(px(LINE)).line_height(px(LINE)).text_size(px(12.5)).text_color(t.text);
        let (n, now, was) = &self.line;
        let all = div().debug_selector(|| "ft-strip-line".into()).relative().flex_1().min_w_0().h(px(LINE)).overflow_hidden();
        if still || *n <= 1 {
            return all.child(line(now).top_0()).into_any_element();
        }
        let change = || Animation::new(CHANGE).with_easing(ease_out_quint());
        let goes = was.as_ref().map(|was| line(was).with_animation(("ft-strip-goes", *n), change(), |d, k| d.top(px(-COMES_FROM * k)).opacity(1.0 - k)));
        all.children(goes).child(line(now).with_animation(("ft-strip-comes", *n), change(), |d, k| d.top(px(COMES_FROM * (1.0 - k))).opacity(k))).into_any_element()
    }
}

impl Render for StripWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::of(cx);
        self.backdrop.follow(&t, window);
        let root = div().relative().size_full().font_family(UI_FONT).text_color(t.text).child(glass::ground(&t));
        let Some(shown) = self.host.shown() else {
            self.over = None;
            return root;
        };
        self.slides.drawn_anew();
        let about = about(&shown);
        if self.about != about {
            self.slides.forget("");
            (self.about, self.sought) = (about.clone(), None);
        }
        let (strip, still) = (shown.strip.clone(), self.host.still());
        let now = cx.background_executor().now();
        let at = self.at(&shown, now);
        // At its end it moves no more, and what is said to come after that does not.
        let end = strip.progress.map(|p| p.of).filter(|of| *of > 0);
        let moves = strip.progress.is_some_and(|p| p.moves) && end.is_none_or(|end| at < end);
        let (_, line) = strip.line_at(at);
        if moves {
            // The next line on its moment, and the clock and the bar now and then.
            let next = strip.lines.get(strip.lines.partition_point(|l| l.at <= at)).filter(|l| end.is_none_or(|end| l.at <= end)).map(|l| Duration::from_millis(u64::from(l.at - at)));
            let bar = end.map(|_| TICK);
            if let Some(after) = next.into_iter().chain(bar).min() {
                self.tick(after.max(Duration::from_millis(15)), cx);
            }
        }

        let scale = window.scale_factor();
        let (of, whose) = (self.host.clone(), shown.plugin.clone());
        let opens = |d: Stateful<Div>| {
            let (host, plugin) = (of.clone(), whose.clone());
            d.cursor_pointer().on_click(move |_, _, _| host.event(StripEvent::Opened(plugin.clone())))
        };
        let wash = shown.tint.filter(|_| !t.high_contrast).map(|_| {
            let c = shown.colour(&t);
            div().absolute().size_full().bg(linear_gradient(90.0, linear_color_stop(c.opacity(0.10), 0.0), linear_color_stop(c.opacity(0.02), 1.0)))
        });
        let picture = opens(div().id("ft-strip-picture"))
            .debug_selector(|| "ft-strip-picture".into())
            .flex_none()
            .size(px(PICTURE))
            .rounded(px(glass::ROW_RADIUS))
            .overflow_hidden()
            .bg(t.blank)
            .hover(|s| s.opacity(0.85))
            .children(shown.picture.as_ref().map(|p| {
                let p = p.drawn_at((PICTURE * scale).round() as u32);
                img(ImageSource::Render(p.0.clone())).size_full().object_fit(ObjectFit::Cover).rounded(px(glass::ROW_RADIUS))
            }));

        let says = self.over.as_ref().and_then(|over| {
            let of = |b: &&Button| over.strip_prefix("ft-strip-") == Some(b.id.as_str());
            let button = strip.buttons.iter().find(of).map(|b| SharedString::from(b.label.clone()));
            button.or_else(|| (over == EXPAND_ID).then(|| tr!("展开", "Show more").into()))
        });
        if says.is_none() {
            self.over = None;
        }
        let second = if let Some(says) = says {
            one_line(says).flex_1().h(px(LINE)).line_height(px(LINE)).text_size(px(SMALL)).text_color(t.secondary).into_any_element()
        } else {
            self.second(SharedString::from(line.to_string()), still, &t)
        };
        let note = (!strip.note.is_empty()).then(|| {
            div()
                .debug_selector(|| "ft-strip-note".into())
                .flex_none()
                .h(px(17.0))
                .px(px(6.0))
                .flex()
                .items_center()
                .rounded(px(5.0))
                .raised(&t)
                .text_size(px(10.5))
                .text_color(t.secondary)
                .child(SharedString::from(strip.note.clone()))
        });
        let hover = t.hover;
        let mut detail = one_line(strip.detail.clone()).debug_selector(|| "ft-strip-detail".into()).text_size(px(SMALL)).text_color(t.secondary);
        detail.style().flex_shrink = Some(6.0);
        let meta = opens(div().id("ft-strip-meta"))
            .debug_selector(|| "ft-strip-meta".into())
            .flex_1()
            .min_w_0()
            .mx(px(-4.0))
            .px(px(4.0))
            .rounded(px(8.0))
            .hover(|s| glass::lit(s, &t, hover))
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(2.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .h(px(LINE))
                    .line_height(px(LINE))
                    .child(one_line(strip.title.clone()).debug_selector(|| "ft-strip-title".into()).text_size(px(TITLE)).font_weight(FontWeight::SEMIBOLD))
                    .when(!strip.detail.is_empty(), |d| d.child(detail)),
            )
            .child(div().flex().items_center().gap(px(6.0)).h(px(LINE)).children(note).child(second));

        let list_open = self.host.list_open();
        let capsule = strip.choice.as_ref().map(|c| {
            let host = self.host.clone();
            div()
                .id("ft-strip-choice")
                .debug_selector(|| "ft-strip-choice".into())
                .flex_none()
                .h(px(26.0))
                .max_w(px(CAPSULE))
                .px(px(9.0))
                .flex()
                .items_center()
                .gap(px(5.0))
                .rounded_full()
                .raised(&t)
                .when(list_open, |d| d.border_color(t.selected_background))
                .cursor_pointer()
                .hover(|s| glass::lit(s, &t, t.raised_hover))
                .text_size(px(11.5))
                .child(one_line(c.label.clone()))
                .child(div().flex_none().font_family(GLYPH_FONT).text_size(px(8.0)).text_color(t.secondary).child(DOWN))
                .on_click(move |_, _, _| host.event(StripEvent::ListToggled))
        });
        let buttons: Vec<_> = strip.buttons.iter().map(|b| self.act(b, &shown.plugin, &t, cx)).collect();
        let expand = opens(self.button(EXPAND_ID, EXPAND, (BUTTON, 12.0), &t, cx))
            .debug_selector(|| "ft-strip-expand".into())
            .text_color(t.secondary)
            .hover(|s| glass::lit(s, &t, hover));
        let controls = div().flex_none().flex().items_center().gap(px(5.0)).children(capsule).children(buttons).child(expand);

        let progress = strip.progress.filter(|p| p.of > 0).map(|p| {
            let time = |ms: u32| div().flex_none().text_size(px(10.0)).line_height(px(11.0)).text_color(t.secondary).child(SharedString::from(clock(ms)));
            let (view, host, plugin, came) = (cx.entity().downgrade(), self.host.clone(), shown.plugin.clone(), shown.came);
            let told = move |part: f32, done: bool, cx: &mut App| {
                let now = cx.background_executor().now();
                let at = (part * p.of as f32).round() as u32;
                let _ = view.update(cx, |this, cx| {
                    // Something else took its place while it was held.
                    if done && this.host.shown().is_some_and(|s| self::about(&s) == about) {
                        this.sought = Some((came, at, now));
                        host.event(StripEvent::Did { plugin: plugin.clone(), act: Act::Sought { at } });
                    }
                    cx.notify();
                });
            };
            let bar = self.slides.bar("", at as f32 / p.of as f32, p.seeks, shown.colour(&t), &t, told).debug_selector(|| "ft-strip-progress".into());
            div().flex().items_center().gap(px(8.0)).h(px(11.0)).child(time(at)).child(bar).child(time(p.of))
        });

        let body = div()
            .flex_1()
            .min_w_0()
            .h(px(PICTURE))
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(3.0))
            .child(div().flex().items_center().gap(px(10.0)).h(px(38.0)).child(meta).child(controls))
            .children(progress);
        // What is on it stays where it is while the strip's top comes and goes over it.
        let folds = self.host.folds();
        if folds.is_some() {
            let host = self.host.clone();
            window.on_next_frame(move |_, _| host.event(StripEvent::Frame));
        }
        root.overflow_hidden()
            .children(wash)
            .child(div().absolute().bottom_0().left_0().w_full().h(px(HEIGHT)).opacity(folds.unwrap_or(1.0)).pl(px(PAD)).pr(px(PAD + 2.0)).flex().items_center().gap(px(12.0)).child(picture).child(body))
            .child(self.slides.follows())
            .child(glass::rim(&t, glass::window_radius(self.rounded.get())))
    }
}

#[cfg(test)]
mod tests;
