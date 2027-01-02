use super::*;

use gpui::{Modifiers, TestAppContext, VisualTestContext};

/// A page of cards: the large ones, what goes together, small ones and rows, as the store's is.
#[derive(Default)]
struct Front {
    many: Kept<usize>,
    shown: Kept<usize>,
    /// The page that tells of one shows instead.
    told_of: Kept<bool>,
    asks: Kept<bool>,
    told: RefCell<Vec<Event>>,
    /// The cards stand the other way round.
    back_to_front: Kept<bool>,
    no_small: Kept<bool>,
}

const BOARD_ID: Id = 50;
const ALL: Id = 51;
const SETS: Id = 52;
const SMALL: Id = 53;
const ROWS: Id = 54;

thread_local!(static PICTURES: RefCell<HashMap<usize, Picture>> = RefCell::default());

/// The same one each time it is asked for.
fn picture(i: usize) -> Picture {
    PICTURES.with(|p| p.borrow_mut().entry(i).or_insert_with(|| Picture::from_premultiplied_bgra(12, 9, &[90; 12 * 9 * 4]).unwrap()).clone())
}

/// With as much to say as a card may have.
fn tale(i: usize) -> Tale {
    let points = if i.is_multiple_of(2) { vec!["点".repeat(16); 3] } else { Vec::new() };
    Tale {
        key: format!("k{i}"),
        cover: Cover { picture: Some(picture(i)), ground: [0x15, 0x14, 0x2B], ink: [0xff; 3] },
        mark: "新功能".into(),
        fresh: i.is_multiple_of(2),
        when: "12 月 28 日 · 10.20.30".into(),
        title: "一二三四五六七八，一二三四五六七八".into(),
        line: "说".repeat(36),
        points,
        name: "名".repeat(20),
        end: Some(Act { label: "重新安装".into(), enabled: true, ..Act::default() }),
        more: "更新介绍".into(),
        ..Tale::default()
    }
}

impl CentreHost for Front {
    fn scene(&self) -> Rc<Scene> {
        let sheet = self.asks.get().then(|| Sheet::Ask { picture: None, icon: None, title: "装？".into(), note: String::new(), texts: Vec::new(), buttons: Vec::new() });
        let base = Scene { chip: "商店".into(), sheet, ..Scene::default() };
        if self.told_of.get() {
            let told = |shown: bool| Told { title: "题".repeat(14), text: "文".repeat(80), shown: shown.then(|| Some(picture(99))) };
            let items = vec![
                Item::Opening(Box::new(tale(0))),
                Item::Change([("以前".into(), "旧".repeat(40)), ("现在".into(), "新".repeat(40))]),
                Item::Told { title: "更新了什么".into(), told: vec![told(true), told(false)] },
                Item::Steps { title: "怎么用".into(), steps: vec!["步".repeat(30); 3] },
            ];
            return Rc::new(Scene { page: 1, back: true, items, ..base });
        }
        let set = |i: usize| Together { key: format!("s{i}"), title: "题".repeat(12), line: "说".repeat(24), ground: [0x0f, 0x4c, 0x63], ink: [0xff; 3], pictures: vec![None; 2 + 3 * i] };
        let mut tales: Vec<Tale> = (0..self.many.get()).map(tale).collect();
        if self.back_to_front.get() {
            tales.reverse();
        }
        let row = Ware { key: "row".into(), name: "名".into(), ..Ware::default() };
        let items = vec![
            Item::Board(Board { id: BOARD_ID, tales, shown: self.shown.get(), all: Some(Button::new(ALL, "全部新鲜事")) }),
            Item::Sets { id: SETS, sets: (0..3).map(set).collect() },
            Item::Tales { id: SMALL, title: "今天".into(), tales: (0..if self.no_small.get() { 0 } else { 5 }).map(tale).collect() },
            Item::Goods { id: ROWS, shelves: vec![Shelf { rows: vec![row], ..Shelf::default() }], empty: Vec::new() },
        ];
        Rc::new(Scene { search: "搜索".into(), items, ..base })
    }

    fn event(&self, event: Event) {
        if let Event::Choose(BOARD_ID, to) = event {
            self.shown.set(to);
        }
        self.told.borrow_mut().push(event);
    }

    fn logo(&self, _: u32) -> Option<Picture> {
        None
    }
}

impl Front {
    fn told(&self) -> Vec<Event> {
        let told = std::mem::take(&mut *self.told.borrow_mut());
        told.into_iter().filter(|e| !matches!(e, Event::Focus(_) | Event::Blur(_) | Event::Seen(..))).collect()
    }
}

type Shown = (Rc<Front>, Entity<Centre>, VisualTestContext);

fn front(cx: &mut TestAppContext, many: usize, (wide, high): (f32, f32)) -> Shown {
    cx.update(|cx| {
        crate::theme::install(cx);
        crate::text_field::bind_keys(cx);
    });
    let host = Rc::new(Front::default());
    host.many.set(many);
    let for_view = host.clone() as Rc<dyn CentreHost>;
    let window = cx.add_window(move |window, cx| Centre::new(for_view, window, cx));
    let view = window.root(cx).expect("the window's view");
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.simulate_resize(size(px(wide), px(high)));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    host.told();
    (host, view, cx)
}

fn redraw(view: &Entity<Centre>, cx: &mut VisualTestContext) {
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

/// So long later, the host having drawn what changed.
fn later(view: &Entity<Centre>, cx: &mut VisualTestContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
    redraw(view, cx);
}

fn at(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not drawn"))
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let at = at(cx, name).center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

/// The row's key the keyboard is on, with its list.
fn on_row(view: &Entity<Centre>, cx: &mut VisualTestContext) -> Option<(Id, String)> {
    view.update_in(cx, |this, window, _| this.heads.iter().find_map(|(id, heads)| heads.iter().find(|(_, f)| f.is_focused(window)).map(|(key, _)| (*id, key.clone()))))
}

#[gpui::test]
fn the_large_card_tells_its_parts_and_stays_on_the_page(cx: &mut TestAppContext) {
    let (host, view, mut cx) = front(cx, 10, (980.0, 4000.0));
    for (wide, high) in [(MIN_SIZE.0, None), (980.0, Some(300.0)), (1600.0, Some(300.0))] {
        cx.simulate_resize(size(px(wide), px(4000.0)));
        for shown in [0, 1] {
            host.shown.set(shown);
            redraw(&view, &mut cx);
            later(&view, &mut cx, 500);
            let card = at(&mut cx, "ft-board-50");
            assert!(card.left() >= px(NAV) && card.right() <= px(wide), "{wide}: {card:?}");
            assert!(high.is_none_or(|h| card.size.height == px(h)), "{wide}: {card:?}");
            let button = cx.debug_bounds(if shown == 0 { "ft-ware-act-50-0" } else { "ft-ware-act-50-1" }).unwrap();
            assert!(button.right() < card.right() && button.bottom() < card.bottom(), "{wide}: {button:?} in {card:?}");
        }
        host.told();
        click(&mut cx, "ft-ware-act-50-1");
        let words = at(&mut cx, "ft-board-50").origin + point(px(40.0), px(60.0));
        cx.simulate_click(words, Modifiers::default());
        click(&mut cx, "ft-item-51");
        click(&mut cx, "ft-set-52-2");
        click(&mut cx, "ft-tale-53-4");
        click(&mut cx, "ft-ware-act-53-3");
        click(&mut cx, "ft-spot-50-0");
        assert_eq!(host.told(), [Event::Press(BOARD_ID, 1), Event::Select(BOARD_ID, 1), Event::Click(ALL), Event::Select(SETS, 2), Event::Select(SMALL, 4), Event::Press(SMALL, 3), Event::Choose(BOARD_ID, 0)], "{wide}");
        for name in ["ft-spot-50-9", "ft-item-51", "ft-set-52-0", "ft-set-52-1", "ft-tale-53-0", "ft-tale-53-1"] {
            let bounds = at(&mut cx, name);
            assert!(bounds.left() >= px(NAV) && bounds.right() <= px(wide), "{wide}: {name} {bounds:?}");
        }
        assert_eq!(at(&mut cx, "ft-set-52-0").top() == at(&mut cx, "ft-set-52-1").top(), wide > 900.0, "{wide}");
        // The icons stand on the card, and it is low, with the longest words there may be and with more icons than fit.
        for (card, icons) in [("ft-set-52-0", "ft-set-icons-52-0"), ("ft-set-52-1", "ft-set-icons-52-1"), ("ft-set-52-2", "ft-set-icons-52-2")] {
            let (card, icons) = (at(&mut cx, card), at(&mut cx, icons));
            assert!(icons.right() < card.right() && icons.top() > card.top() && icons.bottom() < card.bottom(), "{wide}: {icons:?} in {card:?}");
            assert!(icons.size.width <= px(5.0 * SET_ICON + 16.0) && card.size.height < px(110.0), "{wide}: {icons:?} in {card:?}");
        }
        assert_eq!(at(&mut cx, "ft-tale-53-0").top() == at(&mut cx, "ft-tale-53-1").top(), wide > 900.0, "{wide}");
    }
}

/// The next card comes by itself, round and round, but not while somebody is at it, nor where nobody sees it.
#[gpui::test]
fn the_next_card_comes_when_nobody_is_at_it(cx: &mut TestAppContext) {
    let (host, view, mut cx) = front(cx, 3, (980.0, 640.0));
    let away = point(px(20.0), px(300.0));
    cx.simulate_mouse_move(away, None, Modifiers::default());
    let stays = |cx: &mut VisualTestContext, why: &str| {
        host.told();
        for _ in 0..3 {
            later(&view, cx, 5_000);
        }
        assert_eq!(host.told(), [], "{why}");
    };
    redraw(&view, &mut cx);
    for to in [1, 2, 0, 1] {
        later(&view, &mut cx, 4_900);
        assert_eq!(host.told(), [], "its time is not over");
        later(&view, &mut cx, 100);
        assert_eq!(host.told(), [Event::Choose(BOARD_ID, to)]);
    }
    // On its way it is beside its place.
    later(&view, &mut cx, 500);
    let button = at(&mut cx, "ft-ware-act-50-1").center();
    cx.simulate_mouse_move(button, None, Modifiers::default());
    stays(&mut cx, "the pointer is on the page");
    later(&view, &mut cx, 3_000);
    cx.simulate_mouse_move(away, None, Modifiers::default());
    later(&view, &mut cx, 4_900);
    assert_eq!(host.told(), [], "from when it left");
    later(&view, &mut cx, 100);
    assert_eq!(host.told(), [Event::Choose(BOARD_ID, 2)]);
    // It left the window without a stop beside the page: only the window knows.
    cx.simulate_mouse_move(button, None, Modifiers::default());
    stays(&mut cx, "the pointer is on the page again");
    view.update(&mut cx, |this, _| this.turns.inside = true);
    redraw(&view, &mut cx);
    later(&view, &mut cx, 5_000);
    assert_eq!(host.told(), [Event::Choose(BOARD_ID, 0)]);
    host.shown.set(2);
    redraw(&view, &mut cx);

    view.update_in(&mut cx, |this, window, cx| {
        let head = this.heads_of(BOARD_ID, std::iter::once(BOARD), cx)[0].1.clone();
        window.focus(&head, cx);
    });
    stays(&mut cx, "the keyboard is on the card");
    cx.simulate_keystrokes("right");
    redraw(&view, &mut cx);
    assert_eq!((host.told(), on_row(&view, &mut cx)), (vec![Event::Choose(BOARD_ID, 0)], Some((BOARD_ID, BOARD.to_string()))), "the keyboard stays on it");
    cx.simulate_keystrokes("left");
    redraw(&view, &mut cx);
    assert_eq!(host.told(), [Event::Choose(BOARD_ID, 2)], "round the start");
    cx.simulate_keystrokes("tab tab");
    redraw(&view, &mut cx);
    stays(&mut cx, "the keyboard is on the row under it");
    view.update_in(&mut cx, |this, window, cx| window.focus(&this.search.focus_handle(cx), cx));

    view.update(&mut cx, |this, _| this.scroll.set_offset(point(px(0.0), px(-320.0))));
    redraw(&view, &mut cx);
    stays(&mut cx, "it is scrolled away");
    view.update(&mut cx, |this, _| this.scroll.set_offset(point(px(0.0), px(0.0))));
    host.asks.set(true);
    redraw(&view, &mut cx);
    stays(&mut cx, "a question lies over it");
    host.asks.set(false);
    redraw(&view, &mut cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    stays(&mut cx, "nothing is to move");
    cx.update(|_, cx| cx.set_reduce_motion(false));
    redraw(&view, &mut cx);
    cx.deactivate_window();
    stays(&mut cx, "another window is in front");
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    later(&view, &mut cx, 5_000);
    assert_eq!(host.told(), [Event::Choose(BOARD_ID, 0)], "and it goes on");
    // The last shows where the list became shorter, and after it comes the first.
    host.many.set(2);
    host.shown.set(4);
    redraw(&view, &mut cx);
    later(&view, &mut cx, 5_000);
    assert_eq!(host.told(), [Event::Choose(BOARD_ID, 0)]);
    host.many.set(1);
    redraw(&view, &mut cx);
    stays(&mut cx, "there is no other");
    assert!(cx.debug_bounds("ft-spot-50-0").is_none());
    host.many.set(0);
    redraw(&view, &mut cx);
    assert!(cx.debug_bounds("ft-board-50").is_none() && cx.debug_bounds("ft-item-51").is_some(), "what is new without a card is still led to");
}

/// A card slides in and the one before out; then that one is gone, and its picture with it. Where nothing is to move it is
/// there at once.
#[gpui::test]
fn a_card_slides_in_once(cx: &mut TestAppContext) {
    let (host, view, mut cx) = front(cx, 4, (980.0, 640.0));
    redraw(&view, &mut cx);
    let place = at(&mut cx, "ft-board-50");
    let came = |view: &Entity<Centre>, cx: &mut VisualTestContext| view.update(cx, |this, _| this.turns.came.clone().map(|(from, forward, _)| (from, forward)));
    host.shown.set(1);
    redraw(&view, &mut cx);
    assert_eq!(came(&view, &mut cx), Some((tale(0).key, true)));
    // In a list that comes meanwhile with another order it is still that one, and not the one that is in its place.
    host.back_to_front.set(true);
    host.shown.set(2);
    redraw(&view, &mut cx);
    assert_eq!(came(&view, &mut cx), Some((tale(0).key, true)));
    let sizes = |view: &Entity<Centre>, cx: &mut VisualTestContext, i| view.update(cx, |this, _| this.covers.before.keys().filter(|(id, ..)| *id == picture(i).0.id).count());
    assert_eq!((sizes(&view, &mut cx, 0), sizes(&view, &mut cx, 1), sizes(&view, &mut cx, 2)), (2, 2, 1), "large too, and not only among the small ones");
    host.back_to_front.set(false);
    host.shown.set(1);
    later(&view, &mut cx, 500);
    assert_eq!((came(&view, &mut cx), at(&mut cx, "ft-board-50")), (None, place));
    let covers = view.update(&mut cx, |this, _| this.covers.before.len());
    host.shown.set(2);
    redraw(&view, &mut cx);
    later(&view, &mut cx, 500);
    assert_eq!(view.update(&mut cx, |this, _| this.covers.before.len()), covers, "as many pictures as before");
    cx.update(|_, cx| cx.set_reduce_motion(true));
    host.shown.set(0);
    redraw(&view, &mut cx);
    assert_eq!((came(&view, &mut cx), at(&mut cx, "ft-board-50")), (None, place));
    // Shown again after another page, it is there as it was.
    cx.update(|_, cx| cx.set_reduce_motion(false));
    host.told_of.set(true);
    redraw(&view, &mut cx);
    host.shown.set(3);
    host.told_of.set(false);
    redraw(&view, &mut cx);
    assert_eq!(came(&view, &mut cx), None);
}

/// The arrows go from the box through all that is on the page and back, a list after the other.
#[gpui::test]
fn the_arrows_go_through_all_of_the_page(cx: &mut TestAppContext) {
    let (_host, view, mut cx) = front(cx, 3, (980.0, 640.0));
    view.update_in(&mut cx, |this, window, cx| window.focus(&this.search.focus_handle(cx), cx));
    let keys = [("down", BOARD_ID, BOARD), ("down", SETS, "s0"), ("right", SETS, "s1"), ("down", SETS, "s2"), ("down", SMALL, "k0"), ("down", SMALL, "k2"), ("down", SMALL, "k4"), ("down", ROWS, "row"), ("down", ROWS, "row"), ("up", SMALL, "k4"), ("home", SMALL, "k0"), ("up", SETS, "s2"), ("home", SETS, "s0"), ("up", BOARD_ID, BOARD)];
    for (key, id, row) in keys {
        cx.simulate_keystrokes(key);
        redraw(&view, &mut cx);
        redraw(&view, &mut cx);
        assert_eq!(on_row(&view, &mut cx), Some((id, row.to_string())), "{key}");
    }
    assert!(at(&mut cx, "ft-board-50").top() > px(0.0), "brought into sight");
    cx.simulate_keystrokes("up");
    assert!(view.update_in(&mut cx, |this, window, cx| this.search.focus_handle(cx).is_focused(window)));
}

/// The small cards that come near are told, and those that go.
#[gpui::test]
fn the_cards_in_sight_are_told(cx: &mut TestAppContext) {
    let (host, view, mut cx) = front(cx, 0, (980.0, 420.0));
    let seen = |host: &Front| {
        let mut seen: Vec<(usize, bool)> = std::mem::take(&mut *host.told.borrow_mut()).into_iter().filter_map(|e| if let Event::Seen(SMALL, i, sees) = e { Some((i, sees)) } else { None }).collect();
        seen.sort_unstable();
        seen
    };
    seen(&host);
    redraw(&view, &mut cx);
    assert_eq!(seen(&host), [], "once");
    view.update(&mut cx, |this, _| this.scroll.set_offset(point(px(0.0), px(-4_000.0))));
    redraw(&view, &mut cx);
    redraw(&view, &mut cx);
    let now = seen(&host);
    assert!(now.contains(&(4, true)), "{now:?}");
    // Gone from the page, they are out of sight; there again, they are told again.
    host.no_small.set(true);
    redraw(&view, &mut cx);
    let gone = seen(&host);
    assert!(gone.contains(&(4, false)) && gone.iter().all(|(_, sees)| !sees), "{gone:?}");
    host.no_small.set(false);
    redraw(&view, &mut cx);
    redraw(&view, &mut cx);
    assert!(seen(&host).iter().any(|(_, sees)| *sees));
    host.told_of.set(true);
    redraw(&view, &mut cx);
    host.told_of.set(false);
    redraw(&view, &mut cx);
    redraw(&view, &mut cx);
    assert!(seen(&host).iter().any(|(_, sees)| *sees), "told anew when the page is back");
}

/// The page that tells of a feature keeps within the window however much it says.
#[gpui::test]
fn what_is_told_stays_on_the_page(cx: &mut TestAppContext) {
    let (host, view, mut cx) = front(cx, 0, (980.0, 2600.0));
    host.told_of.set(true);
    for (wide, two) in [(MIN_SIZE.0, false), (980.0, true)] {
        cx.simulate_resize(size(px(wide), px(2600.0)));
        redraw(&view, &mut cx);
        for name in ["ft-opening", "ft-change-0", "ft-change-1", "ft-told-0", "ft-told-1", "ft-told-shot-0", "ft-step-0", "ft-step-2"] {
            let bounds = at(&mut cx, name);
            assert!(bounds.left() >= px(NAV) && bounds.right() <= px(wide - 20.0), "{wide}: {name} {bounds:?}");
        }
        assert_eq!(at(&mut cx, "ft-change-0").top() == at(&mut cx, "ft-change-1").top(), two);
        assert_eq!(at(&mut cx, "ft-step-0").top() == at(&mut cx, "ft-step-2").top(), two);
    }
}

#[test]
fn the_next_card_comes_from_the_right_round_the_end_too() {
    for (from, to, many, comes) in [(0, 1, 5, true), (3, 1, 5, false), (4, 0, 5, true), (0, 4, 5, false), (1, 4, 5, true), (0, 1, 2, true), (1, 0, 2, true), (0, 2, 3, false)] {
        assert_eq!(forward(from, to, many), comes, "{from} to {to} of {many}");
    }
}

#[test]
fn a_card_counts_the_icons_it_has_no_room_for() {
    assert_eq!([2, 5, 6, 8].map(icons_drawn), [(2, 0), (5, 0), (4, 2), (4, 4)]);
}

#[test]
fn a_title_has_its_clauses_on_two_lines() {
    assert_eq!(clauses("拖进来，就认得是哪台主机"), ["拖进来，", "就认得是哪台主机"]);
    assert_eq!(clauses("经典游戏"), ["经典游戏"]);
    assert_eq!(title_size("拖进来，就认得是哪台主机", 300.0), TITLE);
    assert_eq!(title_size("Drop a game in, and it finds its console", 230.0), TITLE_LONG);
}

#[test]
fn what_is_on_a_card_has_its_colours_but_under_high_contrast() {
    let look = Look::of(crate::theme::tests_theme());
    let on_card = on(&look, [0x15, 0x14, 0x2B], [0xff; 3]).t;
    assert_eq!((on_card.background, on_card.text, on_card.selected_text), (colour([0x15, 0x14, 0x2B]), colour([0xff; 3]), colour([0x15, 0x14, 0x2B])));
    let high = Look { t: Theme { high_contrast: true, ..look.t }, ..look };
    assert_eq!(on(&high, [0x15, 0x14, 0x2B], [0xff; 3]).t, high.t);
}
