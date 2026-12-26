//! What the plug-ins' pages are made of besides the settings' cards: the store's rows, a plug-in's own page (its head,
//! its screenshots, what it does and the facts about it), the column of the installed ones, and what lies over the
//! whole window: a question, or a screenshot made large.

use gpui::{img, ImageSource, ObjectFit};

use super::*;

/// A row of the store, and the least a list's row shows of its place.
const WARE: f32 = 56.0;
const WARE_ICON: f32 = 36.0;
/// How round a tile's corners are, in parts of its side.
const TILE_ROUND: f32 = 0.236;
/// The least width of the button at a row's end; a sign stands in the middle of it, under and over the others.
const ACT: f32 = 56.0;
/// Where a row's texts begin, and the hairline over the row.
const WARE_TEXT: f32 = 12.0 + WARE_ICON + 12.0;
const HEAD_ICON: f32 = 48.0;
const PAGE_ICON: f32 = 72.0;
/// A screenshot in its row.
const SHOT: (f32, f32) = (296.0, 185.0);
/// The facts beside what a plug-in does, and how wide the window is at the least for the two to lie side by side.
const FACTS: f32 = 292.0;
const FACT_NAME: f32 = 62.0;
pub(super) const BESIDE: f32 = 800.0;
/// The column of the installed plug-ins, and in a window too narrow for it.
const ASIDE: f32 = 256.0;
const ASIDE_NARROW: f32 = 196.0;
const MATE: f32 = 44.0;
const MATE_ICON: f32 = 28.0;
const ASK: f32 = 400.0;

/// What lies over the window, as the host hears of it: [`Event::Escape`] and [`Event::Choose`] carry it. No page's
/// control has this number.
pub const SHEET: Id = Id::MAX - 1;

/// The line above the store's rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Strip {
    /// A choice of what is listed: [`Event::Choose`].
    pub id: Id,
    pub options: Vec<String>,
    pub selected: usize,
    pub text: String,
    /// What is done with all that is listed, before the button of the list itself.
    pub lead: Option<Button>,
    /// Its label is a glyph of the system's icon font.
    pub button: Option<Button>,
}

/// One row of an [`Item::Shelf`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ware {
    /// What tells it from the others: the keyboard stays with it while rows come and go around it.
    pub key: String,
    pub picture: Option<Picture>,
    /// In the picture's place, an icon.
    pub icon: Option<RowIcon>,
    pub name: String,
    pub line: String,
    pub tone: Tone,
    pub end: Option<Act>,
}

/// The button at the end of a row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Act {
    pub label: String,
    pub strong: bool,
    pub enabled: bool,
    /// Drawn in the label's place, which then comes up under the pointer.
    pub sign: Option<Sign>,
}

/// The head of what a page is about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hero {
    pub picture: Option<Picture>,
    /// In the picture's place, the icon a list's row has.
    pub icon: Option<RowIcon>,
    pub name: String,
    pub line: String,
    /// Smaller, under that.
    pub note: String,
    /// Each in a small frame, after the note.
    pub tags: Vec<String>,
    pub buttons: Vec<Button>,
    /// A page of its own; else the head of a pane.
    pub large: bool,
}

/// A screenshot: what it shows, and itself once it is there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shot {
    pub title: String,
    pub picture: Option<Picture>,
}

/// Lines under a title, each with a dot before it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Block {
    pub title: String,
    pub note: String,
    pub lines: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fact {
    pub name: String,
    pub text: String,
    /// Words to type, each on a key of its own.
    pub keys: Vec<String>,
    /// The text is a link: a press is [`Event::Click`].
    pub link: Option<Id>,
}

/// A column between the pages and the page shown: things of one kind, of which the page shows the one chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Aside {
    /// A row pressed, or gone to with the arrows, is [`Event::Select`] with its place among all rows.
    pub id: Id,
    /// The [`Item::Field`] it is searched with.
    pub field: Option<Item>,
    /// Beside the field; its label is a glyph.
    pub button: Option<Button>,
    /// Beside the first group's name.
    pub lead: Option<Button>,
    /// The rows, in groups by name.
    pub groups: Vec<(String, Vec<Mate>)>,
    pub selected: Option<usize>,
    /// Under the rows, or in their place.
    pub under: Vec<Item>,
    /// At the column's foot: a glyph, and what it leads to.
    pub foot: Option<(char, Button)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mate {
    pub picture: Option<Picture>,
    pub name: String,
    pub note: String,
}

/// What lies over the window: nothing under it can be pressed or gone to until it is answered. Esc, and a press beside
/// it, are [`Event::Escape`] of [`SHEET`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sheet {
    Ask { picture: Option<Picture>, icon: Option<RowIcon>, title: String, note: String, texts: Vec<Item>, buttons: Vec<Button> },
    /// A list to choose from or to look through. A press on a row is [`Event::Select`]; the arrows in `field` move the row
    /// marked ([`Event::Choose`]), and Enter in it is the field's own [`Event::Enter`]. `said` is why something was not done.
    Pick { id: Id, title: String, field: Option<Item>, rows: Rc<Vec<PickRow>>, selected: Option<usize>, empty: String, said: String, buttons: Vec<Button> },
    /// One of a row of screenshots, made large: `of` there are, and going to another is [`Event::Choose`] of [`SHEET`].
    Look { shot: Shot, at: usize, of: usize },
}

/// A picture `side` units wide, or a figure in its place while there is none.
fn tile(picture: Option<&Picture>, side: f32, look: &Look, scale: f32) -> AnyElement {
    match picture {
        Some(p) => img(ImageSource::Render(p.drawn_at((side * scale).round() as u32).0)).size(px(side)).flex_none().rounded(px(side * TILE_ROUND)).into_any_element(),
        // Puzzle.
        None => glyph_tile('\u{EA86}', side, &look.t),
    }
}

/// A glyph of the system's icon font where a picture would be.
pub(super) fn glyph_tile(glyph: char, side: f32, t: &Theme) -> AnyElement {
    div()
        .size(px(side))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(side * TILE_ROUND))
        .bg(t.blank)
        .font_family(GLYPH_FONT)
        .text_size(px(side * 0.46))
        .line_height(px(side * 0.6))
        .text_color(t.secondary)
        .child(SharedString::from(glyph.to_string()))
        .into_any_element()
}

/// A line that ends where its box does.
fn cut(text: &str) -> Div {
    div().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(shared(text))
}

fn tag(text: &str, look: &Look) -> Div {
    div().flex_none().px(px(5.0)).rounded(px(5.0)).border_1().border_color(look.t.edge).text_size(px(11.0)).line_height(px(15.0)).text_color(look.t.secondary).whitespace_nowrap().child(shared(text))
}

/// A button that is a glyph in a circle.
fn round(name: (&'static str, usize), glyph: &'static str, look: &Look, act: impl Fn(&mut App) + 'static) -> Stateful<Div> {
    let t = look.t;
    pressable(name, look, act).flex_none().size(px(CONTROL)).flex().items_center().justify_center().rounded_full().raised(&t).text_color(t.text).hover(|s| glass::lit(s, &t, look.raised_hover)).child(Centre::glyph(glyph, 12.0))
}

impl Centre {
    /// What stands for a thing: the icon a list's row has, else its picture ([`tile`]).
    fn face(&self, picture: Option<&Picture>, icon: Option<&RowIcon>, side: f32, look: &Look, scale: f32) -> AnyElement {
        match icon {
            Some(icon) => Self::row_icon(icon, side, look.t.text.into(), &look.t, &self.host, &self.icons, scale),
            None => tile(picture, side, look, scale),
        }
    }

    /// The label a sign has come up over it: none while a sheet lies over the window, as it would come up over that too.
    pub(super) fn tells<'a>(&self, label: &'a str) -> Option<&'a str> {
        self.under_sheet.is_none().then_some(label)
    }

    /// The row's button, or how it stands.
    fn act(&self, id: Id, r: usize, act: &Act, look: &Look) -> AnyElement {
        let t = look.t;
        let name = ("ft-ware-act", r);
        if let Some(sign) = act.sign {
            let host = self.host.clone();
            let made = sign::button(name, (sign, self.tells(&act.label)), CONTROL, (act.strong, act.enabled), look, move |_| host.event(Event::Press(id, r)));
            return div().flex_none().w(px(ACT)).flex().justify_center().child(made.debug_selector(move || format!("ft-ware-act-{id}-{r}")).occlude()).into_any_element();
        }
        let base = |d: Stateful<Div>| {
            d.debug_selector(move || format!("ft-ware-act-{id}-{r}"))
                // A press on it is not one on the row under it.
                .occlude()
                .flex_none()
                .min_w(px(ACT))
                .h(px(CARD_BUTTON))
                .px(px(13.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .whitespace_nowrap()
                .text_size(px(NOTE))
                .line_height(px(NOTE_LINE))
        };
        if !act.enabled {
            return base(div().id(name)).border_1().border_color(t.line).text_color(t.disabled).child(shared(&act.label)).into_any_element();
        }
        let host = self.host.clone();
        let made = base(option(name, look, act.strong, move |_| host.event(Event::Press(id, r))));
        let made = if act.strong { Self::strong(made, look) } else { made.raised(&t).text_color(t.text).hover(|s| glass::lit(s, &t, look.raised_hover)) };
        made.child(shared(&act.label)).into_any_element()
    }

    /// The store's rows, on the ground: a picture, a name, one line and one button each.
    pub(super) fn shelf(&mut self, id: Id, rows: &[Ware], empty: &[Item], look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let scale = window.scale_factor();
        if rows.is_empty() {
            let made: Vec<AnyElement> = empty
                .iter()
                .map(|item| match item {
                    Item::Buttons(_) => div().flex().flex_row().flex_wrap().justify_center().gap(px(8.0)).children(self.buttons(item, false, look, window, cx)).into_any_element(),
                    item => div().w_full().text_center().children(Self::text(item, look)).into_any_element(),
                })
                .collect();
            return div().debug_selector(move || format!("ft-item-{id}")).w_full().flex().flex_col().items_center().gap(px(12.0)).py(px(72.0)).children(made).into_any_element();
        }
        let heads = self.heads_of(id, rows.iter().map(|r| r.key.as_str()), cx);
        let made = rows.iter().enumerate().map(|(r, row)| {
            let (for_press, for_keys, view) = (self.host.clone(), heads.clone(), cx.entity());
            let line = cut(&row.line).text_size(px(NOTE)).line_height(px(NOTE_LINE)).text_color(if row.tone == Tone::Warning { t.warning } else { t.secondary });
            let head = pressable(("ft-ware", r), look, move |_| for_press.event(Event::Select(id, r)))
                .debug_selector(move || format!("ft-ware-{id}-{r}"))
                .track_focus(&heads[r].1)
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if event.keystroke.modifiers.modified() {
                        return;
                    }
                    let last = for_keys.len() - 1;
                    let to = match event.keystroke.key.as_str() {
                        "down" => (r + 1).min(last),
                        "up" if r > 0 => r - 1,
                        "home" => 0,
                        "end" => last,
                        "up" => {
                            // Up from the first row is the box they are searched with.
                            let search = view.read(cx).search.focus_handle(cx);
                            window.focus(&search, cx);
                            return cx.stop_propagation();
                        }
                        _ => return,
                    };
                    cx.stop_propagation();
                    let (key, focus) = for_keys[to].clone();
                    window.focus(&focus, cx);
                    view.update(cx, |this, cx| {
                        this.follow = Some((id, key));
                        cx.notify();
                    });
                })
                .w_full()
                .h(px(WARE))
                .px(px(11.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .rounded(px(11.0))
                .border_1()
                .border_color(gpui::transparent_black())
                .hover(|s| glass::lit(s, &t, look.hover))
                .child(self.face(row.picture.as_ref(), row.icon.as_ref(), WARE_ICON, look, scale))
                .child(div().flex_1().min_w_0().child(cut(&row.name).text_size(px(14.0)).line_height(px(19.0)).font_weight(FontWeight::SEMIBOLD).text_color(t.text)).child(line))
                .children(row.end.as_ref().map(|act| self.act(id, r, act, look)))
                // ChevronRight.
                .child(Self::glyph("\u{E76C}", 10.0).text_color(t.secondary));
            let followed = self.follow.as_ref().is_some_and(|(of, key)| *of == id && *key == row.key);
            div()
                .relative()
                .w_full()
                .when(r > 0, |d| d.child(glass::hairline(&t, 12.0).left(px(WARE_TEXT)).top_0()))
                .children(followed.then(|| into_sight(&self.scroll)))
                .child(head)
        });
        div().debug_selector(move || format!("ft-item-{id}")).w_full().flex().flex_col().children(made).into_any_element()
    }

    /// The keyboard's place on each of these rows, by its key.
    pub(super) fn heads_of<'a>(&mut self, id: Id, keys: impl Iterator<Item = &'a str>, cx: &mut Context<Self>) -> Rc<Vec<(String, FocusHandle)>> {
        let heads = self.heads.entry(id).or_default();
        Rc::new(keys.map(|key| (key.to_string(), heads.entry(key.to_string()).or_insert_with(|| button_focus(cx)).clone())).collect())
    }

    pub(super) fn strip(&mut self, strip: &Strip, look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let id = strip.id;
        let lead = strip.lead.as_ref().map(|b| div().flex_none().mr(px(4.0)).children(self.buttons_as(std::slice::from_ref(b), Kind::Small, look, window, cx)));
        let options = strip.options.iter().enumerate().map(|(i, label)| {
            let (host, chosen) = (self.host.clone(), i == strip.selected);
            pressable(("ft-strip", i), look, move |_| host.event(Event::Choose(id, i)))
                .debug_selector(move || format!("ft-strip-{id}-{i}"))
                .flex_none()
                .h(px(CARD_BUTTON))
                .px(px(13.0))
                .flex()
                .items_center()
                .rounded_full()
                .whitespace_nowrap()
                .text_size(px(NOTE))
                .line_height(px(NOTE_LINE))
                .map(|d| if chosen { d.raised(&t).text_color(t.text) } else { d.border_1().border_color(gpui::transparent_black()).text_color(t.secondary).hover(|s| glass::lit(s, &t, look.hover)) })
                .child(shared(label))
        });
        let button = strip.button.as_ref().map(|b| self.glyph_button(b, look));
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .children(options)
            .child(cut(&strip.text).flex_1().pl(px(8.0)).text_size(px(NOTE)).line_height(px(NOTE_LINE)).text_color(t.secondary))
            .children(lead)
            .children(button)
            .into_any_element()
    }

    /// A button whose label is a glyph.
    fn glyph_button(&self, b: &Button, look: &Look) -> AnyElement {
        let t = look.t;
        let (host, id) = (self.host.clone(), b.id);
        let glyph = div().font_family(GLYPH_FONT).text_size(px(12.0)).line_height(px(16.0)).child(shared(&b.label));
        let base = |d: Stateful<Div>| d.debug_selector(move || format!("ft-item-{id}")).flex_none().size(px(CONTROL)).flex().items_center().justify_center().rounded_full();
        let name = ("ft-button", id as usize);
        if b.enabled {
            base(pressable(name, look, move |_| host.event(Event::Click(id)))).raised(&t).text_color(t.text).hover(|s| glass::lit(s, &t, look.raised_hover)).child(glyph).into_any_element()
        } else {
            base(div().id(name)).border_1().border_color(t.line).text_color(t.disabled).child(glyph).into_any_element()
        }
    }

    pub(super) fn hero(&mut self, hero: &Hero, look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let (icon, name, high) = if hero.large { (PAGE_ICON, 20.0, 27.0) } else { (HEAD_ICON, 17.0, 24.0) };
        let buttons = self.buttons_as(&hero.buttons, if hero.large { Kind::Large } else { Kind::Small }, look, window, cx);
        let note = (!hero.note.is_empty() || !hero.tags.is_empty()).then(|| {
            div().flex().flex_row().flex_wrap().items_center().gap(px(6.0)).text_size(px(NOTE)).line_height(px(NOTE_LINE)).text_color(t.secondary).child(cut(&hero.note).max_w_full()).children(hero.tags.iter().map(|text| tag(text, look)))
        });
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(if hero.large { 16.0 } else { 12.0 }))
            .child(self.face(hero.picture.as_ref(), hero.icon.as_ref(), icon, look, window.scale_factor()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(cut(&hero.name).text_size(px(name)).line_height(px(high)).font_weight(FontWeight::SEMIBOLD).text_color(t.text))
                    .children((!hero.line.is_empty()).then(|| div().text_color(t.text).child(shared(&hero.line))))
                    .children(note),
            )
            .children((!buttons.is_empty()).then(|| div().flex_none().flex().flex_row().gap(px(8.0)).children(buttons)))
            .into_any_element()
    }

    /// The screenshots side by side, scrolled sideways when they are wider than the page.
    pub(super) fn shots(&self, id: Id, shots: &[Shot], look: &Look, scale: f32) -> AnyElement {
        let t = look.t;
        let made = shots.iter().enumerate().map(|(i, shot)| {
            let host = self.host.clone();
            let frame = pressable(("ft-shot", i), look, move |_| host.event(Event::Choose(id, i)))
                .debug_selector(move || format!("ft-shot-{id}-{i}"))
                .w(px(SHOT.0))
                .h(px(SHOT.1))
                .rounded(px(10.0))
                .overflow_hidden()
                .border_1()
                .border_color(t.line)
                .bg(t.blank)
                .children(shot.picture.as_ref().map(|p| img(ImageSource::Render(p.drawn_at((SHOT.0 * scale).round() as u32).0)).size_full().rounded(px(9.0)).object_fit(ObjectFit::Cover)));
            div().flex_none().w(px(SHOT.0)).child(frame).child(cut(&shot.title).mt(px(6.0)).text_size(px(SMALL)).line_height(px(18.0)).text_color(t.secondary))
        });
        // Its own axis only: a wheel over it goes on scrolling the page.
        div().id(("ft-shots", id as usize)).w_full().overflow_x_scroll().restrict_scroll_to_axis().child(div().flex().flex_row().gap(px(12.0)).children(made)).into_any_element()
    }

    pub(super) fn about(&self, blocks: &[Block], facts: &[Fact], look: &Look, wide: f32) -> AnyElement {
        let t = look.t;
        let blocks = blocks.iter().map(|b| {
            let lines = b.lines.iter().map(|line| {
                div()
                    .relative()
                    .py(px(2.0))
                    .pl(px(14.0))
                    .child(div().absolute().left(px(2.0)).top(px(10.0)).size(px(4.0)).rounded_full().bg(t.secondary))
                    .child(shared(line))
            });
            div()
                .w_full()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .pb(px(6.0))
                        .child(div().flex_none().text_size(px(14.0)).font_weight(FontWeight::SEMIBOLD).child(shared(&b.title)))
                        .child(cut(&b.note).text_size(px(SMALL)).text_color(t.secondary)),
                )
                .children(lines)
        });
        let facts = facts.iter().enumerate().map(|(i, f)| {
            let keys = (!f.keys.is_empty()).then(|| {
                div().pt(px(3.0)).flex().flex_row().flex_wrap().gap(px(4.0)).children(f.keys.iter().map(|k| div().flex_none().px(px(6.0)).rounded(px(5.0)).bg(t.blank).text_color(t.secondary).child(shared(k))))
            });
            let text = match f.link {
                Some(id) => {
                    let host = self.host.clone();
                    pressable(("ft-link", id as usize), look, move |_| host.event(Event::Click(id)))
                        .debug_selector(move || format!("ft-item-{id}"))
                        .mx(px(-4.0))
                        .px(px(3.0))
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .text_color(t.text)
                        .underline()
                        .child(shared(&f.text))
                        .into_any_element()
                }
                None => div().child(shared(&f.text)).into_any_element(),
            };
            div()
                .relative()
                .flex()
                .flex_row()
                .gap(px(10.0))
                .py(px(7.0))
                .when(i > 0, |d| d.child(glass::hairline(&t, 0.0).top_0()))
                .child(div().flex_none().w(px(FACT_NAME)).text_color(t.secondary).child(shared(&f.name)))
                .child(div().flex_1().min_w_0().child(text).children(keys))
        });
        let beside = wide >= BESIDE;
        div()
            .w_full()
            .flex()
            .map(|d| if beside { d.flex_row().items_start().gap(px(32.0)) } else { d.flex_col().gap(px(20.0)) })
            .child(div().min_w_0().when(beside, |d| d.flex_1()).when(!beside, |d| d.w_full()).flex().flex_col().gap(px(20.0)).children(blocks))
            .child(
                div()
                    .flex_none()
                    .map(|d| if beside { d.w(px(FACTS)) } else { d.w_full() })
                    .px(px(13.0))
                    .py(px(4.0))
                    .rounded(px(glass::CARD_RADIUS))
                    .raised(&t)
                    .text_size(px(NOTE))
                    .line_height(px(NOTE_LINE))
                    .children(facts),
            )
            .into_any_element()
    }

    /// The column of the installed plug-ins.
    pub(super) fn aside(&mut self, aside: &Aside, look: &Look, wide: f32, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let scale = window.scale_factor();
        let id = aside.id;
        let field = match &aside.field {
            Some(Item::Field { id, .. }) => self.field_box(*id, true, false, look, window, cx),
            _ => None,
        };
        let count = aside.groups.iter().map(|(_, mates)| mates.len()).sum::<usize>();
        let moved = self.aside_shown != aside.selected;
        self.aside_shown = aside.selected;
        let mut at = 0;
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut lead = aside.lead.as_ref().map(|b| self.buttons_as(std::slice::from_ref(b), Kind::Small, look, window, cx));
        for (name, mates) in &aside.groups {
            let lead = lead.take();
            let high = if lead.is_some() { NAV_NAME + 6.0 } else { NAV_NAME };
            rows.push(
                div()
                    .h(px(high))
                    .flex_none()
                    .flex()
                    .items_end()
                    .pb(px(4.0))
                    .px(px(9.0))
                    .text_size(px(SMALL))
                    .line_height(px(16.0))
                    .text_color(t.secondary)
                    .child(div().flex_1().min_w_0().when(lead.is_some(), |d| d.pb(px(5.0))).child(shared(name)))
                    .children(lead.into_iter().flatten())
                    .into_any_element(),
            );
            for mate in mates {
                let r = at;
                at += 1;
                let (host, chosen) = (self.host.clone(), aside.selected == Some(r));
                let (first, second): (Hsla, Hsla) = if chosen { (look.on_accent, look.on_accent) } else { (t.text.into(), t.secondary.into()) };
                rows.push(
                    div()
                        .id(("ft-mate", r))
                        .debug_selector(move || format!("ft-mate-{id}-{r}"))
                        .relative()
                        .children((chosen && moved).then(|| into_sight(&self.aside_scroll)))
                        .cursor_pointer()
                        .on_click(move |_, _, _| host.event(Event::Select(id, r)))
                        .h(px(MATE))
                        .flex_none()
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
                        .child(tile(mate.picture.as_ref(), MATE_ICON, look, scale))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(cut(&mate.name).line_height(px(17.0)).text_color(first))
                                .child(cut(&mate.note).text_size(px(SMALL)).line_height(px(16.0)).text_color(second)),
                        )
                        .into_any_element(),
                );
            }
        }
        let under: Vec<AnyElement> = aside
            .under
            .iter()
            .map(|item| match item {
                Item::Buttons(_) => div().px(px(9.0)).flex().flex_row().flex_wrap().gap(px(8.0)).children(self.buttons(item, false, look, window, cx)).into_any_element(),
                item => div().px(px(9.0)).children(Self::text(item, look)).into_any_element(),
            })
            .collect();
        let (host, selected) = (self.host.clone(), aside.selected);
        // One Tab stop: the arrows go from row to row.
        let list = div()
            .id("ft-aside-list")
            .debug_selector(move || format!("ft-item-{id}"))
            .when(count > 0, |d| d.tab_index(0))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.aside_scroll)
            .rounded(px(glass::ROW_RADIUS))
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(|s| s.border_color(look.accent))
            .on_key_down(move |event: &KeyDownEvent, _, cx| {
                if count == 0 || event.keystroke.modifiers.modified() {
                    return;
                }
                let to = match (event.keystroke.key.as_str(), selected) {
                    ("home", _) | ("down", None) => 0,
                    ("down", Some(s)) => (s + 1).min(count - 1),
                    ("up", Some(s)) => s.saturating_sub(1),
                    ("end", _) => count - 1,
                    _ => return,
                };
                cx.stop_propagation();
                if selected != Some(to) {
                    host.event(Event::Select(id, to));
                }
            })
            .flex()
            .flex_col()
            .gap(px(2.0))
            .children(rows)
            .children((!under.is_empty()).then(|| div().flex_none().pt(px(8.0)).flex().flex_col().gap(px(8.0)).children(under)));
        let foot = aside.foot.as_ref().map(|(glyph, b)| {
            let (host, id) = (self.host.clone(), b.id);
            let name = ("ft-button", id as usize);
            let made = if b.enabled { Self::place(pressable(name, look, move |_| host.event(Event::Click(id))), false, look) } else { div().id(name).flex().items_center().text_color(t.disabled) };
            div().relative().flex_none().h(px(FOOT)).flex().items_center().child(glass::hairline(&t, 0.0).top_0()).child(
                made
                    .debug_selector(move || format!("ft-item-{id}"))
                    .w_full()
                    .h(px(NAV_ROW))
                    .gap(px(9.0))
                    .px(px(9.0))
                    .child(div().flex_none().font_family(GLYPH_FONT).text_size(px(14.0)).line_height(px(20.0)).child(SharedString::from(glyph.to_string())))
                    .child(div().flex_1().child(shared(&b.label)))
                    .child(Self::glyph("\u{E76C}", 10.0).text_color(if b.enabled { t.secondary } else { t.disabled })),
            )
        });
        div()
            .relative()
            .flex_none()
            .w(px(if wide >= BESIDE { ASIDE } else { ASIDE_NARROW }))
            .h_full()
            .flex()
            .flex_col()
            .px(px(12.0))
            .pt(px(12.0))
            .child(div().flex_none().pb(px(4.0)).flex().flex_row().items_center().gap(px(6.0)).children(field.map(|f| div().flex_1().min_w_0().child(f))).children(aside.button.as_ref().map(|b| self.glyph_button(b, look))))
            .child(div().relative().flex_1().min_h_0().child(list).child(listing::bar_of_scroll(self.aside_scroll.clone(), &t)))
            .children(foot)
            .child(div().absolute().top_0().bottom_0().right_0().w(px(1.0)).bg(t.line))
            .into_any_element()
    }

    /// The keyboard goes to what is newly laid over the window, and back to where it was when that is gone. A button the
    /// host names there gets it after this.
    pub(super) fn follow_sheet(&mut self, sheet: Option<&Sheet>, window: &mut Window, cx: &mut Context<Self>) {
        match (sheet.is_some(), self.under_sheet.is_some()) {
            (true, false) => {
                self.under_sheet = Some(window.focused(cx));
                window.focus(&self.sheet_focus, cx);
            }
            (false, true) => {
                if let Some(was) = self.under_sheet.take().flatten().filter(|_| self.sheet_focus.contains_focused(window, cx)) {
                    window.focus(&was, cx);
                }
            }
            _ => {}
        }
        // At the first and the last screenshot the button that led there is gone.
        let at_end = sheet.and_then(|s| match s {
            Sheet::Look { at, of, .. } if *at == 0 || at + 1 == *of => Some(*at),
            _ => None,
        });
        if at_end.is_some() && self.look_end != at_end {
            window.focus(&self.sheet_focus, cx);
        }
        self.look_end = at_end;
    }

    /// Tab stays among what lies over the window.
    fn tab_in_sheet(&self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        const ENOUGH: usize = 512;
        for _ in 0..ENOUGH {
            if back {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            if self.sheet_focus.contains_focused(window, cx) {
                return;
            }
        }
        window.focus(&self.sheet_focus, cx);
    }

    pub(super) fn sheet(&mut self, sheet: &Sheet, look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let scale = window.scale_factor();
        let (for_veil, for_keys, for_step) = (self.host.clone(), self.host.clone(), self.host.clone());
        let step = match sheet {
            Sheet::Look { at, of, .. } => (*at, *of),
            Sheet::Ask { .. } | Sheet::Pick { .. } => (0, 0),
        };
        let made = match sheet {
            Sheet::Pick { id, title, field, rows, selected, empty, said, buttons } => self.pick(*id, title, field.as_ref(), rows, *selected, empty, said, buttons, look, window, cx),
            Sheet::Ask { picture, icon, title, note, texts, buttons } => {
                let buttons = self.buttons_as(buttons, Kind::Sheet, look, window, cx);
                div()
                    .occlude()
                    .debug_selector(|| "ft-ask".into())
                    .w(px(ASK))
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
                    // In a small window all of this scrolls, the name too, which may be long: the buttons stay.
                    .child(
                        div()
                            .id("ft-ask-texts")
                            .debug_selector(|| "ft-ask-texts".into())
                            .min_h_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(self.face(picture.as_ref(), icon.as_ref(), WARE_ICON, look, scale))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(div().text_size(px(16.0)).line_height(px(22.0)).font_weight(FontWeight::SEMIBOLD).child(shared(title)))
                                            .children((!note.is_empty()).then(|| div().text_size(px(NOTE)).line_height(px(NOTE_LINE)).text_color(t.secondary).child(shared(note)))),
                                    ),
                            )
                            .children(texts.iter().filter_map(|item| Self::text(item, look)).map(|text| div().flex_none().debug_selector(|| "ft-ask-text".into()).child(text))),
                    )
                    .child(div().flex_none().pt(px(2.0)).flex().flex_row().flex_wrap().justify_end().gap(px(8.0)).children(buttons))
                    .into_any_element()
            }
            Sheet::Look { shot, at, of } => {
                let room = window.viewport_size();
                // As large as the window leaves room for, in a screenshot's own shape, with the line under it.
                let (w, h) = (f32::from(room.width) - 64.0, f32::from(room.height) - 112.0);
                let shape = shot.picture.as_ref().map_or(SHOT.0 / SHOT.1, |p| p.size().0 as f32 / p.size().1.max(1) as f32);
                let wide = w.min(h * shape);
                let go = |to: Option<usize>, name: &'static str, glyph: &'static str| {
                    let host = self.host.clone();
                    let made = match to {
                        Some(to) => round((name, 0), glyph, look, move |_| host.event(Event::Choose(SHEET, to))),
                        None => div().id((name, 0usize)).flex_none().size(px(CONTROL)),
                    };
                    made.debug_selector(move || name.into())
                };
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div().debug_selector(|| "ft-look-shot".into()).occlude().w(px(wide)).h(px(wide / shape)).rounded(px(12.0)).bg(t.background).overflow_hidden().children(
                            shot.picture.as_ref().map(|p| img(ImageSource::Render(p.drawn_at(((wide * scale) as u32).next_multiple_of(256)).0)).size_full().rounded(px(12.0)).object_fit(ObjectFit::Contain)),
                        ),
                    )
                    .child(
                        div()
                            .occlude()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .p(px(4.0))
                            .rounded_full()
                            .bg(t.background)
                            .border_1()
                            .border_color(t.edge)
                            .child(go(at.checked_sub(1), "ft-look-back", "\u{E76B}"))
                            .child(div().whitespace_nowrap().child(shared(&format!("{}  {} / {of}", shot.title, at + 1))))
                            .child(go(Some(at + 1).filter(|n| n < of), "ft-look-on", "\u{E76C}")),
                    )
                    .into_any_element()
            }
        };
        div()
            .id("ft-sheet")
            .debug_selector(|| "ft-sheet".into())
            .track_focus(&self.sheet_focus)
            .occlude()
            .absolute()
            .inset_0()
            .p(px(16.0))
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::black().opacity(if t.high_contrast { 0.7 } else { 0.42 }))
            .on_click(move |_, _, _| for_veil.event(Event::Escape(SHEET)))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let m = event.keystroke.modifiers;
                match event.keystroke.key.as_str() {
                    "tab" if !m.control && !m.alt && !m.platform => this.tab_in_sheet(m.shift, window, cx),
                    "escape" if !m.modified() => for_keys.event(Event::Escape(SHEET)),
                    "left" if !m.modified() && step.0 > 0 => for_step.event(Event::Choose(SHEET, step.0 - 1)),
                    "right" if !m.modified() && step.0 + 1 < step.1 => for_step.event(Event::Choose(SHEET, step.0 + 1)),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(made)
            .into_any_element()
    }
}
