use ft_shot_core::{
    notice::{HostNotice, Notice},
    region::{
        DesktopRect,
        Direction::{Down as South, Left, Right, Up as North},
        Effect, Hit,
        Input::*,
        Item, Layout, Marks, Monitor, Point, Purpose, Region,
    },
    settings::Selection,
    wire::{handshake, FromHelper, VERSION},
};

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
fn primary() -> Monitor {
    screen(r(0, 0, 1920, 1080), 96)
}
fn layout() -> Layout {
    Layout::new(vec![primary(), screen(r(1920, 0, 5760, 2160), 192)]).unwrap()
}
fn capture() -> Region {
    Region::new(layout(), Purpose::Capture(Selection::Toolbar))
}
fn drag(s: &mut Region, a: Point, b: Point) -> Effect {
    let marks = Marks::default();
    assert_eq!(s.input(Down(a), marks), Effect::None);
    assert_eq!(s.input(Move(b), marks), Effect::None);
    s.input(Up(b), marks)
}
fn ready() -> Region {
    let mut s = capture();
    assert_eq!(
        drag(&mut s, p(100, 100), p(200, 200)),
        Effect::Selected(Selection::Toolbar)
    );
    s
}

#[test]
fn mixed_dpi_physical_grid_and_border() {
    let mut s = capture();
    for (a, b) in [(p(1800, 100), p(2120, 300)), (p(2120, 300), p(1800, 100))] {
        s.reset();
        drag(&mut s, a, b);
        let area = s.rect().unwrap();
        assert_eq!(area.dimensions(), "320 × 200");
        assert_eq!(
            area.intersection(primary().rect),
            Some(r(1800, 100, 1920, 300))
        );
        let right = s.layout().at(p(2120, 300)).unwrap().rect;
        assert_eq!(area.intersection(right), Some(r(1920, 100, 2120, 300)));
        assert_eq!(right.local(p(area.right - 1, area.bottom - 1)), p(199, 299));
        assert_eq!(right.desktop(p(-120, 100)), p(1800, 100));
    }
    let right = screen(r(1920, 0, 5760, 2160), 144);
    let mut s = Region::new(
        Layout::new(vec![primary(), right]).unwrap(),
        Purpose::Capture(Selection::Toolbar),
    );
    drag(&mut s, p(2000, 101), p(2010, 111));
    let area = s.rect().unwrap();
    assert_eq!(area.dimensions(), "10 × 10");
    assert_eq!(right.rect.local(p(area.left, area.top)), p(80, 101));
    assert_eq!(
        right.rect.local(p(area.right - 1, area.bottom - 1)),
        p(89, 110)
    );
}

#[test]
fn staggered_gap_and_exposed_edges() {
    let second = screen(r(1920, 300, 3840, 1380), 144);
    let layout = Layout::new(vec![primary(), second]).unwrap();
    let mut s = Region::new(layout, Purpose::Capture(Selection::Toolbar));
    drag(&mut s, p(1800, 0), p(2040, 400));
    let area = s.rect().unwrap();
    assert_eq!(area.dimensions(), "240 × 400");
    for y in 0..400 {
        for x in 0..240 {
            let pt = area.desktop(p(x, y));
            assert_eq!(s.layout().at(pt).is_none(), x >= 120 && y < 300);
        }
    }
    for (to, right) in [
        (p(1919, 299), 1920),
        (p(1919, 300), 1919),
        (p(1920, 300), 1920),
    ] {
        s.reset();
        drag(&mut s, p(0, 0), to);
        assert_eq!(s.rect(), Some(r(0, 0, right, to.y)));
    }
    s.reset();
    drag(&mut s, p(3839, 1379), p(-20, -20));
    assert_eq!(s.rect(), Some(s.layout().bounds()));
    s.reset();
    drag(&mut s, p(0, 0), p(5000, 5000));
    assert_eq!(s.rect(), Some(s.layout().bounds()));
}

#[test]
fn staggered_seam_does_not_add_width_or_overshoot_during_resize() {
    let second = screen(r(1920, 300, 3840, 1380), 144);
    let layout = Layout::new(vec![primary(), second]).unwrap();
    let mut s = Region::new(layout, Purpose::Capture(Selection::Toolbar));
    assert_eq!(drag(&mut s, p(1919, 100), p(1919, 400)), Effect::None);
    assert_eq!(s.rect(), None);
    drag(&mut s, p(100, 100), p(200, 200));
    for x in [199, 203] {
        drag(&mut s, p(x, 150), p(1919, 150));
        assert_eq!(s.rect(), Some(r(100, 100, 1920, 200)));
        s.reset();
        drag(&mut s, p(100, 100), p(200, 200));
    }
}

#[test]
fn portrait_negative_coordinates_and_snapshot_changes() {
    let left = screen(r(-1080, -500, 0, 1420), 144);
    let layout = Layout::new(vec![left, primary()]).unwrap();
    assert_eq!(layout.bounds(), r(-1080, -500, 1920, 1420));
    assert_eq!(layout.at(p(-1, -1)), Some(left));
    assert_eq!(layout.at(p(0, -1)), None);
    assert_eq!(layout, Layout::new(vec![primary(), left]).unwrap());
    for changed in [
        vec![primary()],
        vec![primary(), screen(left.rect, 192)],
        vec![primary(), screen(r(-1080, -501, 0, 1419), 144)],
    ] {
        assert_ne!(layout, Layout::new(changed).unwrap());
    }
    assert!(Layout::new(vec![]).is_none());
    assert!(Layout::new(vec![screen(r(0, 0, 0, 5), 96)]).is_none());
    assert!(Layout::new(vec![screen(left.rect, 0)]).is_none());
    let mut s = Region::new(layout, Purpose::Capture(Selection::Toolbar));
    drag(&mut s, p(-1080, -500), p(0, 0));
    assert_eq!(s.rect(), Some(r(-1080, -500, 0, 0)));
    s.input(SelectAll(p(-5, 900)), Marks::default());
    assert_eq!(s.rect(), Some(left.rect));
}

#[test]
fn placement_measures_at_target_dpi_and_keeps_controls_on_one_monitor() {
    for dpi in [96, 144, 192] {
        let m = screen(r(1920, 0, 5760, 2160), dpi);
        let layout = Layout::new(vec![primary(), m]).unwrap();
        let place = |area, item| {
            let result = layout
                .place(area, item, |d| (d as i32 * 2, d as i32 / 2))
                .unwrap();
            assert_eq!(result.monitor, m);
            assert_eq!(result.rect.intersection(m.rect), Some(result.rect));
            assert_eq!(result.rect.width(), dpi as i32 * 2);
            result.rect
        };
        let area = r(2200, 200, 3000, 1000);
        let size = place(area, Item::Dimensions);
        assert_eq!((size.left, size.bottom), (2200, 200));
        let bar = place(area, Item::Toolbar);
        assert_eq!((bar.left, bar.top), (2600 - dpi as i32, 1000));
        assert_eq!(place(r(2200, 200, 3000, 2160), Item::Toolbar).bottom, 200);
        assert_eq!(place(m.rect, Item::Toolbar).bottom, 2160);
        assert_eq!(place(m.rect, Item::Dimensions).top, 0);
        assert_eq!(place(r(1800, 0, 1940, 100), Item::Toolbar).left, 1920);
        assert!(layout
            .place(m.rect, Item::Toolbar, |_| (4000, 20))
            .is_none());
    }
}

#[test]
fn gap_anchor_uses_largest_overlap() {
    let layout = Layout::new(vec![primary(), screen(r(1920, 0, 3000, 500), 144)]).unwrap();
    let bar = layout
        .place(r(100, 100, 2050, 700), Item::Toolbar, |_| (200, 40))
        .unwrap();
    assert_eq!(bar.monitor, primary());
    assert_eq!(bar.rect, r(910, 700, 1110, 740));
}

#[test]
fn notices_round_trip_and_reject_old_version() {
    assert_eq!(VERSION, 22);
    assert_eq!(handshake(1), FromHelper::Mismatch {});
    for (notice, text) in [
        (
            Notice::DisplayChanged {
                discarded_marks: false,
            },
            "屏幕设置已改变，截图已取消",
        ),
        (
            Notice::DisplayChanged {
                discarded_marks: true,
            },
            "屏幕设置已改变，截图已取消，标注已舍弃",
        ),
        (Notice::CaptureFailed, "无法截图"),
        (
            Notice::RecordingGone,
            "没有复制：文件已不在原来的位置",
        ),
    ] {
        assert_eq!(HostNotice::Helper(notice.clone()).text(), text);
        let message = FromHelper::Notice(notice);
        assert_eq!(FromHelper::decode(&message.encode().unwrap()), Ok(message));
    }
}

#[test]
fn empty_click_and_thin_regions() {
    let mut s = capture();
    let marks = Marks::default();
    for b in [p(5, 5), p(5, 8), p(10, 5)] {
        assert_eq!(drag(&mut s, p(5, 5), b), Effect::None);
        assert_eq!(s.rect(), None);
        assert!(s.aiming(marks));
        assert_eq!(s.input(Enter, marks), Effect::None);
        assert_eq!(s.input(DoubleClick(b), marks), Effect::None);
    }
    for b in [p(6, 55), p(55, 6), p(6, 6)] {
        s.reset();
        drag(&mut s, p(5, 5), b);
        assert_eq!(s.rect(), Some(r(5, 5, b.x, b.y)));
    }
    drag(&mut s, p(5, 5), p(9, 10));
    assert_eq!(s.rect(), Some(r(9, 10, 10, 11)));
}

#[test]
fn all_handles_and_dpi_radius() {
    let m = Marks::default();
    for (start, hit, expected) in [
        (p(100, 100), Hit::TopLeft, r(110, 110, 200, 200)),
        (p(100, 150), Hit::Left, r(110, 100, 200, 200)),
        (p(100, 199), Hit::BottomLeft, r(110, 100, 200, 210)),
        (p(150, 199), Hit::Bottom, r(100, 100, 200, 210)),
        (p(199, 199), Hit::BottomRight, r(100, 100, 210, 210)),
        (p(199, 150), Hit::Right, r(100, 100, 210, 200)),
        (p(199, 100), Hit::TopRight, r(100, 110, 210, 200)),
        (p(150, 100), Hit::Top, r(100, 110, 200, 200)),
        (p(150, 150), Hit::Interior, r(110, 110, 210, 210)),
    ] {
        let mut s = ready();
        assert_eq!(s.hit(start), hit);
        s.input(Down(start), m);
        assert_eq!(s.aiming(m), hit != Hit::Interior);
        assert_eq!(s.input(Up(p(start.x + 10, start.y + 10)), m), Effect::None);
        assert_eq!(s.rect(), Some(expected));
        assert!(!s.aiming(m));
    }
    let mut s = ready();
    assert_eq!(s.hit(p(96, 150)), Hit::Left);
    assert_eq!(s.hit(p(95, 150)), Hit::Outside);
    drag(&mut s, p(2200, 100), p(2300, 200));
    assert_eq!(s.hit(p(2192, 150)), Hit::Left);
    assert_eq!(s.hit(p(2191, 150)), Hit::Outside);
}

#[test]
fn flip_at_coincidence_then_move_and_reselect() {
    let mut s = ready();
    let m = Marks::default();
    s.input(Down(p(100, 100)), m);
    s.input(Move(p(200, 200)), m);
    assert_eq!(s.rect(), Some(r(199, 199, 200, 200)));
    s.input(Up(p(250, 270)), m);
    assert_eq!(s.rect(), Some(r(200, 200, 250, 270)));
    drag(&mut s, p(225, 220), p(-40, -40));
    assert_eq!(s.rect(), Some(r(0, 0, 50, 70)));
    drag(&mut s, p(25, 35), p(6000, 3000));
    assert_eq!(s.rect(), Some(r(5710, 2090, 5760, 2160)));
    s.input(Down(p(120, 120)), m);
    assert_eq!(s.rect(), None);
    s.input(Up(p(150, 150)), m);
    assert_eq!(s.rect(), Some(r(120, 120, 150, 150)));
}

#[test]
fn arrows_keep_size_or_resize_only_bottom_right() {
    let mut s = ready();
    let m = Marks::default();
    for direction in [Right, Right, Right, South, South] {
        s.input(
            Arrow {
                direction,
                shift: direction == South,
            },
            m,
        );
    }
    assert_eq!(s.rect(), Some(r(103, 100, 203, 202)));
    for _ in 0..110 {
        for direction in [Left, North] {
            s.input(
                Arrow {
                    direction,
                    shift: true,
                },
                m,
            );
        }
    }
    assert_eq!(s.rect(), Some(r(103, 100, 104, 101)));
    s.input(SelectAll(p(2100, 300)), m);
    assert_eq!(s.rect(), Some(r(1920, 0, 5760, 2160)));
    for direction in [Right, South] {
        for shift in [false, true] {
            s.input(Arrow { direction, shift }, m);
        }
    }
    s.input(
        Arrow {
            direction: North,
            shift: false,
        },
        m,
    );
    assert_eq!(s.rect(), Some(r(1920, 0, 5760, 2160)));
}

#[test]
fn marks_and_editor_gate_input_and_discard() {
    let mut s = ready();
    let locked = Marks {
        locked: true,
        unexported: true,
        ..Marks::default()
    };
    let editing = Marks {
        text_editing: true,
        ..Marks::default()
    };
    for marks in [locked, editing] {
        for input in [
            Down(p(100, 100)),
            Up(p(90, 90)),
            Down(p(250, 250)),
            Up(p(260, 260)),
            Arrow {
                direction: Left,
                shift: false,
            },
            Arrow {
                direction: Right,
                shift: true,
            },
            SelectAll(p(0, 0)),
        ] {
            assert_eq!(s.input(input, marks), Effect::None);
            assert_eq!(s.rect(), Some(r(100, 100, 200, 200)));
        }
    }
    assert_eq!(s.input(Enter, editing), Effect::None);
    assert_eq!(s.input(Escape, editing), Effect::None);
    assert_eq!(
        s.input(
            Escape,
            Marks {
                composing: true,
                ..Marks::default()
            }
        ),
        Effect::None
    );
    assert_eq!(s.input(Enter, locked), Effect::Selected(Selection::Copy));
    for input in [Escape, Cancel] {
        assert_eq!(s.input(input, locked), Effect::ConfirmDiscard);
        assert_eq!(s.input(input, Marks::default()), Effect::Close);
    }
    s.input(
        Arrow {
            direction: Left,
            shift: false,
        },
        Marks::default(),
    );
    assert_eq!(s.rect(), Some(r(99, 100, 199, 200)));
}

#[test]
fn completion_once_and_explicit_copy() {
    let m = Marks::default();
    for action in [
        Selection::Toolbar,
        Selection::Copy,
        Selection::Save,
        Selection::Pin,
    ] {
        let mut s = Region::new(layout(), Purpose::Capture(action));
        assert_eq!(s.input(Escape, m), Effect::Close);
        s.input(Down(p(100, 100)), m);
        s.input(Move(p(200, 200)), m);
        assert!(s.aiming(m));
        assert_eq!(s.input(Enter, m), Effect::Selected(Selection::Copy));
        assert_eq!(s.input(CaptureLost, m), Effect::Selected(action));
        assert_eq!(s.input(Up(p(230, 230)), m), Effect::None);
        assert_eq!(s.rect(), Some(r(100, 100, 200, 200)));
        assert_eq!(s.input(DoubleClick(p(200, 200)), m), Effect::None);
        assert_eq!(
            s.input(
                DoubleClick(p(150, 150)),
                Marks {
                    tool_selected: true,
                    ..m
                }
            ),
            Effect::None
        );
        assert_eq!(
            s.input(DoubleClick(p(150, 150)), m),
            Effect::Selected(Selection::Copy)
        );
        s.input(Down(p(100, 100)), m);
        s.input(Move(p(50, 50)), m);
        assert_eq!(s.input(CaptureLost, m), Effect::None);
        assert_eq!(s.rect(), Some(r(50, 50, 200, 200)));
        s.input(Down(p(0, 0)), m);
        assert_eq!(s.input(SelectAll(p(10, 10)), m), Effect::Selected(action));
        assert!(!s.dragging());
        assert_eq!(s.rect(), Some(primary().rect));
    }
}

#[test]
fn recognition_locks_until_reset_without_copy_or_toolbar() {
    let mut s = Region::new(layout(), Purpose::Ocr);
    let m = Marks::default();
    assert_eq!(drag(&mut s, p(10, 10), p(50, 50)), Effect::Recognize);
    for input in [
        Enter,
        DoubleClick(p(20, 20)),
        Down(p(10, 10)),
        Up(p(20, 20)),
        SelectAll(p(2000, 0)),
    ] {
        assert_eq!(s.input(input, m), Effect::None);
        assert_eq!(s.rect(), Some(r(10, 10, 50, 50)));
    }
    s.reset();
    assert_eq!(s.rect(), None);
    assert!(s.aiming(m));
    assert_eq!(s.input(SelectAll(p(0, 0)), m), Effect::Recognize);
}

#[test]
fn offset_handles_snap_to_exposed_top_and_left_but_not_shared_seams() {
    let second = screen(r(1920, 300, 3840, 1380), 144);
    let layout = Layout::new(vec![primary(), second]).unwrap();
    for offset in [-4, 4] {
        let mut s = Region::new(layout.clone(), Purpose::Capture(Selection::Toolbar));
        drag(&mut s, p(2000, 400), p(2300, 1300));
        drag(&mut s, p(2150, 400 + offset), p(2150, 300));
        assert_eq!(s.rect(), Some(r(2000, 300, 2300, 1300)));
        drag(&mut s, p(2000 + offset, 600), p(1920, 600));
        assert_eq!(s.rect(), Some(r(1920 - offset, 300, 2300, 1300)));
        drag(&mut s, p(1920, 1200), p(1930, 1200));
        drag(&mut s, p(1930, 1200), p(1920, 1200));
        assert_eq!(s.rect(), Some(r(1920, 300, 2300, 1300)));
    }
}

#[test]
fn double_click_belongs_to_editor_or_ime() {
    let mut s = ready();
    let m = Marks::default();
    for marks in [
        Marks {
            text_editing: true,
            ..m
        },
        Marks {
            composing: true,
            ..m
        },
    ] {
        assert_eq!(s.input(DoubleClick(p(150, 150)), marks), Effect::None);
    }
    assert_eq!(
        s.input(DoubleClick(p(150, 150)), m),
        Effect::Selected(Selection::Copy)
    );
}
