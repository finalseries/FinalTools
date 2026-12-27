//! What the commands' two pages are made of besides the settings' cards: the column a page's one thing is chosen from
//! ([`Roster`]), the things given to it, each a token ([`Token`]), the hotkeys with what each is bound to
//! ([`KeyRow`]), and a list laid over the window ([`Sheet::Pick`]).

use super::*;

/// The column, and how wide the window is at the least for it to lie beside the page: in a narrower one the column
/// and the page take turns ([`Roster::open`]).
const ROSTER: f32 = 300.0;
const ROSTER_BESIDE: f32 = 860.0;
const MEMBER: f32 = 45.0;
const MEMBER_ICON: f32 = 28.0;
/// How far above and below what is in sight rows are made too.
const BEYOND: f32 = 90.0;
const BAR_ROOM: f32 = 9.0;
const TOKEN: f32 = 26.0;
const KEY_ROW: f32 = 46.0;
const PICK: f32 = 440.0;
const PICK_ROW: f32 = 38.0;
/// The most rows of a list laid over the window that show at once.
const PICKS: usize = 7;

/// A column beside the page: things of many kinds, of which the page shows the one chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roster {
    /// A row gone to is [`Event::Select`], with its place among all rows; one pressed is that and then
    /// [`Event::Enter`], as Enter on it is. Delete on it is [`Event::Press`], and a right click (or the menu key)
    /// [`Event::Menu`].
    pub id: Id,
    /// The [`Item::Field`] it is searched with; the up and down arrows in it walk the rows.
    pub field: Option<Item>,
    /// Beside the field, its label a glyph: a press is [`Event::Menu`].
    pub add: Option<Button>,
    /// Which kinds are listed: [`Event::Choose`].
    pub kinds: Option<(Id, Vec<String>, usize)>,
    pub lines: Vec<RosterLine>,
    pub selected: Option<usize>,
    /// What stands in the place of the rows when there are none.
    pub empty: String,
    /// Over the foot: what was done, or why it was not.
    pub said: Vec<Item>,
    /// At the column's foot: a glyph, and what it leads to.
    pub foot: Option<(char, Button)>,
    /// In a window too narrow for both, the page shows and not the column; `back` leads back to it, and Esc does.
    pub open: bool,
    pub back: Button,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RosterLine {
    /// The name of the rows under it, and what can be done to all of them.
    Group(String, Option<Button>),
    Row(Member),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Member {
    pub icon: Option<RowIcon>,
    pub name: String,
    pub note: String,
    /// The note is a warning.
    pub warns: bool,
    /// It is there but not in use.
    pub dim: bool,
    pub pinned: bool,
    /// The keys of its first hotkey, and how many more hotkeys it has.
    pub keys: Vec<String>,
    pub more: usize,
}

/// One of the things given to a setting: a press on it is [`Event::Select`], one on its cross [`Event::Press`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    Keys(Vec<String>),
    Word(String),
}

/// A token being made or changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entering {
    /// Keys are waited for: what to do.
    Keys(String),
    /// The [`Item::Field`] it is typed in.
    Word(Box<Item>),
}

/// A hotkey and what it is bound to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyRow {
    pub icon: Option<RowIcon>,
    pub name: String,
    /// Under the name.
    pub note: String,
    pub warns: bool,
    pub keys: Vec<String>,
    /// Its keys are waited for: what to do.
    pub recording: Option<String>,
}

/// A row of [`Sheet::Pick`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PickRow {
    pub icon: Option<RowIcon>,
    pub name: String,
    pub note: String,
    pub warns: bool,
    /// It has a button to change it ([`Event::Select`], as a press on the row), and one to take it away ([`Event::Press`]).
    pub edits: bool,
    pub removes: bool,
}

fn cut(text: &str) -> Div {
    div().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(shared(text))
}

/// The keys of a hotkey, each on a key of its own.
fn keycaps(keys: &[String], colour: Hsla, edge: Hsla) -> Div {
    div().flex_none().flex().flex_row().gap(px(3.0)).children(keys.iter().map(|k| {
        div()
            .h(px(19.0))
            .min_w(px(19.0))
            .px(px(5.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(5.0))
            .border_1()
            .border_color(edge)
            .text_size(px(11.0))
            .line_height(px(15.0))
            .text_color(colour)
            .whitespace_nowrap()
            .child(shared(k))
    }))
}

/// Where a menu asked for at `at` comes up, in physical pixels of the window.
fn menu_at(at: Point<Pixels>, scale: f32) -> (i32, i32) {
    ((f32::from(at.x) * scale).round() as i32, (f32::from(at.y) * scale).round() as i32)
}

/// Where key `key` leads from row `from` of `count`.
fn walked(key: &str, from: Option<usize>, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    Some(match (key, from) {
        ("home", _) | ("down" | "up", None) => 0,
        ("down", Some(r)) => (r + 1).min(last),
        ("up", Some(r)) => r.saturating_sub(1),
        ("end", _) => last,
        _ => return None,
    })
}

/// How far the rows are scrolled for the one at `top` to be in sight, from `down`, in a column `seen` high.
fn followed(down: f32, seen: f32, top: f32) -> f32 {
    // With it comes the name of its group, when that is right above.
    let above = (top - NAV_NAME).max(0.0);
    if above < down {
        above
    } else {
        down.max(top + MEMBER - seen)
    }
}

impl Roster {
    fn rows(&self) -> impl Iterator<Item = &Member> {
        self.lines.iter().filter_map(|l| match l {
            RosterLine::Row(m) => Some(m),
            RosterLine::Group(..) => None,
        })
    }

    /// The buttons that the host can give the keyboard to.
    pub(super) fn all_buttons(&self) -> impl Iterator<Item = &Button> {
        self.lines.iter().filter_map(|l| if let RosterLine::Group(_, b) = l { b.as_ref() } else { None }).chain(self.foot.iter().map(|(_, b)| b)).chain(&self.add)
    }

    /// The window is too narrow for the column and the page: they take turns.
    pub(super) fn alone(wide: f32) -> bool {
        wide < ROSTER_BESIDE
    }
}

impl Centre {
    /// A button of the column's own shape, with its place for the keyboard; one that is not enabled does nothing.
    fn way(&mut self, b: &Button, look: &Look, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = b.id;
        let name = ("ft-button", id as usize);
        let d = if b.enabled {
            let host = self.host.clone();
            let focus = self.buttons.entry(id).or_insert_with(|| button_focus(cx)).clone();
            pressable(name, look, move |_| host.event(Event::Click(id))).track_focus(&focus)
        } else {
            div().id(name)
        };
        d.debug_selector(move || format!("ft-item-{id}"))
    }

    /// What the keyboard does on the rows of a column. `back` brings the row chosen in sight again: the wheel may have taken
    /// it out, and nothing changes for the column to follow when the keyboard stays on it.
    fn walk(host: &Rc<dyn CentreHost>, id: Id, key: &str, selected: Option<usize>, count: usize, back: &dyn Fn()) -> bool {
        let Some(to) = walked(key, selected, count) else { return false };
        if selected == Some(to) {
            back();
        } else {
            host.event(Event::Select(id, to));
        }
        true
    }

    /// The column. Only the rows in sight are made, so that no icon is asked for that is not drawn.
    pub(super) fn roster(&mut self, roster: &Roster, look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let id = roster.id;
        let scale = window.scale_factor();
        let alone = Roster::alone(f32::from(window.viewport_size().width));
        let count = roster.rows().count();
        let selected = roster.selected.filter(|s| *s < count);

        let (mut tops, mut total, mut place, mut r) = (Vec::with_capacity(roster.lines.len()), 0.0, 0.0, 0);
        for line in &roster.lines {
            tops.push(total);
            total += match line {
                RosterLine::Group(..) => NAV_NAME,
                RosterLine::Row(_) => {
                    if selected == Some(r) {
                        place = total;
                    }
                    r += 1;
                    MEMBER
                }
            };
        }
        let known = f32::from(self.roster_scroll.bounds().size.height);
        let seen = if known > 0.0 { known } else { f32::from(window.viewport_size().height) };
        let mut down = -f32::from(self.roster_scroll.offset().y);
        if self.roster_shown != selected {
            self.roster_shown = selected;
            if selected.is_some() {
                // Before the first layout the column's own height is not known: well inside the window is in sight.
                down = if known > 0.0 { followed(down, seen, place) } else { (place - seen * 0.25).max(0.0) };
            }
        }
        if known > 0.0 {
            down = down.min((total - seen).max(0.0));
        }
        self.roster_scroll.set_offset(point(px(0.0), px(-down.max(0.0))));

        let mut rows: Vec<AnyElement> = Vec::new();
        let mut r = 0;
        for (line, top) in roster.lines.iter().zip(tops) {
            let at = r;
            r += usize::from(matches!(line, RosterLine::Row(_)));
            if top + MEMBER < down - BEYOND || top > down + seen + BEYOND {
                continue;
            }
            let made = match line {
                RosterLine::Group(name, button) => {
                    let button = button.as_ref().map(|b| {
                        self.way(b, look, cx)
                            .flex_none()
                            .px(px(4.0))
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(gpui::transparent_black())
                            .text_color(if b.enabled { t.text } else { t.disabled })
                            .when(b.enabled, |d| d.underline())
                            .child(shared(&b.label))
                    });
                    div()
                        .w_full()
                        .h(px(NAV_NAME))
                        .flex()
                        .flex_row()
                        .items_end()
                        .pb(px(4.0))
                        .px(px(8.0))
                        .text_size(px(SMALL))
                        .line_height(px(16.0))
                        .text_color(t.secondary)
                        .child(cut(name).flex_1())
                        .children(button)
                        .into_any_element()
                }
                RosterLine::Row(m) => self.member(id, at, m, selected == Some(at), look, scale),
            };
            rows.push(div().absolute().left_0().right_0().top(px(top)).child(made).into_any_element());
        }

        let (for_keys, for_view, for_back) = (self.host.clone(), self.roster_scroll.clone(), self.roster_scroll.clone());
        let back: Rc<dyn Fn()> = Rc::new(move || {
            let seen = f32::from(for_back.bounds().size.height);
            let down = followed(-f32::from(for_back.offset().y), seen, place);
            for_back.set_offset(point(px(0.0), px(-down.min(total - seen).max(0.0))));
        });
        let for_box = back.clone();
        let list = div()
            .id("ft-roster-list")
            .debug_selector(move || format!("ft-item-{id}"))
            .track_focus(&self.roster_focus)
            .size_full()
            .pr(px(BAR_ROOM))
            .overflow_y_scroll()
            .track_scroll(&self.roster_scroll)
            .rounded(px(glass::ROW_RADIUS))
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(|s| s.border_color(look.accent))
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let m = event.keystroke.modifiers;
                let key = event.keystroke.key.as_str();
                let menu = |r: usize| {
                    back();
                    let view = for_view.bounds();
                    let at = point(view.left() + px(40.0), view.top() + px(place + MEMBER) + for_view.offset().y);
                    for_keys.event(Event::Menu { id, row: r, at: menu_at(at, scale) });
                };
                match (key, selected) {
                    ("f10", Some(r)) if m.shift => menu(r),
                    _ if m.modified() => return,
                    ("menu", Some(r)) => menu(r),
                    ("enter", Some(_)) => for_keys.event(Event::Enter(id)),
                    ("delete", Some(r)) => {
                        back();
                        for_keys.event(Event::Press(id, r));
                    }
                    _ if Self::walk(&for_keys, id, key, selected, count, &*back) => {}
                    _ => return,
                }
                window.refresh();
                cx.stop_propagation();
            })
            .child(div().relative().w_full().h(px(total)).children(rows))
            .children((count == 0).then(|| div().w_full().px(px(9.0)).py(px(28.0)).text_center().text_color(t.secondary).child(shared(&roster.empty))));

        let field = match &roster.field {
            Some(Item::Field { id, .. }) => self.field_box(*id, true, false, look, window, cx),
            _ => None,
        };
        let for_field = self.host.clone();
        let field = field.map(|f| {
            div().flex_1().min_w_0().child(f).on_key_down(move |event: &KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                if matches!(key, "up" | "down") && !event.keystroke.modifiers.modified() && Self::walk(&for_field, id, key, selected, count, &*for_box) {
                    window.refresh();
                    cx.stop_propagation();
                }
            })
        });
        let add = roster.add.as_ref().map(|b| {
            let (host, id) = (self.host.clone(), b.id);
            self.menu_button(("ft-button", id as usize), &b.label, b.enabled, look, move |at| host.event(Event::Menu { id, row: 0, at }))
                .debug_selector(move || format!("ft-item-{id}"))
                .size(px(CONTROL))
                .rounded(px(FIELD_RADIUS))
                .raised(&t)
        });
        let kinds = roster.kinds.as_ref().map(|(id, names, chosen)| {
            let id = *id;
            let made = names.iter().enumerate().map(|(i, name)| {
                let host = self.host.clone();
                pressable(("ft-strip", i), look, move |_| host.event(Event::Choose(id, i)))
                    .debug_selector(move || format!("ft-strip-{id}-{i}"))
                    .flex_1()
                    .h(px(24.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(7.0))
                    .whitespace_nowrap()
                    .text_size(px(NOTE))
                    .line_height(px(NOTE_LINE))
                    .map(|d| if i == *chosen { d.raised(&t).text_color(t.text) } else { d.border_1().border_color(gpui::transparent_black()).text_color(t.secondary).hover(|s| glass::lit(s, &t, look.hover)) })
                    .child(shared(name))
            });
            div().flex_none().w_full().pt(px(8.0)).flex().flex_row().gap(px(2.0)).children(made)
        });
        let said: Vec<AnyElement> = roster.said.iter().filter_map(|i| Self::text(i, look)).collect();
        let foot = roster.foot.as_ref().map(|(glyph, b)| {
            let way = self.way(b, look, cx);
            let way = if b.enabled { Self::place(way, false, look) } else { way.flex().items_center().text_color(t.disabled) };
            div().relative().flex_none().h(px(FOOT)).flex().items_center().child(glass::hairline(&t, 0.0).top_0()).child(
                way.w_full()
                    .h(px(NAV_ROW))
                    .gap(px(9.0))
                    .px(px(9.0))
                    .child(div().flex_none().font_family(GLYPH_FONT).text_size(px(14.0)).line_height(px(20.0)).child(SharedString::from(glyph.to_string())))
                    .child(cut(&b.label).flex_1())
                    .child(Self::glyph("\u{E76C}", 10.0).text_color(t.secondary)),
            )
        });
        let for_drop = self.host.clone();
        let hover = look.hover;
        div()
            .id("ft-roster")
            .relative()
            .h_full()
            .map(|d| if alone { d.flex_1().min_w_0() } else { d.flex_none().w(px(ROSTER)) })
            .flex()
            .flex_col()
            .px(px(12.0))
            .pt(px(12.0))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(hover))
            .on_drop(move |paths: &ExternalPaths, _, _| for_drop.event(dropped_paths(paths)))
            .child(div().flex_none().flex().flex_row().items_center().gap(px(6.0)).children(field).children(add))
            .children(kinds)
            // The bar stands in the column's margin, beside the rows.
            .child(div().relative().flex_1().min_h_0().mt(px(4.0)).mr(px(-BAR_ROOM)).child(list).child(listing::bar_of_scroll(self.roster_scroll.clone(), &t)))
            .children((!said.is_empty()).then(|| div().flex_none().px(px(9.0)).py(px(8.0)).children(said)))
            .children(foot)
            .when(!alone, |d| d.child(div().absolute().top_0().bottom_0().right_0().w(px(1.0)).bg(t.line)))
            .into_any_element()
    }

    /// One row of a column.
    fn member(&self, id: Id, r: usize, m: &Member, chosen: bool, look: &Look, scale: f32) -> AnyElement {
        let t = look.t;
        let (first, second): (Hsla, Hsla) = if chosen {
            (look.on_accent, look.on_accent)
        } else {
            (if m.dim { t.disabled.into() } else { t.text.into() }, if m.warns { t.warning.into() } else { t.secondary.into() })
        };
        let edge = if chosen { look.on_accent } else { t.edge };
        let (host, for_menu) = (self.host.clone(), self.host.clone());
        let icon = m.icon.as_ref().map(|icon| div().flex_none().when(m.dim, |d| d.opacity(0.5)).child(Self::row_icon(icon, MEMBER_ICON, first, &t, &self.host, &self.icons, scale)));
        div()
            .id(("ft-member", r))
            .debug_selector(move || format!("ft-member-{id}-{r}"))
            .cursor_pointer()
            .on_click(move |_, _, _| {
                host.event(Event::Select(id, r));
                host.event(Event::Enter(id));
            })
            .on_aux_click(move |event, _, _| {
                if event.is_right_click() {
                    for_menu.event(Event::Menu { id, row: r, at: menu_at(event.position(), scale) });
                }
            })
            .w_full()
            .h(px(MEMBER - 1.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(9.0))
            .px(px(8.0))
            .rounded(px(glass::ROW_RADIUS))
            .border_1()
            .border_color(gpui::transparent_black())
            .when(chosen, |d| d.accented(&t))
            .when(!chosen, |d| d.hover(|s| glass::lit(s, &t, look.hover)))
            .children(icon)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(cut(&m.name).line_height(px(17.0)).text_color(first))
                    .children((!m.note.is_empty()).then(|| cut(&m.note).text_size(px(SMALL)).line_height(px(16.0)).text_color(second))),
            )
            // Pinned.
            .children(m.pinned.then(|| Self::glyph("\u{E718}", 11.0).text_color(second)))
            .children((!m.keys.is_empty()).then(|| keycaps(&m.keys, second, edge)))
            .children((m.more > 0).then(|| div().flex_none().text_size(px(11.0)).text_color(second).child(shared(&format!("+{}", m.more)))))
            .into_any_element()
    }

    /// A button whose label is a glyph and which brings up a menu, under itself or at the pointer.
    fn menu_button(&self, name: (&'static str, usize), glyph: &str, enabled: bool, look: &Look, ask: impl Fn((i32, i32)) + 'static) -> Stateful<Div> {
        let (t, accent) = (look.t, look.accent);
        div()
            .id(name)
            .when(enabled, |d| {
                d.tab_index(0)
                    .cursor_pointer()
                    .focus_visible(move |s| s.border_color(accent))
                    .on_click(move |event, window, _| ask(menu_at(event.position(), window.scale_factor())))
                    .hover(|s| glass::lit(s, &t, look.hover))
            })
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .text_color(if enabled { t.text } else { t.disabled })
            .child(div().font_family(GLYPH_FONT).text_size(px(12.0)).line_height(px(16.0)).child(shared(glyph)))
    }

    /// Back from the page to the column, where the two take turns.
    pub(super) fn way_back(&mut self, back: &Button, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        div()
            .flex()
            .child(
                self.way(back, look, cx)
                    .ml(px(-8.0))
                    .h(px(CONTROL))
                    .px(px(8.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .rounded(px(FIELD_RADIUS))
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .text_color(t.text)
                    .hover(|s| glass::lit(s, &t, look.hover))
                    .child(Self::glyph("\u{E76B}", 10.0))
                    .child(shared(&back.label)),
            )
            .into_any_element()
    }

    /// Where the column and the page take turns, the keyboard goes with the one that shows; whether the page does.
    pub(super) fn turn(&mut self, roster: Option<&Roster>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let alone = Roster::alone(f32::from(window.viewport_size().width));
        let open = roster.filter(|r| alone && r.open);
        if let (Some(r), false) = (open, self.roster_open) {
            let focus = self.buttons.entry(r.back.id).or_insert_with(|| button_focus(cx)).clone();
            window.focus(&focus, cx);
        } else if self.roster_open && open.is_none() && roster.is_some_and(|r| !r.open) {
            window.focus(&self.roster_focus, cx);
        }
        self.roster_open = open.is_some();
        self.roster_open
    }

    /// The tokens of a setting, and the one being made or changed in its place among them.
    pub(super) fn tokens(&self, id: Id, tokens: &[Token], entering: Option<&(usize, Entering)>, look: &Look, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = look.t;
        let mut made: Vec<AnyElement> = tokens
            .iter()
            .enumerate()
            .map(|(i, token)| {
                let (for_value, for_cross) = (self.host.clone(), self.host.clone());
                let name = (id as usize) << 8 | i;
                let part = |d: Stateful<Div>| d.h(px(TOKEN - 2.0)).flex().items_center().rounded(px(7.0)).border_1().border_color(gpui::transparent_black()).hover(|s| glass::lit(s, &t, look.hover));
                let value = part(pressable(("ft-token", name), look, move |_| for_value.event(Event::Select(id, i)))).debug_selector(move || format!("ft-token-{id}-{i}")).px(px(6.0)).child(match token {
                    Token::Keys(keys) => keycaps(keys, t.text.into(), t.edge).into_any_element(),
                    Token::Word(word) => cut(word).max_w(px(180.0)).into_any_element(),
                });
                let cross = part(pressable(("ft-token-cross", name), look, move |_| for_cross.event(Event::Press(id, i))))
                    .debug_selector(move || format!("ft-token-cross-{id}-{i}"))
                    .w(px(20.0))
                    .justify_center()
                    .child(Self::glyph("\u{E8BB}", 8.0).text_color(t.secondary));
                div().flex_none().h(px(TOKEN)).flex().flex_row().items_center().rounded(px(8.0)).border_1().border_color(t.edge).child(value).child(cross).into_any_element()
            })
            .collect();
        if let Some((at, entering)) = entering {
            let new = match entering {
                Entering::Keys(says) => Some(prompt(says, look).into_any_element()),
                Entering::Word(field) => match &**field {
                    Item::Field { id, .. } => self.field_box(*id, false, true, look, window, cx).map(|d| d.w(px(170.0)).into_any_element()),
                    _ => None,
                },
            };
            if let Some(new) = new {
                match made.get_mut(*at) {
                    Some(old) => *old = new,
                    None => made.push(new),
                }
            }
        }
        made
    }

    /// The hotkeys, each a line of one card: what it is bound to, its keys, and a button for the rest.
    pub(super) fn key_rows(&self, id: Id, rows: &[KeyRow], empty: &str, look: &Look, scale: f32) -> AnyElement {
        let t = look.t;
        let card = div().debug_selector(move || format!("ft-item-{id}")).w_full().rounded(px(glass::CARD_RADIUS)).raised(&t).flex().flex_col().py(px(4.0));
        if rows.is_empty() {
            return card.items_center().py(px(28.0)).text_color(t.secondary).child(shared(empty)).into_any_element();
        }
        let made = rows.iter().enumerate().map(|(r, row)| {
            let (for_name, for_keys, for_menu, for_right) = (self.host.clone(), self.host.clone(), self.host.clone(), self.host.clone());
            let icon = row.icon.as_ref().map(|icon| Self::row_icon(icon, ICON_TWO, t.text.into(), &t, &self.host, &self.icons, scale));
            let note = (!row.note.is_empty()).then(|| div().text_size(px(NOTE)).line_height(px(NOTE_LINE)).text_color(if row.warns { t.warning } else { t.secondary }).child(shared(&row.note)));
            let head = pressable(("ft-key-name", r), look, move |_| for_name.event(Event::Select(id, r)))
                .debug_selector(move || format!("ft-key-name-{id}-{r}"))
                .flex_1()
                .min_w_0()
                .min_h(px(KEY_ROW - 10.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(11.0))
                .px(px(6.0))
                .rounded(px(glass::ROW_RADIUS))
                .border_1()
                .border_color(gpui::transparent_black())
                .hover(|s| glass::lit(s, &t, look.hover))
                .children(icon)
                .child(div().flex_1().min_w_0().child(cut(&row.name)).children(note));
            let keys = match &row.recording {
                Some(says) => prompt(says, look).into_any_element(),
                None => pressable(("ft-key-keys", r), look, move |_| for_keys.event(Event::Press(id, r)))
                    .debug_selector(move || format!("ft-key-keys-{id}-{r}"))
                    .flex_none()
                    .h(px(TOKEN))
                    .px(px(5.0))
                    .flex()
                    .items_center()
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(t.edge)
                    .hover(|s| glass::lit(s, &t, look.hover))
                    .child(keycaps(&row.keys, t.text.into(), t.edge))
                    .into_any_element(),
            };
            let more = self
                .menu_button(("ft-key-more", r), "\u{E712}", true, look, move |at| for_menu.event(Event::Menu { id, row: r, at }))
                .debug_selector(move || format!("ft-key-more-{id}-{r}"))
                .size(px(TOKEN))
                .rounded(px(8.0))
                .border_1()
                .border_color(gpui::transparent_black());
            div()
                .id(("ft-key-row", r))
                .relative()
                .w_full()
                .min_h(px(KEY_ROW))
                .pl(px(CARD_PAD - 7.0))
                .pr(px(CARD_PAD - 4.0))
                .py(px(4.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .on_aux_click(move |event, _, _| {
                    if event.is_right_click() {
                        for_right.event(Event::Menu { id, row: r, at: menu_at(event.position(), scale) });
                    }
                })
                .when(r > 0, |d| d.child(glass::hairline(&t, CARD_PAD).top_0()))
                .child(head)
                .child(keys)
                .child(more)
        });
        card.children(made).into_any_element()
    }

    /// The list laid over the window: what is typed, the rows it finds, the buttons.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn pick(&mut self, id: Id, title: &str, field: Option<&Item>, rows: &Rc<Vec<PickRow>>, selected: Option<usize>, empty: &str, said: &str, buttons: &[Button], look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let scale = window.scale_factor();
        let count = rows.len();
        let buttons = self.buttons_as(buttons, Kind::Sheet, look, window, cx);
        let field = match field {
            Some(Item::Field { id, .. }) => self.field_box(*id, true, true, look, window, cx),
            _ => None,
        };
        let (handle, shown) = self.lists.entry(id).or_insert_with(|| (UniformListScrollHandle::new(), None));
        if *shown != selected {
            *shown = selected;
            if let Some(row) = selected {
                handle.scroll_to_item(row, ScrollStrategy::Nearest);
            }
        }
        let handle = handle.clone();
        let for_mark = handle.clone();
        let scrolled = handle.0.borrow().base_handle.clone();
        let (host, icons, for_rows, look) = (self.host.clone(), self.icons.clone(), rows.clone(), *look);
        let list = uniform_list(("ft-pick-rows", id as usize), count, move |range, _, _| {
            range
                .filter_map(|r| {
                    let row = for_rows.get(r)?;
                    let chosen = selected == Some(r);
                    let (first, second): (Hsla, Hsla) = if chosen { (look.on_accent, look.on_accent) } else { (t.text.into(), if row.warns { t.warning.into() } else { t.secondary.into() }) };
                    let (for_row, for_edit, for_remove) = (host.clone(), host.clone(), host.clone());
                    let icon = row.icon.as_ref().map(|icon| Self::row_icon(icon, ICON_TWO, first, &t, &host, &icons, scale));
                    let small = |d: Stateful<Div>, glyph: &'static str| {
                        d.flex_none().size(px(TOKEN)).flex().items_center().justify_center().rounded(px(8.0)).border_1().border_color(gpui::transparent_black()).hover(|s| glass::lit(s, &t, look.hover)).child(Self::glyph(glyph, 13.0).text_color(second))
                    };
                    // Edit, Delete.
                    let edit = row.edits.then(|| small(pressable(("ft-pick-edit", r), &look, move |_| for_edit.event(Event::Select(id, r))), "\u{E70F}").occlude());
                    let remove = row
                        .removes
                        .then(|| small(pressable(("ft-pick-remove", r), &look, move |_| for_remove.event(Event::Press(id, r))).debug_selector(move || format!("ft-pick-remove-{id}-{r}")), "\u{E74D}").occlude());
                    Some(
                        div()
                            .id(("ft-pick-row", r))
                            .debug_selector(move || format!("ft-pick-{id}-{r}"))
                            .w_full()
                            .h(px(PICK_ROW))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .px(px(8.0))
                            .rounded(px(glass::ROW_RADIUS))
                            .cursor_pointer()
                            .on_click(move |_, _, _| for_row.event(Event::Select(id, r)))
                            .when(chosen, |d| d.accented(&t))
                            .when(!chosen, |d| d.hover(|s| glass::lit(s, &t, look.hover)))
                            .children(icon)
                            .child(cut(&row.name).text_color(first).when(row.removes, |d| d.font_weight(FontWeight::SEMIBOLD)))
                            .child(cut(&row.note).flex_1().text_size(px(SMALL)).text_color(second))
                            .children(edit)
                            .children(remove),
                    )
                })
                .collect()
        })
        .track_scroll(&handle)
        .size_full();
        let high = PICK_ROW * count.clamp(2, PICKS) as f32;
        let for_keys = self.host.clone();
        div()
            .occlude()
            .debug_selector(|| "ft-pick".into())
            .w(px(PICK))
            .max_w_full()
            .max_h_full()
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .rounded(px(13.0))
            .bg(t.background)
            .border_1()
            .border_color(t.edge)
            .when(!t.high_contrast, |d| d.shadow(vec![BoxShadow::new(px(0.0), px(16.0), gpui::black().opacity(0.3)).blur_radius(px(40.0))]))
            .child(div().flex_none().text_size(px(16.0)).line_height(px(22.0)).font_weight(FontWeight::SEMIBOLD).child(shared(title)))
            .children(field.map(|f| {
                div().flex_none().w_full().child(f).on_key_down(move |event: &KeyDownEvent, _, cx| {
                    let key = event.keystroke.key.as_str();
                    if !matches!(key, "up" | "down") || event.keystroke.modifiers.modified() {
                        return;
                    }
                    if let Some(to) = walked(key, selected, count) {
                        // In sight also when it was marked already and the wheel took it out.
                        for_mark.scroll_to_item(to, ScrollStrategy::Nearest);
                        for_keys.event(Event::Choose(id, to));
                        cx.stop_propagation();
                    }
                })
            }))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(high))
                    .min_h(px(PICK_ROW))
                    .flex_shrink(1.0)
                    .map(|d| {
                        if count == 0 {
                            d.flex().items_center().justify_center().text_color(t.secondary).child(shared(empty))
                        } else {
                            d.child(list).child(listing::bar_of_scroll(scrolled, &t))
                        }
                    }),
            )
            .children((!said.is_empty()).then(|| div().flex_none().w_full().text_size(px(NOTE)).line_height(px(NOTE_LINE)).text_color(t.warning).child(shared(said))))
            .child(div().flex_none().flex().flex_row().flex_wrap().justify_end().gap(px(8.0)).children(buttons))
            .into_any_element()
    }
}

/// Keys are waited for here.
fn prompt(says: &str, look: &Look) -> Div {
    div().flex_none().h(px(TOKEN)).px(px(10.0)).flex().items_center().rounded(px(8.0)).border_1().border_color(look.accent).text_size(px(NOTE)).text_color(look.t.secondary).whitespace_nowrap().child(shared(says))
}

/// Files let go over the page or its column.
pub(super) fn dropped_paths(paths: &ExternalPaths) -> Event {
    Event::Dropped(paths.paths().iter().map(|p| p.to_string_lossy().into_owned()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arrows_walk_the_rows_and_stop_at_their_ends() {
        assert_eq!(walked("down", None, 3), Some(0));
        assert_eq!((walked("down", Some(1), 3), walked("down", Some(2), 3)), (Some(2), Some(2)));
        assert_eq!((walked("up", Some(1), 3), walked("up", Some(0), 3)), (Some(0), Some(0)));
        assert_eq!((walked("home", Some(2), 3), walked("end", Some(0), 3)), (Some(0), Some(2)));
        assert_eq!((walked("a", Some(0), 3), walked("down", None, 0)), (None, None));
    }

    /// The least scrolling that shows the row, with its group's name when it is the first of it.
    #[test]
    fn a_row_gone_to_comes_into_sight() {
        assert_eq!(followed(0.0, 200.0, 100.0), 0.0, "in sight");
        assert_eq!(followed(0.0, 200.0, 300.0), 300.0 + MEMBER - 200.0, "below");
        assert_eq!(followed(500.0, 200.0, 300.0), 300.0 - NAV_NAME, "above");
        assert_eq!(followed(40.0, 200.0, NAV_NAME), 0.0, "the first of the column");
    }
}
