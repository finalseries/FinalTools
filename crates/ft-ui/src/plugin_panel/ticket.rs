//! A large panel that is a ticket ([`ft_plugin_core::ui::Ticket`]): a piece of paper with a stub that comes off when what it
//! is for is done, the next one looking out from under it, and at the bottom the stubs of those before.
//!
//! The parts are the tree's own components in the paper's colours, whatever the person's theme is ([`Theme::paper`]): what
//! the person does to them is told as in any other panel, and the keys are theirs as they are there. A panel that is not
//! large and an older program draw them as they are.

use ft_plugin_core::ui::Ticket;
use gpui::{fill, point, size, Anchor, Div, PathBuilder};

use super::*;
use crate::theme::GLYPH_FONT;

/// The ticket, the stub of it that comes off, and what is over it.
const WIDE: f32 = 760.0;
const STUB: f32 = 250.0;
const HIGH: f32 = 312.0;
const OVER: f32 = 18.0;
const ROUND: f32 = 16.0;
/// The bites at the ends of the line it is torn along.
const BITE: f32 = 11.0;
/// How far the stub goes, and how long that and a new ticket take.
const OFF: (f32, f32) = (20.0, 7.0);
const TEARS: f32 = 0.42;
/// What is seen of the next one, and how much of it is under this one.
const WAITS: f32 = 42.0;
const UNDER: f32 = 22.0;
/// A stub of one before.
const KEPT: (f32, f32) = (150.0, 84.0);
const KEPT_GAP: f32 = 12.0;
const KEPT_ACROSS: usize = 5;
const KEPT_ROUND: f32 = 10.0;
const KEPT_BITE: f32 = 6.0;
const NAME: f32 = 28.0;
const BARS: f32 = 44.0;
/// Widths of a bar and of the room after it, over and over.
const PATTERN: [(f32, f32); 4] = [(2.0, 3.0), (1.0, 4.0), (4.0, 3.0), (1.0, 5.0)];
const STRONG: f32 = 42.0;
const QUIET: f32 = 32.0;
const CROSS: &str = "\u{E711}";
const CHEVRON: &str = "\u{E70D}";

/// The state of a ticket across frames.
#[derive(Default)]
pub(super) struct State {
    /// Whether the stub is off, and since when; no time for one that was first drawn so.
    torn: Option<(bool, Option<Instant>)>,
    /// The lists that are drawn as names or stubs, whose rows are where they were recorded.
    pub(super) lists: HashSet<String>,
}

/// The ticket a panel is, where it is drawn as one.
pub(super) fn ticket_of(scene: &PanelScene) -> Option<&Ticket> {
    scene.room?;
    scene.tree.ticket()
}

fn eased(part: f32) -> f32 {
    1.0 - (1.0 - part).powi(3)
}

/// How many stubs are side by side in this width, and how wide each is.
fn across(wide: f32) -> (usize, f32) {
    let n = (((wide + KEPT_GAP) / (KEPT.0 + KEPT_GAP)) as usize).clamp(1, KEPT_ACROSS);
    (n, ((wide - KEPT_GAP * (n - 1) as f32) / n as f32).floor())
}

/// From which part on what is on the paper is at its foot: the progress, with the hint before it.
fn foot(parts: &[&Node]) -> Option<usize> {
    let at = parts.iter().position(|n| matches!(n.kind, Kind::Progress { .. }))?;
    let hint = |n: &&Node| matches!(n.kind, Kind::Text { style: TextStyle::Hint, .. });
    Some(if at > 0 && hint(&parts[at - 1]) { at - 1 } else { at })
}

/// Whether a part of the paper is a title: one of its own, or a row of texts that starts with one.
fn titled(node: &Node) -> bool {
    let title = |n: &Node| matches!(n.kind, Kind::Text { style: TextStyle::Title | TextStyle::Display, .. });
    match &node.kind {
        Kind::Row { children } => children.first().is_some_and(title) && children.iter().all(|n| matches!(n.kind, Kind::Text { .. })),
        _ => title(node),
    }
}

/// How a corner, or the middle of an edge, is cut.
#[derive(Clone, Copy, PartialEq)]
enum Cut {
    Round,
    Bite,
}

/// The outline of a piece of paper, clockwise from its top left corner: the corners at the left and at the right, and where a
/// bite is taken out of the top and the bottom, and out of the left side.
fn outline(mut path: PathBuilder, b: Bounds<Pixels>, round: f32, left: Cut, right: Cut, seam: Option<Pixels>, side: Option<f32>) -> Option<gpui::Path> {
    let radius = |cut: Cut| px(if cut == Cut::Round { round } else { BITE });
    let (l, r) = (radius(left), radius(right));
    let arc = |path: &mut PathBuilder, r: Pixels, out: bool, to: Point<Pixels>| path.arc_to(point(r, r), px(0.0), false, out, to);
    let bite = px(BITE);
    path.move_to(point(b.left() + l, b.top()));
    if let Some(x) = seam {
        path.line_to(point(x - bite, b.top()));
        arc(&mut path, bite, false, point(x + bite, b.top()));
    }
    path.line_to(point(b.right() - r, b.top()));
    arc(&mut path, r, right == Cut::Round, point(b.right(), b.top() + r));
    path.line_to(point(b.right(), b.bottom() - r));
    arc(&mut path, r, right == Cut::Round, point(b.right() - r, b.bottom()));
    if let Some(x) = seam {
        path.line_to(point(x + bite, b.bottom()));
        arc(&mut path, bite, false, point(x - bite, b.bottom()));
    }
    path.line_to(point(b.left() + l, b.bottom()));
    arc(&mut path, l, left == Cut::Round, point(b.left(), b.bottom() - l));
    if let Some(r) = side.map(px) {
        path.line_to(point(b.left(), b.center().y + r));
        arc(&mut path, r, false, point(b.left(), b.center().y - r));
    }
    path.line_to(point(b.left(), b.top() + l));
    arc(&mut path, l, left == Cut::Round, point(b.left() + l, b.top()));
    path.close();
    path.build().ok()
}

/// One piece of paper in the theme's ground, or under high contrast its line on the system's ground.
#[allow(clippy::too_many_arguments)]
fn paint(b: Bounds<Pixels>, round: f32, left: Cut, right: Cut, seam: Option<Pixels>, side: Option<f32>, t: &Theme, window: &mut Window) {
    if let Some(path) = outline(PathBuilder::fill(), b, round, left, right, seam, side) {
        window.paint_path(path, t.ground);
    }
    if t.high_contrast {
        if let Some(path) = outline(PathBuilder::stroke(px(1.0)), b, round, left, right, seam, side) {
            window.paint_path(path, t.edge);
        }
    }
}

/// The paper of the ticket, its stub `side` wide and `off` its place.
fn sheet(off: (f32, f32), side: f32, t: Theme) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let seam = b.right() - px(side);
            if off == (0.0, 0.0) {
                paint(b, ROUND, Cut::Round, Cut::Round, Some(seam), None, &t, window);
            } else {
                let main = Bounds::from_corners(b.origin, point(seam, b.bottom()));
                let stub = Bounds::new(point(seam + px(off.0), b.top() + px(off.1)), size(px(side), b.size.height));
                paint(main, ROUND, Cut::Round, Cut::Bite, None, None, &t, window);
                paint(stub, ROUND, Cut::Bite, Cut::Round, None, None, &t, window);
            }
            // Where it is torn.
            let x = seam + px(off.0);
            let (mut y, end) = (b.top() + px(off.1 + BITE + 5.0), b.bottom() + px(off.1 - BITE - 5.0));
            while y < end {
                window.paint_quad(fill(Bounds::new(point(x, y), size(px(1.5), px(5.0).min(end - y))), t.edge));
                y += px(10.0);
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Bars like those a ticket is read by, dark over `from..to` of their width.
fn bars(from: f32, to: f32, t: Theme) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let ink = Hsla::from(t.text);
            let pale = if t.high_contrast { t.disabled.into() } else { ink.opacity(0.15) };
            let (dark_from, dark_to) = (b.left() + b.size.width * from, b.left() + b.size.width * to);
            let mut x = b.left();
            for (bar, room) in PATTERN.iter().cycle() {
                if x >= b.right() {
                    break;
                }
                let end = (x + px(*bar)).min(b.right());
                let whole = |from: Pixels, to: Pixels| Bounds::from_corners(point(from, b.top()), point(to, b.bottom()));
                window.paint_quad(fill(whole(x, end), pale));
                let (l, r) = (x.max(dark_from), end.min(dark_to));
                if l < r {
                    window.paint_quad(fill(whole(l, r), ink));
                }
                x += px(bar + room);
            }
        },
    )
    .size_full()
}

/// What casts the shadow of a piece of paper, and nothing else.
fn shade(t: &Theme, round: f32, strong: f32) -> Div {
    div().absolute().top_0().left_0().size_full().rounded(px(round)).when(!t.high_contrast, |d| {
        d.shadow(vec![BoxShadow::new(px(0.0), px(7.0 * strong), t.shadow.opacity(0.7)).blur_radius(px(20.0 * strong)).spread_radius(px(-2.0 * strong))])
    })
}

/// A text of one line, cut off where it has no room.
fn line_of(text: &str, font: f32, high: f32, colour: Hsla) -> Div {
    div().min_w_0().text_size(px(font)).line_height(px(high)).text_color(colour).whitespace_nowrap().overflow_hidden().text_ellipsis().child(one_line(text))
}

/// What a ticket is about, which is larger where it comes `first`, or a text that is as large in every panel.
fn large_line(text: &str, style: TextStyle, first: bool, colour: Hsla) -> Div {
    let (font, high, weight) = match style {
        TextStyle::Display => (DISPLAY_FONT, DISPLAY_LINE, FontWeight::SEMIBOLD),
        _ if first => (40.0, 50.0, FontWeight::BOLD),
        _ => (20.0, 30.0, FontWeight::SEMIBOLD),
    };
    line_of(text, font, high, colour).font_weight(weight)
}

impl Panel {
    /// The panel of a ticket.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn ticket(&mut self, scene: &PanelScene, host: &Rc<dyn InputHost>, look: &Look, window: &mut Window, cx: &mut Context<InputWindow>, animate: &mut bool) -> Option<AnyElement> {
        self.ticket.lists.clear();
        let Some(ticket) = ticket_of(scene) else {
            self.ticket.torn = None;
            return None;
        };
        let Kind::Column { children } = &scene.tree.root.kind else { return None };
        let part = |id: &String| children.iter().find(|n| n.id == *id);
        let parts = |ids: &[String]| ids.iter().filter_map(part).collect::<Vec<&Node>>();
        let (paper, stub, next) = (parts(&ticket.paper), parts(&ticket.stub), parts(&ticket.next));
        let on_paper = Look { ticket: true, one_zone: look.one_zone, still: look.still, ..Look::of(&look.t.paper()) };
        let plain = Look { ticket: true, ..*look };
        let wide = (f32::from(window.viewport_size().width) - 2.0 * MARGIN).max(1.0);

        let there = !(paper.is_empty() && stub.is_empty());
        let sheet = there.then(|| self.sheet(ticket, &paper, &stub, &next, wide.min(WIDE), scene, host, &on_paper, window, cx, animate));
        if !there {
            self.ticket.torn = None;
        }
        let named: HashSet<&str> = [&ticket.paper, &ticket.stub, &ticket.next].into_iter().flatten().chain([&ticket.kept]).map(String::as_str).collect();
        let between: Vec<AnyElement> = in_place(children)
            .filter(|n| !named.contains(n.id.as_str()) && !matches!(n.kind, Kind::DropZone { .. }))
            .map(|n| self.node(n, scene, host, &plain, window, cx, animate))
            .collect();
        let kept = part(&ticket.kept).map(|n| self.kept(n, ticket, wide, host, look, window, cx));
        let page = div()
            .id("ft-plugin-tree")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(
                div()
                    .w_full()
                    .min_h_full()
                    .px(px(MARGIN))
                    .pt(px(if there { OVER } else { PAD }))
                    .pb(px(PAD + 4.0))
                    .flex()
                    .flex_col()
                    .gap(px(GAP))
                    // The stubs are at the bottom, however little is over them.
                    .children(sheet.map(|s| div().flex_1().w_full().pb(px(GAP)).flex().flex_col().items_center().child(s)))
                    .children(between)
                    .children(kept),
            );
        Some(page.into_any_element())
    }

    /// The ticket itself and the one under it.
    #[allow(clippy::too_many_arguments)]
    fn sheet(&mut self, ticket: &Ticket, paper: &[&Node], stub: &[&Node], next: &[&Node], wide: f32, scene: &PanelScene, host: &Rc<dyn InputHost>, look: &Look, window: &mut Window, cx: &mut Context<InputWindow>, animate: &mut bool) -> AnyElement {
        let t = look.t;
        let now = Instant::now();
        let since = match self.ticket.torn {
            Some((torn, since)) if torn == ticket.torn => since,
            // Another state than the one before: it goes there. The first one stands where it is.
            before => before.map(|_| now),
        };
        self.ticket.torn = Some((ticket.torn, since));
        let part = since.filter(|_| !look.still).map_or(1.0, |s| (now.saturating_duration_since(s).as_secs_f32() / TEARS).min(1.0));
        *animate |= part < 1.0;
        let (gone, comes) = if ticket.torn { (eased(part), 1.0) } else { (0.0, eased(part)) };
        let off = (OFF.0 * gone, OFF.1 * gone);

        let at = foot(paper).unwrap_or(paper.len());
        let mut first = true;
        let mut on_paper = Vec::new();
        for (i, n) in paper.iter().enumerate() {
            if i == at {
                on_paper.push(div().flex_1().min_h_0().into_any_element());
            }
            let title = titled(n);
            on_paper.push(self.on_paper(n, title && first, ticket.stopped, scene, host, look, window, cx, animate));
            first &= !title;
        }
        let at = stub.iter().position(|n| matches!(n.kind, Kind::Button { .. })).unwrap_or(stub.len());
        let mut on_stub = Vec::new();
        for (i, n) in stub.iter().enumerate() {
            if i == at {
                on_stub.push(div().flex_1().min_h_0().into_any_element());
            }
            on_stub.push(self.node(n, scene, host, look, window, cx, animate));
        }
        let under = (!next.is_empty()).then(|| {
            let texts: Vec<AnyElement> = next
                .iter()
                .map(|n| match &n.kind {
                    Kind::Text { text, style } => {
                        let hint = *style == TextStyle::Hint;
                        let line = line_of(text, BODY_FONT, BODY_LINE, if hint { t.secondary.into() } else { t.text.into() });
                        div().relative().child(recorder(self.drawn.clone(), n.id.clone())).map(|d| if hint { d.flex_1().min_w_0() } else { d.flex_none().max_w(relative(0.5)).font_weight(FontWeight::SEMIBOLD) }).child(line).into_any_element()
                    }
                    _ => div().flex_none().child(self.node(n, scene, host, look, window, cx, animate)).into_any_element(),
                })
                .collect();
            let darker = Theme { ground: if t.high_contrast { t.ground } else { t.ground.blend(gpui::black().opacity(0.05)) }, ..t };
            div()
                .absolute()
                .left(px(18.0))
                .right(px(18.0))
                .top(px(HIGH - UNDER))
                .h(px(WAITS + UNDER))
                .child(shade(&t, ROUND, 0.5))
                .child(canvas(|_, _, _| (), move |b, _, window, _| paint(b, ROUND, Cut::Round, Cut::Round, None, None, &darker, window)).absolute().top_0().left_0().size_full())
                .child(div().relative().size_full().pt(px(UNDER)).pl(px(20.0)).pr(px(12.0)).flex().items_center().gap(px(GAP)).children(texts))
        });
        let accent = look.accent;
        // A narrow window leaves the paper less, and never nothing.
        let side = STUB.min(wide * 0.45);
        div()
            .relative()
            .flex_none()
            .w(px(wide))
            .h(px(HIGH + if next.is_empty() { 0.0 } else { WAITS }))
            .top(px(-24.0 * (1.0 - comes)))
            .opacity(comes)
            .children(under)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(px(HIGH))
                    // Two pieces of paper have a shadow each, and light between them.
                    .map(|d| {
                        if gone == 0.0 {
                            return d.child(shade(&t, ROUND, 1.0));
                        }
                        let piece = |left: f32, top: f32, wide: f32| div().absolute().left(px(left)).top(px(top)).w(px(wide)).h_full().child(shade(&t, ROUND, 1.0));
                        d.child(piece(0.0, 0.0, wide - side)).child(piece(wide - side + off.0, off.1, side))
                    })
                    .child(sheet(off, side, t))
                    .child(div().absolute().top_0().left_0().w(px(wide - side)).h_full().px(px(30.0)).pt(px(24.0)).pb(px(26.0)).flex().flex_col().children(on_paper))
                    .child(div().absolute().top(px(off.1)).left(px(wide - side + off.0)).w(px(side)).h_full().px(px(20.0)).py(px(18.0)).flex().flex_col().gap(px(5.0)).children(on_stub))
                    // The files that are dragged over the panel come here.
                    .when(look.one_zone, |d| d.child(div().absolute().top(px(-6.0)).left(px(-6.0)).right(px(-6.0)).bottom(px(-6.0)).rounded(px(ROUND + 6.0)).border_2().border_color(gpui::transparent_black()).group_drag_over::<ExternalPaths>(PANEL_GROUP, move |s| s.border_color(accent)))),
            )
            .into_any_element()
    }

    /// One part of what is on the paper.
    #[allow(clippy::too_many_arguments)]
    fn on_paper(&mut self, node: &Node, first: bool, stopped: bool, scene: &PanelScene, host: &Rc<dyn InputHost>, look: &Look, window: &mut Window, cx: &mut Context<InputWindow>, animate: &mut bool) -> AnyElement {
        let t = look.t;
        let inner = match &node.kind {
            Kind::Text { text, style: style @ (TextStyle::Title | TextStyle::Display) } => {
                large_line(text, *style, first, t.text.into()).when(first, |d| d.mb(px(6.0))).into_any_element()
            }
            // The large text with what is said beside it, on one line.
            Kind::Row { children } if first && titled(node) => {
                let beside = children.iter().map(|n| {
                    let Kind::Text { text, style } = &n.kind else { return div() };
                    let line = if matches!(style, TextStyle::Title | TextStyle::Display) { large_line(text, *style, true, t.text.into()) } else { line_of(text, 17.0, 24.0, t.secondary.into()).flex_none() };
                    line.relative().child(recorder(self.drawn.clone(), n.id.clone()))
                });
                div().w_full().mb(px(6.0)).flex().items_baseline().gap(px(10.0)).children(beside).into_any_element()
            }
            Kind::Text { text, style: TextStyle::Body } => div().w_full().py(px(2.0)).text_size(px(15.0)).line_height(px(22.0)).text_color(t.secondary).child(SharedString::from(text.clone())).into_any_element(),
            Kind::Text { text, style: TextStyle::Hint } => {
                let colour: Hsla = if stopped { t.warning.into() } else { t.secondary.into() };
                div().w_full().pb(px(6.0)).text_size(px(BODY_FONT)).line_height(px(BODY_LINE)).text_color(colour).when(stopped, |d| d.font_weight(FontWeight::SEMIBOLD)).child(SharedString::from(text.clone())).into_any_element()
            }
            Kind::List { rows } => self.names(&node.id, rows, host, look, window, cx),
            Kind::Progress { value } => {
                let (from, to) = match value {
                    Some(v) => (0.0, *v),
                    None => {
                        *animate |= !look.still;
                        let at = if look.still { 0.35 } else { (self.started.elapsed().as_millis() as f32 % SWEEP_MS) / SWEEP_MS * 1.3 - 0.3 };
                        (at.max(0.0), (at + 0.3).min(1.0))
                    }
                };
                div().w_full().h(px(BARS)).child(bars(from, to, t)).into_any_element()
            }
            // What is written in or chosen has some room around it.
            _ => return div().w_full().flex_none().py(px(5.0)).child(self.node(node, scene, host, look, window, cx, animate)).into_any_element(),
        };
        div().relative().w_full().flex_none().child(inner).child(recorder(self.drawn.clone(), node.id.clone())).into_any_element()
    }

    /// The rows of a list as names in two columns.
    fn names(&mut self, id: &str, rows: &[ListRow], host: &Rc<dyn InputHost>, look: &Look, window: &Window, cx: &mut Context<InputWindow>) -> AnyElement {
        self.ticket.lists.insert(id.into());
        let t = look.t;
        let handle = self.handles.get(id).cloned();
        let focused = handle.as_ref().is_some_and(|h| h.is_focused(window));
        let selected = self.lists.get(id).and_then(|l| l.row.clone()).filter(|_| focused);
        let names: Vec<AnyElement> = rows
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let on = selected.as_ref() == Some(&row.id);
                let group = SharedString::from(format!("ft-plugin-name-{id}-{}", row.id));
                let cross = row.buttons.first().map(|b| {
                    let (host, list, row_id, button) = (host.clone(), id.to_string(), row.id.clone(), b.id.clone());
                    div()
                        .id(ElementId::NamedInteger(SharedString::from(format!("ft-plugin-cross-{id}")), i as u64))
                        .relative()
                        .child(recorder(self.drawn.clone(), format!("{id}/{}/{}", row.id, b.id)))
                        .flex_none()
                        .size(px(20.0))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(GLYPH_FONT)
                        .text_size(px(9.0))
                        .cursor_pointer()
                        .when(!on, |d| d.invisible().group_hover(group.clone(), |s| s.visible()))
                        .hover(|s| glass::lit(s, &t, t.hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.panel.choose_row(&list, &row_id, Some(button.clone()), window, cx);
                            host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::RowButton { list: list.clone(), row: row_id.clone(), button: button.clone() })));
                            cx.notify();
                        }))
                        .child(CROSS)
                });
                div()
                    .id(ElementId::NamedInteger(SharedString::from(format!("ft-plugin-name-{id}")), i as u64))
                    .relative()
                    .child(recorder(self.drawn.clone(), format!("{id}/{}", row.id)))
                    .group(group)
                    .w(relative(0.5))
                    .h(px(NAME))
                    .px(px(8.0))
                    .rounded(px(7.0))
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .text_color(t.secondary)
                    .when(on, |d| glass::lit(d, &t, t.hover))
                    .when(cross.is_some(), |d| d.hover(|s| glass::lit(s, &t, t.hover)))
                    .child(div().flex_1().min_w_0().child(line_of(&row.title, BODY_FONT, BODY_LINE, t.secondary.into())))
                    .children(cross)
                    .into_any_element()
            })
            .collect();
        // The names begin where what is over them does; the light under one goes a little farther.
        let mut all = div().id(ElementId::Name(SharedString::from(format!("ft-plugin-list-frame-{id}")))).mx(px(-8.0)).flex().flex_row().flex_wrap().children(names);
        if let Some(h) = &handle {
            all = all.track_focus(h);
        }
        all.into_any_element()
    }

    /// The stubs of those before, as many side by side as there is room for.
    #[allow(clippy::too_many_arguments)]
    fn kept(&mut self, node: &Node, ticket: &Ticket, wide: f32, host: &Rc<dyn InputHost>, look: &Look, window: &Window, cx: &mut Context<InputWindow>) -> AnyElement {
        let Kind::List { rows } = &node.kind else { return div().into_any_element() };
        let id = node.id.as_str();
        self.ticket.lists.insert(id.into());
        let t = look.t.stub();
        let handle = self.handles.get(id).cloned();
        let focused = handle.as_ref().is_some_and(|h| h.is_focused(window));
        let state = self.lists.get(id).filter(|_| focused);
        let (selected, target) = state.map_or((None, None), |l| (l.row.clone(), l.target.clone()));
        let (_, each) = across(wide);
        let accent = Hsla::from(t.selected_background);
        let stubs: Vec<AnyElement> = rows
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let on = selected.as_ref() == Some(&row.id);
                let (soon, over) = (ticket.soon.contains(&row.id), ticket.over.contains(&row.id));
                let group = SharedString::from(format!("ft-plugin-stub-{id}-{}", row.id));
                let buttons: Vec<AnyElement> = row
                    .buttons
                    .iter()
                    .enumerate()
                    .map(|(b, button)| {
                        let (host, list, row_id, button_id) = (host.clone(), id.to_string(), row.id.clone(), button.id.clone());
                        let outlined = on && target.as_deref() == Some(button.id.as_str());
                        div()
                            .id(ElementId::NamedInteger(SharedString::from(format!("ft-plugin-row-button-{id}-{}", row.id)), b as u64))
                            .relative()
                            .child(recorder(self.drawn.clone(), format!("{id}/{}/{}", row.id, button.id)))
                            .min_w_0()
                            .h(px(ROW_BUTTON_HEIGHT))
                            .px(px(8.0))
                            .flex()
                            .items_center()
                            .rounded(px(7.0))
                            .border_1()
                            .border_color(if outlined { accent } else { gpui::transparent_black() })
                            .cursor_pointer()
                            .hover(|s| glass::lit(s, &t, t.hover))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.panel.choose_row(&list, &row_id, Some(button_id.clone()), window, cx);
                                host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::RowButton { list: list.clone(), row: row_id.clone(), button: button_id.clone() })));
                                cx.notify();
                            }))
                            .child(line_of(&button.label, SMALL_FONT, SMALL_LINE, t.text.into()))
                            .into_any_element()
                    })
                    .collect();
                let has = !buttons.is_empty();
                let (host, list, row_id) = (host.clone(), id.to_string(), row.id.clone());
                let says = |text: &str, colour: Hsla| (!text.is_empty()).then(|| line_of(text, SMALL_FONT, SMALL_LINE, colour));
                div()
                    .id(ElementId::NamedInteger(SharedString::from(format!("ft-plugin-stub-{id}")), i as u64))
                    .relative()
                    .child(recorder(self.drawn.clone(), format!("{id}/{}", row.id)))
                    .group(group.clone())
                    .flex_none()
                    .w(px(each))
                    .h(px(KEPT.1))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.panel.choose_row(&list, &row_id, None, window, cx);
                        host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::RowClicked { list: list.clone(), row: row_id.clone() })));
                        cx.notify();
                    }))
                    .child(shade(&t, KEPT_ROUND, 0.15))
                    .child(canvas(|_, _, _| (), move |b, _, window, _| paint(b, KEPT_ROUND, Cut::Round, Cut::Round, None, Some(KEPT_BITE), &t, window)).absolute().top_0().left_0().size_full())
                    .child(div().absolute().top_0().left_0().size_full().rounded(px(KEPT_ROUND)).border_1().border_color(if on { accent } else { gpui::transparent_black() }))
                    .child(
                        div()
                            .relative()
                            .size_full()
                            .pl(px(18.0))
                            .pr(px(10.0))
                            .pt(px(12.0))
                            // One that is over is paler, and can still be read.
                            .child(line_of(&row.title, BODY_FONT, BODY_LINE, if over { t.secondary.into() } else { t.text.into() }).when(!over, |d| d.font_weight(FontWeight::SEMIBOLD)))
                            .child(
                                div()
                                    .pt(px(3.0))
                                    .when(has && on, |d| d.invisible())
                                    .when(has && !on, |d| d.group_hover(group.clone(), |s| s.invisible()))
                                    .children(says(&row.subtitle, t.secondary.into()))
                                    .children(says(&row.right, if soon { t.warning.into() } else { t.secondary.into() })),
                            ),
                    )
                    .when(has, |d| {
                        let row = div().absolute().left(px(10.0)).right(px(8.0)).bottom(px(10.0)).flex().items_center().gap(px(2.0));
                        d.child(row.when(!on, |d| d.invisible().group_hover(group, |s| s.visible())).children(buttons))
                    })
                    .into_any_element()
            })
            .collect();
        let mut all = div()
            .id(ElementId::Name(SharedString::from(format!("ft-plugin-list-frame-{id}"))))
            .relative()
            .flex_none()
            .w_full()
            .child(recorder(self.drawn.clone(), id.to_string()))
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(KEPT_GAP))
            .children(stubs);
        if let Some(h) = &handle {
            all = all.track_focus(h);
        }
        all.into_any_element()
    }

    /// A select on a ticket: its label at the left, and at the right what is chosen, in words alone.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn ticket_select(&self, id: &str, label: &str, now: SharedString, enabled: bool, tree: &Rc<Tree>, host: &Rc<dyn InputHost>, look: &Look, window: &Window, cx: &mut Context<InputWindow>) -> AnyElement {
        let t = look.t;
        let handle = self.handles.get(id).cloned();
        let focused = handle.as_ref().is_some_and(|h| h.is_focused(window)) || self.menu_of() == Some(id);
        let menu = self.menu(id, Anchor::TopRight, px(170.0), tree, host, look, window, cx);
        let mut shape = div()
            .id(ElementId::Name(SharedString::from(format!("ft-plugin-select-{id}"))))
            .relative()
            .child(recorder(self.drawn.clone(), format!("{id}/box")))
            .min_w_0()
            .h(px(BUTTON_HEIGHT))
            .px(px(8.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .rounded(px(glass::ROW_RADIUS))
            .border_1()
            .border_color(if focused { look.accent } else { gpui::transparent_black() })
            .child(line_of(&now, BODY_FONT, BODY_LINE, if enabled { t.text.into() } else { t.disabled.into() }).font_weight(FontWeight::SEMIBOLD))
            .child(div().flex_none().font_family(GLYPH_FONT).text_size(px(9.0)).text_color(if enabled { t.secondary } else { t.disabled }).child(CHEVRON))
            .children(menu.map(|m| div().absolute().right_0().top(px(BUTTON_HEIGHT + 2.0)).child(m)));
        if let Some(h) = &handle {
            shape = shape.track_focus(h);
        }
        if enabled {
            let (tree, id) = (tree.clone(), id.to_string());
            shape = shape.cursor_pointer().hover(|s| glass::lit(s, &t, t.hover)).on_click(cx.listener(move |this, _, window, cx| {
                this.panel.focus(&id, window, cx);
                this.panel.open_menu(&id, &tree, window, cx);
                cx.notify();
            }));
        }
        let named = div().flex_1().min_w(px(40.0)).child(line_of(label, BODY_FONT, BODY_LINE, t.secondary.into()));
        // What is chosen ends where the button under it does.
        div().w_full().flex().items_center().gap(px(4.0)).child(named).child(shape.mr(px(-8.0))).into_any_element()
    }

    /// A button on a ticket or beside it: the strong one is as wide as it can be and says that Enter does it, any other is
    /// only its words until the pointer is on it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn ticket_button(&self, id: &str, label: &str, enabled: bool, strong: bool, host: &Rc<dyn InputHost>, look: &Look, window: &Window, cx: &mut Context<InputWindow>) -> AnyElement {
        let t = look.t;
        let handle = self.handles.get(id).cloned();
        let focused = handle.as_ref().is_some_and(|h| h.is_focused(window));
        let on_accent = Hsla::from(t.selected_text);
        let colour: Hsla = match (enabled, strong) {
            (_, true) => on_accent,
            (true, false) => t.secondary.into(),
            (false, false) => t.disabled.into(),
        };
        // Enter in the input box and on the button itself.
        let enter = strong && enabled && (focused || self.box_focus.is_focused(window));
        let high = if strong { STRONG } else { QUIET };
        let mut b = div()
            .id(ElementId::Name(SharedString::from(format!("ft-plugin-button-{id}"))))
            .h(px(high))
            .px(px(if strong { 14.0 } else { 10.0 }))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(GAP))
            .rounded(px(if strong { high / 2.0 } else { glass::ROW_RADIUS }))
            .border_1()
            .border_color(gpui::transparent_black())
            .when(strong, |d| d.w_full().accented(&t).font_weight(FontWeight::SEMIBOLD))
            .when(strong && !enabled, |d| d.opacity(0.42))
            .when(focused && !strong, |d| d.border_color(look.accent))
            .when(focused && strong, |d| d.border_color(on_accent).shadow(vec![BoxShadow::new(px(0.0), px(0.0), look.accent).spread_radius(px(2.0))]))
            .child(line_of(label, BODY_FONT, BODY_LINE, colour))
            .children(enter.then(|| div().flex_none().text_size(px(SMALL_FONT)).font_weight(FontWeight::NORMAL).text_color(on_accent).child("Enter")));
        if let Some(h) = &handle {
            b = b.track_focus(h);
        }
        if enabled {
            let (host, id) = (host.clone(), id.to_string());
            b = b.cursor_pointer().hover(|s| if strong { s.border_color(on_accent.opacity(0.6)) } else { glass::lit(s, &t, t.hover) }).on_click(cx.listener(move |this, _, window, cx| {
                this.panel.focus(&id, window, cx);
                host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::Clicked { id: id.clone() })));
                cx.notify();
            }));
        }
        b.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_many_stubs_are_side_by_side_as_have_room() {
        assert_eq!(across(948.0), (5, 180.0));
        assert_eq!(across(320.0), (2, 154.0));
        assert_eq!(across(90.0), (1, 90.0));
        for wide in 90..1600 {
            let (n, each) = across(wide as f32);
            assert!(n as f32 * each + (n - 1) as f32 * KEPT_GAP <= wide as f32, "{wide}");
        }
    }

    #[test]
    fn the_bars_are_at_the_foot_with_the_hint_over_them() {
        let text = |style| Node { id: "t".into(), kind: Kind::Text { text: String::new(), style } };
        let (title, hint, bars) = (text(TextStyle::Title), text(TextStyle::Hint), Node { id: "b".into(), kind: Kind::Progress { value: None } });
        assert_eq!(foot(&[&title, &hint, &bars]), Some(1));
        assert_eq!(foot(&[&hint, &title, &bars]), Some(2));
        assert_eq!(foot(&[&bars]), Some(0));
        assert_eq!(foot(&[&title, &hint]), None);
    }
}
