//! The panel's one menu: the options of a select that was pressed, or all the panel's actions. It lies over the panel, as
//! near to what it belongs to as the window has room, and while it is open it has the focus and every key: Up and Down, Home
//! and End move in it past what is off, Enter or Space takes one, Esc and Tab close it, and so does a press beside it.

use ft_plugin_core::ui::shortcut;
use gpui::{anchored, deferred, Anchor, BoxShadow};

use super::*;
use crate::theme::GLYPH_FONT;

const ITEM_HEIGHT: f32 = 28.0;
/// The menu shows this many at most and scrolls for the rest.
const ITEMS: f32 = 8.0;
const EDGE: f32 = 4.0;
/// How far it stays off the window's edges.
const OFF: f32 = 8.0;
const TICK: &str = "\u{e73e}";

pub(super) struct Menu {
    /// The select or the actions it belongs to.
    pub id: String,
    /// It is the actions', not a select's.
    pub acts: bool,
    /// The item the keys are on.
    at: Option<String>,
    /// Where among the items that was when it was last brought into sight.
    shown: Option<usize>,
    /// The control that had the focus before; none for the input box.
    back: Option<String>,
    scroll: ScrollHandle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Item {
    id: String,
    label: String,
    keys: String,
    enabled: bool,
    danger: bool,
    chosen: bool,
}

/// What the menu of `id` holds, or none when it has none.
fn items(tree: &Tree, id: &str) -> Option<Vec<Item>> {
    match &tree.find(id)?.kind {
        Kind::Select { options, chosen, enabled: true, .. } => {
            let item = |o: &RowButton| Item { id: o.id.clone(), label: o.label.clone(), keys: String::new(), enabled: true, danger: false, chosen: o.id == *chosen };
            Some(options.iter().map(item).collect())
        }
        Kind::Actions { actions } if tree.listed_actions().is_some_and(|(_, all)| all.len() > 1) => {
            let keys = |i: usize, keys: &str| if i == 0 && keys.is_empty() { FIRST_KEYS.into() } else { shown_keys(keys) };
            let item = |(i, a): (usize, &ui::Action)| Item { id: a.id.clone(), label: a.label.clone(), keys: keys(i, &a.shortcut), enabled: a.enabled, danger: a.danger, chosen: false };
            Some(actions.iter().filter(|a| a.shortcut != ui::ESC).enumerate().map(item).collect())
        }
        _ => None,
    }
}

fn is_actions(tree: &Tree, id: &str) -> bool {
    matches!(tree.find(id).map(|n| &n.kind), Some(Kind::Actions { .. }))
}

/// The keys of the first action, whatever others it has.
pub(super) const FIRST_KEYS: &str = "Ctrl+Enter";

/// An action's keys as the panel writes them.
fn shown_keys(keys: &str) -> String {
    shortcut(keys).map_or_else(String::new, |(shift, key)| format!("Ctrl+{}{}", if shift { "Shift+" } else { "" }, key.to_ascii_uppercase()))
}

/// How an item is drawn: its text, what is under it, and its border. One that takes something away stays in the warning
/// colour when it is the one Enter takes, and is marked by a border instead of the accent, which that colour is not read on.
fn looks(item: &Item, at: bool, t: &Theme, accent: Hsla) -> (Hsla, Hsla, Hsla) {
    let none = gpui::transparent_black();
    match (item.enabled, item.danger, at) {
        (false, ..) => (t.disabled.into(), none, none),
        (_, true, true) => (t.warning.into(), t.hover, t.warning.into()),
        (_, true, false) => (t.warning.into(), none, none),
        (_, false, true) => (t.selected_text.into(), accent, none),
        (_, false, false) => (t.text.into(), none, none),
    }
}

/// Where a key goes among the items from `at`: only to one that is on.
fn moved(items: &[Item], at: Option<usize>, key: &str) -> Option<usize> {
    let on = |i: &usize| items[*i].enabled;
    match (key, at) {
        ("up", Some(at)) => (0..at).rev().find(on).or(Some(at)),
        ("down", Some(at)) => (at + 1..items.len()).find(on).or(Some(at)),
        ("end", _) | ("up", None) => (0..items.len()).rev().find(on),
        _ => (0..items.len()).find(on),
    }
}

impl Panel {
    /// The component whose menu is open.
    pub(crate) fn menu_of(&self) -> Option<&str> {
        self.menu.as_ref().map(|m| m.id.as_str())
    }

    /// The item the keys are on in the open menu.
    #[cfg(test)]
    pub(crate) fn menu_at(&self) -> Option<&str> {
        self.menu.as_ref().and_then(|m| m.at.as_deref())
    }

    pub(super) fn open_menu(&mut self, id: &str, tree: &Tree, window: &mut Window, cx: &mut App) {
        let Some(items) = items(tree, id) else { return };
        let at = items.iter().position(|i| i.chosen).or_else(|| moved(&items, None, "home"));
        let scroll = ScrollHandle::new();
        if let Some(at) = at {
            scroll.scroll_to_item(at);
        }
        let back = self.focused(window, cx);
        // Where the items were in a menu before this one says nothing of these.
        let own = item_of(id, "");
        self.drawn.borrow_mut().retain(|place, _| !place.starts_with(&own));
        self.menu = Some(Menu { id: id.into(), acts: is_actions(tree, id), at: at.map(|at| items[at].id.clone()), shown: at, back, scroll });
        window.focus(&self.menu_focus, cx);
    }

    /// Closes the menu; the focus goes back to where it was, or to the input box when that is gone.
    pub(super) fn close_menu(&mut self, window: &mut Window, cx: &mut App) {
        let Some(menu) = self.menu.take() else { return };
        if !menu.back.is_some_and(|id| self.focus(&id, window, cx)) {
            window.focus(&self.box_focus, cx);
        }
    }

    /// The tree is another: the menu goes when what it belongs to has none any more, and stays on an item that is there.
    pub(super) fn follow_menu(&mut self, tree: &Tree, window: &mut Window, cx: &mut App) {
        let Some(menu) = &mut self.menu else { return };
        // Another kind's menu with the same id is another menu: what Enter was going to do is not what it does there.
        let Some(items) = items(tree, &menu.id).filter(|_| menu.acts == is_actions(tree, &menu.id)) else { return self.close_menu(window, cx) };
        let at = items.iter().position(|i| i.enabled && Some(&i.id) == menu.at.as_ref()).or_else(|| moved(&items, None, "home"));
        menu.at = at.map(|at| items[at].id.clone());
        if at != menu.shown {
            menu.shown = at;
            at.into_iter().for_each(|at| menu.scroll.scroll_to_item(at));
        }
    }

    /// Something else took the focus, such as a press in the input box or the window coming up anew: the menu is over.
    pub(super) fn drop_menu(&mut self, window: &Window) {
        if !self.menu_focus.is_focused(window) {
            self.menu = None;
        }
    }

    /// A key while the menu is open.
    pub(super) fn menu_key(&mut self, key: &str, held: bool, tree: &Tree, host: &Rc<dyn InputHost>, window: &mut Window, cx: &mut App) {
        let Some(menu) = &mut self.menu else { return };
        let Some(items) = items(tree, &menu.id) else { return self.close_menu(window, cx) };
        let at = menu.at.as_ref().and_then(|at| items.iter().position(|i| i.id == *at));
        match key {
            "up" | "down" | "home" | "end" => {
                if let Some(to) = moved(&items, at, key) {
                    menu.scroll.scroll_to_item(to);
                    (menu.at, menu.shown) = (Some(items[to].id.clone()), Some(to));
                }
            }
            "enter" | "space" if !held => {
                if let Some(at) = at {
                    let (place, view) = (self.drawn.borrow().get(&item_of(&menu.id, &items[at].id)).copied(), menu.scroll.bounds());
                    if place.is_none_or(|p| p.top() < view.top() - px(0.5) || p.bottom() > view.bottom() + px(0.5)) {
                        // Not drawn yet, or the wheel took it out of sight: nothing the person cannot see.
                        menu.scroll.scroll_to_item(at);
                        return;
                    }
                    let item = items[at].clone();
                    self.take_item(&item, tree, host, window, cx);
                }
            }
            "escape" | "tab" if !held => self.close_menu(window, cx),
            _ => {}
        }
    }

    fn take_item(&mut self, item: &Item, tree: &Tree, host: &Rc<dyn InputHost>, window: &mut Window, cx: &mut App) {
        let Some(id) = self.menu_of().map(str::to_string) else { return };
        self.close_menu(window, cx);
        if !item.enabled {
            return;
        }
        let event = match tree.find(&id).map(|n| &n.kind) {
            Some(Kind::Actions { .. }) => ui::Event::Acted { id, action: item.id.clone() },
            Some(Kind::Select { .. }) if !item.chosen => ui::Event::Chosen { id, option: item.id.clone() },
            _ => return,
        };
        host.event(InputEvent::Panel(PanelEvent::Component(event)));
    }

    /// What takes a press beside the open menu, over all of what it is put in.
    pub(crate) fn beside_menu(&self, cx: &mut Context<InputWindow>) -> Option<AnyElement> {
        self.menu.as_ref()?;
        let close = cx.listener(|this: &mut InputWindow, _: &MouseDownEvent, window, cx| {
            this.panel.close_menu(window, cx);
            cx.stop_propagation();
            cx.notify();
        });
        Some(div().id("ft-plugin-beside-menu").absolute().top_0().left_0().size_full().occlude().on_any_mouse_down(close).into_any_element())
    }

    /// The menu of `id`, when it is the one open: to be put where one corner of it is to be, at least `width` wide.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn menu(&self, id: &str, corner: Anchor, width: Pixels, tree: &Rc<Tree>, host: &Rc<dyn InputHost>, look: &Look, window: &Window, cx: &mut Context<InputWindow>) -> Option<AnyElement> {
        let menu = self.menu.as_ref().filter(|m| m.id == id)?;
        let t = look.t;
        let room = window.viewport_size();
        let high = (ITEMS * ITEM_HEIGHT + 2.0 * EDGE + 2.0).min(f32::from(room.height) - 2.0 * OFF).max(ITEM_HEIGHT);
        let items = items(tree, id)?;
        let ticks = items.iter().any(|i| i.chosen);
        let rows: Vec<AnyElement> = items
            .into_iter()
            .enumerate()
            .map(|(i, item)| {
                let at = menu.at.as_ref() == Some(&item.id);
                let (colour, under, border) = looks(&item, at, &t, look.accent);
                let keys: Hsla = if at || !item.enabled { colour } else { t.secondary.into() };
                let (tree, host, own) = (tree.clone(), host.clone(), item.id.clone());
                let tick = ticks.then(|| div().flex_none().w(px(16.0)).font_family(GLYPH_FONT).text_size(px(SMALL_FONT)).when(item.chosen, |d| d.child(SharedString::from(TICK))));
                div()
                    .id(ElementId::NamedInteger("ft-plugin-menu-item".into(), i as u64))
                    .relative()
                    .child(recorder(self.drawn.clone(), item_of(id, &item.id)))
                    .flex_none()
                    .h(px(ITEM_HEIGHT))
                    .px(px(9.0))
                    .border_1()
                    .border_color(border)
                    .bg(under)
                    .flex()
                    .items_center()
                    .gap(px(GAP))
                    .rounded(px(glass::ROW_RADIUS - EDGE))
                    .text_size(px(BODY_FONT))
                    .text_color(colour)
                    .whitespace_nowrap()
                    .when(item.enabled, |d| {
                        d.cursor_pointer()
                            // The mark goes with the pointer once it moves, as it does with the keys.
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if let Some(menu) = this.panel.menu.as_mut().filter(|m| m.at.as_ref() != Some(&own)) {
                                    (menu.at, menu.shown) = (Some(own.clone()), Some(i));
                                    cx.notify();
                                }
                            }))
                    })
                    .children(tick)
                    .child(div().flex_auto().min_w_0().overflow_hidden().text_ellipsis().child(one_line(&item.label)))
                    .children((!item.keys.is_empty()).then(|| div().flex_none().text_size(px(SMALL_FONT)).text_color(keys).child(SharedString::from(item.keys.clone()))))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if item.enabled {
                            this.panel.take_item(&item, &tree, &host, window, cx);
                            cx.notify();
                        }
                    }))
                    .into_any_element()
            })
            .collect();
        let shape = div()
            .id("ft-plugin-menu")
            .track_focus(&self.menu_focus)
            .occlude()
            .min_w(width)
            .max_w((room.width - px(2.0 * OFF)).max(width))
            .max_h(px(high))
            .overflow_y_scroll()
            .track_scroll(&menu.scroll)
            .flex()
            .flex_col()
            .p(px(EDGE))
            // It hides what it lies on, so its texts are read on the palette's own background.
            .bg(t.background)
            .border_1()
            .border_color(if t.high_contrast { t.edge } else { Hsla::from(t.secondary).opacity(0.35) })
            .rounded(px(glass::ROW_RADIUS))
            .when(!t.high_contrast, |d| d.shadow(vec![BoxShadow::new(px(0.0), px(4.0), t.shadow).blur_radius(px(14.0))]))
            .children(rows);
        Some(deferred(anchored().anchor(corner).snap_to_window_with_margin(px(OFF)).child(shape)).into_any_element())
    }
}

/// What a menu's item is recorded under.
pub(super) fn item_of(id: &str, item: &str) -> String {
    format!("{id}/menu/{item}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_pass_over_what_is_off() {
        let item = |id: &str, enabled| Item { id: id.into(), label: String::new(), keys: String::new(), enabled, danger: false, chosen: false };
        let all = [item("a", false), item("b", true), item("c", false), item("d", true), item("e", false)];
        let to = |at, key| moved(&all, at, key);
        assert_eq!([to(None, "home"), to(None, "end"), to(None, "up"), to(None, "down")], [Some(1), Some(3), Some(3), Some(1)]);
        assert_eq!([to(Some(1), "down"), to(Some(3), "down"), to(Some(3), "up"), to(Some(1), "up")], [Some(3), Some(3), Some(1), Some(1)]);
        assert_eq!(moved(&all[..1], None, "home"), None);
    }

    #[test]
    fn an_item_that_takes_something_away_warns_also_when_it_is_the_one() {
        use ft_actions_core::tools::Rgb;
        use ft_prefs_core::palette::{Palette, System, SystemColours};
        let item = |enabled, danger| Item { id: String::new(), label: String::new(), keys: String::new(), enabled, danger, chosen: false };
        let system = SystemColours { window: Rgb(0, 0, 0), window_text: Rgb(255, 255, 255), gray_text: Rgb(0, 255, 0), highlight: Rgb(0, 255, 255), highlight_text: Rgb(0, 0, 0) };
        for high_contrast in [None, Some(system)] {
            let prefs = ft_prefs_core::prefs::Prefs::default();
            let t = Theme::from(Palette::resolve(prefs.theme, prefs.accent, System { dark: false, high_contrast, transparency: false }));
            let warning = Hsla::from(t.warning);
            let of = |enabled, danger, at| looks(&item(enabled, danger), at, &t, t.accent.0);
            assert_eq!((of(true, true, false).0, of(true, true, true).0), (warning, warning));
            assert_eq!(of(true, true, true).2, warning, "it is marked");
            assert_eq!(of(true, false, true).1, t.accent.0);
            assert_eq!(of(false, true, true).0, Hsla::from(t.disabled));
        }
    }

    #[test]
    fn an_action_s_keys_are_written_as_on_the_keyboard() {
        assert_eq!(["ctrl+d", "ctrl+shift+c", "ctrl+1", ""].map(shown_keys), ["Ctrl+D", "Ctrl+Shift+C", "Ctrl+1", ""]);
    }
}
