//! The store's own parts: the row of its categories over the page, its rows under their titles and side by side where there
//! is room, what says that updates wait, and the few facts a plug-in's page begins with.

use gpui::{img, ImageSource, ObjectFit};

use super::*;

/// The icon of a row, the row with it, and where its texts begin.
const ICON: f32 = 56.0;
const HIGH: f32 = 76.0;
const TEXT: f32 = ICON + 12.0;
/// Between two rows side by side.
const BETWEEN: f32 = 26.0;
/// The page is this wide at the least for two of anything side by side.
const TWO: f32 = 640.0;
/// A row is lit this far beyond what it says.
const AROUND: f32 = 8.0;
/// The screenshot under a row: as wide as the row, and no higher than this.
const SHOT: f32 = 206.0;
/// The plug-ins shown on [`Banner`], each over a part of the one before.
const FACES: usize = 5;
const FACE: f32 = 34.0;
/// The keyboard's place on each row, by the row's key.
pub(super) type Heads = Rc<Vec<(String, FocusHandle)>>;
/// The title of a part of the page.
const TITLE: (f32, f32) = (17.0, 24.0);

/// Over the page, which does not scroll it away: what of the store is shown, and the button that brings it anew.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tabs {
    /// [`Event::Choose`].
    pub id: Id,
    pub options: Vec<String>,
    /// None while the box's text says what is shown.
    pub selected: Option<usize>,
    /// Its label is a glyph of the system's icon font.
    pub button: Option<Button>,
}

/// Rows of an [`Item::Goods`] that belong together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shelf {
    /// None is drawn for an empty one.
    pub title: String,
    /// At the end of the title's line: what leads to all of them.
    pub more: Option<Button>,
    pub rows: Vec<Ware>,
}

/// Something about several things at once, and the button that sees to them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Banner {
    pub pictures: Vec<Option<Picture>>,
    pub name: String,
    pub line: String,
    pub button: Option<Button>,
}

/// A fact in a few words, in a row of them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub name: String,
    pub text: String,
    pub note: String,
}

/// How many stand side by side on a page so wide.
pub(super) fn columns(wide: f32) -> usize {
    if wide < TWO { 1 } else { 2 }
}

/// Where `key` leads from row `at`, of shelves with so many rows each laid out in `columns`: none for a key that leads
/// nowhere, and no row for the box they are searched with, over the first line.
fn walked(shelves: &[usize], columns: usize, at: usize, key: &str) -> Option<Option<usize>> {
    // The first row of each line, and how many are on it.
    let mut lines: Vec<(usize, usize)> = Vec::new();
    let mut from = 0;
    for &rows in shelves {
        lines.extend((0..rows).step_by(columns).map(|r| (from + r, columns.min(rows - r))));
        from += rows;
    }
    let line = lines.iter().position(|(first, many)| (*first..first + many).contains(&at))?;
    let beside = |to: usize| {
        let (first, many) = lines[to];
        first + (at - lines[line].0).min(many - 1)
    };
    Some(match key {
        "down" => Some(if line + 1 < lines.len() { beside(line + 1) } else { at }),
        "up" if line == 0 => None,
        "up" => Some(beside(line - 1)),
        "left" => Some(at.max(lines[line].0 + 1) - 1),
        "right" => Some((at + 1).min(lines[line].0 + lines[line].1 - 1)),
        "home" => Some(0),
        "end" => Some(from - 1),
        _ => return None,
    })
}

impl Centre {
    /// How wide what stands on the page is.
    pub(super) fn page_wide(&self, window: &Window) -> f32 {
        // On its way the window is smaller than what it shows.
        let all = self.host.travel().map_or(f32::from(window.viewport_size().width), |t| t.width_px as f32 / window.scale_factor());
        (all - NAV - 2.0 * PAGE_PAD).min(PAGE_WIDE)
    }

    pub(super) fn tabs(&mut self, tabs: &Tabs, look: &Look) -> AnyElement {
        let t = look.t;
        let id = tabs.id;
        let options = tabs.options.iter().enumerate().map(|(i, label)| {
            let (host, chosen) = (self.host.clone(), tabs.selected == Some(i));
            pressable(("ft-tab", i), look, move |_| host.event(Event::Choose(id, i)))
                .debug_selector(move || format!("ft-tab-{id}-{i}"))
                .flex_none()
                .h(px(CARD_BUTTON))
                .px(px(11.0))
                .flex()
                .items_center()
                .rounded_full()
                .whitespace_nowrap()
                .map(|d| if chosen { d.raised(&t).text_color(t.text).font_weight(FontWeight::SEMIBOLD) } else { d.border_1().border_color(gpui::transparent_black()).text_color(t.secondary).hover(|s| glass::lit(s, &t, look.hover)) })
                .child(shared(label))
        });
        let button = tabs.button.as_ref().map(|b| self.glyph_button(b, look));
        let gone = self.scroll.offset().y < px(0.0);
        div()
            .debug_selector(|| "ft-tabs".into())
            .relative()
            .flex_none()
            .w_full()
            .px(px(PAGE_PAD))
            .py(px(10.0))
            .child(
                div()
                    .w_full()
                    .max_w(px(PAGE_WIDE))
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(8.0))
                    // Two lines of them where one is too short: none is out of sight.
                    .child(div().flex_1().min_w_0().ml(px(-11.0)).flex().flex_row().flex_wrap().gap(px(2.0)).children(options))
                    .children(button),
            )
            .children(gone.then(|| glass::hairline(&t, 0.0).bottom_0()))
            .into_any_element()
    }

    /// The title of a part of the page, and what leads on from there.
    pub(super) fn part_title(&mut self, title: &str, more: Option<&Button>, look: &Look, cx: &mut Context<Self>) -> Option<AnyElement> {
        if title.is_empty() {
            return None;
        }
        let more = more.map(|b| self.leads_on(b, look, cx));
        let name = div().flex_1().min_w_0().text_size(px(TITLE.0)).line_height(px(TITLE.1)).font_weight(FontWeight::BOLD).text_color(look.t.text).child(shared(title));
        Some(div().w_full().flex().flex_row().items_center().gap(px(12.0)).child(name).children(more).into_any_element())
    }

    /// A button that is its words alone.
    pub(super) fn leads_on(&mut self, b: &Button, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let (host, id) = (self.host.clone(), b.id);
        let focus = self.buttons.entry(id).or_insert_with(|| button_focus(cx)).clone();
        pressable(("ft-button", id as usize), look, move |_| host.event(Event::Click(id)))
            .debug_selector(move || format!("ft-item-{id}"))
            .track_focus(&focus)
            .flex_none()
            .mr(px(-6.0))
            .px(px(6.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(gpui::transparent_black())
            .text_color(look.t.mark)
            .hover(|s| glass::lit(s, &look.t, look.hover))
            .child(shared(&b.label))
            .into_any_element()
    }

    /// What the keys do on row `r` of a list: they walk it, and go on into what is before and after it.
    pub(super) fn walks(id: Id, r: usize, shelves: &Rc<Vec<usize>>, columns: usize, heads: &Heads, cx: &Context<Self>) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
        let (shelves, heads, view) = (shelves.clone(), heads.clone(), cx.entity());
        move |event, window, cx| {
            if event.keystroke.modifiers.modified() {
                return;
            }
            let key = event.keystroke.key.as_str();
            let Some(to) = walked(&shelves, columns, r, key) else { return };
            cx.stop_propagation();
            match to {
                None => Self::beyond(&view, id, false, window, cx),
                Some(to) if to == r && key == "down" => Self::beyond(&view, id, true, window, cx),
                Some(to) => {
                    let (key, focus) = heads[to].clone();
                    window.focus(&focus, cx);
                    view.update(cx, |this, cx| {
                        this.follow = Some((id, key));
                        cx.notify();
                    });
                }
            }
        }
    }

    /// The keyboard goes from list `id` to the one after it on the page, or to the last of the one before it, over the first of
    /// which is the box.
    pub(super) fn beyond(view: &Entity<Self>, id: Id, down: bool, window: &mut Window, cx: &mut App) {
        view.update(cx, |this, cx| {
            let scene = this.host.scene();
            let lists: Vec<(Id, Vec<&str>)> = scene.items.iter().filter_map(Item::wares).map(|(id, keys)| (id, keys.collect::<Vec<_>>())).filter(|(_, keys)| !keys.is_empty()).collect();
            let Some(at) = lists.iter().position(|(list, _)| *list == id) else { return };
            let to = if down { lists.get(at + 1).and_then(|(list, keys)| Some((*list, *keys.first()?))) } else { at.checked_sub(1).and_then(|at| Some((lists[at].0, *lists[at].1.last()?))) };
            if let Some((list, key)) = to {
                let focus = this.heads_of(list, std::iter::once(key), cx)[0].1.clone();
                window.focus(&focus, cx);
                this.follow = Some((list, key.to_string()));
                cx.notify();
            } else if !down && !scene.search.is_empty() {
                window.focus(&this.search.focus_handle(cx), cx);
            }
        });
    }

    pub(super) fn goods(&mut self, id: Id, shelves: &[Shelf], empty: &[Item], look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if shelves.iter().all(|s| s.rows.is_empty()) {
            return self.nothing(id, empty, look, window, cx);
        }
        let columns = columns(self.page_wide(window));
        let many: Rc<Vec<usize>> = Rc::new(shelves.iter().map(|s| s.rows.len()).collect());
        let heads = self.heads_of(id, shelves.iter().flat_map(|s| &s.rows).map(|r| r.key.as_str()), cx);
        let mut from = 0;
        let mut made = Vec::new();
        for shelf in shelves {
            let title = self.part_title(&shelf.title, shelf.more.as_ref(), look, cx);
            let mut lines = Vec::new();
            for (k, line) in shelf.rows.chunks(columns).enumerate() {
                let first = from + k * columns;
                let rows: Vec<AnyElement> = line.iter().enumerate().map(|(c, row)| self.good(id, first + c, row, k > 0, &heads, (&many, columns), look, window, cx)).collect();
                let rest = (line.len()..columns).map(|_| div().flex_1().min_w_0());
                lines.push(div().w_full().flex().flex_row().items_start().gap(px(BETWEEN)).children(rows).children(rest));
            }
            from += shelf.rows.len();
            made.push(div().w_full().flex().flex_col().gap(px(4.0)).children(title).child(div().w_full().flex().flex_col().children(lines)));
        }
        div().debug_selector(move || format!("ft-item-{id}")).w_full().flex().flex_col().gap(px(22.0)).children(made).into_any_element()
    }

    /// One row, under a hairline where there is one over it, and its screenshot.
    #[allow(clippy::too_many_arguments)]
    fn good(&self, id: Id, r: usize, row: &Ware, under: bool, heads: &Heads, (shelves, columns): (&Rc<Vec<usize>>, usize), look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let scale = window.scale_factor();
        let wide = (self.page_wide(window) - BETWEEN * (columns - 1) as f32) / columns as f32;
        let (for_press, for_shot) = (self.host.clone(), self.host.clone());
        let line = div()
            .w_full()
            .line_clamp(2)
            .text_ellipsis()
            .text_size(px(NOTE))
            .line_height(px(17.0))
            .text_color(if row.tone == Tone::Warning { t.warning } else { t.secondary })
            .child(shared(&row.line));
        let head = pressable(("ft-ware", r), look, move |_| for_press.event(Event::Select(id, r)))
            .debug_selector(move || format!("ft-ware-{id}-{r}"))
            .track_focus(&heads[r].1)
            .on_key_down(Self::walks(id, r, shelves, columns, heads, cx))
            .h(px(HIGH))
            .mx(px(-AROUND))
            .px(px(AROUND - 1.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.0))
            .rounded(px(13.0))
            .border_1()
            .border_color(gpui::transparent_black())
            .hover(|s| glass::lit(s, &t, look.hover))
            .child(shop::tile(row.picture.as_ref(), ICON, look, scale))
            .child(div().flex_1().min_w_0().child(shop::cut(&row.name).text_size(px(14.0)).line_height(px(19.0)).font_weight(FontWeight::SEMIBOLD).text_color(t.text)).child(line))
            .children(row.end.as_ref().map(|act| self.act(id, r, act, t.mark, look)));
        let followed = self.follow.as_ref().is_some_and(|(of, key)| *of == id && *key == row.key);
        // The row is what the keyboard goes to: a second place for it would be the same press.
        let shot = row.shot.as_ref().map(|shot| {
            div()
                .id(("ft-ware-shot", r))
                .debug_selector(move || format!("ft-ware-shot-{id}-{r}"))
                .cursor_pointer()
                .on_click(move |_, _, _| for_shot.event(Event::Select(id, r)))
                .mt(px(2.0))
                .mb(px(14.0))
                .w_full()
                .h(px(SHOT))
                .rounded(px(12.0))
                .overflow_hidden()
                .border_1()
                .border_color(t.line)
                .bg(t.blank)
                .children(shot.picture.as_ref().map(|p| img(ImageSource::Render(p.drawn_at((wide * scale).round() as u32).0)).size_full().rounded(px(11.0)).object_fit(ObjectFit::Cover)))
        });
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .when(under && row.shot.is_none(), |d| d.child(glass::hairline(&t, 0.0).left(px(TEXT)).top_0()))
            .children(followed.then(|| into_sight(&self.scroll)))
            .child(head)
            .children(shot)
            .into_any_element()
    }

    pub(super) fn banner(&mut self, banner: &Banner, look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let scale = window.scale_factor();
        let button = self.buttons_as(banner.button.as_slice(), Kind::Card, look, window, cx);
        let faces = banner.pictures.iter().take(FACES).enumerate().map(|(i, p)| {
            // Each keeps off the one under it.
            div().flex_none().when(i > 0, |d| d.ml(px(-10.0))).p(px(2.0)).rounded(px(10.0)).bg(t.background).child(shop::tile(p.as_ref(), FACE, look, scale))
        });
        div()
            .debug_selector(|| "ft-banner".into())
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.0))
            .px(px(CARD_PAD))
            .py(px(10.0))
            .rounded(px(glass::CARD_RADIUS))
            .raised(&t)
            .children((!banner.pictures.is_empty()).then(|| div().flex_none().flex().flex_row().children(faces)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(shared(&banner.name)))
                    .child(shop::cut(&banner.line).text_size(px(NOTE)).line_height(px(NOTE_LINE)).text_color(t.secondary)),
            )
            .children(button)
            .into_any_element()
    }

    /// The facts side by side, or two and two where that is too narrow.
    pub(super) fn cells(&self, cells: &[Cell], look: &Look, window: &Window) -> AnyElement {
        let t = look.t;
        let on_line = if columns(self.page_wide(window)) == 1 { 2 } else { cells.len().max(1) };
        let lines = cells.chunks(on_line).enumerate().map(|(k, line)| {
            let made = line.iter().enumerate().map(|(i, cell)| {
                let at = k * on_line + i;
                div()
                    .debug_selector(move || format!("ft-cell-{at}"))
                    .flex_1()
                    .min_w_0()
                    .px(px(10.0))
                    .text_center()
                    .when(i > 0, |d| d.border_l_1().border_color(t.line))
                    .child(div().text_size(px(NOTE)).line_height(px(NOTE_LINE)).text_color(t.secondary).child(shared(&cell.name)))
                    .child(div().text_size(px(16.0)).line_height(px(24.0)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(shared(&cell.text)))
                    .children((!cell.note.is_empty()).then(|| div().text_size(px(NOTE)).line_height(px(NOTE_LINE)).text_color(t.secondary).child(shared(&cell.note))))
            });
            let rest = (line.len()..on_line).map(|_| div().flex_1().min_w_0());
            div().w_full().flex().flex_row().children(made).children(rest)
        });
        div().relative().w_full().py(px(14.0)).flex().flex_col().gap(px(14.0)).child(glass::hairline(&t, 0.0).top_0()).child(glass::hairline(&t, 0.0).bottom_0()).children(lines).into_any_element()
    }

    /// What a thing does and the like: one beside the other where there is room for two.
    pub(super) fn about(&mut self, title: &str, blocks: &[Block], look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let columns = columns(self.page_wide(window)).min(blocks.len().max(1));
        let title = self.part_title(title, None, look, cx);
        let lines = blocks.chunks(columns).map(|line| {
            let made = line.iter().map(|b| {
                let said = b.lines.iter().map(|line| {
                    let dot = b.glyph.is_none().then(|| div().absolute().left(px(2.0)).top(px(10.0)).size(px(4.0)).rounded_full().bg(t.secondary));
                    div().relative().py(px(2.0)).when(dot.is_some(), |d| d.pl(px(14.0))).children(dot).child(shared(line))
                });
                let high = if b.glyph.is_some() { (14.0, LINE) } else { TITLE };
                let head = div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_baseline()
                    .gap_x(px(8.0))
                    .pb(px(4.0))
                    .child(div().text_size(px(high.0)).line_height(px(high.1)).font_weight(if b.glyph.is_some() { FontWeight::SEMIBOLD } else { FontWeight::BOLD }).child(shared(&b.title)))
                    .children((!b.note.is_empty()).then(|| div().text_size(px(SMALL)).text_color(t.secondary).child(shared(&b.note))));
                let glyph = b.glyph.map(|glyph| div().pb(px(6.0)).font_family(GLYPH_FONT).text_size(px(20.0)).line_height(px(24.0)).text_color(t.mark).child(shared(&glyph.to_string())));
                let text = div().when(b.glyph.is_some(), |d| d.text_color(t.secondary)).children(said);
                div().flex_1().min_w_0().when(b.glyph.is_some(), |d| d.px(px(CARD_PAD)).py(px(13.0)).rounded(px(glass::CARD_RADIUS)).raised(&t)).children(glyph).child(head).child(text)
            });
            let rest = (line.len()..columns).map(|_| div().flex_1().min_w_0());
            let apart = if line.iter().any(|b| b.glyph.is_some()) { 14.0 } else { 32.0 };
            div().w_full().flex().flex_row().gap(px(apart)).children(made).children(rest)
        });
        div().w_full().flex().flex_col().gap(px(8.0)).children(title).child(div().w_full().flex().flex_col().gap(px(18.0)).children(lines)).into_any_element()
    }

    /// The facts about a thing, each on a line of its own.
    pub(super) fn facts(&mut self, title: &str, facts: &[Fact], look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let t = look.t;
        let title = self.part_title(title, None, look, cx);
        let host = &self.host;
        let lines = facts.iter().enumerate().map(|(i, f)| {
            let text = match f.link {
                Some(id) => {
                    let host = host.clone();
                    pressable(("ft-link", id as usize), look, move |_| host.event(Event::Click(id)))
                        .debug_selector(move || format!("ft-item-{id}"))
                        .mx(px(-4.0))
                        .px(px(3.0))
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .text_color(t.mark)
                        .child(shared(&f.text))
                        .into_any_element()
                }
                None => div().text_right().child(shared(&f.text)).into_any_element(),
            };
            let text = (!f.text.is_empty()).then_some(text);
            let keys = (!f.keys.is_empty()).then(|| div().flex().flex_row().flex_wrap().justify_end().gap(px(4.0)).children(f.keys.iter().map(|k| div().max_w_full().px(px(6.0)).rounded(px(5.0)).bg(t.blank).child(shared(k)))));
            div()
                .relative()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(24.0))
                .py(px(8.0))
                .when(i > 0, |d| d.child(glass::hairline(&t, 0.0).top_0()))
                .child(div().flex_none().text_color(t.secondary).child(shared(&f.name)))
                .child(div().flex_1().min_w_0().flex().flex_col().items_end().gap(px(4.0)).children(text).children(keys))
        });
        div().w_full().flex().flex_col().gap(px(4.0)).children(title).child(div().w_full().children(lines)).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The arrows go to what is over, under or beside a row as it is seen, from one shelf into the next, and over the first
    /// line is the box.
    #[test]
    fn the_arrows_follow_what_is_seen() {
        // 0 1 / 2 . / 3 4 / 5 6 / 7 .
        let to = |at, key| walked(&[3, 5], 2, at, key);
        for (at, key, leads) in [
            (0, "right", Some(1)),
            (1, "right", Some(1)),
            (1, "left", Some(0)),
            (0, "left", Some(0)),
            (1, "down", Some(2)),
            (2, "down", Some(3)),
            (4, "up", Some(2)),
            (4, "down", Some(6)),
            (6, "down", Some(7)),
            (7, "down", Some(7)),
            (2, "right", Some(2)),
            (3, "left", Some(3)),
            (1, "up", None),
            (0, "up", None),
            (5, "home", Some(0)),
            (5, "end", Some(7)),
        ] {
            assert_eq!(to(at, key), Some(leads), "{key} from {at}");
        }
        assert_eq!(to(0, "a"), None);
        assert_eq!(walked(&[2, 0, 1], 1, 1, "down"), Some(Some(2)), "an empty shelf is stepped over");
        assert_eq!(walked(&[2, 0, 1], 1, 2, "down"), Some(Some(2)));
        assert_eq!((columns(639.0), columns(640.0)), (1, 2));
    }
}
