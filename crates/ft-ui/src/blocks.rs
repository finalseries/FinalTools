//! Rendering a bounded, non-focusable layout. The owner supplies the clock and dispatches events.
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use ft_plugin_core::blocks::{Align, Click, Icon, Kind, Layout, Node, Style, Width, STEPS};
use gpui::{
    div, img, prelude::*, px, relative, AnyElement, App, Div, FontWeight, Hsla, ImageSource, ObjectFit, Rgba, ScrollHandle, SharedString,
    StyledImage,
};

use crate::glass::{self, Glassy};
use crate::moving::Moving;
use crate::picture::Picture;
use crate::slide::Slides;
use crate::strip::{glides, unsung, Glide};
use crate::theme::{Theme, GLYPH_FONT};

/// `m:ss`, or `h:mm:ss`.
pub(crate) fn clock(ms: u32) -> String {
    let s = ms / 1_000;
    let (h, m, s) = (s / 3_600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// The glyph in [`GLYPH_FONT`].
pub(crate) fn glyph(icon: Icon) -> &'static str {
    match icon {
        Icon::Play => "\u{F5B0}",
        Icon::Pause => "\u{F8AE}",
        Icon::Stop => "\u{E978}",
        Icon::Previous => "\u{F8AC}",
        Icon::Next => "\u{F8AD}",
        Icon::Close => "\u{E711}",
        Icon::Check => "\u{E73E}",
        Icon::Add => "\u{E710}",
        Icon::Mute => "\u{E74F}",
        Icon::Volume => "\u{E767}",
        Icon::Minus => "\u{E738}",
        Icon::Down => "\u{E70D}",
        Icon::Expand => "\u{E740}",
        Icon::Dot => "\u{E915}",
    }
}

pub(crate) fn one_line(text: impl Into<SharedString>) -> Div {
    div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(text.into())
}

// Extend only the painted highlight, keeping the content and its hit box in place.
const LIGHT_PAD: f32 = 4.;

fn lights_up(d: Div, t: &Theme) -> Div {
    let t = *t;
    let light = div()
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(-LIGHT_PAD))
        .right(px(-LIGHT_PAD))
        .rounded(px(5.))
        .group_hover("block-link", move |s| glass::lit(s, &t, t.hover));
    d.relative().group("block-link").child(light)
}

#[derive(Default)]
pub(crate) struct Local {
    inside: bool,
    progress_of: Option<u32>,
    left: Option<Instant>,
    open: HashSet<String>,
    pub scroll: HashMap<String, ScrollHandle>,
    pub values: HashMap<String, u16>,
    masks: HashMap<(usize, [u32; 4]), (Picture, Picture)>,
    // Keep the actual images submitted to GPUI, including any resized copies.
    drawn: HashMap<gpui::ImageId, Picture>,
    drawing: HashMap<gpui::ImageId, Picture>,
}

impl Local {
    pub fn pointer(&mut self, inside: bool, now: Instant) {
        self.inside = inside;
        self.left = (!inside).then_some(now);
    }
    /// Whether what belongs to the pointer is to be there.
    pub fn over(&self, slides: &Slides, list_open: bool) -> bool {
        self.inside || !self.open.is_empty() || list_open || slides.dragging()
    }
    /// Everything begins anew but where the pointer is: that is only told as it changes.
    pub fn renew(&mut self) {
        *self = Local { inside: self.inside, left: self.left, ..Local::default() };
    }
    #[cfg(test)]
    pub fn inside(&self) -> bool {
        self.inside
    }
    pub fn toggle(&mut self, key: String, tree: &Layout) {
        if !self.open.remove(&key) {
            let mut present = false;
            tree.root.visit(&mut |n| present |= matches!(&n.kind, Kind::View { key: k, .. } if *k == key));
            if present {
                self.open.insert(key);
            }
        }
    }
    /// Only a removed control loses its state. Inactive branches count too.
    pub fn refresh(&mut self, tree: &Layout, slides: &Slides) {
        let mut scroll = HashMap::new();
        let mut open = HashSet::new();
        self.values.clear();
        tree.root.visit(&mut |node| match &node.kind {
            Kind::Scroll { id, .. } => {
                if let Some(h) = self.scroll.remove(id) {
                    scroll.insert(id.clone(), h);
                }
            }
            Kind::View { key, .. } if self.open.contains(key) => {
                open.insert(key.clone());
            }
            _ => {}
        });
        self.scroll = scroll;
        self.open = open;
        let of = tree.progress.filter(|p| p.seeks).map(|p| p.of);
        slides.keep(|id| if id.is_empty() { of.is_some() && self.progress_of == of } else { tree.has_slider(id) });
        self.progress_of = of;
    }
    pub fn expire(&mut self, tree: &Layout, now: Instant, dragging: bool) -> Option<Duration> {
        let left = self.left.filter(|_| !dragging && !self.open.is_empty())?;
        let mut after = None;
        tree.root.visit(&mut |n| {
            if let Kind::View { key, reset_ms, .. } = &n.kind {
                if self.open.contains(key) {
                    let due = left + Duration::from_millis((*reset_ms).into());
                    if due <= now {
                        self.open.remove(key);
                    } else {
                        after = Some(after.map_or(due - now, |a: Duration| a.min(due - now)));
                    }
                }
            }
        });
        after
    }

    fn image(&mut self, p: Picture) -> Picture {
        self.drawing.entry(p.0.id).or_insert_with(|| p.clone());
        p
    }

    /// Release an image only after all the nodes in the new frame have had a chance to reuse it.
    pub fn finish_frame(&mut self, mut release: impl FnMut(Picture)) {
        std::mem::swap(&mut self.drawing, &mut self.drawn);
        self.masks.retain(|_, (_, p)| self.drawn.contains_key(&p.0.id));
        for (id, p) in self.drawing.drain() {
            if !self.drawn.contains_key(&id) {
                release(p);
            }
        }
    }

    fn mask(&mut self, index: usize, p: &Picture, colour: Rgba) -> Option<Picture> {
        let key = (index, [colour.r, colour.g, colour.b, colour.a].map(f32::to_bits));
        if let Some((was, made)) = self.masks.get(&key) {
            if was == p {
                return Some(self.image(made.clone()));
            }
        }
        let (w, h) = p.size();
        if w.max(h) > 64 {
            return None;
        }
        let mut bytes = p.0.as_bytes(0)?.to_vec();
        for b in bytes.as_chunks_mut::<4>().0 {
            let a = f32::from(b[3]);
            b[..3].copy_from_slice(&[colour.b, colour.g, colour.r].map(|c| (c * a).round() as u8));
        }
        let made = Picture::from_premultiplied_bgra(w, h, &bytes)?;
        self.masks.insert(key, (p.clone(), made.clone()));
        Some(self.image(made))
    }
}

pub(crate) enum Event {
    Click(Click),
    Hover(String, bool),
    Slider(String, u16, bool),
    Seek(u32, bool),
}
pub(crate) type SendEvent = Rc<dyn Fn(Event, &mut App)>;

/// Of a quiet strip: how it stands between rest and the pointer.
pub(crate) struct Quiet {
    pub over: bool,
    /// How much is to be seen of what is there only now.
    pub seen: f32,
    /// The room of the words at rest, and where they go under the pointer.
    pub room: f32,
    pub slot: Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
}

pub(crate) struct Scene<'a> {
    pub tree: &'a Layout,
    pub local: &'a mut Local,
    pub slides: &'a Slides,
    pub images: &'a [Option<Picture>],
    pub scale: f32,
    pub theme: &'a Theme,
    pub accent: Hsla,
    pub at: u32,
    pub send: SendEvent,
    pub list_open: bool,
    pub second: Option<AnyElement>,
    pub legacy: bool,
    pub quiet: Option<Quiet>,
    /// Of the line that is due.
    pub glide: Glide,
    /// For the node that is drawn next.
    pub fade: Option<f32>,
    pub serial: usize,
    pub bar_visible: bool,
    pub lines_visible: bool,
    /// Nothing moves.
    pub still: bool,
    /// How soon the next frame of what moves is due.
    pub moves: Option<Duration>,
}

impl Scene<'_> {
    fn progress(&mut self, times: bool, remaining: bool) -> Div {
        let Some(p) = self.tree.progress.filter(|p| p.of > 0) else { return div() };
        self.bar_visible = true;
        let t = self.theme;
        if self.quiet.as_ref().is_some_and(|q| !q.over) {
            let bar = self.slides.bar("", self.at as f32 / p.of as f32, false, self.accent, t, |_, _, _| ());
            return div().flex().items_center().child(bar.debug_selector(|| "ft-strip-progress".into()));
        }
        let send = self.send.clone();
        let bar = self
            .slides
            .bar("", self.at as f32 / p.of as f32, p.seeks, self.accent, t, move |part, done, cx| {
                send(Event::Seek((part * p.of as f32).round() as u32, done), cx)
            })
            .debug_selector(|| "ft-strip-progress".into());
        let label =
            |s: String| one_line(s).flex_none().text_size(px(if times { 10. } else { 11. })).line_height(px(12.)).text_color(t.secondary);
        div()
            .flex()
            .items_center()
            .gap(px(if times { 8. } else { 6. }))
            .when(times, |d| d.child(label(clock(self.at))))
            .child(bar)
            .when(times, |d| d.child(label(clock(p.of))))
            .when(remaining, |d| d.child(label(format!("-{}", clock(p.of.saturating_sub(self.at))))))
    }

    fn lines(&mut self, three: bool, fallback: &Node, toggled: bool) -> Div {
        self.lines_visible = true;
        if let Some(second) = self.second.take() {
            return div().flex().child(second);
        }
        let lines = &self.tree.lines;
        let k = lines.partition_point(|l| l.at <= self.at);
        if k == 0 || lines[k - 1].text.trim().is_empty() {
            return div().flex().flex_col().justify_center().child(self.node(fallback, false, toggled));
        }
        let t = self.theme;
        let mut d = div().flex().flex_col().justify_center().overflow_hidden();
        // Where the words are translated, what the line means stands under it, and the one before it is not there. A line that
        // has no translation among them has the next two under it.
        let rows: &[(isize, bool)] = match three {
            false => &[(0, false)],
            true if !lines[k - 1].under.trim().is_empty() => &[(0, false), (0, true), (1, false)],
            true if lines.iter().any(|l| !l.under.trim().is_empty()) => &[(0, false), (1, false), (2, false)],
            true => &[(-1, false), (0, false), (1, false)],
        };
        for (n, &(i, under)) in rows.iter().enumerate() {
            let line = (k - 1).checked_add_signed(i).and_then(|k| lines.get(k));
            let text = SharedString::from(line.map_or(String::new(), |l| if under { l.under.clone() } else { l.text.clone() }));
            let sung = i == 0 && !under;
            let far = !under && matches!(i, -1 | 2);
            let mut row = if sung { div().child(glides(text, self.glide, unsung(t))) } else { one_line(text) }
                .id(("cue", self.serial * 3 + n))
                .debug_selector(move || if under { "cue-under".into() } else { format!("cue-{i}") })
                .h(px(22.))
                .line_height(px(22.))
                .flex_none()
                .rounded(px(4.))
                .text_size(px(if sung { 13. } else { 12. }))
                .when(sung, |d| d.font_weight(FontWeight::SEMIBOLD))
                .when(under && !t.high_contrast, |d| d.opacity(0.8))
                .when(!sung && !under, |d| d.text_color(t.secondary).when(far && !t.high_contrast, |d| d.opacity(0.74)));
            if let Some(at) = line.map(|l| l.at).filter(|at| self.tree.progress.is_some_and(|p| p.seeks && *at <= p.of)) {
                let send = self.send.clone();
                row = row.cursor_pointer().hover(|s| glass::lit(s, t, t.hover)).on_click(move |_, _, cx| send(Event::Seek(at, true), cx));
            }
            d = d.child(row);
        }
        d
    }

    fn slider(&self, id: &str, value: u16, muted: bool, neutral: bool, wheel: u16) -> Div {
        let t = self.theme;
        let value = self.local.values.get(id).copied().unwrap_or(value);
        let colour = if muted {
            t.disabled.into()
        } else if neutral {
            t.text.into()
        } else {
            self.accent
        };
        let (send, key) = (self.send.clone(), id.to_string());
        let bar = self.slides.bar(id, f32::from(value) / f32::from(STEPS), true, colour, t, move |part, done, cx| {
            send(Event::Slider(key.clone(), (part * f32::from(STEPS)).round() as u16, done), cx)
        });
        let (send, key, slides) = (self.send.clone(), id.to_string(), self.slides.clone());
        let name = format!("slider-{id}");
        div().flex().items_center().child(bar.debug_selector(move || name)).when(wheel > 0, |d| {
            d.on_scroll(move |e, _, cx| {
                let y = e.delta.pixel_delta(px(16.)).y;
                if y != px(0.) && slides.held(&key).is_none() {
                    let next = if y > px(0.) { value.saturating_add(wheel).min(STEPS) } else { value.saturating_sub(wheel) };
                    send(Event::Slider(key.clone(), next, true), cx);
                    cx.stop_propagation();
                }
            })
        })
    }

    fn icon(&mut self, icon: Icon, mask: Option<usize>, strong: bool, disabled: bool, toggled: bool) -> Div {
        let t = self.theme;
        let fg = if disabled && (t.high_contrast || !self.legacy) {
            t.disabled
        } else if icon == Icon::Expand && self.legacy {
            t.secondary
        } else if strong {
            t.background
        } else {
            t.text
        };
        let mut d = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .font_family(GLYPH_FONT)
            .text_size(px(if strong {
                13.
            } else if icon == Icon::Down {
                8.
            } else if matches!(icon, Icon::Volume | Icon::Mute) {
                11.
            } else {
                12.
            }))
            .text_color(fg)
            .when(strong, |d| d.bg(t.text))
            .when(disabled && !t.high_contrast, |d| d.opacity(if self.legacy {0.35} else {0.5}));
        if !self.legacy && matches!(icon, Icon::Add | Icon::Minus) {
            d = d.bg(t.raised);
        }
        if let Some(p) = mask.and_then(|index| self.local.mask(index, self.images.get(index)?.as_ref()?, fg)) {
            d = d.child(img(ImageSource::Render(p.0)).size(px(14.)).object_fit(ObjectFit::Contain));
        } else if icon == Icon::Down && toggled {
            d = d.child("\u{E76C}");
        } else if icon == Icon::Stop && strong {
            d = d.child(div().size(px(9.)).rounded(px(1.)).bg(fg));
        } else if icon == Icon::Pause {
            let bar = || div().w(px(if self.legacy { 3.5 } else { 2.5 })).h(px(if self.legacy { 12. } else { 10. })).rounded(px(1.)).bg(fg);
            d = d.gap(px(3.)).child(bar()).child(bar());
        } else {
            d = d.child(glyph(icon));
        }
        d
    }

    pub fn node(&mut self, n: &Node, in_row: bool, toggled: bool) -> AnyElement {
        let toggled = match &n.click {
            Some(Click::Toggle(key)) => self.local.open.contains(key),
            Some(_) => false,
            None => toggled,
        };
        let link = !self.legacy && n.click.is_some() && matches!(n.kind, Kind::Text { .. } | Kind::Row(_));
        let fade = self.fade.take();
        self.serial += 1;
        let serial = self.serial;
        let t = self.theme;
        let mut name = format!("block-{serial}");
        let mut d = match &n.kind {
            Kind::Hover { idle, over } => {
                self.fade = self.quiet.as_ref().map(|q| q.seen);
                return self.node(if self.local.over(self.slides, self.list_open) { over } else { idle }, in_row, toggled);
            }
            Kind::View { key, open, closed, .. } => {
                return self.node(if self.local.open.contains(key) { open } else { closed }, in_row, toggled)
            }
            Kind::Empty => return div().size_0().into_any_element(),
            Kind::Row(s) | Kind::Column(s) => {
                let row = matches!(n.kind, Kind::Row(_));
                let [top, right, bottom, left] = s.pad.map(|v| px(v.into()));
                let mut group = div().flex().gap(px(s.gap.into())).pt(top).pr(right).pb(bottom).pl(left).when(!row, |d| d.flex_col());
                group = match s.align {
                    Align::Start => group.items_start(),
                    Align::End => group.items_end(),
                    Align::Center => group.items_center(),
                    Align::Stretch => group,
                };
                group = match s.justify {
                    Align::Start => group.justify_start(),
                    Align::End => group.justify_end(),
                    Align::Center => group.justify_center(),
                    Align::Stretch => group.justify_between(),
                };
                if self.legacy && n.click == Some(Click::Open) {
                    name = "ft-strip-meta".into();
                    group = group.mx(px(-4.)).px(px(4.)).rounded(px(8.));
                }
                group.when(link, |d| lights_up(d, t)).children(s.children.iter().map(|child| self.node(child, row, toggled)))
            }
            Kind::Scroll { id, children } => {
                let scroll = self.local.scroll.entry(id.clone()).or_default().clone();
                let list = div()
                    .id(SharedString::from(format!("scroll-{id}")))
                    // The bar is drawn inside the tracked bounds. Leave it a gutter there.
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .ml(px(-LIGHT_PAD))
                    .pl(px(LIGHT_PAD))
                    .pr(px(9.))
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .flex()
                    .flex_col()
                    .children(children.iter().map(|c| self.node(c, false, toggled)));
                div().relative().flex().min_h_0().child(list).child(crate::listing::bar_of_scroll(scroll, t))
            }
            Kind::Divider { horizontal } => {
                div().bg(t.line).when(*horizontal, |d| d.h(px(1.)).w_full()).when(!horizontal, |d| d.w(px(1.)).h_full())
            }
            Kind::Image { index } => {
                name = "ft-strip-picture".into();
                let radius = px(glass::ROW_RADIUS);
                div().relative().rounded(radius).overflow_hidden().bg(t.blank).children(self.images.get(*index).and_then(Option::as_ref).map(|p| {
                    let p = if let Width::Fixed(w) = n.width {
                        p.drawn_at((f32::from(w.max(n.high)) * self.scale).round() as u32)
                    } else {
                        p.clone()
                    };
                    img(ImageSource::Render(self.local.image(p).0)).size_full().object_fit(ObjectFit::Cover).rounded(radius)
                }))
                // It is the way to the panel, and there is no button for that.
                .children(self.quiet.as_ref().filter(|q| q.over).map(|q| {
                    let glyph = div().font_family(GLYPH_FONT).text_size(px(14.)).text_color(gpui::white()).child(glyph(Icon::Expand));
                    let dim = div().absolute().inset_0().rounded(radius).bg(gpui::black().opacity(0.42)).opacity(q.seen);
                    dim.flex().items_center().justify_center().debug_selector(|| "ft-strip-expands".into()).child(glyph)
                }))
            }
            Kind::Moving(m) => {
                let mut picture = |i: usize| self.images.get(i).cloned().flatten().map(|p| self.local.image(p));
                let moving = picture(m.index).map(|light| Moving { light, dark: m.dark.and_then(picture), fps: m.frames.fps });
                let pace = moving.as_ref().and_then(|m| m.pace(self.still, t));
                self.moves = self.moves.into_iter().chain(pace).min();
                name = "ft-strip-moving".into();
                div().children(moving.map(|m| m.draw(self.still, t).size_full()))
            }
            Kind::Text { text, style } => {
                let content = one_line(text.clone());
                let mut text = if link { lights_up(div().min_w_0(), t).child(content) } else { content };
                let (font, h) = match style {
                    Style::Title => (16., 22.),
                    Style::Strong => (13., 20.),
                    Style::Body => (12.5, 18.),
                    Style::Quiet | Style::Secondary => (12., 18.),
                    Style::Small => (11., 16.),
                    Style::Heading => {
                        name = "ft-strip-title".into();
                        (13.5, 18.)
                    }
                    Style::Detail => {
                        name = "ft-strip-detail".into();
                        text.style().flex_shrink = Some(6.);
                        (12., 18.)
                    }
                    Style::Badge => {
                        name = "ft-strip-note".into();
                        text = text.flex_none().px(px(6.)).rounded(px(5.)).raised(t);
                        (10.5, 17.)
                    }
                };
                text.text_size(px(font))
                    .h(px(h))
                    .line_height(px(h))
                    .when(matches!(style, Style::Strong | Style::Heading | Style::Title), |d| d.font_weight(FontWeight::SEMIBOLD))
                    .when(matches!(style, Style::Secondary | Style::Quiet | Style::Small | Style::Badge | Style::Detail), |d| {
                        d.text_color(t.secondary)
                    })
                    .when(*style == Style::Quiet && !t.high_contrast, |d| d.opacity(0.75))
            }
            Kind::Icon { icon, mask, strong, disabled } => {
                let side = if let Width::Fixed(w) = n.width { f32::from(w) } else { 24. };
                self.icon(*icon, *mask, *strong, *disabled, toggled).size(px(side))
            }
            Kind::Capsule { text } => {
                let old = n.click == Some(Click::List);
                if old {
                    name = "ft-strip-choice".into();
                }
                div()
                    .h(px(if old { 26. } else { 21. }))
                    .max_w(px(116.))
                    .px(px(if old { 9. } else { 6. }))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .rounded_full()
                    .raised(t)
                    .when(old && self.list_open, |d| d.border_color(t.selected_background))
                    .text_size(px(11.5))
                    .child(one_line(text.clone()))
                    .when(old, |d| {
                        d.child(div().flex_none().font_family(GLYPH_FONT).text_size(px(8.)).text_color(t.secondary).child(glyph(Icon::Down)))
                    })
            }
            Kind::Slider { id, value, muted, neutral, wheel } => self.slider(id, *value, *muted, *neutral, *wheel),
            Kind::Progress { remaining, times } => self.progress(*times, *remaining),
            Kind::Cue { rest } => {
                self.lines_visible = true;
                let q = self.quiet.as_ref().expect("only of a quiet strip");
                if *rest {
                    div().w(px(q.room)).h_full()
                } else {
                    div().relative().flex().h(px(18.)).child(crate::strip::finds(q.slot.clone())).children(self.second.take())
                }
            }
            Kind::Lines { three, fallback } => self.lines(*three, fallback, toggled),
        };
        d = match n.width {
            Width::Fill if in_row => d.flex_1().min_w_0(),
            Width::Fill => d.w_full().flex_none(),
            Width::Fixed(w) => d.w(px(w.into())).flex_none(),
            Width::Auto if in_row && matches!(n.kind, Kind::Text { .. }) => d,
            Width::Auto => d.flex_none(),
        };
        if serial == 1 && n.high == 0 {
            d = d.h_full();
        }
        if n.high != 0 {
            d = d.h(px(n.high.into()));
        }
        if let Some(seen) = fade {
            d = d.opacity(seen);
        }
        let mut d = d.id(("part", serial));
        if let Some(click) = n.click.clone() {
            let disabled = matches!(n.kind, Kind::Icon { disabled: true, .. });
            if let Click::Toggle(key) = &click {
                name = format!("toggle-{key}");
            }
            if self.legacy && matches!(n.kind, Kind::Icon { .. }) {
                let id = if let Click::Press(id) = &click { format!("ft-strip-{id}") } else { "ft-strip expand".to_owned() };
                name = id.replace(' ', "-");
                let send = self.send.clone();
                d = d.on_hover(move |on, _, cx| send(Event::Hover(id.clone(), *on), cx));
            }
            if !disabled {
                let send = self.send.clone();
                d = d.cursor_pointer().active(|s| s.opacity(0.7)).on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    send(Event::Click(click.clone()), cx)
                });
                d = if link || self.quiet.is_some() && matches!(n.kind, Kind::Row(_) | Kind::Column(_)) {
                    d
                } else if matches!(n.kind, Kind::Icon { strong: true, .. } | Kind::Image { .. } | Kind::Moving(_)) {
                    d.hover(|s| s.opacity(0.88))
                } else {
                    d.hover(|s| glass::lit(s, t, t.hover))
                };
            }
        }
        d.debug_selector(move || name).into_any_element()
    }

    pub fn edge(&mut self) -> Option<Div> {
        let p = self.tree.progress.filter(|p| self.tree.edge && p.of > 0)?;
        self.bar_visible = true;
        Some(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .h(px(3.))
                .bg(self.theme.blank)
                .child(div().h_full().w(relative(self.at as f32 / p.of as f32)).bg(self.accent)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_mask_keeps_both_colours_across_frames() {
        let mut local = Local::default();
        let mask = Picture::from_premultiplied_bgra(1, 1, &[255; 4]).unwrap();
        let colours = [gpui::white().into(), gpui::black().into()];
        let icons = colours.map(|colour| local.mask(0, &mask, colour).unwrap());
        assert_ne!(icons[0], icons[1]);
        local.finish_frame(|_| panic!("nothing retired"));
        assert_eq!(icons, colours.map(|colour| local.mask(0, &mask, colour).unwrap()));
        local.finish_frame(|_| panic!("both colours are reused"));

        let replacement = Picture::from_premultiplied_bgra(1, 1, &[0; 4]).unwrap();
        let new = local.mask(0, &replacement, colours[0]).unwrap();
        let mut retired = vec![];
        local.finish_frame(|p| retired.push(p));
        assert_eq!(retired.len(), 2);
        assert!(icons.iter().all(|icon| retired.contains(icon)));
        assert_eq!(local.masks.len(), 1);
        retired.clear();
        local.finish_frame(|p| retired.push(p));
        assert_eq!(retired, [new]);
        assert!(local.masks.is_empty());
    }

    #[test]
    fn only_images_that_leave_the_frame_are_retired_once() {
        let mut local = Local::default();
        let cover = Picture::from_premultiplied_bgra(32, 32, &[255; 32 * 32 * 4]).unwrap();
        let small = cover.drawn_at(8);
        assert_ne!(cover, small);
        local.image(cover.clone());
        local.image(small.clone());
        local.image(small.clone());
        let mut retired = vec![];
        local.finish_frame(|p| retired.push(p));
        local.image(cover.clone());
        local.finish_frame(|p| retired.push(p));
        assert_eq!(retired, std::slice::from_ref(&small));
        local.finish_frame(|p| retired.push(p));
        assert_eq!(retired, [small, cover]);
    }

    #[test]
    fn an_icon_uses_only_the_alpha_of_the_supplied_pixels() {
        let mut local = Local::default();
        let mask = Picture::from_premultiplied_bgra(2, 1, &[0, 0, 128, 128, 0, 0, 0, 0]).unwrap();
        let tint = Rgba { r: 0., g: 1., b: 0., a: 1. };
        let icon = local.mask(0, &mask, tint).unwrap();
        assert_eq!(icon.0.as_bytes(0).unwrap(), &[0, 255, 0, 128, 0, 0, 0, 0]);
        assert_eq!(local.mask(0, &mask, tint).unwrap(), icon);
        let large = Picture::from_premultiplied_bgra(65, 1, &[255; 65 * 4]).unwrap();
        assert!(local.mask(0, &large, tint).is_none());
    }
}
