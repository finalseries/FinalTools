use std::cell::RefCell;

use ft_plugin_core::strip::{Amount, Choice, Item, ItemButton, Line, Progress, STEPS};
use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext};

use super::*;

struct Fake {
    shown: RefCell<Option<Shown>>,
    events: RefCell<Vec<StripEvent>>,
    says: RefCell<Option<Says>>,
    folds: Cell<Option<f32>>,
    list: Cell<bool>,
    moves: Cell<bool>,
}

impl StripHost for Fake {
    fn says(&self) -> Option<Says> {
        self.says.borrow().clone()
    }
    fn folds(&self) -> Option<f32> {
        self.folds.get()
    }
    fn shown(&self) -> Option<Shown> {
        self.shown.borrow().clone()
    }
    fn list_open(&self) -> bool {
        self.list.get()
    }
    fn still(&self) -> bool {
        !self.moves.get()
    }
    fn event(&self, event: StripEvent) {
        self.events.borrow_mut().push(event);
    }
}

impl Fake {
    fn acts(&self) -> Vec<Act> {
        self.events.borrow_mut().drain(..).filter_map(|e| if let StripEvent::Did { act, .. } = e { Some(act) } else { None }).collect()
    }
}

fn song() -> Strip {
    let button = |id: &str, icon, strong| Button { id: id.into(), icon, label: format!("按{id}"), strong, enabled: true };
    let line = |at, text: &str| Line { at, text: text.into(), ..Line::default() };
    let item = |id: &str, on: bool| Item {
        id: id.into(),
        title: format!("音箱{id}"),
        on,
        amount: on.then(|| Amount { value: 500, text: "50".into() }),
        buttons: vec![ItemButton { id: "go".into(), label: "转到这里".into() }],
        ..Item::default()
    };
    Strip {
        title: "琥珀色黄昏".into(),
        detail: "林予晴".into(),
        text: "专辑".into(),
        lines: vec![line(2_000, "第一句"), line(4_000, "第二句")],
        progress: Some(Progress { at: 0, of: 100_000, moves: true, seeks: true }),
        choice: Some(Choice { label: "客厅".into(), title: "音箱".into(), items: vec![item("a", true), item("b", false)] }),
        buttons: vec![button("back", Icon::Previous, false), button("play", Icon::Pause, true), button("next", Icon::Next, false)],
        ..Strip::default()
    }
}

fn host(cx: &TestAppContext, strip: Strip) -> Rc<Fake> {
    let came = cx.executor().now();
    Rc::new(Fake { shown: RefCell::new(Some(Shown { plugin: "roon".into(), picture: None, images:Arc::default(), tint: None, strip: Arc::new(strip), came })), events: RefCell::default(), says: RefCell::default(), folds: Cell::default(), list: Cell::default(), moves: Cell::default() })
}

fn strip_window<'a>(cx: &'a mut TestAppContext, host: &Rc<Fake>, width: f32) -> (gpui::Entity<StripWindow>, &'a mut VisualTestContext) {
    cx.update(crate::theme::install);
    let of = host.clone();
    let (view, cx) = cx.add_window_view(|_, _| StripWindow::new(of, Rc::default()));
    cx.simulate_resize(size(px(width), px(INITIAL_HEIGHT)));
    cx.run_until_parked();
    (view, cx)
}

#[test]
fn a_clock_has_hours_only_from_an_hour_on() {
    assert_eq!([0, 59_999, 61_000, 3_600_000, 86_400_000].map(clock), ["0:00", "0:59", "1:01", "1:00:00", "24:00:00"]);
}

#[gpui::test]
fn the_second_line_and_the_progress_go_on_by_themselves(cx: &mut TestAppContext) {
    let host = host(cx, song());
    let (view, cx) = strip_window(cx, &host, 640.0);
    let line = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.line.1.to_string());
    assert_eq!(line(cx), "专辑");
    let mut seen = Vec::new();
    for _ in 0..50 {
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        seen.push(line(cx));
    }
    seen.dedup();
    assert_eq!(seen, ["专辑", "第一句", "第二句"]);
    // Paused, nothing goes on.
    let mut paused = song();
    paused.progress = Some(Progress { at: 2_500, moves: false, ..paused.progress.unwrap() });
    let now = Shown { strip: Arc::new(paused), came: cx.executor().now(), ..host.shown.borrow().clone().unwrap() };
    *host.shown.borrow_mut() = Some(now);
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    assert_eq!(line(cx), "第一句");
}

#[gpui::test]
fn each_press_is_told_with_the_plug_in_it_is_for(cx: &mut TestAppContext) {
    let mut song = song();
    song.buttons[0].enabled = false;
    let host = host(cx, song);
    let (_, cx) = strip_window(cx, &host, 640.0);
    assert_eq!(cx.debug_bounds("ft-strip-title").unwrap().left(), cx.debug_bounds("ft-strip-picture").unwrap().right() + px(12.));
    for name in ["ft-strip-back", "ft-strip-play", "ft-strip-next", "ft-strip-choice", "ft-strip-picture", "ft-strip-meta", "ft-strip-expand"] {
        let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("{name}")).center();
        cx.simulate_click(at, Modifiers::none());
    }
    let did = |b: &str| StripEvent::Did { plugin: "roon".into(), act: Act::Pressed { button: b.into() } };
    let opened = || StripEvent::Opened("roon".into());
    assert_eq!(*host.events.borrow(), [did("play"), did("next"), StripEvent::ListToggled, opened(), opened(), opened()]);
}

#[gpui::test]
fn a_button_says_what_it_does_while_the_pointer_is_on_it(cx: &mut TestAppContext) {
    let host = host(cx, song());
    let (view, cx) = strip_window(cx, &host, 640.0);
    let at = cx.debug_bounds("ft-strip-next").unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    let over = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.over.clone());
    assert_eq!(over(cx).as_deref(), Some("ft-strip-next"));
    let away = cx.debug_bounds("ft-strip-title").unwrap().center();
    cx.simulate_mouse_move(away, None, Modifiers::none());
    assert_eq!(over(cx), None);
    // Called something else under the pointer it still goes with it, and with the button.
    cx.simulate_mouse_move(at, None, Modifiers::none());
    let mut other = song();
    other.buttons[2].label = "别的".into();
    show(&host, &view, cx, other);
    assert_eq!(over(cx).as_deref(), Some("ft-strip-next"));
    cx.simulate_mouse_move(away, None, Modifiers::none());
    assert_eq!(over(cx), None);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    let mut fewer = song();
    fewer.buttons.clear();
    show(&host, &view, cx, fewer);
    assert_eq!(over(cx), None);
}

/// The plug-in sent this now.
fn show<V: Render>(host: &Rc<Fake>, view: &gpui::Entity<V>, cx: &mut VisualTestContext, strip: Strip) {
    let next = Shown { strip: Arc::new(strip), came: cx.executor().now(), ..host.shown.borrow().clone().unwrap() };
    *host.shown.borrow_mut() = Some(next);
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

#[gpui::test]
fn a_song_that_changes_sooner_does_not_wait_for_the_one_before(cx: &mut TestAppContext) {
    let far = Strip { lines: vec![Line { at: 60_000, text: "很久以后".into(), ..Line::default() }], progress: Some(Progress { moves: true, ..Progress::default() }), ..song() };
    let host = host(cx, far);
    let (view, cx) = strip_window(cx, &host, 640.0);
    show(&host, &view, cx, song());
    cx.executor().advance_clock(Duration::from_millis(2_100));
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |v, _| v.line.1.to_string()), "第一句");
}

#[gpui::test]
fn nothing_is_drawn_any_more_once_it_is_at_its_end(cx: &mut TestAppContext) {
    let late = Strip { lines: vec![Line { at: 3_001, text: "太晚".into(), ..Line::default() }], progress: Some(Progress { of: 3_000, moves: true, ..Progress::default() }), ..song() };
    let host = host(cx, late);
    let (view, cx) = strip_window(cx, &host, 640.0);
    for _ in 0..10 {
        cx.executor().advance_clock(Duration::from_millis(500));
        cx.run_until_parked();
    }
    assert_eq!(view.read_with(cx, |v, _| (v.due.is_none(), v.line.1.to_string())), (true, "专辑".to_string()));
}

#[gpui::test]
fn a_bar_that_is_held_is_let_go_of_when_something_else_plays(cx: &mut TestAppContext) {
    let host = host(cx, song());
    let (view, cx) = strip_window(cx, &host, 640.0);
    let bar = cx.debug_bounds("ft-strip-progress").unwrap();
    let half = bar.center();
    let next = || Strip { title: "下一首".into(), progress: Some(Progress { of: 200_000, ..song().progress.unwrap() }), ..song() };
    cx.simulate_mouse_down(half, MouseButton::Left, Modifiers::none());
    show(&host, &view, cx, next());
    cx.simulate_mouse_up(half, MouseButton::Left, Modifiers::none());
    assert_eq!(host.acts(), []);
    // Nor when it is let go before that was drawn. The same song told again takes nothing out of the hand.
    show(&host, &view, cx, song());
    cx.simulate_mouse_down(half, MouseButton::Left, Modifiers::none());
    show(&host, &view, cx, song());
    host.shown.borrow_mut().as_mut().unwrap().strip = Arc::new(next());
    cx.simulate_mouse_up(half, MouseButton::Left, Modifiers::none());
    assert_eq!(host.acts(), []);
    show(&host, &view, cx, song());
    cx.simulate_mouse_down(half, MouseButton::Left, Modifiers::none());
    show(&host, &view, cx, song());
    cx.simulate_mouse_up(half, MouseButton::Left, Modifiers::none());
    assert_eq!(host.acts().len(), 1);
}

#[gpui::test]
fn the_progress_is_told_once_where_it_is_let_go_and_goes_on_from_there(cx: &mut TestAppContext) {
    let host = host(cx, song());
    let (view, cx) = strip_window(cx, &host, 640.0);
    let bar = cx.debug_bounds("ft-strip-progress").unwrap();
    let x = |part: f32| point(bar.left() + bar.size.width * part, bar.center().y);
    let at = |cx: &mut VisualTestContext| {
        let now = cx.executor().now();
        view.read_with(cx, |v, _| v.at(&host.shown.borrow().clone().unwrap(), now))
    };
    cx.simulate_mouse_down(x(0.2), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(point(x(0.5).x, px(400.0)), Some(MouseButton::Left), Modifiers::none());
    assert_eq!((at(cx), host.acts()), (50_000, vec![]), "it follows the pointer, out of the window too");
    cx.simulate_mouse_up(point(x(0.75).x, px(400.0)), MouseButton::Left, Modifiers::none());
    assert_eq!(host.acts(), [Act::Sought { at: 75_000 }]);
    cx.executor().advance_clock(Duration::from_secs(1));
    assert_eq!(at(cx), 76_000);
    // The plug-in's word counts again with the next strip.
    let next = Shown { came: cx.executor().now(), ..host.shown.borrow().clone().unwrap() };
    *host.shown.borrow_mut() = Some(next);
    assert_eq!(at(cx), 0);
}

#[gpui::test]
fn one_without_an_end_has_no_bar_and_a_long_title_leaves_the_buttons_their_room(cx: &mut TestAppContext) {
    let long = Strip { title: "很长的标题".repeat(40), detail: "很长的名字".repeat(40), text: "很长的一行".repeat(40), note: "直播".into(), lines: vec![], progress: Some(Progress { moves: true, ..Progress::default() }), ..song() };
    let host = host(cx, long);
    for width in [640.0, 420.0] {
        let (_, cx) = strip_window(cx, &host, width);
        assert!(cx.debug_bounds("ft-strip-progress").is_none() && cx.debug_bounds("ft-strip-note").is_some());
        let expand = cx.debug_bounds("ft-strip-expand").unwrap();
        assert!(expand.right() <= px(width) && expand.size.width == px(BUTTON), "{expand:?}");
        let (title, detail, choice) = (cx.debug_bounds("ft-strip-title").unwrap(), cx.debug_bounds("ft-strip-detail").unwrap(), cx.debug_bounds("ft-strip-choice").unwrap());
        assert!(title.right() <= detail.left() && detail.right() <= choice.left(), "{title:?} {detail:?} {choice:?}");
        assert!(title.size.width > detail.size.width);
    }
}

#[gpui::test]
fn the_list_offers_what_there_is_and_tells_an_amount_as_it_moves(cx: &mut TestAppContext) {
    let host = host(cx, song());
    cx.update(crate::theme::install);
    let of = host.clone();
    let (view, cx) = cx.add_window_view(|_, _| list::ListWindow::new(of, Rc::default()));
    let height = list_height(host.shown.borrow().as_ref().unwrap().strip.choice.as_ref().unwrap());
    cx.simulate_resize(size(px(LIST_WIDTH), px(height)));
    cx.run_until_parked();
    let last = cx.debug_bounds("ft-strip-b-go").unwrap();
    assert!(last.bottom() < px(height), "all of it is seen without scrolling: {last:?} in {height}");
    cx.simulate_click(last.center(), Modifiers::none());
    assert_eq!(host.acts(), [Act::ItemPressed { item: "b".into(), button: "go".into() }]);
    assert!(cx.debug_bounds("ft-strip-amount-b").is_none());
    let bar = cx.debug_bounds("ft-strip-amount-a").unwrap();
    let x = |part: f32| point(bar.left() + bar.size.width * part, bar.center().y);
    cx.simulate_mouse_down(x(0.0), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(x(1.0), Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(x(1.0), MouseButton::Left, Modifiers::none());
    let set = |value, done| Act::ItemSet { item: "a".into(), value, done };
    assert_eq!(host.acts(), [set(0, false), set(STEPS, false), set(STEPS, true)]);
    drop(view);
}

#[test]
fn a_long_list_scrolls() {
    let of = |n: usize| list_height(&Choice { label: "a".into(), title: String::new(), items: (0..n).map(|k| Item { id: k.to_string(), title: "a".into(), ..Item::default() }).collect() });
    assert!(of(0) > 0.0 && of(1) < of(2) && of(2) < of(5));
    assert_eq!(of(20), of(64));
}

#[gpui::test]
fn long_words_leave_every_button_in_the_list_and_bars_that_went_are_forgotten(cx: &mut TestAppContext) {
    let long = |id: &str| ItemButton { id: id.into(), label: "很长".repeat(16) };
    let item = |id: &str| Item { id: id.into(), title: "很长的名字".repeat(9), amount: Some(Amount { value: 1, text: String::new() }), buttons: vec![long("x"), long("y")], ..Item::default() };
    let with = |id: &str| Strip { choice: Some(Choice { items: vec![item(id)], ..song().choice.unwrap() }), ..song() };
    let host = host(cx, with("a"));
    cx.update(crate::theme::install);
    let of = host.clone();
    let (view, cx) = cx.add_window_view(|_, _| list::ListWindow::new(of, Rc::default()));
    cx.simulate_resize(size(px(LIST_WIDTH), px(200.0)));
    cx.run_until_parked();
    let (x, y) = (cx.debug_bounds("ft-strip-a-x").unwrap(), cx.debug_bounds("ft-strip-a-y").unwrap());
    assert!(x.left() > px(40.0) && x.right() <= y.left() && y.right() < px(LIST_WIDTH - 10.0), "{x:?} {y:?}");
    for id in ["b", "c"] {
        show(&host, &view, cx, with(id));
    }
    assert_eq!(view.read_with(cx, |v, _| v.bars()), ["c"]);
}

/// Half gone, what is on the strip is where it was, cut off from above; and each frame is told.
#[gpui::test]
fn a_strip_that_folds_keeps_what_is_on_it_in_its_place(cx: &mut TestAppContext) {
    let host = host(cx, song());
    let (_, cx) = strip_window(cx, &host, 640.0);
    let under = |cx: &mut VisualTestContext, high: f32| px(high) - cx.debug_bounds("ft-strip-picture").unwrap().bottom();
    let was = under(cx, INITIAL_HEIGHT);
    assert!(!host.events.borrow().contains(&StripEvent::Frame));
    host.folds.set(Some(0.5));
    cx.simulate_resize(size(px(640.0), px(INITIAL_HEIGHT / 2.0)));
    cx.run_until_parked();
    assert_eq!(under(cx, INITIAL_HEIGHT / 2.0), was);
    cx.update(|window, cx| window.simulate_next_frame(cx));
    assert!(host.events.borrow().contains(&StripEvent::Frame));
}

/// Everything a gauge says fits the window made for it, one line under another; the host is asked again and again whether
/// the pointer is still there.
#[gpui::test]
fn a_gauge_s_card_is_as_high_as_what_it_says(cx: &mut TestAppContext) {
    use crate::gauge::Gauge;
    use ft_plugin_core::protocol::{GaugeCard, GaugeLine, Ring};
    let line = |note: &str, ring: bool| GaugeLine { left: "本周".into(), right: "61%".into(), ring: ring.then_some(Ring { value: 61, mark: Some(40), ..Ring::default() }), note: note.into() };
    let cards = [
        GaugeCard { title: "Claude".into(), ..GaugeCard::default() },
        GaugeCard { title: "Claude".into(), subtitle: "a@example.com".into(), lines: vec![line("周四 2:00 重置", true), line("", false)], foot: "18:05 查到".into() },
        GaugeCard { title: "很长".repeat(32), subtitle: "很长".repeat(32), lines: vec![GaugeLine { left: "很长".repeat(32), right: "很长".repeat(32), ..line(&"很长".repeat(32), true) }; 4], foot: "很长的一句话".repeat(10) },
        GaugeCard { title: "x".into(), foot: "WWWW ".repeat(7), ..GaugeCard::default() },
    ];
    let host = host(cx, song());
    let says = |card: &GaugeCard, now| Some(Says { gauge: Gauge { plugin: "p".into(), card: Some(card.clone()), ..Gauge::default() }, since: now, others: 0 });
    cx.update(crate::theme::install);
    let of = host.clone();
    let (view, cx) = cx.add_window_view(|_, _| card::CardWindow::new(of, Rc::default()));
    for c in &cards {
        *host.says.borrow_mut() = says(c, Instant::now());
        let high = card_height(c);
        cx.simulate_resize(size(px(CARD_WIDTH), px(high)));
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("ft-gauge-card").unwrap().size, size(px(CARD_WIDTH), px(high)));
        let last = ["ft-gauge-foot", "ft-gauge-line"].into_iter().zip([!c.foot.is_empty(), !c.lines.is_empty()]).find(|(_, there)| *there);
        if let Some((name, _)) = last {
            let end = f32::from(cx.debug_bounds(name).unwrap().bottom());
            assert!((high - 14.0 - end).abs() <= 1.0, "{end} of {high}");
        }
        if let Some(right) = cx.debug_bounds("ft-gauge-right") {
            assert!(right.left() > px(60.0) && right.right() <= px(CARD_WIDTH - 14.0), "{right:?}");
        }
    }
    host.events.borrow_mut().clear();
    cx.executor().advance_clock(Duration::from_millis(350));
    cx.run_until_parked();
    assert_eq!(*host.events.borrow(), vec![StripEvent::Looked; 3]);
    *host.says.borrow_mut() = None;
    cx.executor().advance_clock(Duration::from_millis(350));
    cx.run_until_parked();
    assert_eq!(host.events.borrow().len(), 3, "nothing is said: nobody asks");
}

/// Those that stand over a gauge fill the window made for them, the nearest at its foot, and their rings are in a line.
#[gpui::test]
fn the_others_stand_over_a_gauge(cx: &mut TestAppContext) {
    use crate::gauge::Gauge;
    use ft_plugin_core::protocol::{GaugeOther, Level, Ring};
    let other = |title: &str, halo| GaugeOther { title: title.into(), note: "9 小时后重置，还剩很多".into(), rings: vec![Ring { value: 61, ..Ring::default() }], badge: "Na".into(), glow: None, halo };
    let others = vec![other("a", None), other(&"很长".repeat(32), Some(Level::Info)), other("c", Some(Level::Error)), other("d", None)];
    let host = host(cx, song());
    cx.update(crate::theme::install);
    let of = host.clone();
    let (view, cx) = cx.add_window_view(|_, _| stack::StackWindow::new(of, Rc::default()));
    for seen in [4, 3] {
        *host.says.borrow_mut() = Some(Says { gauge: Gauge { plugin: "p".into(), others: others.clone(), ..Gauge::default() }, since: Instant::now(), others: seen });
        let (wide, high) = (stack_width(&others), stack_height(seen, 4));
        cx.simulate_resize(size(px(wide), px(high)));
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(600));
        cx.run_until_parked();
        let names = ["ft-gauge-other-0", "ft-gauge-other-1", "ft-gauge-other-2", "ft-gauge-other-3"];
        let at: Vec<_> = names[..seen].iter().map(|n| cx.debug_bounds(n).expect("one of them")).collect();
        assert!(at.windows(2).all(|two| two[1].bottom() < two[0].top() && two[1].right() == two[0].right()), "{at:?}");
        assert!(f32::from(at[seen - 1].top()) >= if seen < 4 { 20.0 } else { 0.0 } && at[0].bottom() < px(high) && at[0].left() > px(0.0), "{at:?} in {wide} by {high}");
    }
    *host.says.borrow_mut() = None;
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

#[gpui::test]
fn local_views_hold_hover_and_keep_drag_and_scroll_across_updates(cx: &mut TestAppContext) {
    use ft_plugin_core::blocks::*;
    let make = |value| {
        let toggle = Node::text("show", Style::Body).click(Click::Toggle("more".into()));
        let slider = Node::new(Kind::Slider { id: "gain".into(), value, muted: false, neutral: true, wheel: 10 }).fill();
        let scroll = Node::new(Kind::Scroll { id: "rows".into(), children: vec![slider, Node::text("row", Style::Body).high(100)] }).fixed(220).high(50);
        let view = Node::view("more", 500, Node::text("closed", Style::Body), scroll);
        let root = Node::row(10, vec![Node::hover(Node::text("idle", Style::Body), toggle), view]);
        Strip { layout: Some(Box::new(Layout::new(72, root))), ..Strip::default() }
    };
    let host = host(cx, make(250));
    let (v, cx) = strip_window(cx, &host, 640.);
    let move_to = |cx: &mut VisualTestContext, y| cx.simulate_mouse_move(point(px(15.), px(y)), None, Modifiers::none());
    move_to(cx, 35.);
    let toggle = cx.debug_bounds("toggle-more").unwrap().center();
    cx.simulate_click(toggle, Modifiers::none());
    let bar = cx.debug_bounds("slider-gain").unwrap().center();
    cx.simulate_mouse_move(bar, None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_millis(550));
    cx.run_until_parked();
    assert!(cx.debug_bounds("slider-gain").is_some(), "the pointer is still in the window");
    cx.simulate_mouse_down(bar, MouseButton::Left, Modifiers::none());
    v.read_with(cx, |v, _| v.local.scroll["rows"].set_offset(point(px(0.), px(-5.))));
    show(&host, &v, cx, make(0));
    v.read_with(cx, |v, _| {
        assert_eq!(v.slides.held("gain"), Some(0.5));
        assert_eq!(v.local.scroll["rows"].offset().y, px(-5.));
    });
    cx.simulate_mouse_up(bar, MouseButton::Left, Modifiers::none());
    move_to(cx, 120.);
    cx.executor().advance_clock(Duration::from_millis(499));
    cx.run_until_parked();
    assert!(cx.debug_bounds("toggle-more").is_some() && cx.debug_bounds("slider-gain").is_some());
    cx.executor().advance_clock(Duration::from_millis(2));
    cx.run_until_parked();
    assert!(cx.debug_bounds("toggle-more").is_none() && cx.debug_bounds("slider-gain").is_none());
}

#[gpui::test]
fn block_duration_changes_cancel_only_the_seek(cx: &mut TestAppContext) {
    use ft_plugin_core::blocks::*;
    let make = |of| {
        let toggle = Node::text("show", Style::Body).click(Click::Toggle("more".into()));
        let bar = Node::new(Kind::Progress { times: false, remaining: true }).fill();
        let gain = Node::new(Kind::Slider { id: "gain".into(), value: 100, neutral: false, muted: false, wheel: 0 }).fill();
        let list = Node::new(Kind::Scroll { id: "list".into(), children: vec![gain, Node::text("row", Style::Body).high(100)] })
            .fixed(180)
            .high(50);
        let mut tree = Layout::new(72, Node::row(10, vec![toggle, bar, Node::view("more", 500, Node::default(), list)]));
        tree.progress = Some(Progress { at: 0, of, moves: false, seeks: true });
        Strip { layout: Some(Box::new(tree)), ..Strip::default() }
    };
    let host = host(cx, make(10000));
    let (v, cx) = strip_window(cx, &host, 640.);
    let toggle = cx.debug_bounds("toggle-more").unwrap().center();
    cx.simulate_click(toggle, Modifiers::none());
    let bar = cx.debug_bounds("ft-strip-progress").unwrap().center();
    cx.simulate_mouse_down(bar, MouseButton::Left, Modifiers::none());
    show(&host, &v, cx, make(10000));
    assert!(v.read_with(cx, |v, _| v.slides.held("").is_some()));
    v.read_with(cx, |v, _| v.local.scroll["list"].set_offset(point(px(0.), px(-5.))));
    show(&host, &v, cx, make(20000));
    assert!(v.read_with(cx, |v, _| v.slides.held("").is_none()));
    cx.simulate_mouse_up(bar, MouseButton::Left, Modifiers::none());
    assert_eq!(host.acts(), []);
    assert_eq!(v.read_with(cx, |v, _| v.local.scroll["list"].offset().y), px(-5.));
    let gain = cx.debug_bounds("slider-gain").unwrap().center();
    cx.simulate_mouse_down(gain, MouseButton::Left, Modifiers::none());
    show(&host, &v, cx, make(30000));
    cx.simulate_mouse_up(gain, MouseButton::Left, Modifiers::none());
    assert!(matches!(host.acts().last(), Some(Act::ItemSet { done: true, .. })));

    // A release can arrive before the new snapshot has been drawn.
    cx.simulate_mouse_down(bar, MouseButton::Left, Modifiers::none());
    host.shown.borrow_mut().as_mut().unwrap().strip = Arc::new(make(40000));
    cx.simulate_mouse_up(bar, MouseButton::Left, Modifiers::none());
    assert_eq!(host.acts(), []);
}

#[gpui::test]
fn cues_seek_locally_and_a_hidden_layout_has_no_timer(cx: &mut TestAppContext) {
    use ft_actions_core::tools::Rgb;
    use ft_plugin_core::blocks::{Kind, Layout, Node};
    use ft_prefs_core::palette::{Palette, System, SystemColours};
    use ft_prefs_core::prefs::{Accent, ThemeMode};
    let mut tree = Layout::new(72, Node::new(Kind::Lines { three: true, fallback: Box::default() }));
    tree.progress = Some(Progress { at: 1000, of: 5000, moves: true, seeks: true });
    tree.lines = (0..4).map(|i| Line { at: i * 1000, text: format!("第{i}行 line"), ..Line::default() }).collect();
    let host = host(cx, Strip { layout: Some(Box::new(tree)), ..Strip::default() });
    let (v, cx) = strip_window(cx, &host, 640.);
    let c = SystemColours {
        window: Rgb(0, 0, 0),
        window_text: Rgb(255, 255, 255),
        gray_text: Rgb(0, 255, 0),
        highlight: Rgb(0, 255, 255),
        highlight_text: Rgb(0, 0, 0),
    };
    cx.update(|_, cx| {
        crate::theme::set(
            cx,
            Palette::resolve(ThemeMode::Light, Accent::Custom(Rgb(1, 2, 3)), System { dark: false, high_contrast: Some(c), transparency: true }),
        )
    });
    cx.run_until_parked();
    let next = cx.debug_bounds("cue-1").unwrap().center();
    cx.simulate_click(next, Modifiers::none());
    assert_eq!(host.acts(), [Act::Sought { at: 2000 }]);
    assert_eq!(v.read_with(cx, |v, _| v.due.as_ref().unwrap().0) - cx.executor().now(), Duration::from_secs(1));
    cx.update(|window, cx| v.update(cx, |v, _| v.suspend(window)));
    assert!(v.read_with(cx, |v, _| v.due.is_none()));
}

/// What a line means stands under it, and the next one under that. A line without it has the next two.
#[gpui::test]
fn a_translated_line_has_what_it_means_under_it(cx: &mut TestAppContext) {
    use ft_plugin_core::blocks::{Kind, Layout, Node};
    let mut tree = Layout::new(96, Node::new(Kind::Lines { three: true, fallback: Box::default() }));
    tree.progress = Some(Progress { at: 0, of: 9_000, moves: false, seeks: true });
    tree.lines = (0..4).map(|i| Line { at: i * 1_000, text: format!("line {i}"), under: if i == 1 { String::new() } else { format!("第{i}行") }, ..Line::default() }).collect();
    let host = host(cx, Strip { layout: Some(Box::new(tree.clone())), ..Strip::default() });
    let (v, cx) = strip_window(cx, &host, 640.);
    let rows = |cx: &mut VisualTestContext| {
        let mut all: Vec<_> = ["cue--1", "cue-0", "cue-under", "cue-1", "cue-2"].into_iter().filter_map(|n| Some((cx.debug_bounds(n)?.top(), n))).collect();
        all.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        all.into_iter().map(|r| r.1).collect::<Vec<_>>()
    };
    assert_eq!(rows(cx), ["cue-0", "cue-under", "cue-1"]);
    let under = cx.debug_bounds("cue-under").unwrap().center();
    cx.simulate_click(under, Modifiers::none());
    assert_eq!(host.acts(), [Act::Sought { at: 0 }]);
    let at = |tree: &mut Layout, at, cx: &mut VisualTestContext| {
        tree.progress.as_mut().unwrap().at = at;
        // It was sought before this came.
        cx.executor().advance_clock(Duration::from_millis(1));
        show(&host, &v, cx, Strip { layout: Some(Box::new(tree.clone())), ..Strip::default() });
        rows(cx)
    };
    assert_eq!(at(&mut tree, 1_500, cx), ["cue-0", "cue-1", "cue-2"]);
    tree.lines.iter_mut().for_each(|l| l.under.clear());
    assert_eq!(at(&mut tree, 1_600, cx), ["cue--1", "cue-0", "cue-1"]);
}

/// A line whose words have their times is drawn again and again until the last is sung.
#[gpui::test]
fn words_are_followed_until_the_last_is_sung(cx: &mut TestAppContext) {
    for quiet in [false, true] {
        let line = Line { at: 0, text: "一 二".into(), sung: vec![(0, 0), (400, 1), (1_000, 1), (2_000, 3)], under: "one two".into() };
        let host = host(cx, Strip { quiet, lines: vec![line, Line { at: 60_000, text: "三".into(), ..Line::default() }], ..song() });
        host.moves.set(true);
        let (view, cx) = strip_window(cx, &host, 640.);
        let after = |ms, cx: &mut VisualTestContext| {
            cx.executor().advance_clock(Duration::from_millis(ms));
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
            view.read_with(cx, |v, _| v.follows.gone.round())
        };
        after(0, cx);
        assert_eq!([after(130, cx), after(50, cx)], [130., 180.]);
        let _ = (after(2_000, cx), after(0, cx));
        let before = after(0, cx);
        assert_eq!(after(50, cx), before);
        // Its end is before its last word is sung.
        let mut s = host.shown.borrow().as_ref().unwrap().strip.as_ref().clone();
        s.lines[0].sung = vec![(0, 0), (90_000, 3)];
        s.progress = Some(Progress { at: 2_900, of: 3_000, moves: true, seeks: true });
        show(&host, &view, cx, s);
        let _ = (after(200, cx), after(0, cx));
        let before = after(0, cx);
        assert_eq!(after(50, cx), before);
    }
}

/// The buttons of a quiet strip of the old fields come with the pointer and go with it, but for the list they opened.
#[gpui::test]
fn a_quiet_strip_shows_its_buttons_under_the_pointer(cx: &mut TestAppContext) {
    let host = host(cx, Strip { quiet: true, ..song() });
    let (v, cx) = strip_window(cx, &host, 640.);
    let there = |cx: &mut VisualTestContext| cx.debug_bounds("ft-strip-play").is_some();
    let to = |x: f32, y: f32, cx: &mut VisualTestContext| {
        cx.simulate_mouse_move(point(px(x), px(y)), None, Modifiers::none());
        cx.run_until_parked();
    };
    to(15., 200., cx);
    assert!(!there(cx));
    to(150., 35., cx);
    assert!(there(cx));
    // Over a button the second line is its name, and the words are back once the pointer left.
    let play = cx.debug_bounds("ft-strip-play").unwrap().center();
    cx.simulate_mouse_move(play, None, Modifiers::none());
    assert!(v.read_with(cx, |v, _| v.over.is_some()));
    to(15., 200., cx);
    assert!(!there(cx) && v.read_with(cx, |v, _| v.over.is_none()));
    host.list.set(true);
    v.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(there(cx), "what opened the list stays with it");
}

/// At rest the line that is due and the next one stand on the right. Under the pointer the line is under the title, clear
/// of the buttons, and how loud it is can be set at once.
#[gpui::test]
fn a_quiet_strip_has_the_words_on_the_right_until_the_pointer_comes(cx: &mut TestAppContext) {
    let mut s = Strip { quiet: true, ..song() };
    s.progress = Some(Progress { at: 2_500, moves: false, ..s.progress.unwrap() });
    s.lines[0].text = "很长的一句歌词".repeat(12);
    let host = host(cx, s.clone());
    let (v, cx) = strip_window(cx, &host, 640.);
    let to = |x: f32, y: f32, cx: &mut VisualTestContext| {
        cx.simulate_mouse_move(point(px(x), px(y)), None, Modifiers::none());
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    };
    let at = |name: &'static str, cx: &mut VisualTestContext| cx.debug_bounds(name).unwrap_or_else(|| panic!("{name}"));
    to(15., 200., cx);
    let (cue, next, title) = (at("ft-strip-cue", cx), at("ft-strip-cue-next", cx), at("ft-strip-title", cx));
    assert_eq!((cue.right(), next.right()), (px(628.), px(628.)));
    assert!(cue.bottom() <= next.top() && next.bottom() <= at("ft-strip-progress", cx).top(), "{cue:?} {next:?}");
    assert!(title.right() <= cue.left(), "{title:?} {cue:?}");
    to(150., 35., cx);
    let (cue, title, back) = (at("ft-strip-cue", cx), at("ft-strip-title", cx), at("ft-strip-back", cx));
    assert!(cue.left() == title.left() && cue.top() >= title.bottom() && cue.right() <= back.left(), "{cue:?} {title:?} {back:?}");
    assert!(cx.debug_bounds("ft-strip-cue-next").is_none());
    let slider = at("slider-a", cx);
    cx.simulate_click(slider.center(), Modifiers::none());
    assert!(matches!(&host.acts()[..], [.., Act::ItemSet { item, value: 480..=520, done: true }] if item == "a"));
    let picture = at("ft-strip-picture", cx);
    cx.simulate_click(picture.center(), Modifiers::none());
    assert!(host.events.borrow().contains(&StripEvent::Opened("roon".into())));
    // Before the first line there is only the next one, and with no words at all nothing.
    to(15., 200., cx);
    s.progress = Some(Progress { at: 0, ..s.progress.unwrap() });
    show(&host, &v, cx, s.clone());
    assert!(cx.debug_bounds("ft-strip-cue").is_none() && cx.debug_bounds("ft-strip-cue-next").is_some());
    s.lines.clear();
    show(&host, &v, cx, s);
    assert!(cx.debug_bounds("ft-strip-cue").is_none() && cx.debug_bounds("ft-strip-cue-next").is_none());
}

/// A long line that goes keeps the title out of its place until it is gone.
#[gpui::test]
fn a_line_that_goes_keeps_its_room(cx: &mut TestAppContext) {
    let mut s = Strip { quiet: true, title: "很长的歌名".repeat(20), ..song() };
    s.lines = vec![Line { at: 0, text: "很长的一句歌词在这里".into(), ..Line::default() }, Line { at: 1_000, text: "短".into(), ..Line::default() }];
    let host = host(cx, s);
    let (view, cx) = strip_window(cx, &host, 640.);
    cx.simulate_mouse_move(point(px(15.), px(200.)), None, Modifiers::none());
    cx.run_until_parked();
    host.moves.set(true);
    let title = |cx: &mut VisualTestContext| cx.debug_bounds("ft-strip-title").unwrap().right();
    let before = title(cx);
    cx.executor().advance_clock(Duration::from_millis(1_000));
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |v, _| v.line.1.clone()), "短");
    assert_eq!(title(cx), before);
    assert!(before <= cx.debug_bounds("ft-strip-cue").unwrap().left());
    cx.executor().advance_clock(CHANGE);
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(title(cx) > before);
}

/// Only a line that is cut off is drawn again and again, and that until its end is there.
#[gpui::test]
fn a_line_longer_than_its_place_goes_along_it(cx: &mut TestAppContext) {
    for (text, quiet, goes) in [("短", false, false), ("很长的一句歌词", false, true), ("很长的一句歌词", true, true)] {
        let text = if goes { text.repeat(12) } else { text.into() };
        let s = Strip { quiet, lines: vec![Line { at: 0, text, ..Line::default() }, Line { at: 10_000, text: "下一句".into(), ..Line::default() }], ..song() };
        let host = host(cx, s);
        host.moves.set(true);
        let (view, cx) = strip_window(cx, &host, 640.);
        let after = |ms, cx: &mut VisualTestContext| {
            cx.executor().advance_clock(Duration::from_millis(ms));
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
            view.read_with(cx, |v, _| v.follows.gone.round())
        };
        after(0, cx);
        let before = after(300, cx);
        assert_eq!(after(100, cx) - before, if goes { 100. } else { 0. });
        let shown = host.shown.borrow().as_ref().unwrap().strip.as_ref().clone();
        let part = view.read_with(cx, |v, _| v.glides[0]).unwrap();
        if quiet {
            // Another line comes before this one is through: it goes from where it is.
            let sought = Progress { at: 10_000, ..shown.progress.unwrap() };
            show(&host, &view, cx, Strip { progress: Some(sought), ..shown });
            assert_eq!(view.read_with(cx, |v, _| v.glides[1]), Some(part.stopped()));
            continue;
        }
        // Its end is there: it is drawn with the bar only.
        let _ = (after(8_600, cx), after(0, cx));
        let before = after(0, cx);
        assert_eq!(after(100, cx), before);
    }
}

#[test]
fn the_line_goes_back_from_where_it_is() {
    let start = Instant::now();
    let after = |ms| start + Duration::from_millis(ms);
    let mut cue = cue::Cue::default();
    assert_eq!(cue.turn(false, false, start), (0., false));
    assert_eq!(cue.turn(true, false, start), (0., true));
    let (there, _) = cue.turn(true, false, after(90));
    assert!(there > 0.5 && there < 1. && cue.others(0.5) == 0.);
    assert_eq!(cue.turn(false, false, after(90)), (there, true));
    assert!(cue.turn(false, false, after(200)).0 < there);
    assert_eq!(cue.turn(false, false, after(390)), (0., false));
    assert_eq!((cue.turn(true, true, after(400)), cue.others(1.)), ((1., false), 1.), "with no animation it is there");
}

/// GPUI tells only that the pointer came or went. A song that changes under it, or a strip that was hidden under it and is
/// back, must not take the buttons away until it leaves and comes again.
#[gpui::test]
fn the_buttons_stay_under_a_pointer_that_stays(cx: &mut TestAppContext) {
    use ft_plugin_core::blocks::*;
    let make = |title: &str| {
        let over = Node::new(Kind::Icon { icon: Icon::Play, mask: None, strong: true, disabled: false }).fixed(28).click(Click::Press("play".into()));
        let root = Node::row(10, vec![Node::hover(Node::text("idle", Style::Body), over)]);
        Strip { title: title.into(), layout: Some(Box::new(Layout::new(72, root))), ..Strip::default() }
    };
    let host = host(cx, make("one"));
    let (v, cx) = strip_window(cx, &host, 640.);
    let there = |v: &gpui::Entity<StripWindow>, cx: &mut VisualTestContext| v.read_with(cx, |v, _| v.local.inside());
    cx.simulate_mouse_move(point(px(15.), px(200.)), None, Modifiers::none());
    assert!(!there(&v, cx));
    cx.simulate_mouse_move(point(px(15.), px(35.)), None, Modifiers::none());
    assert!(there(&v, cx));
    show(&host, &v, cx, make("two"));
    assert!(there(&v, cx), "another song");
    // Hidden there is no frame, so GPUI still takes the pointer for the one it was.
    v.update_in(cx, |v, window, _| v.suspend(window));
    show(&host, &v, cx, make("two"));
    assert!(there(&v, cx), "it is back");
    cx.simulate_mouse_move(point(px(15.), px(200.)), None, Modifiers::none());
    assert!(!there(&v, cx));
    // A frame with nothing on it: GPUI begins anew with the next one.
    cx.simulate_mouse_move(point(px(15.), px(35.)), None, Modifiers::none());
    let was = host.shown.borrow_mut().take();
    v.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(!there(&v, cx));
    *host.shown.borrow_mut() = was;
    v.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(there(&v, cx), "GPUI says so of a new one under the pointer");
}
