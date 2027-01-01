//! The rows of a settings page as they are drawn and pressed, in GPUI's test window.

use super::*;
use std::cell::{Cell, RefCell};

use ft_plugin_core::blocks::{Click, Node};
use gpui::{Modifiers, TestAppContext, VisualTestContext};

const SWITCH: Id = 1;
const SEGMENTS: Id = 2;
const MENU: Id = 3;
const LIST: Id = 4;
const LOOKS: Id = 5;
const SECRET: Id = 6;
const KEYS: Id = 7;
const CLEAR: Id = 8;
const TEST: Id = 9;
const LINK: Id = 10;
const INFO: Id = 11;
const BACK: Id = 99;
const LEAD: Id = 98;

struct Page {
    items: RefCell<Vec<Item>>,
    title: Cell<&'static str>,
    search: Cell<&'static str>,
    bar: RefCell<Option<Bar>>,
    sheet: RefCell<Option<Sheet>>,
    visit: Cell<u32>,
    comes: Cell<Comes>,
    seek: RefCell<Option<(Sought, u32)>>,
    told: RefCell<Vec<Event>>,
}

impl CentreHost for Page {
    fn scene(&self) -> Rc<Scene> {
        Rc::new(Scene { items: self.items.borrow().clone(), title: self.title.get().into(), search: self.search.get().into(), lead: vec![Button::new(LEAD, "检查更新")], bar: self.bar.borrow().clone(), sheet: self.sheet.borrow().clone(), page: self.visit.get(), comes: self.comes.get(), seek: self.seek.borrow().clone(), ..Scene::default() })
    }

    fn event(&self, event: Event) {
        self.told.borrow_mut().push(event);
    }

    fn logo(&self, _: u32) -> Option<Picture> {
        Picture::from_premultiplied_bgra(1, 1, &[0, 0, 0, 255])
    }
}

impl Page {
    /// What was told since, but for where the keyboard is.
    fn told(&self) -> Vec<Event> {
        let told = std::mem::take(&mut *self.told.borrow_mut());
        told.into_iter().filter(|e| !matches!(e, Event::Focus(_) | Event::Blur(_))).collect()
    }
}

fn row(id: Id, set: Set) -> Setting {
    Setting { id, title: format!("第 {id} 行"), set, ..Setting::default() }
}

fn group(rows: Vec<Setting>) -> Item {
    Item::Group(Group { rows, ..Group::default() })
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

/// A strip with a button on it, as wide as it is given.
fn strip() -> Stage {
    let tree = Layout::new(60, Node::text("一行", Default::default()).click(Click::Open));
    Stage { place: Place::AboveInput, view: View::Layout { tree: Arc::new(tree), images: Arc::new([]), tint: Some((0.4, 0.5)) } }
}

fn gauge() -> Stage {
    let ring = ft_plugin_core::protocol::Ring { value: 64, ..Default::default() };
    let gauge = Gauge { plugin: "echo".into(), icon: None, rings: vec![ring], text: String::new(), badge: String::new(), glow: None, card: None, halo: None, others: Vec::new(), moving: None };
    Stage { place: Place::InputRow, view: View::Gauge(Box::new(gauge)) }
}

fn secret() -> Set {
    let field = Item::Field { id: SECRET, label: String::new(), value: String::new(), epoch: 0, placeholder: "key-…".into(), hint: String::new(), wide: false, limit: None };
    Set::Field { field: Box::new(field), masked: true, clears: true, short: false, buttons: Vec::new() }
}

/// One of each kind.
fn each() -> Vec<Setting> {
    vec![
        row(SWITCH, Set::Switch(true)),
        row(SEGMENTS, Set::Segments(words(&["1", "2", "3"]), Some(1))),
        row(MENU, Set::Menu("书房".into())),
        row(LIST, Set::Listed(words(&["甲", "乙"]), Some(0))),
        row(LOOKS, Set::Styles(vec![("一".into(), Some(gauge())), ("二".into(), None)], Some(0))),
        row(SECRET, secret()),
        row(KEYS, Set::Hotkey { keys: words(&["Ctrl", "K"]), says: "未设置".into(), recording: false, clears: true }),
        row(CLEAR, Set::Button { label: String::new(), danger: true, busy: false }),
        row(TEST, Set::Button { label: "检查".into(), danger: false, busy: false }),
        row(LINK, Set::Link("已填入".into(), Level::Warning)),
        row(INFO, Set::Info("3 次".into(), Level::Info)),
    ]
}

fn shown(cx: &mut TestAppContext, items: Vec<Item>) -> (Rc<Page>, gpui::Entity<Centre>, VisualTestContext) {
    cx.update(|cx| {
        crate::theme::install(cx);
        crate::text_field::bind_keys(cx);
    });
    let host = Rc::new(Page { items: RefCell::new(items), title: Cell::new("我的扩展"), search: Cell::default(), bar: RefCell::default(), sheet: RefCell::default(), visit: Cell::new(1), comes: Cell::default(), seek: RefCell::default(), told: RefCell::default() });
    let for_view = host.clone() as Rc<dyn CentreHost>;
    let window = cx.add_window(move |window, cx| Centre::new(for_view, window, cx));
    let view = window.root(cx).expect("the window's view");
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.simulate_resize(gpui::size(px(1000.0), px(1200.0)));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (host, view, cx)
}

fn again(view: &gpui::Entity<Centre>, cx: &mut VisualTestContext) {
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

fn at(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is not drawn"))
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let place = at(cx, selector).center();
    cx.simulate_click(place, Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn each_kind_of_row_tells_what_was_pressed(cx: &mut TestAppContext) {
    let (host, _view, mut cx) = shown(cx, vec![group(each())]);
    let pressed: [(&'static str, Event); 9] = [
        ("ft-item-1", Event::Click(SWITCH)),
        ("ft-option-2-2", Event::Choose(SEGMENTS, 2)),
        ("ft-option-4-1", Event::Choose(LIST, 1)),
        ("ft-option-5-1", Event::Choose(LOOKS, 1)),
        ("ft-cross-6", Event::Press(SECRET, 0)),
        ("ft-item-7", Event::Click(KEYS)),
        ("ft-item-8", Event::Click(CLEAR)),
        ("ft-item-9", Event::Click(TEST)),
        ("ft-item-10", Event::Click(LINK)),
    ];
    for (selector, event) in pressed {
        click(&mut cx, selector);
        assert_eq!(host.told(), [event], "{selector}");
    }
    click(&mut cx, "ft-cross-7");
    assert_eq!(host.told(), [Event::Press(KEYS, 0)], "and not the row under it");
    click(&mut cx, "ft-item-3");
    assert!(matches!(host.told()[..], [Event::Menu { id: MENU, row: 0, .. }]));
}

#[gpui::test]
fn what_is_off_is_drawn_and_not_pressed(cx: &mut TestAppContext) {
    let off = each().into_iter().map(|r| Setting { off: true, ..r }).collect();
    let (host, _view, mut cx) = shown(cx, vec![group(off)]);
    for selector in ["ft-option-2-2", "ft-option-4-1", "ft-option-5-1", "ft-item-9"] {
        click(&mut cx, selector);
    }
    for gone in ["ft-item-1", "ft-item-3", "ft-item-7", "ft-item-8", "ft-item-10", "ft-cross-6", "ft-cross-7"] {
        assert!(cx.debug_bounds(gone).is_none(), "{gone}");
    }
    assert_eq!(at(&mut cx, "ft-seen-6").size.width, px(FIELD_WIDTH), "its text stays in sight");
    click(&mut cx, "ft-seen-6");
    cx.simulate_input("typed");
    assert_eq!(host.told(), []);
}

/// The rows of a list that is off are there to be read; no press, key or drag does anything to them.
#[gpui::test]
fn a_list_that_is_off_is_only_read(cx: &mut TestAppContext) {
    let list = |off: bool| {
        let rows = ["one", "two", "three"].map(crate::centre::Row::plain).to_vec();
        let list = Item::List { id: 61, rows, selected: Some(0), visible: 3, two_lines: false, empty: String::new(), sortable: true };
        vec![group(vec![Setting { off, ..row(61, Set::List { list: Box::new(list), buttons: Vec::new() }) }])]
    };
    let (host, view, mut cx) = shown(cx, list(false));
    let act = |cx: &mut VisualTestContext| {
        let place = at(cx, "ft-item-61");
        let of = |part: f32| gpui::point(place.center().x, place.top() + place.size.height * part);
        cx.simulate_click(of(0.5), Modifiers::default());
        cx.simulate_keystrokes("end");
        cx.simulate_mouse_down(of(0.2), gpui::MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(of(0.4), gpui::MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(of(0.9), gpui::MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(of(0.9), gpui::MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
    };
    act(&mut cx);
    let told = host.told();
    assert!(told.contains(&Event::Select(61, 1)) && told.contains(&Event::Select(61, 2)) && told.iter().any(|e| matches!(e, Event::Dragged { id: 61, .. })), "{told:?}");
    *host.items.borrow_mut() = list(true);
    again(&view, &mut cx);
    act(&mut cx);
    assert_eq!(host.told(), []);
}

/// What is wrong with a row without a title is said under its buttons.
#[gpui::test]
fn buttons_without_a_title_say_what_is_wrong(cx: &mut TestAppContext) {
    let buttons = Set::Buttons(vec![crate::centre::Button::new(71, "Add")]);
    let (_host, _view, mut cx) = shown(cx, vec![group(vec![Setting { title: String::new(), warns: "No.".into(), ..row(70, buttons) }])]);
    let (button, says) = (at(&mut cx, "ft-item-71"), at(&mut cx, "ft-warns-70"));
    assert!(says.top() >= button.bottom() && says.size.height > px(0.0));
}

/// And what there is to say of them when nothing is wrong.
#[gpui::test]
fn buttons_without_a_title_say_what_they_are_for(cx: &mut TestAppContext) {
    let buttons = |id| Set::Buttons(vec![crate::centre::Button::new(id, "Add")]);
    let untitled = |id, detail: &str| Setting { title: String::new(), detail: detail.into(), ..row(id, buttons(id + 1)) };
    let (_host, _view, mut cx) = shown(cx, vec![group(vec![untitled(70, ""), row(75, Set::Switch(true)), untitled(80, "What it adds."), row(85, Set::Switch(true))])]);
    let mut under = |button, next| at(&mut cx, next).top() - at(&mut cx, button).bottom();
    let (bare, told) = (under("ft-item-71", "ft-item-75"), under("ft-item-81", "ft-item-85"));
    assert!(told > bare + px(8.0), "{told:?} {bare:?}");
}

/// The buttons of a row that is off tell nothing, whatever kind of row has them, and those of the same row turned on do.
#[gpui::test]
fn the_buttons_of_a_row_that_is_off_are_not_pressed(cx: &mut TestAppContext) {
    let button = |id| vec![crate::centre::Button::new(id, "Add")];
    let field = Item::Field { id: 74, label: String::new(), value: String::new(), epoch: 0, placeholder: String::new(), hint: String::new(), wide: false, limit: None };
    let list = Item::List { id: 76, rows: Vec::new(), selected: None, visible: 1, two_lines: false, empty: "None".into(), sortable: false };
    let rows = |off| {
        let rows = [
            row(70, Set::Buttons(button(71))),
            row(72, Set::Field { field: Box::new(field.clone()), masked: false, clears: false, short: false, buttons: button(73) }),
            row(75, Set::List { list: Box::new(list.clone()), buttons: button(77) }),
        ];
        vec![group(rows.into_iter().map(|r| Setting { off, ..r }).collect())]
    };
    let (host, view, mut cx) = shown(cx, rows(true));
    let pressed = |cx: &mut VisualTestContext| {
        for selector in ["ft-item-71", "ft-item-73", "ft-item-77"] {
            click(cx, selector);
        }
        host.told()
    };
    assert_eq!(pressed(&mut cx), []);
    assert!(![71, 73, 77].into_iter().any(|id| host.scene().has_button(id)), "nor from the keyboard");
    host.items.replace(rows(false));
    again(&view, &mut cx);
    assert_eq!(pressed(&mut cx), [Event::Click(71), Event::Click(73), Event::Click(77)]);
}

/// A number's field is short; a long text's has the line under the name.
#[gpui::test]
fn a_field_is_as_wide_as_what_goes_in_it(cx: &mut TestAppContext) {
    let field = |id: Id, short: bool, long: bool| {
        let field = Item::Field { id, label: String::new(), value: String::new(), epoch: 0, placeholder: String::new(), hint: String::new(), wide: long, limit: None };
        Setting { title: "Name".into(), ..row(id, Set::Field { field: Box::new(field), masked: false, clears: false, short, buttons: Vec::new() }) }
    };
    let (_host, _view, mut cx) = shown(cx, vec![group(vec![field(41, true, false), field(42, false, false), field(43, false, true)])]);
    let [number, text, long] = ["ft-item-41", "ft-item-42", "ft-item-43"].map(|s| at(&mut cx, s));
    assert_eq!((number.size.width, text.size.width), (px(SHORT_FIELD), px(FIELD_WIDTH)));
    assert_eq!(number.right(), text.right(), "both at the row's end");
    assert!(long.size.width > px(FIELD_WIDTH) && long.left() < text.left() && long.right() == text.right());
}

/// GPUI makes a click of Enter and of Space on what has the keyboard: the menu opens under the row, as if it was pressed there.
#[gpui::test]
fn a_menu_opens_from_the_keyboard(cx: &mut TestAppContext) {
    for key in ["enter", "space"] {
        let (host, _view, mut cx) = shown(cx, vec![group(vec![row(MENU, Set::Menu("书房".into()))])]);
        let place = at(&mut cx, "ft-item-3");
        let opened = (0..12).find_map(|_| {
            cx.simulate_keystrokes("tab");
            cx.simulate_keystrokes(key);
            cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse(key).expect("a key") });
            cx.run_until_parked();
            host.told().into_iter().find_map(|e| if let Event::Menu { id: MENU, row: 0, at } = e { Some(at) } else { None })
        });
        let scale = cx.update(|window, _| window.scale_factor());
        assert_eq!(opened, Some(super::roster::menu_at(place.bottom_left(), scale)), "{key}");
    }
}

/// The keyboard goes through the rows from the first to the last, and Space presses.
#[gpui::test]
fn the_keyboard_reaches_every_row(cx: &mut TestAppContext) {
    let (host, _view, mut cx) = shown(cx, vec![group(vec![row(SWITCH, Set::Switch(false)), row(SEGMENTS, Set::Segments(words(&["1", "2"]), None)), row(LINK, Set::Link(String::new(), Level::Info))])]);
    let mut told = Vec::new();
    for _ in 0..24 {
        cx.simulate_keystrokes("tab space");
        cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("space").expect("a key") });
        cx.run_until_parked();
        told.extend(host.told());
    }
    let first = |e: &Event| told.iter().position(|t| t == e).unwrap_or_else(|| panic!("{e:?} is not reached"));
    let order = [Event::Click(SWITCH), Event::Choose(SEGMENTS, 0), Event::Choose(SEGMENTS, 1), Event::Click(LINK)].map(|e| first(&e));
    assert!(order.is_sorted(), "{order:?}");
}

#[gpui::test]
fn a_secret_shows_no_letter_of_itself(cx: &mut TestAppContext) {
    let (host, view, mut cx) = shown(cx, vec![group(vec![row(SECRET, secret())])]);
    assert!(view.update(&mut cx, |v, cx| v.fields[&SECRET].field.read(cx).is_masked()));
    let cross = at(&mut cx, "ft-cross-6");
    cx.simulate_click(point(cross.left() - px(60.0), cross.center().y), Modifiers::default());
    cx.simulate_input("key-1");
    assert_eq!(host.told().last(), Some(&Event::Typed(SECRET, "key-1".into())));
}

/// The row that led to another page is gone with the keyboard on it: Esc still leads back, and Tab on.
#[gpui::test]
fn the_keyboard_is_not_lost_with_the_row_that_had_it(cx: &mut TestAppContext) {
    let (host, view, mut cx) = shown(cx, vec![group(vec![row(LINK, Set::Link(String::new(), Level::Info))])]);
    host.search.set("搜索");
    again(&view, &mut cx);
    click(&mut cx, "ft-item-10");
    *host.items.borrow_mut() = vec![group(vec![row(SWITCH, Set::Switch(true))])];
    host.visit.set(2);
    again(&view, &mut cx);
    host.told();
    cx.simulate_keystrokes("escape");
    assert_eq!(host.told(), [Event::Leave]);
    cx.simulate_keystrokes("tab");
    assert!(cx.update(|window, cx| window.focused(cx)).is_some_and(|f| view.update(&mut cx, |v, _| v.nowhere != f)));
}

/// A row that becomes a secret, or is one no more, has a field that shows as much.
#[gpui::test]
fn a_field_is_masked_as_its_row_says(cx: &mut TestAppContext) {
    let (host, view, mut cx) = shown(cx, vec![group(vec![row(SECRET, secret())])]);
    for on in [false, true] {
        let Set::Field { field, .. } = secret() else { panic!("no field") };
        *host.items.borrow_mut() = vec![group(vec![row(SECRET, Set::Field { field, masked: on, clears: false, short: false, buttons: Vec::new() })])];
        again(&view, &mut cx);
        assert_eq!(view.update(&mut cx, |v, cx| v.fields[&SECRET].field.read(cx).is_masked()), on);
    }
}

/// The stage lies over the rows' card, as wide as it, and nothing on it is pressed.
#[gpui::test]
fn a_stage_is_looked_at_only(cx: &mut TestAppContext) {
    for stage in [strip(), gauge()] {
        let with = Item::Group(Group { stage: Some(stage), rows: vec![row(LINK, Set::Link(String::new(), Level::Info))], note: "注".into(), warns: "不行".into(), ..Group::default() });
        let (host, _view, mut cx) = shown(cx, vec![with]);
        let (stage, link, warns) = (at(&mut cx, "ft-stage"), at(&mut cx, "ft-item-10"), at(&mut cx, "ft-group-warns"));
        assert!(stage.bottom() <= link.top() && link.bottom() <= warns.top() && stage.left() < link.left() && stage.right() > link.right());
        click(&mut cx, "ft-stage");
        cx.simulate_click(point(stage.left() + px(60.0), stage.top() + px(40.0)), Modifiers::default());
        assert_eq!(host.told(), []);
    }
}

/// The window drawn for its width is to scale and in the middle, and what is shown of a file in it grows with it.
#[gpui::test]
fn the_window_is_drawn_as_wide_as_was_chosen(cx: &mut TestAppContext) {
    let with = |wide: u32| {
        let stage = Some(Stage { place: Place::Plain, view: View::Sketch(Sketch::Wide(wide)) });
        vec![Item::Group(Group { stage, rows: vec![row(LINK, Set::Link(String::new(), Level::Info))], ..Group::default() })]
    };
    let (host, view, mut cx) = shown(cx, with(640));
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let mut seen = Vec::new();
    for wide in [640, 760, 860] {
        *host.items.borrow_mut() = with(wide);
        again(&view, &mut cx);
        let (stage, window, picture) = (at(&mut cx, "ft-stage"), at(&mut cx, "ft-sketch-window"), at(&mut cx, "ft-sketch-picture"));
        assert!((window.center().x - stage.center().x).abs() <= px(1.0), "{wide}: {window:?} in {stage:?}");
        assert!(window.contains(&picture.origin) && picture.bottom() < window.bottom() && picture.right() < window.right(), "{wide}: {picture:?} in {window:?}");
        seen.push((window.size.width, picture.size.width, picture.size.height));
    }
    for (narrow, wide) in [(0, 1), (1, 2)] {
        assert!(seen[narrow].0 < seen[wide].0 && seen[narrow].1 < seen[wide].1 && seen[narrow].2 < seen[wide].2, "{seen:?}");
    }
    assert!((seen[0].0 / seen[2].0 - 640.0 / 860.0).abs() < 0.01, "{seen:?}");
}

/// What moves is drawn again in time while it is in sight, and not once it is scrolled away or where nothing moves.
#[gpui::test]
fn what_moves_is_drawn_again_while_it_is_in_sight(cx: &mut TestAppContext) {
    let picture = Picture::from_premultiplied_bgra(1, 1, &[255; 4]).unwrap();
    let own = crate::moving::Moving { light: picture, dark: None, fps: 10 };
    let around = {
        let Stage { place, view: View::Gauge(g) } = gauge() else { unreachable!() };
        Stage { place, view: View::Gauge(Box::new(Gauge { moving: Some(own.clone()), ..*g })) }
    };
    for stage in [around, Stage { place: Place::Plain, view: View::Moving(own) }] {
        let with = Item::Group(Group { stage: Some(stage), rows: (0..60).map(|i| row(LINK + i, Set::Link(String::new(), Level::Info))).collect(), ..Group::default() });
        let (_host, view, mut cx) = shown(cx, vec![with]);
        let due = |cx: &mut VisualTestContext| view.update(cx, |v, _| v.rows.again.waits());
        let later = |cx: &mut VisualTestContext| {
            std::thread::sleep(Duration::from_millis(120));
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        };
        assert!(due(&mut cx));
        later(&mut cx);
        assert!(due(&mut cx), "and again");
        view.update(&mut cx, |v, cx| {
            v.scroll.set_offset(point(px(0.0), px(-900.0)));
            cx.notify();
        });
        later(&mut cx);
        later(&mut cx);
        assert!(!due(&mut cx), "scrolled away");
        view.update(&mut cx, |v, cx| {
            v.scroll.set_offset(point(px(0.0), px(0.0)));
            cx.notify();
        });
        cx.run_until_parked();
        assert!(due(&mut cx));
        cx.update(|_, cx| cx.set_reduce_motion(true));
        later(&mut cx);
        later(&mut cx);
        assert!(!due(&mut cx), "nothing moves");
        cx.update(|_, cx| cx.set_reduce_motion(false));
    }
}

/// Options too long to stand beside the row's name stand under it, inside the card.
#[gpui::test]
fn long_options_do_not_leave_the_card(cx: &mut TestAppContext) {
    let long = words(&["跟随系统的设置", "只在播放的时候", "从来不显示它们", "一直显示在上面"]);
    let (_host, _view, mut cx) = shown(cx, vec![group(vec![row(SEGMENTS, Set::Segments(long, Some(0))), row(LINK, Set::Link(String::new(), Level::Info))])]);
    let (first, last, link) = (at(&mut cx, "ft-option-2-0"), at(&mut cx, "ft-option-2-3"), at(&mut cx, "ft-item-10"));
    assert!(first.left() < link.left() + px(40.0) && last.right() < link.right(), "{first:?} {last:?} {link:?}");
    assert_eq!(first.size.width, last.size.width);
}

/// Options that are wider together than the card share it, and the last one is pressed as the others are.
#[gpui::test]
fn the_longest_options_share_the_card(cx: &mut TestAppContext) {
    let long = "这一项的名称比别的都要长得多得多，一行放不下五个".to_string();
    let (host, view, mut cx) = shown(cx, vec![group(vec![row(SEGMENTS, Set::Segments(vec![long; 5], Some(0))), row(LINK, Set::Link(String::new(), Level::Info))])]);
    for wide in [1000.0, MIN_SIZE.0] {
        cx.simulate_resize(gpui::size(px(wide), px(600.0)));
        again(&view, &mut cx);
        let (first, last, link) = (at(&mut cx, "ft-option-2-0"), at(&mut cx, "ft-option-2-4"), at(&mut cx, "ft-item-10"));
        assert!(first.left() >= link.left() && last.right() <= link.right() && last.size.height == first.size.height, "{first:?} {last:?} {link:?}");
        click(&mut cx, "ft-option-2-4");
        assert_eq!(host.told(), [Event::Choose(SEGMENTS, 4)]);
    }
}

/// A page below the first has a way back: its button, Alt+Left and the mouse's own.
#[gpui::test]
fn a_page_below_the_first_leads_back(cx: &mut TestAppContext) {
    let (host, view, mut cx) = shown(cx, vec![group(each())]);
    *host.bar.borrow_mut() = Some(Bar { back: Some((BACK, "echo".into())), title: "密钥".into(), picture: None });
    host.title.set("");
    host.visit.set(2);
    host.comes.set(Comes::Right);
    again(&view, &mut cx);
    assert!(cx.debug_bounds("ft-bar").is_some());
    click(&mut cx, "ft-item-99");
    assert_eq!(host.told(), [Event::Click(BACK)]);
    cx.simulate_keystrokes("alt-left");
    assert_eq!(host.told(), [Event::Click(BACK)]);
    let place = at(&mut cx, "ft-item-1").center();
    cx.simulate_mouse_down(place, MouseButton::Navigate(NavigationDirection::Back), Modifiers::default());
    assert_eq!(host.told(), [Event::Click(BACK)]);
    // Not from under a question.
    *host.sheet.borrow_mut() = Some(Sheet::Ask { picture: None, icon: None, title: "清空".into(), note: String::new(), texts: Vec::new(), buttons: vec![Button::new(LEAD, "取消")] });
    again(&view, &mut cx);
    cx.simulate_keystrokes("alt-left");
    cx.simulate_mouse_down(place, MouseButton::Navigate(NavigationDirection::Back), Modifiers::default());
    assert_eq!(host.told(), []);
}

/// The title and the buttons beside it stay where they are while the page is scrolled, and what the page is about takes the
/// title's place once its own head is gone.
#[gpui::test]
fn the_title_stays_over_a_page_that_is_scrolled(cx: &mut TestAppContext) {
    let (host, view, mut cx) = shown(cx, vec![group(each()), group(each().into_iter().map(|r| Setting { id: r.id + 50, ..r }).filter(|r| !matches!(r.set, Set::Field { .. })).collect())]);
    cx.simulate_resize(gpui::size(px(1000.0), px(500.0)));
    let first = at(&mut cx, "ft-item-1");
    *host.bar.borrow_mut() = Some(Bar { back: None, title: "Echo".into(), picture: None });
    again(&view, &mut cx);
    let (bar, row) = (at(&mut cx, "ft-bar"), at(&mut cx, "ft-item-1"));
    assert!(cx.debug_bounds("ft-bar-name").is_none() && bar.bottom() <= row.top());
    assert!((row.top() - first.top()).abs() < px(6.0), "the page stands where it stands without one: {row:?} {first:?}");
    view.update(&mut cx, |v, cx| {
        v.scroll.set_offset(point(px(0.0), px(-200.0)));
        cx.notify();
    });
    cx.run_until_parked();
    let name = at(&mut cx, "ft-bar-name");
    assert_eq!(at(&mut cx, "ft-bar"), bar);
    assert!(name.top() >= bar.top() && name.bottom() <= bar.bottom());
    click(&mut cx, "ft-item-98");
    assert_eq!(host.told(), [Event::Click(LEAD)], "under the name, and still there to press");
}

/// A knob goes once for each change, from where it stood, and a page that comes begins with its own.
#[test]
fn a_knob_moves_from_where_it_was() {
    let mut rows = Rows::default();
    assert_eq!([rows.turned(1, 0), rows.turned(1, 0), rows.turned(1, 1), rows.turned(1, 1), rows.turned(1, 0)], [(0, 0), (0, 0), (0, 1), (0, 1), (1, 2)]);
    rows.page_turned();
    assert_eq!(rows.turned(1, 1), (1, 0));
}

#[gpui::test]
fn the_program_s_own_kinds_of_row_tell_what_was_pressed(cx: &mut TestAppContext) {
    let colour = |label: &str, swatch| Opt { label: label.into(), swatch };
    let offer = |label: &str| Offer { label: label.into(), mark: "推荐".into(), cost: "约 1 MB".into(), text: "说明".into() };
    let list = Item::List { id: 25, rows: vec![Row::plain("一"), Row::plain("二")], selected: None, visible: 3, two_lines: false, empty: String::new(), sortable: true };
    let rows = vec![
        row(20, Set::Popup(words(&["甲", "乙"]), Some(1))),
        row(21, Set::Offers(vec![offer("快"), offer("慢")], Some(0))),
        row(22, Set::Swatches(vec![colour("蓝", Some((0, 0, 255))), colour("自定义", None)], Some(0))),
        row(23, Set::Buttons(vec![Button::new(30, "导出…"), Button::new(31, "导入…")])),
        Setting { undo: "恢复默认".into(), ..row(24, Set::Switch(true)) },
        row(26, Set::List { list: Box::new(list), buttons: vec![Button::new(32, "移除")] }),
        row(27, Set::Box("许可".into(), 3)),
    ];
    let (host, _view, mut cx) = shown(cx, vec![group(rows)]);
    let pressed: [(&'static str, Event); 7] = [
        ("ft-option-21-1", Event::Choose(21, 1)),
        ("ft-option-22-1", Event::Choose(22, 1)),
        ("ft-item-31", Event::Click(31)),
        ("ft-undo-24", Event::Press(24, 1)),
        ("ft-item-24", Event::Click(24)),
        ("ft-item-32", Event::Click(32)),
        ("ft-item-30", Event::Click(30)),
    ];
    for (selector, event) in pressed {
        click(&mut cx, selector);
        assert_eq!(host.told(), [event], "{selector}");
    }
    click(&mut cx, "ft-item-20");
    assert!(matches!(host.told()[..], [Event::Menu { id: 20, row: 0, .. }]), "the host puts up the menu");
    let list = at(&mut cx, "ft-item-25");
    cx.simulate_click(list.origin + gpui::point(px(30.0), px(ROW * 1.5)), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(host.told(), [Event::Select(25, 1)]);
}

#[gpui::test]
fn what_a_row_says_went_wrong_stands_on_it(cx: &mut TestAppContext) {
    let (_host, _view, mut cx) = shown(cx, vec![group(vec![Setting { warns: "没有保存".into(), ..row(SWITCH, Set::Switch(false)) }, row(LINK, Set::Link(String::new(), Level::Info))])]);
    let (says, whole) = (at(&mut cx, "ft-warns-1"), at(&mut cx, "ft-item-1"));
    assert!(whole.contains(&says.origin) && says.bottom() <= whole.bottom());
}

#[gpui::test]
fn the_row_looked_for_is_brought_into_sight_once(cx: &mut TestAppContext) {
    let rows = |n: Id| (0..60).map(|i| row(n + i, Set::Switch(false))).collect::<Vec<_>>();
    let (host, view, mut cx) = shown(cx, vec![group(rows(100))]);
    assert!(cx.debug_bounds("ft-sought").is_none());
    host.seek.replace(Some((Sought::Titled("第 155 行".into()), 1)));
    again(&view, &mut cx);
    again(&view, &mut cx);
    let there = at(&mut cx, "ft-sought");
    assert!(there.top() >= px(0.0) && there.bottom() <= px(1200.0), "{there:?}");
    view.update(&mut cx, |v, _| v.scroll.set_offset(gpui::point(px(0.0), px(0.0))));
    again(&view, &mut cx);
    assert_eq!(view.read_with(&cx, |v, _| v.scroll.offset().y), px(0.0), "the person scrolls away from it as they like");
    host.seek.replace(Some((Sought::Titled("第 155 行".into()), 2)));
    again(&view, &mut cx);
    assert!(view.read_with(&cx, |v, _| v.scroll.offset().y) < px(0.0), "looked for again");
}

/// What has no title of its own under a row comes along with it, as a report under its record.
#[gpui::test]
fn what_belongs_to_the_row_looked_for_comes_into_sight_with_it(cx: &mut TestAppContext) {
    let mut rows = (100..160).map(|i| row(i, Set::Switch(false))).collect::<Vec<_>>();
    for r in &mut rows[56..58] {
        r.title = String::new();
    }
    // Another of the same name comes before it.
    rows[3].title = rows[55].title.clone();
    let (host, view, mut cx) = shown(cx, vec![group(rows)]);
    host.seek.replace(Some((Sought::Row(155), 1)));
    again(&view, &mut cx);
    again(&view, &mut cx);
    let (there, last, next) = (at(&mut cx, "ft-sought"), at(&mut cx, "ft-item-157"), at(&mut cx, "ft-item-158"));
    let seen = view.read_with(&cx, |v, _| v.scroll.bounds());
    assert!(there.top() >= seen.top() && last.bottom() <= seen.bottom() && next.bottom() > seen.bottom(), "{there:?} {last:?} {next:?} {seen:?}");
}

/// The row looked for may come after the page that has it, as what is read from the disk does.
#[gpui::test]
fn a_row_that_comes_later_is_brought_into_sight_too(cx: &mut TestAppContext) {
    let rows = |to: Id| vec![group((100..to).map(|i| row(i, Set::Switch(false))).collect::<Vec<_>>())];
    let (host, view, mut cx) = shown(cx, rows(140));
    host.seek.replace(Some((Sought::Titled("第 155 行".into()), 1)));
    again(&view, &mut cx);
    assert_eq!(view.read_with(&cx, |v, _| v.scroll.offset().y), px(0.0));
    host.items.replace(rows(160));
    again(&view, &mut cx);
    again(&view, &mut cx);
    let there = at(&mut cx, "ft-sought");
    assert!(there.top() >= px(0.0) && there.bottom() <= px(1200.0), "{there:?}");
}

// ---- 运行状态

const MINUTE: Id = 50;
const KIND: Id = 51;
const NOW: Id = 52;

fn usage(chosen: Option<usize>, is_past: bool) -> Item {
    let share = |colour, name: &str, part| crate::centre::Share { colour, name: name.into(), value: "1.0 MB".into(), part };
    Item::Usage(Box::new(crate::centre::Usage {
        id: MINUTE,
        kinds: Some((KIND, words(&["内存", "处理器"]), 0)),
        total: "640 MB".into(),
        note: "实际占用".into(),
        shares: vec![share(Some(0), "主程序", 750), share(None, "其他", 250)],
        room: 30,
        bars: vec![Some(500), None, Some(1000)],
        chosen,
        is_past,
        peak: "最高 640 MB".into(),
        when: "现在".into(),
        back: chosen.map(|_| crate::centre::Button::new(NOW, "回到现在")),
    }))
}

/// K-489: a moment of the minute is chosen with the pointer and with the arrows, and left again. The bars stand at the end of
/// the minute, one that could not be read among them.
#[gpui::test]
fn a_moment_of_the_minute_is_chosen(cx: &mut TestAppContext) {
    let (host, view, mut cx) = shown(cx, vec![usage(None, false)]);
    let bar = |cx: &mut VisualTestContext, i: usize| cx.debug_bounds(Box::leak(format!("ft-minute-{MINUTE}-{i}").into_boxed_str())).expect("the bar is drawn");
    let (first, last) = (bar(&mut cx, 0), bar(&mut cx, 2));
    let all = cx.debug_bounds("ft-usage").unwrap();
    assert!(first.left() > all.center().x && last.right() < all.right(), "the newest is at the end");
    assert_eq!(first.size.height, last.size.height, "the whole height is pressed");
    let second = bar(&mut cx, 1);
    cx.simulate_click(second.center(), Modifiers::default());
    assert_eq!(host.told(), [Event::Choose(MINUTE, 1)]);
    // What is now may have been read after the last bar: then it is behind that one.
    for (chosen, is_past, keys) in [
        (None, false, [("left", 1), ("right", 2), ("home", 0), ("end", 2)]),
        (None, true, [("left", 2), ("right", 3), ("home", 0), ("end", 3)]),
        (Some(2), true, [("left", 1), ("right", 3), ("home", 0), ("end", 3)]),
        (Some(1), false, [("left", 0), ("right", 2), ("home", 0), ("end", 2)]),
    ] {
        *host.items.borrow_mut() = vec![usage(chosen, is_past)];
        again(&view, &mut cx);
        for (key, to) in keys {
            cx.simulate_keystrokes(key);
            assert_eq!(host.told(), [Event::Choose(MINUTE, to)], "{chosen:?} {is_past} {key}");
        }
    }
    let back = cx.debug_bounds(Box::leak(format!("ft-item-{NOW}").into_boxed_str())).expect("the way back is drawn");
    cx.simulate_click(back.center(), Modifiers::default());
    assert_eq!(host.told(), [Event::Click(NOW)]);
}

/// The knob stands where the number is between nothing and three times the limit, and nowhere while that is not judged.
#[gpui::test]
fn the_zones_show_where_it_stands(cx: &mut TestAppContext) {
    let zones = |at| Item::Zones(crate::centre::Zones { at, names: ["正常", "偏高", "不健康"].map(Into::into), borders: ["10 MB", "20 MB"].map(Into::into) });
    let verdict = Item::Verdict(crate::centre::Verdict { level: None, title: "不判断".into(), note: "刚启动".into() });
    let (host, view, mut cx) = shown(cx, vec![verdict, zones(Some((500, 1)))]);
    assert!(cx.debug_bounds("ft-verdict").is_some());
    let all = cx.debug_bounds("ft-zones").unwrap();
    let at = |host: &Rc<Page>, cx: &mut VisualTestContext, to| {
        *host.items.borrow_mut() = vec![zones(to)];
        again(&view, cx);
        cx.debug_bounds("ft-zones-at").map(|b| f32::from(b.center().x - all.center().x).round())
    };
    assert_eq!(at(&host, &mut cx, Some((500, 1))), Some(0.0));
    assert!(at(&host, &mut cx, Some((1000, 2))) > Some(200.0));
    assert!(at(&host, &mut cx, Some((5000, 2))) == at(&host, &mut cx, Some((1000, 2))), "never past the end");
    assert_eq!(at(&host, &mut cx, None), None);
}
