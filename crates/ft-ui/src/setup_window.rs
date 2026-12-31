//! The installer's window: what `FinalTools-<version>-Setup.exe` shows a person, in the glass of the program's other
//! windows (docs/09-glass). On its left stand the logo and the steps, on its right the step in hand; the controls are
//! the management centre's.
//!
//! As the other windows, this one draws what its host says and decides nothing. Each frame asks the host for the
//! [`Scene`]; what the person does goes back as an [`Event`], after GPUI is done with the message it came in, so the
//! host may start programs from it.

use std::rc::Rc;

use gpui::{
    div, img, prelude::*, px, relative, size, AnyElement, App, AsyncApp, Bounds, BoxShadow, ClickEvent, Context, Div, FocusHandle, FontWeight, Hsla, ImageSource,
    KeyDownEvent, SharedString, Stateful, TitlebarOptions, Window, WindowBounds, WindowControlArea, WindowHandle, WindowKind, WindowOptions,
};

use crate::glass::{self, Backdrop, Glassy};
use crate::picture::Picture;
use crate::theme::{Theme, GLYPH_FONT, UI_FONT};

/// The window's size, in logical units; it cannot be changed.
pub const SIZE: (f32, f32) = (880.0, 600.0);
/// The column of the logo and the steps, the space around the window's parts and inside a card.
const SIDE: f32 = 236.0;
const PAD: f32 = 28.0;
const CARD_PAD: f32 = 16.0;
/// The logo's side.
pub const LOGO: f32 = 104.0;

const FONT: f32 = 13.0;
const LINE: f32 = 20.0;
const NOTE: f32 = 12.0;
const NOTE_LINE: f32 = 18.0;
const BUTTON: f32 = 34.0;
const PILL: f32 = 28.0;
const STEP_ROW: f32 = 36.0;

/// ChromeClose, ChromeMinimize, CheckMark.
const CLOSE: &str = "\u{E8BB}";
const MINIMIZE: &str = "\u{E921}";
const DONE: &str = "\u{E73E}";

/// How a card's subject stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Good,
    /// Not set, which is as good a choice.
    Open,
    Bad,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Control {
    #[default]
    None,
    /// `false` for one that shows how it is and cannot be changed.
    Switch { on: bool, can: bool },
    Button(String),
}

/// One thing the person can choose, or read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Card {
    pub title: String,
    pub text: String,
    /// On the title's line, at its end.
    pub control: Control,
    /// One of these is chosen.
    pub options: Vec<String>,
    pub chosen: usize,
    /// How it stands: at the end of the title's line, or under it where a control is there.
    pub status: Option<(Tone, String)>,
    /// A switch of its own at the card's foot, and whether it is on.
    pub extra: Option<(String, bool)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scene {
    pub version: String,
    pub steps: Vec<String>,
    /// The step in hand.
    pub at: usize,
    pub heading: String,
    /// The languages to choose from, at the end of the heading's line, and the one in use.
    pub languages: Vec<String>,
    /// Which of them the program will have, a line for each language it is said in.
    pub language_after: Vec<String>,
    pub language: usize,
    pub text: String,
    pub cards: Vec<Card>,
    /// How far the work is, in hundredths; its line says what is being done.
    pub progress: Option<(u32, String)>,
    /// A combination, key by key, as keycaps.
    pub keys: Vec<String>,
    pub note: String,
    /// Left to right; the last is the one Enter presses.
    pub buttons: Vec<String>,
    /// The window can be closed now.
    pub closes: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Button `usize` of the scene.
    Button(usize),
    /// The switch or the button on a card's title line.
    Control(usize),
    /// Option `.1` of card `.0`.
    Choose(usize, usize),
    /// The switch at a card's foot.
    Extra(usize),
    Language(usize),
    /// The × or Esc.
    Close,
}

pub trait SetupHost {
    fn scene(&self) -> Scene;
    /// Called outside GPUI's handling of the message the event came in.
    fn event(&self, event: Event);
    fn logo(&self) -> Option<Picture>;
}

pub struct Setup {
    host: Rc<dyn SetupHost>,
    logo: Option<Picture>,
    /// The keyboard's place while it is on no control: Enter and Esc are the window's then.
    focus: FocusHandle,
    rounded: bool,
    backdrop: Backdrop,
}

/// The host's hold on the window. Main thread only.
#[derive(Clone)]
pub struct SetupHandle {
    window: WindowHandle<Setup>,
    cx: AsyncApp,
    hwnd: isize,
}

impl SetupHandle {
    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    /// Draws the window again. Not from inside GPUI's handling of a message.
    pub fn refresh(&self) {
        let _ = self.window.update(&mut self.cx.clone(), |_, _, cx| cx.notify());
    }

    /// Whether the system rounds the native window's corners.
    pub fn set_rounded(&self, rounded: bool) {
        let _ = self.window.update(&mut self.cx.clone(), |this, _, cx| {
            this.rounded = rounded;
            cx.notify();
        });
    }
}

/// Makes the window in the middle of the screen, hidden: `ready` gets the handle and shows it. GPUI never closes it.
pub fn open(cx: &mut App, host: Rc<dyn SetupHost>, title: &str, ready: impl FnOnce(gpui::Result<SetupHandle>) + 'static) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(SIZE.0), px(SIZE.1)), cx))),
        titlebar: Some(TitlebarOptions { title: Some(SharedString::from(title.to_string())), appears_transparent: true, traffic_light_position: None }),
        focus: true,
        show: false,
        kind: WindowKind::Normal,
        is_movable: true,
        is_resizable: false,
        is_minimizable: true,
        ..crate::pace::options()
    };
    let for_close = host.clone();
    let opening = cx.open_window(options, move |window, cx| {
        window.on_window_should_close(cx, move |_, cx| {
            tell(&for_close, Event::Close, cx);
            false
        });
        cx.new(|cx| Setup::new(host, window, cx))
    });
    cx.spawn(async move |cx| {
        let opened = opening.await.and_then(|window| {
            let hwnd = window.update(cx, |_, window, _| crate::native::hwnd(window))?;
            let hwnd = hwnd.ok_or_else(|| gpui::private::anyhow::anyhow!("the installer's window has no native handle"))?;
            Ok(SetupHandle { window, cx: cx.clone(), hwnd })
        });
        ready(opened);
    })
    .detach();
}

/// Hands `event` over once the message in hand is done with, and draws what came of it.
fn tell(host: &Rc<dyn SetupHost>, event: Event, cx: &mut App) {
    let host = host.clone();
    cx.spawn(async move |cx| {
        host.event(event);
        cx.update(|cx| cx.refresh_windows());
    })
    .detach();
}

fn shared(text: &str) -> SharedString {
    SharedString::from(text.to_string())
}

/// A coloured light on the glass: under the ground, where whatever lies behind the window is, so it is among what
/// every text is readable over.
fn glow(colour: Hsla, x: f32, y: f32, side: f32) -> Div {
    div()
        .absolute()
        .left(px(x))
        .top(px(y))
        .size(px(side))
        .rounded_full()
        .shadow(vec![BoxShadow::new(px(0.0), px(0.0), colour).blur_radius(px(side * 0.45)).spread_radius(px(side * 0.05))])
}

/// A small text under a title.
fn note(t: &Theme, text: &str) -> Div {
    div().text_size(px(NOTE)).line_height(px(NOTE_LINE)).text_color(t.secondary).child(shared(text))
}

impl Setup {
    fn new(host: Rc<dyn SetupHost>, window: &mut Window, cx: &mut Context<Setup>) -> Setup {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Setup { logo: host.logo(), host, focus, rounded: false, backdrop: Backdrop::default() }
    }

    /// A control the Tab key stops at and a click, Enter or Space acts on.
    fn pressable(&self, id: (&'static str, usize), t: &Theme, event: Event) -> Stateful<Div> {
        let (host, accent) = (self.host.clone(), Hsla::from(t.selected_background));
        div()
            .id(id)
            .debug_selector(move || format!("ft-setup-{}-{}", id.0, id.1))
            .tab_index(0)
            .occlude()
            .cursor_pointer()
            .focus_visible(move |s| s.border_color(accent))
            .on_click(move |_: &ClickEvent, _, cx| tell(&host, event, cx))
    }

    /// [`Setup::pressable`] filled with the accent: the keyboard on it shows as a line in its text's colour inside a ring.
    fn filled(&self, id: (&'static str, usize), t: &Theme, event: Event) -> Stateful<Div> {
        let (accent, on_accent) = (Hsla::from(t.selected_background), Hsla::from(t.selected_text));
        self.pressable(id, t, event)
            .accented(t)
            .text_color(on_accent)
            .hover(move |s| s.border_color(on_accent.opacity(0.6)))
            .focus_visible(move |s| s.border_color(on_accent).shadow(vec![BoxShadow::new(px(0.0), px(0.0), accent).spread_radius(px(2.0))]))
    }

    fn side(&self, scene: &Scene, t: &Theme) -> Div {
        let steps = scene.steps.iter().enumerate().map(|(i, name)| {
            let (now, done) = (i == scene.at, i < scene.at);
            let colour: Hsla = if now { t.selected_text.into() } else if done { t.text.into() } else { t.secondary.into() };
            let mark = if done { DONE.to_string() } else { (i + 1).to_string() };
            div()
                .h(px(STEP_ROW))
                .flex()
                .items_center()
                .gap(px(10.0))
                .px(px(12.0))
                .rounded(px(glass::CARD_RADIUS))
                .border_1()
                .border_color(gpui::transparent_black())
                .when(now, |d| d.accented(t))
                .text_color(colour)
                .child(div().w(px(16.0)).flex().justify_center().text_size(px(NOTE)).when(done, |d| d.font_family(GLYPH_FONT)).child(shared(&mark)))
                .child(shared(name))
        });
        div()
            .relative()
            .w(px(SIDE))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .px(px(16.0))
            .pt(px(36.0))
            .pb(px(PAD))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .children(self.logo.as_ref().map(|p| img(ImageSource::Render(p.0.clone())).size(px(LOGO))))
                    .child(div().mt(px(12.0)).text_size(px(20.0)).line_height(px(28.0)).font_weight(FontWeight::SEMIBOLD).child("FinalTools"))
                    .child(note(t, &scene.version)),
            )
            .child(div().mt(px(30.0)).flex().flex_col().gap(px(4.0)).children(steps))
            .child(div().absolute().top(px(PAD)).bottom(px(PAD)).right_0().w(px(1.0)).bg(t.line))
    }

    fn track(on: bool, can: bool, t: &Theme) -> Div {
        let bead: Hsla = if on { t.selected_text.into() } else if t.high_contrast { t.text.into() } else { gpui::white() };
        div()
            .w(px(40.0))
            .h(px(22.0))
            .flex_none()
            .flex()
            .items_center()
            .px(px(2.0))
            .rounded_full()
            .border_1()
            .border_color(t.edge)
            .when(!on && !t.high_contrast, |d| d.bg(t.blank))
            .when(on, |d| d.accented(t).justify_end())
            .when(!can, |d| d.opacity(0.5))
            .child(div().size(px(16.0)).rounded_full().bg(bead).shadow(vec![BoxShadow::new(px(0.0), px(1.0), t.shadow).blur_radius(px(2.0))]))
    }

    /// A line with a switch at its end, the whole of which switches it.
    fn switch(&self, id: (&'static str, usize), t: &Theme, event: Event, can: bool) -> Stateful<Div> {
        let line = if can { self.pressable(id, t, event) } else { div().id(id) };
        line.w_full().flex().items_center().gap(px(16.0)).rounded(px(glass::ROW_RADIUS)).border_1().border_color(gpui::transparent_black())
    }

    fn card(&self, i: usize, card: &Card, t: &Theme) -> Div {
        let words = div()
            .flex_1()
            .min_w_0()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(shared(&card.title)))
            .when(!card.text.is_empty(), |d| d.child(note(t, &card.text)));
        let mut status = card.status.as_ref().map(|(tone, text)| Self::status(*tone, text, t));
        let top: AnyElement = match &card.control {
            Control::Switch { on, can } => self.switch(("control", i), t, Event::Control(i), *can).child(words).child(Self::track(*on, *can, t)).into_any_element(),
            Control::Button(label) => div()
                .flex()
                .items_center()
                .gap(px(16.0))
                .child(words)
                .child(Self::pill(self.pressable(("control", i), t, Event::Control(i)), t).child(shared(label)))
                .into_any_element(),
            // With no control there, how it stands is at the title line's end.
            Control::None => div().flex().items_start().gap(px(16.0)).child(words).children(status.take()).into_any_element(),
        };
        let options = (!card.options.is_empty())
            .then(|| self.options(&card.options, card.chosen, t, |o| (("option", i << 8 | o), Event::Choose(i, o))).flex_wrap());
        let extra = card.extra.as_ref().map(|(label, on)| {
            self.switch(("extra", i), t, Event::Extra(i), true).text_size(px(NOTE)).child(div().flex_1().min_w_0().child(shared(label))).child(Self::track(*on, true, t))
        });
        div().raised(t).rounded(px(glass::CARD_RADIUS)).p(px(CARD_PAD)).flex().flex_col().gap(px(10.0)).child(top).children(options).children(status).children(extra)
    }

    /// Capsules in a row, the chosen one filled; `each` says a capsule's name and what a click on it is.
    fn options(&self, labels: &[String], chosen: usize, t: &Theme, each: impl Fn(usize) -> ((&'static str, usize), Event)) -> Div {
        div().flex().gap(px(6.0)).children(labels.iter().enumerate().map(|(o, label)| {
            let (id, event) = each(o);
            if o == chosen {
                self.filled(id, t, event).h(px(PILL)).px(px(13.0)).flex().items_center().rounded_full().text_size(px(NOTE)).child(shared(label))
            } else {
                Self::pill(self.pressable(id, t, event), t).child(shared(label))
            }
        }))
    }

    /// A dot and a line: how the card's subject stands.
    fn status(tone: Tone, text: &str, t: &Theme) -> Div {
        let dot = div().size(px(8.0)).flex_none().rounded_full();
        let (dot, colour) = match tone {
            Tone::Good => (dot.bg(if t.high_contrast { Hsla::from(t.text) } else { gpui::rgb(0x34C759).into() }), t.text),
            Tone::Open => (dot.border_1().border_color(t.secondary), t.secondary),
            Tone::Bad => (dot.bg(t.warning), t.warning),
        };
        div().flex_none().flex().items_center().gap(px(8.0)).text_size(px(NOTE)).line_height(px(LINE)).text_color(colour).child(dot).child(shared(text))
    }

    /// The outline of a small button on a card, which is the one raised layer its text may lie on.
    fn pill(shape: Stateful<Div>, t: &Theme) -> Stateful<Div> {
        let (theme, hover) = (*t, t.hover);
        shape
            .h(px(PILL))
            .px(px(13.0))
            .flex_none()
            .flex()
            .items_center()
            .rounded_full()
            .border_1()
            .border_color(t.edge)
            .text_size(px(NOTE))
            .whitespace_nowrap()
            .hover(move |s| glass::lit(s, &theme, hover))
    }

    fn progress(percent: u32, says: &str, t: &Theme) -> Div {
        let percent = percent.min(100);
        div()
            .flex_1()
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(14.0))
            .pb(px(60.0))
            .child(
                div()
                    .flex()
                    .items_end()
                    .justify_between()
                    .child(div().text_size(px(56.0)).line_height(px(60.0)).font_weight(FontWeight::LIGHT).child(shared(&format!("{percent}%"))))
                    .child(div().pb(px(8.0)).child(note(t, says))),
            )
            .child(
                div()
                    .w_full()
                    .h(px(14.0))
                    .p(px(2.0))
                    .rounded_full()
                    .border_1()
                    .border_color(t.edge)
                    .when(!t.high_contrast, |d| d.bg(t.blank))
                    // Never narrower than it is high, so that it stays a capsule.
                    .child(div().h_full().min_w(px(8.0)).w(relative(percent as f32 / 100.0)).rounded_full().accented(t)),
            )
    }

    fn keycaps(keys: &[String], t: &Theme) -> Div {
        div().flex().items_center().gap(px(10.0)).py(px(18.0)).children(keys.iter().map(|key| {
            div()
                .min_w(px(64.0))
                .h(px(56.0))
                .px(px(18.0))
                .flex()
                .items_center()
                .justify_center()
                .raised(t)
                .rounded(px(glass::CARD_RADIUS))
                .text_size(px(20.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(shared(key))
        }))
    }

    fn body(&self, scene: &Scene, t: &Theme) -> Div {
        let last = scene.buttons.len().saturating_sub(1);
        let buttons = scene.buttons.iter().enumerate().map(|(i, label)| {
            let shape = if i == last {
                self.filled(("button", i), t, Event::Button(i))
            } else {
                let (theme, hover) = (*t, t.raised_hover);
                self.pressable(("button", i), t, Event::Button(i)).raised(t).hover(move |s| glass::lit(s, &theme, hover))
            };
            shape.h(px(BUTTON)).px(px(22.0)).flex_none().flex().items_center().justify_center().rounded_full().whitespace_nowrap().child(shared(label))
        });
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .px(px(PAD))
            .pt(px(40.0))
            .pb(px(PAD - 4.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.0))
                    .child(div().flex_1().min_w_0().text_size(px(24.0)).line_height(px(34.0)).font_weight(FontWeight::SEMIBOLD).child(shared(&scene.heading)))
                    .when(!scene.languages.is_empty(), |d| {
                        d.child(self.options(&scene.languages, scene.language, t, |o| (("language", o), Event::Language(o))).flex_none())
                    }),
            )
            .children(scene.language_after.iter().map(|says| note(t, says)))
            .when(!scene.text.is_empty(), |d| d.child(div().mt(px(if scene.language_after.is_empty() { 4.0 } else { 10.0 })).text_color(t.secondary).child(shared(&scene.text))))
            .when(!scene.keys.is_empty(), |d| d.child(Self::keycaps(&scene.keys, t)))
            .children(scene.progress.as_ref().map(|(percent, says)| Self::progress(*percent, says, t)))
            .when(scene.progress.is_none(), |d| {
                d.child(
                    div()
                        .id(("ft-setup-cards", scene.at))
                        .flex_1()
                        .min_h_0()
                        .mt(px(16.0))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .children(scene.cards.iter().enumerate().map(|(i, c)| self.card(i, c, t).flex_none())),
                )
            })
            .child(div().flex_none().mt(px(14.0)).min_h(px(BUTTON)).flex().items_center().gap(px(10.0)).child(div().flex_1().min_w_0().child(note(t, &scene.note))).children(buttons))
    }

    fn corner(shape: Stateful<Div>, glyph: &'static str, t: &Theme) -> Stateful<Div> {
        let (theme, hover) = (*t, t.hover);
        shape
            .size(px(30.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(gpui::transparent_black())
            .font_family(GLYPH_FONT)
            .text_size(px(10.0))
            .hover(move |s| glass::lit(s, &theme, hover))
            .child(glyph)
    }
}

impl Render for Setup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::of(cx);
        self.backdrop.follow(&t, window);
        let scene = self.host.scene();
        let host = self.host.clone();
        let (last, closes) = (scene.buttons.len().checked_sub(1), scene.closes);
        let own = self.focus.clone();
        let accent = Hsla::from(t.selected_background);
        let turned = |by: f32| Hsla { h: (accent.h + by).rem_euclid(1.0), s: 0.85, l: 0.55, a: 0.9 };
        let glows = t.glass.then(|| [glow(turned(0.0), -120.0, -140.0, 420.0), glow(turned(0.16), 560.0, 330.0, 460.0), glow(turned(-0.12), 330.0, -260.0, 380.0)]);
        div()
            .id("ft-setup")
            .key_context("FtSetup")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .overflow_hidden()
            .font_family(UI_FONT)
            .text_size(px(FONT))
            .line_height(px(LINE))
            .text_color(t.text)
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let m = event.keystroke.modifiers;
                match event.keystroke.key.as_str() {
                    "escape" if !m.modified() && closes => tell(&host, Event::Close, cx),
                    "enter" if !m.modified() && own.is_focused(window) => {
                        if let Some(last) = last {
                            tell(&host, Event::Button(last), cx);
                        }
                    }
                    "tab" if !m.control && !m.alt && !m.platform => {
                        if m.shift {
                            window.focus_prev(cx);
                        } else {
                            window.focus_next(cx);
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation();
            })
            .children(glows.into_iter().flatten())
            .child(glass::ground(&t))
            .child(div().absolute().top_0().left_0().size_full().window_control_area(WindowControlArea::Drag))
            .child(div().relative().size_full().flex().child(self.side(&scene, &t)).child(self.body(&scene, &t)))
            .child(
                div()
                    .absolute()
                    .top(px(8.0))
                    .right(px(8.0))
                    .flex()
                    .gap(px(2.0))
                    .child(Self::corner(div().id("ft-setup-minimize").occlude().cursor_pointer().on_click(|_, window, _| window.minimize_window()), MINIMIZE, &t))
                    .when(scene.closes, |d| d.child(Self::corner(self.pressable(("close", 0), &t, Event::Close), CLOSE, &t))),
            )
            .child(glass::rim(&t, glass::window_radius(self.rounded)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::cell::RefCell;

    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    #[derive(Default)]
    struct Shown {
        scene: RefCell<Scene>,
        told: RefCell<Vec<Event>>,
    }

    impl SetupHost for Shown {
        fn scene(&self) -> Scene {
            self.scene.borrow().clone()
        }
        fn event(&self, event: Event) {
            self.told.borrow_mut().push(event);
        }
        fn logo(&self) -> Option<Picture> {
            Picture::from_premultiplied_bgra(1, 1, &[0, 0, 0, 255])
        }
    }

    fn scene() -> Scene {
        let card = |control, options: &[&str], extra: Option<(String, bool)>| Card {
            title: "题".into(),
            text: "说明".into(),
            control,
            options: options.iter().map(|o| o.to_string()).collect(),
            status: Some((Tone::Bad, "状态".into())),
            extra,
            ..Card::default()
        };
        Scene {
            steps: vec!["一".into(), "二".into()],
            cards: vec![
                card(Control::Switch { on: false, can: true }, &[], None),
                card(Control::Switch { on: true, can: false }, &[], None),
                card(Control::Button("打开".into()), &["Alt+Space", "Ctrl+Alt+Space"], Some(("抢回".into(), false))),
            ],
            buttons: vec!["关闭".into(), "安装".into()],
            languages: vec!["简体中文".into(), "English".into()],
            closes: true,
            ..Scene::default()
        }
    }

    fn shown(cx: &mut TestAppContext, scene: Scene) -> (Rc<Shown>, VisualTestContext) {
        cx.update(crate::theme::install);
        let host = Rc::new(Shown { scene: RefCell::new(scene), ..Shown::default() });
        let for_view = host.clone() as Rc<dyn SetupHost>;
        let window = cx.add_window(move |window, cx| Setup::new(for_view, window, cx));
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.simulate_resize(size(px(SIZE.0), px(SIZE.1)));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (host, cx)
    }

    #[gpui::test]
    fn every_control_tells_the_host_what_was_pressed(cx: &mut TestAppContext) {
        let (host, mut cx) = shown(cx, scene());
        for (selector, event) in [
            ("ft-setup-control-0", Event::Control(0)),
            ("ft-setup-control-2", Event::Control(2)),
            ("ft-setup-option-513", Event::Choose(2, 1)),
            ("ft-setup-extra-2", Event::Extra(2)),
            ("ft-setup-language-1", Event::Language(1)),
            ("ft-setup-button-0", Event::Button(0)),
            ("ft-setup-button-1", Event::Button(1)),
            ("ft-setup-close-0", Event::Close),
        ] {
            let at = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is not drawn")).center();
            cx.simulate_click(at, Modifiers::default());
            cx.run_until_parked();
            assert_eq!(std::mem::take(&mut *host.told.borrow_mut()), [event], "{selector}");
        }
        assert!(cx.debug_bounds("ft-setup-control-1").is_none(), "one that cannot be changed takes no click");
    }

    #[gpui::test]
    fn enter_goes_on_and_escape_closes_only_while_the_window_may(cx: &mut TestAppContext) {
        let (host, mut cx) = shown(cx, scene());
        cx.simulate_keystrokes("enter escape");
        cx.run_until_parked();
        assert_eq!(std::mem::take(&mut *host.told.borrow_mut()), [Event::Button(1), Event::Close]);
        *host.scene.borrow_mut() = Scene { progress: Some((40, "正在安装".into())), ..Scene::default() };
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.simulate_keystrokes("enter escape");
        cx.run_until_parked();
        assert!(host.told.borrow().is_empty());
        assert!(cx.debug_bounds("ft-setup-close-0").is_none());
    }
}
