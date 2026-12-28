use ft_shot_core::{
    notice::Notice,
    pin::{
        PinEffect::*,
        PinInput::{Arrow, DragTo, Raise, Wheel},
        WheelMode::*,
        *,
    },
    region::{DesktopRect, Direction::*, Point},
    watch::Choice,
};

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> DesktopRect {
    DesktopRect {
        left,
        top,
        right,
        bottom,
    }
}
fn pt(x: i32, y: i32) -> Point {
    Point { x, y }
}
fn at(left: i32, top: i32) -> PinPlacement {
    PinPlacement::AtDesktop { left, top }
}
fn monitor() -> DisplayMonitor {
    DisplayMonitor {
        monitor: rect(0, 0, 1920, 1080),
        work: rect(10, 40, 1920, 1080),
        dpi: 192,
        primary: true,
    }
}
fn secondary() -> DisplayMonitor {
    DisplayMonitor {
        monitor: rect(-1920, -200, 0, 880),
        work: rect(-1920, -200, 0, 840),
        dpi: 96,
        primary: false,
    }
}
fn displays() -> DisplayLayout {
    DisplayLayout::new(vec![monitor(), secondary()]).unwrap()
}
fn add(p: &mut PinCollection) -> PinId {
    p.create(400, 300, at(0, 0), true).unwrap()
}
fn cmd(p: &mut PinCollection, id: PinId, command: Command) -> PinEffect {
    p.interact(
        id,
        PinInput::Command(command, MenuOptions::default()),
        &displays(),
    )
}
fn wheel(
    p: &mut PinCollection,
    id: PinId,
    mode: WheelMode,
    delta: i32,
    cursor: Point,
) -> PinEffect {
    p.interact(
        id,
        Wheel {
            mode,
            delta,
            cursor,
        },
        &displays(),
    )
}
fn hint(id: PinId, mode: WheelMode, percent: u16) -> PinEffect {
    ShowPercent { id, mode, percent }
}

#[test]
fn layout_validates_work_areas_and_uses_a_stable_fallback() {
    let main = monitor();
    let left = secondary();
    assert!(DisplayLayout::new(vec![]).is_none());
    for m in [
        DisplayMonitor { dpi: 0, ..main },
        DisplayMonitor {
            work: rect(0, 0, 0, 500),
            ..main
        },
        DisplayMonitor {
            work: rect(-1, 0, 50, 50),
            ..main
        },
        DisplayMonitor {
            monitor: rect(0, 0, 0, 0),
            ..main
        },
        DisplayMonitor {
            monitor: rect(i32::MIN, 0, i32::MAX, 1080),
            ..main
        },
    ] {
        assert!(DisplayLayout::new(vec![m]).is_none());
    }
    let layout = DisplayLayout::new(vec![main, left]).unwrap();
    assert_eq!(layout.bounds(), rect(-1920, -200, 1920, 1080));
    assert_eq!(layout.primary_work(), main.work);
    assert_eq!(layout, DisplayLayout::new(vec![left, main]).unwrap());
    assert_eq!(
        DisplayLayout::new(vec![left]).unwrap().primary_work(),
        left.work
    );
}

#[test]
fn capture_and_annotation_placement_stays_one_to_one_across_dpi_boundaries() {
    let layout = DisplayLayout::new(vec![monitor(), secondary()]).unwrap();
    let mut p = PinCollection::default();
    let id = p.create(300, 200, at(-512, -144), true).unwrap();
    let v = p.get(id).unwrap();
    assert_eq!(v.content_rect(), rect(-512, -144, -212, 56));
    assert_eq!(v.outer_rect(2), rect(-514, -146, -210, 58));
    assert_eq!(v.scale, 1.0);
    for x in [-300, 600, -150] {
        assert_eq!(p.interact(id, DragTo(pt(x, 10)), &layout), Update(id));
        assert_eq!(p.get(id).unwrap().content_rect(), rect(x, 10, x + 300, 210));
    }
    assert_eq!(
        p.visible_content_rects(),
        vec![(id, rect(-150, 10, 150, 210))]
    );
}

#[test]
fn external_sources_center_or_align_both_axes_without_scaling() {
    let work_area = rect(-1920, -40, 0, 1040);
    for (w, h, x, y) in [
        (300, 200, -1110, 400),
        (5000, 3000, -1920, -40),
        (1921, 20, -1920, -40),
        (20, 1081, -1920, -40),
    ] {
        let v = PinView::new(
            PinId(1),
            w,
            h,
            PinPlacement::CenteredOnMonitor { work_area },
            false,
        )
        .unwrap();
        assert_eq!((v.left, v.top, v.scale), (x, y, 1.0));
        assert_eq!(v.display_size(), (w as i32, h as i32));
    }
}

#[test]
fn large_viewport_clips_source_outwards_without_inventing_edges() {
    let desktop = monitor().monitor;
    let mut p = PinCollection::default();
    let id = p.create(1920, 1080, at(-17, 10), false).unwrap();
    let small = p.get(id).unwrap().viewport(desktop, 2).unwrap();
    assert_eq!(small.window, small.outer);
    assert_eq!(small.source, Some(rect(0, 0, 1920, 1080)));
    wheel(&mut p, id, Zoom, 120 * 30, pt(-17, 10));
    let v = p.get(id).unwrap();
    assert_eq!(v.display_size(), (30720, 17280));
    let clip = v.viewport(desktop, 2).unwrap();
    assert_eq!(clip.outer, rect(-19, 8, 30705, 17292));
    assert_eq!(clip.window, rect(0, 8, 1920, 1080));
    assert_eq!(clip.destination, Some(rect(0, 10, 1920, 1080)));
    assert_eq!(clip.source, Some(rect(1, 0, 122, 67)));
    assert_eq!(
        clip.borders,
        Borders {
            left: false,
            top: true,
            right: false,
            bottom: false
        }
    );
    let end = v.viewport(rect(30700, 17286, 31000, 18000), 2).unwrap();
    assert_eq!(end.source, Some(rect(1919, 1079, 1920, 1080)));
    assert_eq!(
        end.borders,
        Borders {
            left: false,
            top: false,
            right: true,
            bottom: true
        }
    );
    let frame = v.viewport(rect(-19, 20, -17, 300), 2).unwrap();
    assert!(frame.borders.left);
    assert_eq!((frame.destination, frame.source), (None, None));
    assert!(v.viewport(rect(-500, -500, -100, -100), 2).is_none());
}

#[test]
fn invalid_geometry_cannot_damage_existing_pins_or_overflow() {
    let mut p = PinCollection::default();
    let id = add(&mut p);
    let before = *p.get(id).unwrap();
    for (w, h, placement) in [
        (0, 10, at(0, 0)),
        (1, 0, at(0, 0)),
        (u32::MAX, 1, at(0, 0)),
        (1, 1 << 27, at(0, 0)),
        (20, 10, at(i32::MAX, 0)),
        (2, 3, at(0, i32::MAX - 1)),
        (
            20,
            10,
            PinPlacement::CenteredOnMonitor {
                work_area: rect(i32::MIN, 0, i32::MAX, 20),
            },
        ),
    ] {
        assert_eq!(
            p.create(w, h, placement, true),
            Err(CreateError::InvalidGeometry)
        );
    }
    assert_eq!(p.total_count(), 1);
    assert_eq!(*p.get(id).unwrap(), before);
    let edge = p.create(1, 1, at(i32::MIN, i32::MAX - 1), true).unwrap();
    let v = p.get(edge).unwrap();
    assert_eq!(v.outer_rect(-1), v.content_rect());
    assert!(v.outer_rect(i32::MAX).width() > 0);
    assert_eq!(
        wheel(&mut p, edge, Zoom, i32::MAX, pt(i32::MAX, i32::MIN)),
        hint(edge, Zoom, 1600)
    );
    assert_eq!(p.get(edge).unwrap().content_rect().height(), 16);
    assert_eq!(
        wheel(&mut p, edge, Opacity, i32::MIN, pt(0, 0)),
        hint(edge, Opacity, 10)
    );
}

#[test]
fn recovery_and_reset_keep_the_full_content_at_the_coordinate_limit() {
    let mut p = PinCollection::default();
    let id = add(&mut p);
    let end = i32::MAX;
    let corner = rect(end - 5, end - 5, end, end);
    let layout = DisplayLayout::new(vec![DisplayMonitor {
        monitor: corner,
        work: corner,
        ..monitor()
    }])
    .unwrap();
    assert_eq!(p.apply_display_layout(&layout), vec![id]);
    let full = rect(end - 400, end - 300, end, end);
    assert_eq!(p.get(id).unwrap().content_rect(), full);
    p.interact(
        id,
        Wheel {
            mode: Zoom,
            delta: -120,
            cursor: pt(end - 1, end - 1),
        },
        &layout,
    );
    assert!(p.get(id).unwrap().left > full.left);
    p.interact(
        id,
        PinInput::Command(Command::ResetZoom, MenuOptions::default()),
        &layout,
    );
    assert_eq!(p.get(id).unwrap().content_rect(), full);
}

#[test]
fn reset_clamps_only_when_no_monitor_keeps_a_content_pixel() {
    let single = DisplayLayout::new(vec![monitor()]).unwrap();
    let dual = displays();
    for (layout, left, expected) in [
        (&single, -500, -399),
        (&single, -399, -399),
        (&single, -120, -120),
        (&dual, -500, -500),
    ] {
        let mut p = PinCollection::default();
        let id = add(&mut p);
        p.interact(
            id,
            Wheel {
                mode: Zoom,
                delta: 240,
                cursor: pt(0, 0),
            },
            layout,
        );
        p.interact(id, DragTo(pt(left, 80)), layout);
        assert_eq!(p.get(id).unwrap().left, left);
        let reset = PinInput::Command(Command::ResetZoom, MenuOptions::default());
        assert_eq!(p.interact(id, reset, layout), hint(id, Zoom, 100));
        let v = p.get(id).unwrap();
        assert_eq!((v.left, v.top, v.scale), (expected, 80, 1.0));
        assert!(layout.overlaps(v.content_rect()));
    }
}

#[test]
fn zoom_at_frame_keeps_the_anchor_until_the_last_pixel_would_disappear() {
    let layout = DisplayLayout::new(vec![monitor()]).unwrap();
    for (left, expected) in [(1919, 1919), (1918, 1919), (1900, 1901)] {
        let mut p = PinCollection::default();
        let id = p.create(400, 300, at(left, 20), true).unwrap();
        let input = Wheel {
            mode: Zoom,
            delta: 120,
            cursor: pt(left - 2, 20),
        };
        assert_eq!(p.interact(id, input, &layout), hint(id, Zoom, 125));
        assert_eq!(
            p.get(id).unwrap().content_rect(),
            rect(expected, 20, expected + 500, 395)
        );
    }
}

#[test]
fn shrinking_from_the_top_frame_cannot_round_the_last_pixel_off_screen() {
    let layout = DisplayLayout::new(vec![monitor()]).unwrap();
    let mut p = PinCollection::default();
    let id = p.create(1, 1, at(0, 10), true).unwrap();
    p.interact(
        id,
        Wheel {
            mode: Zoom,
            delta: 240,
            cursor: pt(0, 10),
        },
        &layout,
    );
    p.interact(id, DragTo(pt(-1, 10)), &layout);
    assert_eq!(p.get(id).unwrap().content_rect(), rect(-1, 10, 1, 12));
    // At the upper frame the anchored x would round from -0.5 to -1.
    let input = Wheel {
        mode: Zoom,
        delta: -120,
        cursor: pt(0, 9),
    };
    assert_eq!(p.interact(id, input, &layout), hint(id, Zoom, 125));
    assert_eq!(p.get(id).unwrap().content_rect(), rect(0, 10, 1, 11));
}

#[test]
fn zoom_anchors_rounded_display_dimensions_even_on_negative_desktops() {
    for c in [pt(-400, -300), pt(-200, -150), pt(-1, -1), pt(-301, -91)] {
        let mut p = PinCollection::default();
        let id = p.create(400, 300, at(-400, -300), false).unwrap();
        for percent in [125, 156] {
            let old = p.get(id).unwrap().content_rect();
            assert_eq!(wheel(&mut p, id, Zoom, 120, c), hint(id, Zoom, percent));
            let new = p.get(id).unwrap().content_rect();
            for (cursor, a, b, m, n) in [
                (c.x, old.left, new.left, old.width(), new.width()),
                (c.y, old.top, new.top, old.height(), new.height()),
            ] {
                let error = ((cursor - a) * n - (cursor - b) * m).abs();
                assert!(2 * error <= m);
            }
        }
        assert_eq!(p.get(id).unwrap().display_size(), (625, 469));
        assert_eq!(wheel(&mut p, id, Zoom, -240, c), hint(id, Zoom, 100));
        assert_eq!(p.get(id).unwrap().scale, 1.0);
        wheel(&mut p, id, Zoom, 240, c);
        let before = *p.get(id).unwrap();
        assert_eq!(cmd(&mut p, id, Command::ResetZoom), hint(id, Zoom, 100));
        assert_eq!(
            *p.get(id).unwrap(),
            PinView {
                scale: 1.0,
                ..before
            }
        );
    }
}

#[test]
fn scale_limits_keep_reporting_the_actual_stop() {
    for (w, h, percent, size) in [
        (400, 400, 5, (20, 20)),
        (32, 20, 80, (26, 16)),
        (16, 16, 100, (16, 16)),
        (10, 8, 100, (10, 8)),
        (15, 200, 100, (15, 200)),
    ] {
        let mut p = PinCollection::default();
        let id = p.create(w, h, at(0, 0), false).unwrap();
        let c = pt(0, 0);
        for delta in [-3600, -120] {
            assert_eq!(wheel(&mut p, id, Zoom, delta, c), hint(id, Zoom, percent));
            assert_eq!(p.get(id).unwrap().display_size(), size);
        }
        for delta in [3600, 120] {
            assert_eq!(wheel(&mut p, id, Zoom, delta, c), hint(id, Zoom, 1600));
            assert_eq!(p.get(id).unwrap().scale, 16.0);
        }
        if w < 16 {
            assert_eq!(wheel(&mut p, id, Zoom, -3600, c), hint(id, Zoom, 100));
            assert_eq!(p.get(id).unwrap().scale, 1.0);
        }
    }
}

#[test]
fn high_resolution_remainders_are_per_pin_and_reset_when_ctrl_changes() {
    let mut p = PinCollection::default();
    let a = add(&mut p);
    let b = add(&mut p);
    let c = pt(1, 1);
    assert_eq!(wheel(&mut p, a, Zoom, 90, c), Ignored);
    assert_eq!(wheel(&mut p, b, Zoom, 30, c), Ignored);
    assert_eq!(wheel(&mut p, a, Opacity, -60, c), Ignored);
    assert_eq!(wheel(&mut p, a, Opacity, -60, c), hint(a, Opacity, 90));
    assert_eq!(wheel(&mut p, a, Opacity, -90, c), Ignored);
    assert_eq!(wheel(&mut p, a, Zoom, 30, c), Ignored);
    assert_eq!(wheel(&mut p, a, Zoom, 90, c), hint(a, Zoom, 125));
    assert_eq!(wheel(&mut p, b, Zoom, 210, c), hint(b, Zoom, 156));
}

#[test]
fn opacity_and_alpha_saturate_without_altering_geometry() {
    let mut p = PinCollection::default();
    let id = add(&mut p);
    let before = *p.get(id).unwrap();
    assert_eq!(before.source_constant_alpha(), 255);
    for (steps, percent, alpha) in [
        (-3, 70, 179),
        (-6, 10, 26),
        (-1, 10, 26),
        (9, 100, 255),
        (1, 100, 255),
    ] {
        assert_eq!(
            wheel(&mut p, id, Opacity, steps * 120, pt(20, 10)),
            hint(id, Opacity, percent)
        );
        let v = *p.get(id).unwrap();
        assert_eq!(v.source_constant_alpha(), alpha);
        assert_eq!(
            v,
            PinView {
                opacity_percent: percent as u8,
                ..before
            }
        );
    }
}

#[test]
fn arrows_and_drag_keep_a_content_pixel_on_a_real_monitor() {
    let main = monitor();
    let layout = DisplayLayout::new(vec![main]).unwrap();
    let mut p = PinCollection::default();
    let id = add(&mut p);
    for _ in 0..3 {
        p.interact(id, Arrow(Right), &layout);
    }
    assert_eq!(p.get(id).unwrap().left, 3);
    for (target, expected, a, b) in [
        (pt(i32::MIN, i32::MIN), rect(-399, -299, 1, 1), Left, Up),
        (
            pt(i32::MAX, i32::MAX),
            rect(1919, 1079, 2319, 1379),
            Right,
            Down,
        ),
    ] {
        p.interact(id, DragTo(target), &layout);
        assert_eq!(p.get(id).unwrap().content_rect(), expected);
        for dir in [a, b] {
            assert_eq!(p.interact(id, Arrow(dir), &layout), Ignored);
            assert_eq!(p.get(id).unwrap().content_rect(), expected);
        }
        assert!(p.apply_display_layout(&layout).is_empty());
    }
    let layout = DisplayLayout::new(vec![main, secondary()]).unwrap();
    let small = p.create(10, 8, at(-4000, 1000), true).unwrap();
    p.interact(small, Arrow(Right), &layout);
    assert!(layout.overlaps(p.get(small).unwrap().content_rect()));
    p.interact(small, DragTo(pt(-100, 910)), &layout);
    assert_eq!(
        p.get(small).unwrap().content_rect(),
        rect(-100, 879, -90, 887)
    );
    p.interact(small, DragTo(pt(-100, 700)), &layout);
    assert_eq!(
        p.get(small).unwrap().content_rect(),
        rect(-100, 700, -90, 708)
    );
}

#[test]
fn unplug_moves_only_detached_content_and_preserves_both_kinds_of_hiding() {
    let mut p = PinCollection::default();
    let hidden = p.create(300, 200, at(-500, 50), false).unwrap();
    wheel(&mut p, hidden, Zoom, 120, pt(-500, 50));
    wheel(&mut p, hidden, Opacity, -360, pt(0, 0));
    p.toggle_all(false, false);
    let temporary = p.create(100, 200, at(-100, 10), true).unwrap();
    let saved = p.hide_visible_for_capture();
    let visible = p.create(100, 200, at(-100, 10), true).unwrap();
    let stays = p.create(100, 200, at(-99, 10), false).unwrap();
    let layout = DisplayLayout::new(vec![monitor()]).unwrap();
    assert_eq!(p.apply_display_layout(&layout), vec![visible]);
    for id in [visible, hidden, temporary] {
        let v = p.get(id).unwrap();
        assert_eq!((v.left, v.top), (10, 40));
        assert_eq!(v.visible(), id == visible);
    }
    let v = p.get(hidden).unwrap();
    assert_eq!(
        (v.scale, v.opacity_percent, v.topmost, v.user_hidden),
        (1.25, 70, false, true)
    );
    assert_eq!(p.get(stays).unwrap().left, -99);
    assert!(p.apply_display_layout(&layout).is_empty());
    assert_eq!(p.restore_after_capture(&saved), vec![temporary]);
    assert!(p.get(hidden).unwrap().user_hidden);
}

#[test]
fn toggle_preserves_stacking_and_independent_topmost_when_new_pins_arrive() {
    let mut p = PinCollection::default();
    let a = add(&mut p);
    let b = add(&mut p);
    assert_eq!(cmd(&mut p, b, Command::ToggleTopmost), Update(b));
    assert!(p.get(a).unwrap().topmost);
    assert!(!p.get(b).unwrap().topmost);
    wheel(&mut p, b, Zoom, 240, pt(120, 100));
    wheel(&mut p, b, Opacity, -360, pt(0, 0));
    let before = *p.get(b).unwrap();
    assert_eq!(p.toggle_all(false, false), Hide(vec![b, a]));
    let c = add(&mut p);
    assert!(p.get(c).unwrap().topmost);
    assert_eq!(p.visible_content_rects(), vec![(c, rect(0, 0, 400, 300))]);
    assert_eq!(p.stats(false), (3, 2, false));
    assert_eq!(p.toggle_all(false, false), Hide(vec![c]));
    assert_eq!(p.toggle_all(false, false), Show(vec![b, a, c]));
    assert_eq!(*p.get(b).unwrap(), before);
    p.interact(a, Raise, &displays());
    assert_eq!(p.toggle_all(false, false), Hide(vec![b, c, a]));
    assert_eq!(p.toggle_all(false, false), Show(vec![b, c, a]));
}

#[test]
fn capture_excludes_only_visible_content_and_restores_only_the_saved_set() {
    let mut p = PinCollection::default();
    let a = add(&mut p);
    p.toggle_all(false, false);
    let b = add(&mut p);
    let c = add(&mut p);
    assert_eq!(p.visible_content_rects().len(), 2);
    assert_eq!(p.toggle_all(true, false), Ignored);
    assert_eq!(p.request_close_all(true), Ignored);
    assert_eq!(p.hide_visible_for_capture(), vec![b, c]);
    assert!(p.hide_visible_for_capture().is_empty());
    assert_eq!(p.stats(false), (3, 1, false));
    assert!(p.visible_content_rects().is_empty());
    assert!(!p.get(a).unwrap().capture_hidden);
    assert_eq!(p.restore_after_capture(&[a, b, b, PinId(999)]), vec![b]);
    assert_eq!(p.visible_content_rects(), vec![(b, rect(0, 0, 400, 300))]);
    assert_eq!(p.restore_after_capture(&[b, c]), vec![c]);
    assert!(!p.get(a).unwrap().visible());
}

#[test]
fn empty_collection_notifies_unless_overlay_blocks_the_action() {
    let mut p = PinCollection::default();
    assert_eq!(p.toggle_all(false, false), Notify(Notice::NoPins));
    assert_eq!(p.request_close_all(false), Notify(Notice::NoPins));
    assert_eq!(p.answer_close_all(Choice::Confirm), Ignored);
    assert_eq!(p.request_close_all(true), Ignored);
    assert_eq!(p.toggle_all(true, false), Ignored);
    assert_eq!(p.stats(false), (0, 0, false));
}

#[test]
fn save_dialog_blocks_toggle_but_confirmation_locks_all_user_interactions() {
    let mut p = PinCollection::default();
    let a = add(&mut p);
    assert_eq!(p.stats(true), (1, 0, true));
    assert_eq!(p.toggle_all(false, true), Notify(Notice::DialogOpen));
    assert_eq!(p.toggle_all(true, true), Ignored);
    assert!(p.get(a).unwrap().visible());
    // A background write without a dialog does not block or cancel on hide.
    assert_eq!(p.toggle_all(false, false), Hide(vec![a]));
    let b = add(&mut p);
    let before = *p.get(b).unwrap();
    let confirm = ConfirmClose {
        count: 2,
        default: Choice::Cancel,
    };
    assert_eq!(p.request_close_all(false), confirm);
    assert!(p.confirmation_open());
    assert_eq!(p.stats(false), (2, 1, true));
    assert_eq!(p.request_close_all(false), RaiseConfirmation);
    assert_eq!(p.create(1, 1, at(0, 0), false), Err(CreateError::Locked));
    assert_eq!(p.toggle_all(false, false), Notify(Notice::DialogOpen));
    assert_eq!(p.stats(false), (2, 1, true));
    assert!(p.hide_visible_for_capture().is_empty());
    for command in [Command::Close, Command::ToggleTopmost, Command::Save] {
        assert_eq!(cmd(&mut p, b, command), Ignored);
    }
    assert_eq!(p.interact(b, Raise, &displays()), Ignored);
    assert_eq!(wheel(&mut p, b, Zoom, 120, pt(0, 0)), Ignored);
    assert_eq!(p.answer_close_all(Choice::default()), CancelConfirmation);
    assert_eq!(*p.get(b).unwrap(), before);
    assert!(p.get(a).unwrap().user_hidden);
    assert_eq!(p.stats(false), (2, 1, false));
    assert_eq!(p.request_close_all(false), confirm);
    assert_eq!(
        p.answer_close_all(Choice::Confirm),
        CancelJobsThenClose(vec![a, b])
    );
    assert_eq!(p.stats(false), (0, 0, false));
    assert!(add(&mut p) > b);
}

#[test]
fn shutdown_bypasses_confirmation_and_stale_answers_do_nothing() {
    let mut p = PinCollection::default();
    let id = add(&mut p);
    p.request_close_all(false);
    assert_eq!(p.force_close_all(), CancelJobsThenClose(vec![id]));
    let next = add(&mut p);
    assert!(next > id);
    assert_eq!(p.answer_close_all(Choice::Confirm), Ignored);
    assert!(p.get(next).unwrap().visible());
}

#[test]
fn fifty_plus_one_pins_can_move_zoom_and_close_independently() {
    let layout = DisplayLayout::new(vec![monitor()]).unwrap();
    let mut p = PinCollection::default();
    let mut ids = Vec::new();
    for x in 0..51 {
        let id = p.create(1920, 1080, at(0, 0), true).unwrap();
        p.interact(id, DragTo(pt(x, 0)), &layout);
        wheel(&mut p, id, Zoom, 120, pt(x, 0));
        ids.push(id);
    }
    assert_eq!(p.total_count(), 51);
    for (i, id) in ids.into_iter().enumerate() {
        let v = p.get(id).unwrap();
        assert_eq!((v.left, v.scale), (i as i32, 1.25));
        assert_eq!(
            cmd(&mut p, id, Command::Close),
            CancelJobsThenClose(vec![id])
        );
        assert_eq!(cmd(&mut p, id, Command::Close), Ignored);
        assert!(p.get(id).is_none());
        assert!(p.restore_after_capture(&[id]).is_empty());
        assert_eq!(p.total_count(), 50 - i as u32);
    }
    assert!(add(&mut p) > PinId(51));
}

#[test]
fn menu_and_keyboard_share_copy_gate_and_extension_availability() {
    use Command::*;
    use MenuItem::{Action, Separator};
    let mut p = PinCollection::default();
    let id = add(&mut p);
    let options = MenuOptions::default();
    let base = menu_items(true, options);
    assert_eq!(
        base,
        vec![
            Action {
                command: Copy,
                label: "复制 (Ctrl+C)",
                enabled: false,
                checked: false
            },
            Action {
                command: Save,
                label: "保存 (Ctrl+S)",
                enabled: true,
                checked: false
            },
            Action {
                command: SaveAs,
                label: "另存为…",
                enabled: true,
                checked: false
            },
            Separator,
            Action {
                command: ResetZoom,
                label: "恢复 100% (Ctrl+0)",
                enabled: true,
                checked: false
            },
            Action {
                command: ToggleTopmost,
                label: "保持在最上层",
                enabled: true,
                checked: true
            },
            Separator,
            Action {
                command: Manage,
                label: "管理贴图…",
                enabled: true,
                checked: false
            },
            Action {
                command: Close,
                label: "关闭 (Esc)",
                enabled: true,
                checked: false
            },
        ]
    );
    for command in [Copy, Extension(0x2000)] {
        assert_eq!(cmd(&mut p, id, command), Ignored);
    }
    for command in [Save, SaveAs] {
        assert_eq!(cmd(&mut p, id, command), Dispatch(id, command));
    }
    let enabled = MenuOptions {
        copy_available: true,
        extensions: &[MenuExtension {
            id: 0x2000,
            label: ft_common::lang::Text::same("识别文字"),
            enabled: true,
        }],
    };
    let menu = menu_items(false, enabled);
    assert!(matches!(
        menu[0],
        Action {
            command: Copy,
            enabled: true,
            ..
        }
    ));
    assert!(matches!(
        menu[2],
        Action {
            command: SaveAs,
            label: "另存为…",
            ..
        }
    ));
    assert!(matches!(
        menu[3],
        Action {
            command: Extension(0x2000),
            label: "识别文字",
            ..
        }
    ));
    assert!(matches!(
        menu[6],
        Action {
            command: ToggleTopmost,
            checked: false,
            ..
        }
    ));
    for command in [Copy, SaveAs, Extension(0x2000)] {
        assert_eq!(
            p.interact(id, PinInput::Command(command, enabled), &displays()),
            Dispatch(id, command)
        );
    }
}

#[test]
fn the_list_of_pins_reaches_hidden_and_lost_ones() {
    let layout = displays();
    let mut p = PinCollection::default();
    let a = p.create(100, 80, at(100, 100), false).unwrap();
    let b = p.create(100, 80, at(120, 100), false).unwrap();
    assert_eq!(p.set_hidden(Some(a), true), Hide(vec![a]));
    assert_eq!(p.set_hidden(Some(a), true), Hide(vec![]));
    assert_eq!(cmd(&mut p, a, Command::ToggleTopmost), Ignored);
    let options = MenuOptions::default();
    assert_eq!(
        p.manage(a, Command::ToggleTopmost, options, &layout),
        Update(a)
    );
    assert!(p.get(a).unwrap().topmost && p.get(a).unwrap().user_hidden);
    assert_eq!(p.manage(a, Command::Copy, options, &layout), Ignored);
    assert_eq!(
        p.manage(a, Command::Save, options, &layout),
        Dispatch(a, Command::Save)
    );
    assert_eq!(p.set_hidden(None, false), Show(vec![a]));

    // Where it can be seen it stays. A last pixel at the edge is not enough.
    let before = *p.get(b).unwrap();
    assert_eq!(p.reveal(b, &layout), Update(b));
    assert_eq!(p.get(b), Some(&before));
    let bounds = layout.bounds();
    let far = Point {
        x: bounds.right - 1,
        y: bounds.bottom - 1,
    };
    p.interact(b, PinInput::DragTo(far), &layout);
    p.reveal(b, &layout);
    let r = p.get(b).unwrap().content_rect();
    assert_eq!(layout.primary_work().intersection(r), Some(r));
}

#[test]
fn the_light_of_a_new_pin_breathes_then_stands_and_goes() {
    use glow::{light, Light, LASTS_MS};
    let full = |moves| {
        Some(Light {
            strength: 255,
            moves,
        })
    };
    // At its strongest at once, and three times weaker on the way.
    assert_eq!(light(0, false), full(true));
    let weak = (0..2700).filter(|&t| light(t, false).unwrap().strength < 70);
    assert!(weak.count() > 300);
    assert_eq!(light(2700, false), full(false));
    assert_eq!(light(LASTS_MS - 700, false), full(false));
    let last = light(LASTS_MS - 60, false).unwrap();
    assert!(last.moves && last.strength < 30);
    assert_eq!(light(LASTS_MS, false), None);
    // Where Windows does not animate, it only comes and goes.
    assert!((0..LASTS_MS).all(|t| light(t, true) == full(false)));
    assert_eq!(light(LASTS_MS + 5, true), None);
}

#[test]
fn the_light_lies_around_a_pin_and_over_it_only_at_the_edge_of_a_screen() {
    let layout = displays();
    let light = |width, height, place| {
        let view = PinView::new(PinId(1), width, height, place, true).unwrap();
        let glow = glow::Glow::around(&view, 2, &layout)?;
        let strips = glow.strips();
        for (i, a) in strips.iter().enumerate() {
            assert!(strips[..i].iter().all(|b| b.intersection(*a).is_none()));
        }
        Some((glow, strips, view.outer_rect(2)))
    };
    // 200%, so it reaches 32 pixels.
    let (glow, strips, outer) = light(400, 300, at(500, 400)).unwrap();
    assert_eq!(
        strips,
        [
            rect(466, 366, 934, 398),
            rect(466, 702, 934, 734),
            rect(466, 398, 498, 702),
            rect(902, 398, 934, 702),
        ]
    );
    assert!(strips.iter().all(|s| s.intersection(outer).is_none()));
    assert_eq!((glow.alpha(497, 500), glow.alpha(498, 500)), (255, 0));
    assert!(glow.alpha(485, 500) > glow.alpha(475, 500));
    assert!(glow.alpha(466, 500) < 5 && glow.alpha(466, 366) == 0);

    // A picture of the whole screen has no room around it.
    let (glow, strips, _) = light(1920, 1080, at(0, 0)).unwrap();
    let screen = rect(0, 0, 1920, 1080);
    assert_eq!(strips.len(), 4);
    assert!(strips.iter().all(|s| s.intersection(screen) == Some(*s)));
    assert_eq!(glow.alpha(0, 500), 255);
    assert_eq!(glow.alpha(1919, 1079), 255);
    assert_eq!(glow.alpha(900, 500), 0);

    // At one edge only that side goes inwards. A tiny pin has it all over.
    let (glow, strips, _) = light(400, 300, at(500, 0)).unwrap();
    assert_eq!(strips[0], rect(466, 0, 934, 32));
    assert_eq!((glow.alpha(700, 0), glow.alpha(700, 200)), (255, 0));
    let (_, strips, _) = light(1, 1, at(0, 0)).unwrap();
    assert!(!strips.is_empty());
    assert!(light(10, 10, at(5000, 5000)).is_none());
}
