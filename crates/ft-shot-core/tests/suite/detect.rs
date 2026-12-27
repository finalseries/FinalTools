use ft_shot_core::{
    region::{
        detectable, DesktopRect, Direction, Effect,
        Input::{self, *},
        Kind, Layout, Marks, Monitor, Point, Purpose, Region, TopLevel, Traits,
    },
    settings::Selection,
};

const OFF: Marks = Marks {
    locked: false,
    text_editing: false,
    composing: false,
    tool_selected: false,
    unexported: false,
};
const TOOLBAR: Purpose = Purpose::Capture(Selection::Toolbar);

fn p(x: i32, y: i32) -> Point {
    Point { x, y }
}
fn r(left: i32, top: i32, right: i32, bottom: i32) -> DesktopRect {
    DesktopRect {
        left,
        top,
        right,
        bottom,
    }
}
fn screen(rect: DesktopRect, dpi: u32) -> Monitor {
    Monitor { rect, dpi }
}
fn single(dpi: u32) -> Layout {
    Layout::new(vec![screen(r(0, 0, 1920, 1080), dpi)]).unwrap()
}
/// 100 % on the left, 200 % on the right, top edges aligned.
fn mixed() -> Layout {
    Layout::new(vec![
        screen(r(0, 0, 1920, 1080), 96),
        screen(r(1920, 0, 5760, 2160), 192),
    ])
    .unwrap()
}
fn window(frame: DesktopRect) -> TopLevel {
    TopLevel {
        frame,
        kind: Kind::Window { maximized: false },
    }
}
fn maximized(frame: DesktopRect) -> TopLevel {
    TopLevel {
        frame,
        kind: Kind::Window { maximized: true },
    }
}
fn backdrop(frame: DesktopRect) -> TopLevel {
    TopLevel {
        frame,
        kind: Kind::Backdrop,
    }
}
fn region(layout: Layout, purpose: Purpose, front_to_back: &[TopLevel]) -> Region {
    Region::with_windows(layout, purpose, front_to_back).unwrap()
}
fn plain(layout: Layout, frame: DesktopRect) -> Region {
    region(layout, TOOLBAR, &[window(frame)])
}
fn send(s: &mut Region, inputs: &[Input]) -> Vec<Effect> {
    inputs.iter().map(|&i| s.input(i, OFF)).collect()
}
/// Ignore any earlier selection, whose handles could catch the press.
fn draw(s: &mut Region, a: Point, b: Point) -> Option<DesktopRect> {
    s.reset();
    drag(s, a, b);
    s.rect()
}
fn drag(s: &mut Region, a: Point, b: Point) -> Effect {
    assert_eq!(send(s, &[Down(a), Move(b)]), [Effect::None; 2]);
    s.input(Up(b), OFF)
}

#[test]
fn only_windows_that_show_and_take_clicks_are_detectable() {
    let frame = r(0, 0, 300, 200);
    let shown = Traits {
        visible: true,
        minimized: false,
        cloaked: false,
        layered: false,
        transparent: false,
        alpha: None,
    };
    let layered = Traits {
        layered: true,
        ..shown
    };
    for (traits, expected) in [
        (shown, true),
        (
            Traits {
                visible: false,
                ..shown
            },
            false,
        ),
        (
            Traits {
                minimized: true,
                ..shown
            },
            false,
        ),
        (
            Traits {
                cloaked: true,
                ..shown
            },
            false,
        ),
        (layered, true),
        (
            Traits {
                alpha: Some(1),
                ..layered
            },
            true,
        ),
        (
            Traits {
                alpha: Some(0),
                ..layered
            },
            false,
        ),
        (
            Traits {
                transparent: true,
                ..layered
            },
            false,
        ),
        // The style alone does not pass clicks to other programs.
        (
            Traits {
                transparent: true,
                ..shown
            },
            true,
        ),
    ] {
        assert_eq!(detectable(traits, frame), expected);
    }
    for (width, height, expected) in [(3, 3, true), (2, 300, false), (300, 2, false)] {
        assert_eq!(detectable(shown, r(-9, 5, width - 9, height + 5)), expected);
    }
}

#[test]
fn the_front_window_wins_with_its_whole_frame() {
    let a = r(100, 100, 500, 400);
    let b = r(300, 50, 800, 450);
    let s = region(single(96), TOOLBAR, &[window(b), window(a)]);
    for (at, expected) in [
        (p(100, 100), a),
        (p(299, 399), a),
        (p(300, 100), b),
        (p(299, 400), r(0, 0, 1920, 1080)),
        (p(800, 100), r(0, 0, 1920, 1080)),
    ] {
        assert_eq!(s.candidate(at), Some(expected));
    }
}

#[test]
fn the_desktop_background_is_the_monitor_under_the_cursor() {
    let layout = mixed();
    let everything = layout.bounds();
    let left = r(0, 0, 1920, 1080);
    let right = r(1920, 0, 5760, 2160);
    let w = r(1800, 200, 2200, 600);
    for list in [
        vec![],
        vec![backdrop(everything)],
        vec![backdrop(everything), backdrop(everything)],
        // "Show desktop" leaves the other windows below the backdrop.
        vec![backdrop(everything), window(w)],
    ] {
        let s = region(layout.clone(), TOOLBAR, &list);
        assert_eq!(s.candidate(p(1900, 300)), Some(left));
        assert_eq!(s.candidate(p(1920, 300)), Some(right));
    }
    let s = region(layout, TOOLBAR, &[window(w), backdrop(everything)]);
    assert_eq!(s.candidate(p(1900, 300)), Some(w));
    assert_eq!(s.candidate(p(1920, 300)), Some(w));
    assert_eq!(s.candidate(p(1920, 100)), Some(right));
}

#[test]
fn windows_under_a_raised_desktop_are_not_snap_targets() {
    let layout = single(96);
    let w = r(400, 300, 900, 700);
    let desktop = backdrop(layout.bounds());
    for (list, right) in [([window(w), desktop], 400), ([desktop, window(w)], 403)] {
        let mut s = region(layout.clone(), TOOLBAR, &list);
        drag(&mut s, p(100, 100), p(403, 203));
        assert_eq!(s.rect(), Some(r(100, 100, right, 203)));
    }
}

#[test]
fn backdrops_on_each_monitor_cover_a_window_together() {
    let left = backdrop(r(0, 0, 1920, 1080));
    let right = backdrop(r(1920, 0, 5760, 2160));
    // Also reaches into the gap below the left monitor, where nothing shows.
    let w = window(r(1800, 500, 2200, 1500));
    // Two backdrops can also share one monitor.
    let upper = backdrop(r(1920, 0, 5760, 900));
    let lower = backdrop(r(1920, 900, 5760, 2160));
    let hole = backdrop(r(1920, 901, 5760, 2160));
    for (list, edge) in [
        (vec![left, right, w], 1803),
        (vec![right, left, w], 1803),
        (vec![left, lower, upper, w], 1803),
        (vec![left, upper, hole, w], 1800),
        (vec![left, w], 1800),
        (vec![right, w], 1800),
        (vec![left, w, right], 1800),
        (vec![w, left, right], 1800),
    ] {
        let mut s = region(mixed(), TOOLBAR, &list);
        assert_eq!(
            draw(&mut s, p(100, 100), p(1803, 203)),
            Some(r(100, 100, edge, 203))
        );
    }
}

#[test]
fn maximized_windows_stop_at_their_own_monitor() {
    let frame = r(-8, -8, 1928, 1088);
    let at = p(960, 540);
    let s = region(mixed(), TOOLBAR, &[maximized(frame)]);
    assert_eq!(s.candidate(at), Some(r(0, 0, 1920, 1080)));
    assert_eq!(s.candidate(p(1920, 540)), Some(r(1920, 0, 5760, 2160)));
    // A plain window at the same place really does span both monitors.
    let s = region(mixed(), TOOLBAR, &[window(frame)]);
    assert_eq!(s.candidate(at), Some(r(0, 0, 1928, 1088)));
    let s = region(mixed(), TOOLBAR, &[maximized(r(1904, -16, 5776, 2176))]);
    assert_eq!(s.candidate(p(3000, 100)), Some(r(1920, 0, 5760, 2160)));
    assert_eq!(s.candidate(at), Some(r(0, 0, 1920, 1080)));
}

#[test]
fn frames_clip_to_the_desktop_and_keep_gaps() {
    let layout = Layout::new(vec![
        screen(r(0, 0, 1920, 1080), 96),
        screen(r(1920, 300, 3840, 1380), 144),
    ])
    .unwrap();
    for (frame, at, expected) in [
        (r(-300, 200, 300, 600), p(0, 200), Some(r(0, 200, 300, 600))),
        (
            r(-300, 200, 1, 600),
            p(0, 200),
            // One visible column is still a legal selection.
            Some(r(0, 200, 1, 600)),
        ),
        // The gap above the right monitor belongs to the desktop bounds.
        (
            r(1700, -50, 2100, 500),
            p(2000, 400),
            Some(r(1700, 0, 2100, 500)),
        ),
        (r(-300, 200, 0, 600), p(0, 200), Some(r(0, 0, 1920, 1080))),
        // The cursor cannot be in a gap.
        (r(1700, -50, 2100, 500), p(2000, 100), None),
    ] {
        assert_eq!(plain(layout.clone(), frame).candidate(at), expected);
    }
}

#[test]
fn a_click_selects_physical_pixels_across_scales() {
    let frame = r(1733, 211, 2467, 899);
    for at in [p(1733, 211), p(1919, 500), p(1920, 500), p(2466, 898)] {
        let mut s = plain(mixed(), frame);
        assert_eq!(
            send(&mut s, &[Down(at), Up(at)]),
            [Effect::None, Effect::Selected(Selection::Toolbar)]
        );
        assert_eq!(s.rect(), Some(frame));
        assert_eq!(s.rect().unwrap().dimensions(), "734 × 688");
        assert!(!s.dragging());
        assert_eq!(s.candidate(at), None);
    }
}

#[test]
fn three_logical_pixels_click_and_more_drag() {
    let frame = r(300, 300, 900, 900);
    let start = p(500, 500);
    for (dpi, limit) in [(96, 3), (120, 3), (144, 4), (168, 5), (192, 6)] {
        for (x, y) in [(1, 0), (0, 1), (-1, 0), (0, -1), (1, 1), (-1, -1)] {
            let at = |n: i32| p(start.x + x * n, start.y + y * n);
            for moved in [true, false] {
                let mut s = plain(single(dpi), frame);
                s.input(Down(start), OFF);
                assert!(s.dragging());
                if moved {
                    s.input(Move(at(limit)), OFF);
                    assert_eq!(s.candidate(at(limit)), Some(frame));
                    assert_eq!(s.rect(), None);
                }
                assert_eq!(
                    s.input(Up(at(limit)), OFF),
                    Effect::Selected(Selection::Toolbar)
                );
                assert_eq!(s.rect(), Some(frame));

                // Without a move message, the release alone decides.
                let mut s = plain(single(dpi), frame);
                let end = at(limit + 1);
                s.input(Down(start), OFF);
                if moved {
                    s.input(Move(end), OFF);
                    assert_eq!(s.candidate(end), None);
                }
                s.input(Up(end), OFF);
                let expected = (x != 0 && y != 0).then(|| {
                    r(
                        start.x.min(end.x),
                        start.y.min(end.y),
                        start.x.max(end.x),
                        start.y.max(end.y),
                    )
                });
                assert_eq!(s.rect(), expected);
            }
        }
    }
}

#[test]
fn the_monitor_of_the_press_sets_the_click_tolerance() {
    let frame = r(1800, 200, 2200, 600);
    for (start, end, clicks) in [
        (p(1922, 300), p(1916, 300), true),
        (p(1922, 300), p(1915, 300), false),
        (p(1918, 300), p(1921, 300), true),
        (p(1918, 300), p(1922, 300), false),
    ] {
        let mut s = plain(mixed(), frame);
        send(&mut s, &[Down(start), Up(end)]);
        assert_eq!(s.rect(), clicks.then_some(frame));
    }
}

#[test]
fn a_press_keeps_its_candidate_until_it_becomes_a_drag() {
    let a = r(100, 100, 300, 300);
    let b = r(300, 100, 600, 300);
    let list = [window(a), window(b)];
    let mut s = region(single(96), TOOLBAR, &list);
    s.input(Down(p(299, 200)), OFF);
    s.input(Move(p(301, 200)), OFF);
    assert_eq!(s.candidate(p(301, 200)), Some(a));
    s.input(Up(p(301, 200)), OFF);
    assert_eq!(s.rect(), Some(a));

    // Coming back does not turn a drag into a click again.
    let mut s = region(single(96), TOOLBAR, &list);
    send(&mut s, &[Down(p(200, 200)), Move(p(240, 240))]);
    assert_eq!(s.rect(), Some(r(200, 200, 240, 240)));
    assert_eq!(s.input(Move(p(200, 200)), OFF), Effect::None);
    assert_eq!(s.candidate(p(200, 200)), None);
    assert_eq!(s.input(Up(p(200, 200)), OFF), Effect::None);
    assert_eq!(s.rect(), None);
    assert_eq!(s.candidate(p(200, 200)), Some(a));
}

#[test]
fn a_press_is_not_a_selection() {
    let frame = r(100, 100, 300, 300);
    let at = p(200, 200);
    let mut s = plain(single(96), frame);
    for _ in 0..2 {
        assert!(s.aiming(OFF));
        assert_eq!(
            send(&mut s, &[Enter, DoubleClick(at), Down(at)]),
            [Effect::None; 3]
        );
        assert!(s.aiming(OFF));
        assert_eq!(send(&mut s, &[Enter, DoubleClick(at)]), [Effect::None; 2]);
        assert_eq!(s.rect(), None);
        // Losing the mouse is not a release.
        assert_eq!(s.input(CaptureLost, OFF), Effect::None);
        assert_eq!(s.rect(), None);
        assert!(!s.dragging());
        assert_eq!(s.input(Up(at), OFF), Effect::None);
        assert_eq!(s.rect(), None);
        assert_eq!(s.candidate(at), Some(frame));
    }
    s.input(Down(at), OFF);
    assert_eq!(s.input(Escape, OFF), Effect::Close);
    assert_eq!(
        s.input(SelectAll(at), OFF),
        Effect::Selected(Selection::Toolbar)
    );
    assert_eq!(s.input(Up(at), OFF), Effect::None);
    assert_eq!(s.rect(), Some(r(0, 0, 1920, 1080)));
}

#[test]
fn every_action_and_recognition_complete_on_one_click() {
    let frame = r(100, 100, 300, 300);
    let at = p(200, 200);
    for action in [
        Selection::Toolbar,
        Selection::Copy,
        Selection::Save,
        Selection::Pin,
    ] {
        let mut s = region(single(96), Purpose::Capture(action), &[window(frame)]);
        assert_eq!(
            send(&mut s, &[Down(at), Up(at), Up(at), CaptureLost]),
            [
                Effect::None,
                Effect::Selected(action),
                Effect::None,
                Effect::None
            ]
        );
        assert_eq!(
            s.input(DoubleClick(at), OFF),
            Effect::Selected(Selection::Copy)
        );
    }
    let mut s = region(single(96), Purpose::Ocr, &[window(frame)]);
    assert_eq!(
        send(&mut s, &[Down(at), Up(at), DoubleClick(at), Down(p(9, 9))]),
        [Effect::None, Effect::Recognize, Effect::None, Effect::None]
    );
    assert_eq!(s.rect(), Some(frame));
    assert_eq!(s.candidate(p(9, 9)), None);
    s.reset();
    assert_eq!(s.candidate(at), Some(frame));
}

#[test]
fn a_click_outside_a_selection_picks_what_it_hits() {
    let a = r(100, 100, 300, 300);
    let b = r(500, 100, 900, 300);
    let mut s = region(single(96), TOOLBAR, &[window(a), window(b)]);
    send(&mut s, &[Down(p(200, 200)), Up(p(200, 200))]);
    assert_eq!(s.rect(), Some(a));
    assert_eq!(s.candidate(p(600, 200)), None);
    s.input(Down(p(600, 200)), OFF);
    assert_eq!((s.rect(), s.candidate(p(600, 200))), (None, Some(b)));
    assert_eq!(
        s.input(Up(p(600, 200)), OFF),
        Effect::Selected(Selection::Toolbar)
    );
    assert_eq!(s.rect(), Some(b));
    // A drag from outside still draws a new selection.
    drag(&mut s, p(400, 600), p(450, 650));
    assert_eq!(s.rect(), Some(r(400, 600, 450, 650)));
    // A click on the selection itself changes nothing.
    send(&mut s, &[Down(p(425, 625)), Up(p(425, 625))]);
    assert_eq!(s.rect(), Some(r(400, 600, 450, 650)));
}

#[test]
fn drawing_snaps_within_five_logical_pixels() {
    let w = r(400, 300, 900, 700);
    for (dpi, reach) in [(96, 5), (120, 6), (144, 7), (192, 10)] {
        for (distance, snaps) in [(reach, true), (reach + 1, false)] {
            for side in [-1, 1] {
                let x = 400 + side * distance;
                let mut s = plain(single(dpi), w);
                let got = draw(&mut s, p(100, 100), p(x, 200));
                let right = if snaps { 400 } else { x };
                assert_eq!(got, Some(r(100, 100, right, 200)));
                // The far side of the window, drawn from the right.
                let x = 900 + side * distance;
                let got = draw(&mut s, p(1500, 100), p(x, 200));
                let left = if snaps { 900 } else { x };
                assert_eq!(got, Some(r(left, 100, 1500, 200)));
            }
        }
    }
}

#[test]
fn hidden_windows_and_monitor_edges_are_targets_too() {
    let hidden = r(400, 300, 900, 700);
    let front = r(350, 250, 950, 750);
    let mut s = region(mixed(), TOOLBAR, &[window(front), window(hidden)]);
    assert_eq!(
        draw(&mut s, p(100, 100), p(403, 304)),
        Some(r(100, 100, 400, 300))
    );
    // Shared seam, then the exposed bottom edge of the left monitor.
    assert_eq!(
        draw(&mut s, p(1000, 800), p(1917, 1076)),
        Some(r(1000, 800, 1920, 1080))
    );
    // The cursor is on the 200 % monitor now, so the reach is 10 pixels.
    assert_eq!(
        draw(&mut s, p(1000, 800), p(1930, 1070)),
        Some(r(1000, 800, 1920, 1080))
    );
    assert_eq!(
        draw(&mut s, p(1000, 800), p(1931, 1069)),
        Some(r(1000, 800, 1931, 1069))
    );
}

#[test]
fn ties_take_the_larger_selection_and_the_nearest_line_wins() {
    let list = [window(r(400, 0, 408, 1080)), window(r(600, 0, 607, 1080))];
    let mut s = region(single(96), TOOLBAR, &list);
    assert_eq!(
        draw(&mut s, p(100, 100), p(404, 200)),
        Some(r(100, 100, 408, 200))
    );
    assert_eq!(
        draw(&mut s, p(1000, 100), p(404, 200)),
        Some(r(400, 100, 1000, 200))
    );
    for (x, line) in [(603, 600), (604, 607)] {
        assert_eq!(
            draw(&mut s, p(100, 100), p(x, 200)),
            Some(r(100, 100, line, 200))
        );
    }
}

#[test]
fn snapping_never_empties_or_flips_a_selection() {
    let mut s = plain(single(96), r(400, 300, 900, 700));
    // The nearest line is the fixed edge itself, or lies behind it.
    assert_eq!(
        draw(&mut s, p(400, 100), p(402, 200)),
        Some(r(400, 100, 402, 200))
    );
    assert_eq!(
        draw(&mut s, p(401, 100), p(403, 200)),
        Some(r(401, 100, 403, 200))
    );
    assert_eq!(
        draw(&mut s, p(399, 100), p(402, 200)),
        Some(r(399, 100, 400, 200))
    );
    // No area without snapping means no area at all.
    assert_eq!(draw(&mut s, p(100, 298), p(200, 298)), None);
}

#[test]
fn resizing_snaps_only_the_edges_that_travel() {
    let w = r(400, 300, 900, 700);
    let start = || {
        let mut s = plain(single(96), w);
        // Far from every line, then nudged close with the keyboard.
        drag(&mut s, p(100, 100), p(380, 280));
        for _ in 0..18 {
            for direction in [Direction::Right, Direction::Down] {
                s.input(
                    Arrow {
                        direction,
                        shift: true,
                    },
                    OFF,
                );
            }
        }
        assert_eq!(s.rect(), Some(r(100, 100, 398, 298)));
        s
    };
    // A click on the corner has no travel.
    let mut s = start();
    send(&mut s, &[Down(p(397, 297)), Up(p(397, 297))]);
    assert_eq!(s.rect(), Some(r(100, 100, 398, 298)));
    // Horizontal travel leaves the bottom edge alone.
    drag(&mut s, p(397, 297), p(396, 297));
    assert_eq!(s.rect(), Some(r(100, 100, 400, 298)));
    let mut s = start();
    drag(&mut s, p(397, 297), p(395, 295));
    assert_eq!(s.rect(), Some(r(100, 100, 400, 300)));
    // One side only moves on one axis.
    let mut s = start();
    drag(&mut s, p(397, 200), p(399, 260));
    assert_eq!(s.rect(), Some(r(100, 100, 400, 298)));
    // Flip across the fixed edge, then snap on the other side.
    drag(&mut s, p(100, 200), p(903, 200));
    assert_eq!(s.rect(), Some(r(400, 100, 900, 298)));
}

#[test]
fn moving_keeps_the_size_and_takes_the_nearer_edge() {
    let w = r(400, 300, 900, 700);
    let selected = |left: i32, top: i32| {
        let mut s = plain(single(96), w);
        drag(&mut s, p(1200, 800), p(1400, 900));
        let grab = p(1300, 850);
        assert_eq!(s.rect(), Some(r(1200, 800, 1400, 900)));
        // Leave the position to the arrow keys, which do not snap.
        for (from, to, less, more) in [
            (1200_i32, left, Direction::Left, Direction::Right),
            (800, top, Direction::Up, Direction::Down),
        ] {
            for _ in 0..from.abs_diff(to) {
                let direction = if to < from { less } else { more };
                s.input(
                    Arrow {
                        direction,
                        shift: false,
                    },
                    OFF,
                );
            }
        }
        (s, p(grab.x + left - 1200, grab.y + top - 800))
    };
    // The vector in the specification.
    let (mut s, grab) = selected(409, 500);
    drag(&mut s, grab, p(grab.x - 4, grab.y));
    assert_eq!(s.rect(), Some(r(400, 500, 600, 600)));
    let (mut s, grab) = selected(409, 500);
    drag(&mut s, grab, p(grab.x - 3, grab.y));
    assert_eq!(s.rect(), Some(r(406, 500, 606, 600)));
    // The right edge is nearer to 900 than the left one is to any line.
    let (mut s, grab) = selected(690, 500);
    drag(&mut s, grab, p(grab.x + 8, grab.y));
    assert_eq!(s.rect(), Some(r(700, 500, 900, 600)));
    // Vertical travel alone does not pull the selection sideways.
    let (mut s, grab) = selected(402, 500);
    drag(&mut s, grab, p(grab.x, grab.y + 95));
    assert_eq!(s.rect(), Some(r(402, 600, 602, 700)));

    // Equal distances: the left edge at 100 beats the right edge at 306.
    let list = [window(r(100, 0, 306, 1080))];
    let mut s = region(single(96), TOOLBAR, &list);
    drag(&mut s, p(500, 500), p(700, 600));
    drag(&mut s, p(600, 550), p(203, 550));
    assert_eq!(s.rect(), Some(r(100, 500, 300, 600)));
}

#[test]
fn a_snapped_edge_lets_go_as_soon_as_the_cursor_leaves() {
    let mut s = plain(single(96), r(400, 300, 900, 700));
    s.input(Down(p(100, 100)), OFF);
    for (x, right) in (380..=420)
        .chain((380..420).rev())
        .map(|x: i32| (x, if x.abs_diff(400) <= 5 { 400 } else { x }))
    {
        s.input(Move(p(x, 200)), OFF);
        assert_eq!(s.rect(), Some(r(100, 100, right, 200)));
    }
}

#[test]
fn keys_and_marks_never_snap() {
    let mut s = plain(single(96), r(400, 300, 900, 700));
    drag(&mut s, p(100, 100), p(390, 200));
    for step in 1..=20 {
        s.input(
            Arrow {
                direction: Direction::Right,
                shift: false,
            },
            OFF,
        );
        assert_eq!(s.rect(), Some(r(100 + step, 100, 390 + step, 200)));
    }
    for step in 1..=20 {
        s.input(
            Arrow {
                direction: Direction::Left,
                shift: true,
            },
            OFF,
        );
        assert_eq!(s.rect(), Some(r(120, 100, 410 - step, 200)));
    }
    let locked = Marks {
        locked: true,
        unexported: true,
        ..OFF
    };
    for input in [Down(p(389, 199)), Move(p(398, 298)), Up(p(398, 298))] {
        assert_eq!(s.input(input, locked), Effect::None);
        assert_eq!(s.rect(), Some(r(120, 100, 390, 200)));
        assert_eq!(s.candidate(p(600, 500)), None);
    }
    // Undoing every mark brings snapping back.
    drag(&mut s, p(389, 199), p(397, 199));
    assert_eq!(s.rect(), Some(r(120, 100, 400, 200)));
}

#[test]
fn without_detection_nothing_is_marked_clicked_or_snapped() {
    let at = p(500, 500);
    let mut s = Region::new(single(96), TOOLBAR);
    assert_eq!(s.candidate(at), None);
    s.input(Down(at), OFF);
    assert_eq!(s.candidate(at), None);
    assert_eq!(s.input(Up(at), OFF), Effect::None);
    assert_eq!(s.rect(), None);
    // Even the monitor edge is not a target.
    drag(&mut s, p(500, 500), p(1917, 502));
    assert_eq!(s.rect(), Some(r(500, 500, 1917, 502)));
}

struct Random(u64);
impl Random {
    fn below(&mut self, n: i32) -> i32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as i32
    }
    fn point(&mut self, b: DesktopRect) -> Point {
        // A few points outside, as mouse capture can report them.
        p(
            b.left - 9 + self.below(b.width() + 18),
            b.top - 9 + self.below(b.height() + 18),
        )
    }
}

/// Every drag against a second region without detection and a linear search.
#[test]
fn random_drags_match_an_independent_model() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let layouts = [
        Layout::new(vec![
            screen(r(-60, -20, 0, 50), 144),
            screen(r(0, 0, 90, 70), 96),
        ])
        .unwrap(),
        Layout::new(vec![
            screen(r(0, 0, 80, 60), 192),
            screen(r(80, 25, 170, 90), 120),
        ])
        .unwrap(),
    ];
    let mut snapped = 0;
    for round in 0..30_000 {
        let layout = layouts[round % 2].clone();
        let b = layout.bounds();
        let mut frames = Vec::new();
        for _ in 0..random.below(4) {
            let (a, c) = (random.point(b), random.point(b));
            let frame = r(a.x.min(c.x), a.y.min(c.y), a.x.max(c.x), a.y.max(c.y));
            if frame.width() >= 3 && frame.height() >= 3 {
                frames.push(window(frame));
            }
        }
        let edges: Vec<_> = frames
            .iter()
            .filter_map(|w| w.frame.intersection(b))
            .chain(layout.monitors().iter().map(|m| m.rect))
            .collect();
        let xs: Vec<_> = edges.iter().flat_map(|r| [r.left, r.right]).collect();
        let ys: Vec<_> = edges.iter().flat_map(|r| [r.top, r.bottom]).collect();

        // The same selection for both, by the same keyboard-free route.
        let mut on = region(layout.clone(), TOOLBAR, &frames);
        let mut off = Region::new(layout.clone(), TOOLBAR);
        let inside = |random: &mut Random| {
            let at = random.point(b);
            p(
                at.x.clamp(b.left, b.right - 1),
                at.y.clamp(b.top, b.bottom - 1),
            )
        };
        let whole = layout.monitors()[round / 2 % 2].rect;
        for s in [&mut on, &mut off] {
            s.input(SelectAll(p(whole.left, whole.top)), OFF);
        }
        for _ in 0..random.below(60) {
            let direction = [Direction::Left, Direction::Up][random.below(2) as usize];
            for s in [&mut on, &mut off] {
                s.input(
                    Arrow {
                        direction,
                        shift: true,
                    },
                    OFF,
                );
            }
        }
        let before = on.rect().unwrap();
        assert_eq!(off.rect(), Some(before));

        let start = inside(&mut random);
        let end = random.point(b);
        let hit = on.hit(start);
        for s in [&mut on, &mut off] {
            send(
                s,
                &[
                    Down(start),
                    Move(inside(&mut Random(round as u64 + 1))),
                    Move(end),
                ],
            );
        }
        let Some(raw) = off.rect() else {
            assert_eq!(on.rect(), None);
            continue;
        };
        let Some(got) = on.rect() else {
            // Still within the click tolerance.
            assert!(on.candidate(end).is_some());
            continue;
        };
        assert_eq!(got.intersection(b), Some(got));
        let dpi = layout
            .monitors()
            .iter()
            .min_by_key(|m| {
                let dx = (m.rect.left - end.x).max(end.x - m.rect.right + 1).max(0);
                let dy = (m.rect.top - end.y).max(end.y - m.rect.bottom + 1).max(0);
                dx * dx + dy * dy
            })
            .unwrap()
            .dpi;
        let reach = 5 * dpi as i32 / 96;
        for (lines, travel, (l, h), (raw_l, raw_h), (old_l, old_h)) in [
            (
                &xs,
                start.x != end.x,
                (got.left, got.right),
                (raw.left, raw.right),
                (before.left, before.right),
            ),
            (
                &ys,
                start.y != end.y,
                (got.top, got.bottom),
                (raw.top, raw.bottom),
                (before.top, before.bottom),
            ),
        ] {
            assert!(l < h);
            snapped += i32::from((l, h) != (raw_l, raw_h));
            if !travel {
                assert_eq!((l, h), (raw_l, raw_h));
                continue;
            }
            let nearest = |at: i32| lines.iter().map(|line| (line - at).abs()).min().unwrap();
            if hit == ft_shot_core::region::Hit::Interior {
                assert_eq!(h - l, old_h - old_l);
                let best = nearest(raw_l).min(nearest(raw_h));
                let expected = if best > reach {
                    0
                } else if lines.contains(&(raw_l - best)) {
                    -best
                } else if lines.contains(&(raw_l + best)) {
                    best
                } else if lines.contains(&(raw_h - best)) {
                    -best
                } else {
                    best
                };
                assert_eq!(l - raw_l, expected);
                continue;
            }
            // At most one edge moves away from the unsnapped position, to the
            // nearest line, and only within reach.
            assert!(l == raw_l || h == raw_h);
            for (edge, raw) in [(l, raw_l), (h, raw_h)] {
                if edge != raw {
                    assert!(lines.contains(&edge));
                    assert_eq!((edge - raw).abs(), nearest(raw));
                    assert!(nearest(raw) <= reach);
                }
            }
        }
    }
    assert!(snapped > 5_000, "{snapped}");
}

#[test]
fn window_types_cannot_be_printed() {
    use std::{fmt::Debug, marker::PhantomData};
    struct Probe<T>(PhantomData<T>);
    trait Silent {
        const PRINTS: bool = false;
    }
    impl<T> Silent for Probe<T> {}
    // An inherent constant wins over the trait whenever its bound holds.
    impl<T: Debug> Probe<T> {
        const PRINTS: bool = true;
    }
    let printable = [
        Probe::<Point>::PRINTS,
        Probe::<Traits>::PRINTS,
        Probe::<TopLevel>::PRINTS,
        Probe::<Region>::PRINTS,
    ];
    assert_eq!(printable, [true, false, false, false]);
}
