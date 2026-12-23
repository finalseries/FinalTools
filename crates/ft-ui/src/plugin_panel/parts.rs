//! The parts of a form and of a page: a toggle, a select, a text area, a document, and the bar of the panel's actions.

use ft_common::placement::LAUNCHER_SURFACE;
use ft_plugin_core::document::{Block, Span};
use gpui::{Anchor, Div, FontStyle, HighlightStyle, InteractiveText, Keystroke, StyledText, UnderlineStyle};

use super::menu::FIRST_KEYS;
use super::*;
use crate::theme::GLYPH_FONT;

const SWITCH: (f32, f32) = (36.0, 20.0);
const KNOB: f32 = 14.0;
const TICK_BOX: f32 = 18.0;
const TICK: &str = "\u{e73e}";
const CHEVRON: &str = "\u{e70d}";
const CODE_FAMILY: &str = "Consolas";
const CODE_FONT: f32 = 13.0;
const CODE_LINE: f32 = 19.0;
const CODE_PAD: f32 = 10.0;
/// An item's indent for each step in, and the room of its mark.
const STEP: f32 = 18.0;
const MARK: f32 = 22.0;
const QUOTE: f32 = 12.0;

pub(super) fn area_height(lines: u8) -> f32 {
    f32::from(lines) * BODY_LINE + 12.0
}

/// The font size, line height and weight of a heading.
fn heading(level: u8) -> (f32, f32) {
    match level {
        1 => (20.0, 28.0),
        2 => (TITLE_FONT, TITLE_LINE),
        _ => (BODY_FONT, BODY_LINE),
    }
}

/// The space over a block, which says what it goes with.
fn above(before: Option<&Block>, block: &Block) -> f32 {
    match (before, block) {
        (None, _) => 0.0,
        (Some(Block::Item { .. }), Block::Item { .. }) => 3.0,
        (Some(Block::Heading { .. }), _) => 5.0,
        (_, Block::Heading { .. }) => 14.0,
        _ => 9.0,
    }
}

/// What a panel as wide as the launcher has room for.
const ROOM: f32 = LAUNCHER_SURFACE.width_dip as f32 - 2.0 * MARGIN;

/// About how many lines `text` takes in `width`. Where they break is not known before it is laid out: a character counts as
/// wide as its script's usually are.
fn lines(text: &str, font: f32, width: f32) -> f32 {
    let wide = |line: &str| line.chars().map(|c| if c.is_ascii() { 0.55 } else { 1.0 }).sum::<f32>() * font;
    text.split('\n').map(|line| (wide(line) / width).ceil().max(1.0)).sum()
}

/// About how high a toggle is: its label goes on in the next line where it is long, for a person has to read what they agree
/// to.
pub(super) fn toggle_height(label: &str, check: bool) -> f32 {
    // The ring around the switch or the box has its room too.
    let mark = if check { TICK_BOX } else { SWITCH.0 } + 8.0;
    (lines(label, BODY_FONT, ROOM - mark - GAP) * BODY_LINE).max(BUTTON_HEIGHT)
}

/// About how high a document is in a panel as wide as the launcher.
pub(super) fn document_height(blocks: &[Block]) -> f32 {
    let width = ROOM;
    let text = |spans: &[Span]| spans.iter().map(|s| s.text.as_str()).collect::<String>();
    let one = |(i, block): (usize, &Block)| {
        let high = match block {
            Block::Heading { level, spans } => {
                let (font, line) = heading(*level);
                lines(&text(spans), font, width) * line
            }
            Block::Paragraph(spans) => lines(&text(spans), BODY_FONT, width) * BODY_LINE,
            Block::Item { steps, spans, .. } => lines(&text(spans), BODY_FONT, width - f32::from(*steps) * STEP - MARK) * BODY_LINE,
            Block::Quote(spans) => lines(&text(spans), BODY_FONT, width - QUOTE) * BODY_LINE,
            Block::Code(code) => lines(code, CODE_FONT, width - 2.0 * CODE_PAD) * CODE_LINE + 2.0 * CODE_PAD,
            Block::Rule => DIVIDER_HEIGHT,
        };
        above(i.checked_sub(1).map(|b| &blocks[b]), block) + high
    };
    blocks.iter().enumerate().map(one).sum()
}

impl Panel {
    /// The keys that are the whole panel's, wherever the focus is, and those of a toggle and a select. Not asked while an
    /// input method composes. False when the key is none of them.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn command(&mut self, stroke: &Keystroke, held: bool, tree: &Tree, in_box: bool, host: &Rc<dyn InputHost>, window: &mut Window, cx: &mut App) -> bool {
        let (m, key) = (stroke.modifiers, stroke.key.as_str());
        if m.alt || m.platform {
            return false;
        }
        let menu = self.menu.is_some();
        if menu && !m.control {
            self.menu_key(key, held, tree, host, window, cx);
            return true;
        }
        if menu && key == "k" && !m.shift {
            if held {
                return true;
            }
            // Of a select it goes on to the menu of the actions, if there is one.
            let own = self.menu.as_ref().is_some_and(|m| m.acts);
            self.close_menu(window, cx);
            if own {
                return true;
            }
        }
        let actions = tree.actions();
        // Also while the menu is open, which shows these keys: it is done with then.
        let mut act = |of: &str, action: &ui::Action| {
            if action.enabled && !held {
                self.close_menu(window, cx);
                host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::Acted { id: of.into(), action: action.id.clone() })));
            }
        };
        if key == "enter" && (m.control && !m.shift || in_box && !m.control) {
            // The first action, from anywhere with Ctrl. It is on the panel's bar whether the panel is scrolled or not.
            if let Some((of, all)) = actions {
                act(of, &all[0]);
                return true;
            }
        }
        if m.control {
            if let Some((of, all)) = actions {
                let of_key = |a: &&ui::Action| ui::shortcut(&a.shortcut).is_some_and(|(shift, c)| shift == m.shift && key.chars().eq([c]));
                if let Some(action) = all.iter().find(of_key) {
                    act(of, action);
                    return true;
                }
                if key == "k" && !m.shift && all.len() > 1 {
                    if !held {
                        self.open_menu(of, tree, window, cx);
                    }
                    return true;
                }
            }
        }
        if menu {
            return true;
        }
        if in_box {
            return false;
        }
        let Some(id) = self.focused(window, cx) else { return false };
        if m.control && !m.shift && key == "enter" {
            let Some(field) = self.fields.get(&id).filter(|f| f.entity.read(cx).has_lines()) else { return false };
            if !held {
                let value = field.entity.read(cx).committed();
                host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::Submitted { id, value })));
            }
            return true;
        }
        if m.control || !matches!(key, "enter" | "space") {
            return false;
        }
        let kind = tree.find(&id).map(|n| &n.kind);
        if !matches!(kind, Some(Kind::Toggle { .. } | Kind::Select { .. })) {
            return false;
        }
        if held {
            return true;
        }
        if !self.in_sight(&id) {
            // As Enter on a button: nothing the person cannot see.
            self.reveal(&id);
        } else if let Some(Kind::Toggle { on, .. }) = kind {
            host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::Switched { id, on: !on })));
        } else {
            self.open_menu(&id, tree, window, cx);
        }
        true
    }

    /// Whether the focus is in a text area, whose keys are its own but for Tab.
    pub(crate) fn in_lines(&self, window: &Window, cx: &App) -> bool {
        self.focused(window, cx).and_then(|id| self.fields.get(&id)).is_some_and(|f| f.entity.read(cx).has_lines())
    }

    /// Something on or off, all of it to be pressed: its words and a switch after them, or a box with a tick before them.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn toggle(&self, id: &str, label: &str, on: bool, check: bool, enabled: bool, host: &Rc<dyn InputHost>, look: &Look, window: &Window, cx: &mut Context<InputWindow>) -> AnyElement {
        let t = look.t;
        let handle = self.handles.get(id).cloned();
        let focused = handle.as_ref().is_some_and(|h| h.is_focused(window));
        let filled = |d: Div| match (on, enabled) {
            (true, true) => d.accented(&t),
            (true, false) => d.border_1().border_color(t.line).bg(t.blank),
            (false, _) => d.border_1().border_color(if t.high_contrast { t.edge } else { Hsla::from(t.secondary).opacity(0.6) }).bg(t.blank),
        };
        let inner: Hsla = match (on, enabled) {
            (_, false) => t.disabled.into(),
            (true, true) => t.selected_text.into(),
            (false, true) => t.secondary.into(),
        };
        let mark = if check {
            filled(div().size(px(TICK_BOX)).flex().items_center().justify_center().rounded(px(5.0)))
                .when(on, |d| d.font_family(GLYPH_FONT).text_size(px(SMALL_FONT)).text_color(inner).child(SharedString::from(TICK)))
        } else {
            let (wide, high) = SWITCH;
            let off = (high - KNOB) / 2.0 - 1.0;
            filled(div().relative().w(px(wide)).h(px(high)).rounded_full())
                .child(div().absolute().top(px(off)).map(|d| if on { d.right(px(off)) } else { d.left(px(off)) }).size(px(KNOB)).rounded_full().bg(inner))
        };
        let ring = div().flex_none().p(px(2.0)).border_2().map(|d| if check { d.rounded(px(9.0)) } else { d.rounded_full() }).border_color(if focused { t.text.into() } else { gpui::transparent_black() }).child(mark);
        let words = div().flex_auto().min_w_0().text_size(px(BODY_FONT)).line_height(px(BODY_LINE)).text_color(if enabled { t.text } else { t.disabled }).child(SharedString::from(label.to_string()));
        let mut line = div().id(ElementId::Name(SharedString::from(format!("ft-plugin-toggle-{id}")))).w_full().min_h(px(BUTTON_HEIGHT)).flex().flex_row().items_center().gap(px(GAP));
        if let Some(h) = &handle {
            line = line.track_focus(h);
        }
        if enabled {
            let (host, id) = (host.clone(), id.to_string());
            line = line.cursor_pointer().on_click(cx.listener(move |this, _, window, cx| {
                this.panel.focus(&id, window, cx);
                host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::Switched { id: id.clone(), on: !on })));
                cx.notify();
            }));
        }
        if check { line.child(ring).child(words) } else { line.child(words).child(ring) }.into_any_element()
    }

    /// The box of a select, with what is chosen; its options are the menu's.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn select(&self, id: &str, label: &str, options: &[RowButton], chosen: &str, placeholder: &str, enabled: bool, tree: &Rc<Tree>, host: &Rc<dyn InputHost>, look: &Look, window: &Window, cx: &mut Context<InputWindow>) -> AnyElement {
        let t = look.t;
        let handle = self.handles.get(id).cloned();
        let focused = handle.as_ref().is_some_and(|h| h.is_focused(window)) || self.menu_of() == Some(id);
        let now = options.iter().find(|o| o.id == chosen);
        let colour = match (enabled, now) {
            (false, _) => t.disabled,
            (true, Some(_)) => t.text,
            (true, None) => t.secondary,
        };
        let place = format!("{id}/box");
        let width = self.drawn.borrow().get(&place).map_or(px(160.0), |b| b.size.width);
        let menu = self.menu(id, Anchor::TopLeft, width, tree, host, look, window, cx);
        let mut shape = div()
            .id(ElementId::Name(SharedString::from(format!("ft-plugin-select-{id}"))))
            .relative()
            .child(recorder(self.drawn.clone(), place))
            .flex_auto()
            .min_w_0()
            .h(px(BUTTON_HEIGHT))
            .px(px(10.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(GAP))
            .rounded(px(glass::ROW_RADIUS))
            .raised(&t)
            .when(focused, |d| d.border_color(look.accent))
            .text_size(px(BODY_FONT))
            .text_color(colour)
            .whitespace_nowrap()
            .child(div().flex_auto().min_w_0().overflow_hidden().text_ellipsis().child(one_line(now.map_or(placeholder, |o| &o.label))))
            .child(div().flex_none().font_family(GLYPH_FONT).text_size(px(10.0)).text_color(if enabled { t.secondary } else { t.disabled }).child(SharedString::from(CHEVRON)))
            .children(menu.map(|m| div().absolute().left_0().top(px(BUTTON_HEIGHT + 2.0)).child(m)));
        if let Some(h) = &handle {
            shape = shape.track_focus(h);
        }
        if enabled {
            let (tree, id) = (tree.clone(), id.to_string());
            shape = shape.cursor_pointer().hover(|s| glass::lit(s, &t, look.raised_hover)).on_click(cx.listener(move |this, _, window, cx| {
                this.panel.focus(&id, window, cx);
                this.panel.open_menu(&id, &tree, window, cx);
                cx.notify();
            }));
        }
        let named = (!label.is_empty()).then(|| {
            div().flex_none().max_w(relative(0.4)).overflow_hidden().text_ellipsis().text_size(px(SMALL_FONT)).text_color(t.secondary).whitespace_nowrap().child(one_line(label))
        });
        div().w_full().flex().flex_row().items_center().gap(px(GAP)).children(named).child(shape).into_any_element()
    }

    /// Text of many lines the person edits.
    pub(super) fn text_area(&self, id: &str, lines: u8, look: &Look, window: &Window, cx: &mut Context<InputWindow>) -> AnyElement {
        let t = look.t;
        let Some(f) = self.fields.get(id) else { return div().into_any_element() };
        let focused = f.entity.read(cx).focus_handle(cx).is_focused(window);
        div()
            .relative()
            .w_full()
            .h(px(area_height(lines)))
            .py(px(5.0))
            .px(px(8.0))
            .rounded(px(glass::ROW_RADIUS))
            .raised(&t)
            .when(focused, |d| d.border_color(look.accent))
            .text_size(px(BODY_FONT))
            .line_height(px(BODY_LINE))
            .child(TextField::element(&f.entity, t.field(), cx))
            .children(TextField::bar(&f.entity, &t, cx))
            .into_any_element()
    }

    /// A page of formatted text.
    pub(super) fn document(&self, id: &str, host: &Rc<dyn InputHost>, look: &Look) -> AnyElement {
        let t = look.t;
        let Some(blocks) = self.documents.get(id).cloned() else { return div().into_any_element() };
        let words = |i: usize, spans: &[Span]| written(ElementId::Name(SharedString::from(format!("ft-plugin-document-{id}-{i}"))), id, spans, host, &t);
        let body = |d: Div| d.text_size(px(BODY_FONT)).line_height(px(BODY_LINE));
        let all = blocks.iter().enumerate().map(|(i, block)| {
            let shape = match block {
                Block::Heading { level, spans } => {
                    let (font, line) = heading(*level);
                    div().text_size(px(font)).line_height(px(line)).font_weight(FontWeight::SEMIBOLD).child(words(i, spans))
                }
                Block::Paragraph(spans) => body(div()).child(words(i, spans)),
                Block::Item { steps, number, spans } => {
                    let mark = number.map_or("•".to_string(), |n| format!("{n}."));
                    body(div())
                        .flex()
                        .flex_row()
                        .pl(px(f32::from(*steps) * STEP))
                        .child(div().flex_none().min_w(px(MARK)).text_color(t.secondary).child(SharedString::from(mark)))
                        .child(div().flex_1().min_w_0().child(words(i, spans)))
                }
                Block::Quote(spans) => body(div()).pl(px(QUOTE - 2.0)).border_l_2().border_color(Hsla::from(t.secondary).opacity(0.5)).text_color(t.secondary).child(words(i, spans)),
                Block::Code(code) => div().p(px(CODE_PAD - 1.0)).rounded(px(glass::ROW_RADIUS)).raised(&t).font_family(CODE_FAMILY).text_size(px(CODE_FONT)).line_height(px(CODE_LINE)).child(SharedString::from(code.clone())),
                Block::Rule => div().h(px(DIVIDER_HEIGHT)).bg(t.line),
            };
            div().w_full().pt(px(above(i.checked_sub(1).map(|b| &blocks[b]), block))).child(shape.w_full())
        });
        div().w_full().flex().flex_col().text_color(t.text).children(all.collect::<Vec<_>>()).into_any_element()
    }

    /// The bar under the panel: the first action as its button, and what opens the rest.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn actions(&self, id: &str, actions: &[ui::Action], tree: &Rc<Tree>, host: &Rc<dyn InputHost>, look: &Look, window: &Window, cx: &mut Context<InputWindow>) -> AnyElement {
        let t = look.t;
        let shape = |name: &str, key: String, label: &str, keys: &str| {
            div()
                .id(ElementId::Name(SharedString::from(format!("ft-plugin-{name}-{id}"))))
                .relative()
                .child(recorder(self.drawn.clone(), key))
                .min_w_0()
                .h(px(BUTTON_HEIGHT))
                .px(px(14.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(GAP))
                .rounded_full()
                .border_1()
                .border_color(t.line)
                .text_size(px(BODY_FONT))
                .whitespace_nowrap()
                .child(div().min_w_0().overflow_hidden().text_ellipsis().child(one_line(label)))
                .child(div().flex_none().text_size(px(SMALL_FONT)).child(SharedString::from(keys.to_string())))
        };
        let first = &actions[0];
        let main = shape("action", tile_of(id, &first.id), &first.label, FIRST_KEYS);
        let main = match (first.enabled, first.danger) {
            (false, _) => main.text_color(t.disabled),
            (true, true) => main.raised(&t).text_color(t.warning).hover(|s| glass::lit(s, &t, look.raised_hover)),
            (true, false) => main.accented(&t).text_color(t.selected_text),
        };
        let main = main.when(first.enabled, |d| {
            let (host, id, action) = (host.clone(), id.to_string(), first.id.clone());
            d.cursor_pointer().on_click(move |_, _, _| host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::Acted { id: id.clone(), action: action.clone() }))))
        });
        let more = (actions.len() > 1).then(|| {
            let (tree, id) = (tree.clone(), id.to_string());
            shape("actions", format!("{id}/menu"), "操作", "Ctrl+K").flex_none().raised(&t).text_color(t.text).cursor_pointer().hover(|s| glass::lit(s, &t, look.raised_hover)).on_click(cx.listener(move |this, _, window, cx| {
                this.panel.open_menu(&id, &tree, window, cx);
                cx.notify();
            }))
        });
        let menu = self.menu(id, Anchor::BottomRight, px(240.0), tree, host, look, window, cx);
        div()
            .relative()
            .w_full()
            .h(px(ACTIONS_HEIGHT))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .gap(px(GAP))
            .px(px(MARGIN))
            .child(glass::hairline(&t, MARGIN).top_0())
            .child(recorder(self.drawn.clone(), id.to_string()))
            .children(more)
            .child(main)
            .children(menu.map(|m| div().absolute().right(px(MARGIN)).top(px(2.0)).child(m)))
            .into_any_element()
    }
}

/// What the component of a later host has in its place.
pub(super) fn unknown(look: &Look) -> AnyElement {
    div().text_size(px(SMALL_FONT)).line_height(px(SMALL_LINE)).text_color(look.t.secondary).child(SharedString::from("这一部分要用更新版本的 FinalTools 才能显示")).into_any_element()
}

/// Spans as one text; a press on a link is told with its address.
fn written(name: ElementId, id: &str, spans: &[Span], host: &Rc<dyn InputHost>, t: &Theme) -> AnyElement {
    let (mut text, mut looks, mut code, mut links) = (String::new(), Vec::new(), Vec::new(), Vec::new());
    for span in spans {
        let range = text.len()..text.len() + span.text.len();
        text.push_str(&span.text);
        let link = span.link.is_some();
        let mark = Hsla::from(t.mark);
        looks.push((
            range.clone(),
            HighlightStyle {
                color: link.then_some(mark),
                font_weight: span.bold.then_some(FontWeight::BOLD),
                font_style: span.slanted.then_some(FontStyle::Italic),
                background_color: span.code.then_some(t.raised),
                underline: link.then_some(UnderlineStyle { color: Some(mark), thickness: px(1.0), wavy: false }),
                ..HighlightStyle::default()
            },
        ));
        if span.code {
            code.push((range.clone(), SharedString::from(CODE_FAMILY)));
        }
        links.extend(span.link.clone().map(|address| (range, address)));
    }
    let styled = StyledText::new(text).with_highlights(looks).with_font_family_overrides(code);
    if links.is_empty() {
        return styled.into_any_element();
    }
    let (ranges, addresses): (Vec<_>, Vec<_>) = links.into_iter().unzip();
    let (host, id) = (host.clone(), id.to_string());
    InteractiveText::new(name, styled)
        .on_click(ranges, move |i, _, _| host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::LinkClicked { id: id.clone(), link: addresses[i].clone() }))))
        .into_any_element()
}
