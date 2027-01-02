use super::*;

fn monitor(left: i32, top: i32, dpi: u32) -> Monitor {
    Monitor {
        rect: DesktopRect {
            left,
            top,
            right: left + 640,
            bottom: top + 480,
        },
        dpi,
    }
}

fn pixel(frame: &Frame, x: i32, y: i32) -> u32 {
    let dc = unsafe { CreateCompatibleDC(None) };
    assert!(!dc.is_invalid());
    // SAFETY: a private 1x1 target. Shift the viewport so the queried
    // source pixel lands at (0,0) without reading a real screen.
    unsafe {
        let bitmap = windows::core::Owned::new(CreateBitmap(1, 1, 1, 32, None));
        let old = SelectObject(dc, (*bitmap).into());
        assert!(SetViewportOrgEx(dc, -x, -y, None).as_bool());
        let drawn = frame.present(
            dc,
            windows::Win32::Foundation::RECT {
                left: x,
                top: y,
                right: x + 1,
                bottom: y + 1,
            },
        );
        let result = GetPixel(dc, x, y).0;
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
        assert!(drawn);
        result
    }
}

#[test]
fn mixed_dpi_render_has_exact_edges_and_no_seam() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let selection = DesktopRect {
        left: -50,
        top: 120,
        right: 160,
        bottom: 240,
    };
    let pixels = [44, 80, 160, 255].repeat(640 * 480);
    for dpi in [144, 192] {
        let a = monitor(-640, -40, 96);
        let b = monitor(0, 0, dpi);
        let layout = Layout::new(vec![a, b]).unwrap();
        for m in [a, b] {
            let mut frame = Frame::new(m, &pixels).unwrap();
            assert_eq!(pixel(&frame, 100, 100), 0x162850);
            let damage = frame
                .update(&pixels, &layout, None, Some(selection))
                .unwrap()
                .unwrap();
            assert!(
                damage.left >= 0 && damage.top >= 0 && damage.right <= 640 && damage.bottom <= 480
            );
            let y = 150 - m.rect.top;
            let edge = if m == a { 590 } else { 159 };
            let delta = if m == a { 1 } else { -1 };
            assert_eq!(pixel(&frame, edge, y), 0xf0c828);
            assert_eq!(pixel(&frame, edge + delta, y), 0x2c50a0);
            assert_eq!(pixel(&frame, edge - delta, y), 0x162850);
            let seam = if m == a { 639 } else { 0 };
            assert_eq!(pixel(&frame, seam, y), 0x2c50a0);
            for row in [120, 239] {
                assert_eq!(pixel(&frame, seam, row - m.rect.top), 0xf0c828);
            }
            frame
                .update(&pixels, &layout, Some(selection), None)
                .unwrap();
            assert_eq!(pixel(&frame, edge, y), 0x162850);
        }
    }
    assert!(pixels
        .as_chunks::<4>()
        .0
        .iter()
        .all(|p| *p == [44, 80, 160, 255]));
}

#[test]
fn moving_selection_erases_label_and_handles_on_previous_monitor() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let a = monitor(-640, 0, 96);
    let b = monitor(0, 0, 192);
    let layout = Layout::new(vec![a, b]).unwrap();
    let old = DesktopRect {
        left: -400,
        top: 120,
        right: -300,
        bottom: 200,
    };
    let pixels = vec![255; 640 * 480 * 4];
    let mut frame = Frame::new(a, &pixels).unwrap();
    frame.update(&pixels, &layout, None, Some(old)).unwrap();
    assert_eq!(old.dimensions(), "100 × 80");
    let label = frame::dimensions(&layout, old).unwrap();
    assert_eq!(label.rect.bottom, old.top);
    let plate = |frame: &Frame| {
        let x = label.rect.left.midpoint(label.rect.right) + 640;
        pixel(frame, x, label.rect.top + 4)
    };
    assert_ne!(plate(&frame), 0x7f7f7f);
    assert_eq!(pixel(&frame, 238, 160), 0xffffff);
    frame
        .update(&pixels, &layout, Some(old), Some(b.rect))
        .unwrap();
    assert_eq!(plate(&frame), 0x7f7f7f);
    assert_eq!(pixel(&frame, 238, 160), 0x7f7f7f);
    let inside = frame::dimensions(&layout, b.rect).unwrap();
    assert_eq!(inside.monitor, b);
    assert_eq!(inside.rect.top, b.rect.top);
    assert_eq!(inside.rect.height(), 2 * label.rect.height());
}

#[test]
fn capture_coordinates_are_signed_and_cursors_follow_hit_targets() {
    let screen = monitor(-640, -40, 192).rect;
    assert_eq!(
        point(screen, LPARAM(0xfffe_fffd_u32 as isize)),
        Point { x: -643, y: -42 }
    );
    for (hit, expected) in [
        (Hit::Outside, IDC_CROSS),
        (Hit::Interior, IDC_SIZEALL),
        (Hit::Right, IDC_SIZEWE),
        (Hit::Top, IDC_SIZENS),
        (Hit::TopLeft, IDC_SIZENWSE),
        (Hit::BottomLeft, IDC_SIZENESW),
    ] {
        assert_eq!(shape(hit), expected);
    }
}

#[test]
fn rejects_incomplete_frame_before_upload() {
    assert!(matches!(
        Frame::new(monitor(0, 0, 96), &[0; 4]),
        Err(Notice::CaptureFailed)
    ));
}

fn bar_for(layout: &Layout, selection: DesktopRect, recovery: bool) -> toolbar::Bar {
    let purpose = Purpose::Capture(Selection::Toolbar);
    toolbar::for_purpose(layout, selection, recovery, purpose).unwrap()
}

#[test]
fn toolbar_follows_physical_edges_and_separates_the_label() {
    let a = monitor(-640, -40, 96);
    for dpi in [96, 144, 192] {
        let b = monitor(0, 0, dpi);
        let layout = Layout::new(vec![a, b]).unwrap();
        for (selection, expected) in [
            (
                DesktopRect {
                    left: -300,
                    top: 30,
                    right: 540,
                    bottom: 190,
                },
                b,
            ),
            (
                DesktopRect {
                    left: 130,
                    top: 280,
                    right: 370,
                    bottom: 480,
                },
                b,
            ),
            (
                DesktopRect {
                    left: -345,
                    top: 360,
                    right: -340,
                    bottom: 414,
                },
                a,
            ),
            (b.rect, b),
        ] {
            let mut p = bar_for(&layout, selection, false);
            assert_eq!(p.monitor, expected);
            for sub in [None, Some(false), Some(true)] {
                p.sub = sub.map(|layer| toolbar::Sub { mask: false, layer });
                for (_, r) in toolbar::slots(p) {
                    assert_eq!(r.intersection(expected.rect), Some(r));
                    let label = frame::dimensions(&layout, selection).unwrap();
                    assert!(r.intersection(label.rect).is_none());
                    let covered = r.intersection(selection);
                    assert_eq!(covered, (selection == b.rect).then_some(r));
                }
            }
        }
    }
}

/// In the middle of the selection, below it or, where there is no room, in it.
#[test]
fn toolbar_starts_in_the_middle_of_the_selection() {
    for dpi in [96, 144] {
        let px = |n| frame::px(dpi, n);
        let mut m = monitor(0, 0, dpi);
        (m.rect.right, m.rect.bottom) = (px(1900), px(1000));
        let layout = Layout::new(vec![m]).unwrap();
        let small = DesktopRect {
            left: px(700),
            top: px(200),
            right: px(1400),
            bottom: px(700),
        };
        for selection in [m.rect, small] {
            let bar = bar_for(&layout, selection, false).rect;
            let middle = |r: DesktopRect| r.left.midpoint(r.right);
            assert!((middle(bar) - middle(selection)).abs() <= 1);
            let inside = selection == m.rect;
            assert_eq!(bar.intersection(selection).is_some(), inside);
        }
        // Not past the edge of the screen for one in a corner.
        let corner = DesktopRect {
            left: 0,
            right: px(200),
            ..small
        };
        assert_eq!(bar_for(&layout, corner, false).rect.left, 0);
    }
}

#[cfg(feature = "shot-test-actions")]
#[test]
fn result_validation_checks_alpha_and_global_coordinates() {
    let layout = Layout::new(vec![monitor(-640, -40, 96), monitor(0, 100, 192)]).unwrap();
    let origin = &layout;
    let rect = DesktopRect {
        left: -385,
        top: -39,
        right: -383,
        bottom: -38,
    };
    assert_eq!(
        probe::count_errors(origin, rect, &[0, 1, 255, 255, 1, 1, 0, 255]),
        0
    );
    assert_eq!(
        probe::count_errors(origin, rect, &[0, 1, 255, 0, 0, 1, 0, 255]),
        2
    );
    let gap = DesktopRect {
        left: 0,
        top: 0,
        right: 1,
        bottom: 1,
    };
    assert_eq!(probe::count_errors(origin, gap, &[0, 0, 0, 255]), 0);
    assert_eq!(probe::count_errors(origin, gap, &[2, 40, 128, 255]), 1);
}

use ft_shot_core::annotate::{Color, Mark, Tool};

/// From the largest button on the left to the hand on the picture on the
/// right, with the adjustments of the tool in a row of their own.
#[test]
fn rows_share_hit_targets_and_stay_on_screen_at_each_dpi() {
    for dpi in [96, 144, 192] {
        let mut m = monitor(-640, -40, dpi);
        m.rect.right = m.rect.left + frame::px(dpi, 1000);
        m.rect.bottom = m.rect.top + frame::px(dpi, 700);
        let layout = Layout::new(vec![m]).unwrap();
        for recovery in [false, true] {
            let mut main = vec![
                Button::Output(Selection::Copy),
                Button::Tool(Tool::Arrow),
                Button::Tool(Tool::Rect),
                Button::Tool(Tool::Ellipse),
                Button::Tool(Tool::Line),
                Button::Tool(Tool::Freehand),
                Button::Tool(Tool::Text),
                Button::Tool(Tool::Number),
                Button::Tool(Tool::Mosaic),
                Button::Tool(Tool::Blur),
                Button::Undo,
                Button::Redo,
                Button::Scroll,
                Button::Record,
                Button::Recognize,
                Button::Output(Selection::Pin),
                Button::Output(Selection::Save),
            ];
            if recovery {
                main.push(Button::SaveAs);
            }
            main.extend([Button::Cancel, Button::Pointer]);
            let layer = [Button::LayerUp, Button::LayerDown, Button::LayerDelete];
            let mut palette = vec![Button::Shade, Button::Hue];
            palette.extend(Color::PALETTE.map(Button::Swatch));
            palette.push(Button::More);
            for (sub, open, extra) in [
                (None, false, vec![]),
                (
                    Some((false, false)),
                    false,
                    vec![Button::Size, Button::Color],
                ),
                (Some((true, false)), false, vec![Button::Size]),
                (
                    Some((true, true)),
                    false,
                    [&[Button::Size][..], &layer].concat(),
                ),
                (
                    Some((false, true)),
                    true,
                    [&[Button::Size, Button::Color][..], &layer, &palette].concat(),
                ),
            ] {
                for rect in [
                    m.rect,
                    DesktopRect {
                        bottom: 250,
                        ..m.rect
                    },
                    DesktopRect {
                        top: 310,
                        left: -80,
                        right: 40,
                        ..m.rect
                    },
                ] {
                    let mut bar = bar_for(&layout, rect, recovery);
                    let place = bar.rect;
                    bar.sub = sub.map(|(mask, layer)| toolbar::Sub { mask, layer });
                    bar.palette = open;
                    assert_eq!(bar.rect, place);
                    let slots = toolbar::slots(bar);
                    let buttons: Vec<_> = slots.iter().map(|(b, _)| *b).collect();
                    assert_eq!(buttons, [&main[..], &extra].concat());
                    let widest = slots.iter().take(main.len()).max_by_key(|(_, r)| r.width());
                    assert_eq!(widest.unwrap().0, Button::Output(Selection::Copy));
                    for (i, &(button, r)) in slots.iter().enumerate() {
                        assert_eq!(r.top == bar.rect.top, i < main.len());
                        assert_eq!(r.intersection(bar.area()), Some(r));
                        assert_eq!(r.intersection(m.rect), Some(r));
                        for (x, y) in [(r.left, r.top), (r.right - 1, r.bottom - 1)] {
                            let p = Point { x, y };
                            assert_eq!(toolbar::hit(bar, p), Some(button), "{button:?}");
                            assert!(!bar.grips(p));
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_gap_between_the_rows_belongs_to_the_picture() {
    let layout = Layout::new(vec![monitor(0, 0, 96)]).unwrap();
    let selection = DesktopRect {
        left: 100,
        top: 60,
        right: 600,
        bottom: 200,
    };
    let mut bar = bar_for(&layout, selection, false);
    bar.sub = Some(toolbar::Sub {
        mask: false,
        layer: true,
    });
    let slots = toolbar::slots(bar);
    let size = slots.iter().find(|(b, _)| *b == Button::Size).unwrap().1;
    assert!(size.top > bar.rect.bottom);
    let between = Point {
        x: size.left + 5,
        y: size.top - 1,
    };
    assert!(!bar.grips(between) && toolbar::hit(bar, between).is_none());
    assert!(bar.grips(bar.grip()));
}

#[test]
fn the_size_control_reaches_every_size_and_keeps_masks_unreadable() {
    let layout = Layout::new(vec![monitor(0, 0, 96)]).unwrap();
    for (mask, least) in [(false, 1), (true, 6)] {
        let mut bar = bar_for(&layout, monitor(0, 0, 96).rect, false);
        bar.sub = Some(toolbar::Sub { mask, layer: false });
        let sizes: Vec<u8> = (0..640).map(|x| bar.size_at(x).unwrap().into()).collect();
        let mut seen = sizes.clone();
        seen.dedup();
        assert_eq!(seen, (least..=24).collect::<Vec<u8>>());
    }
}

struct Solid {
    crops: Cell<usize>,
    fail: Cell<bool>,
}

impl Background for Solid {
    fn pixel(&self, _: Point) -> Option<[u8; 4]> {
        Some([44, 80, 160, 255])
    }
    fn screens(&self) -> impl Iterator<Item = (DesktopRect, &[u8])> {
        std::iter::empty()
    }
    fn copy_rect(&self, rect: DesktopRect) -> Result<capture::Shot, Notice> {
        self.crops.set(self.crops.get() + 1);
        if self.fail.get() {
            return Err(Notice::OutOfMemory);
        }
        Ok(capture::Shot {
            rect,
            bgra: [44, 80, 160, 255].repeat((rect.width() * rect.height()) as usize),
        })
    }
}

fn fixture(purpose: Purpose) -> Overlay<Solid> {
    let settings = Settings::defaults(&ft_shot_core::settings::Context {
        pictures: r"C:\Pictures",
        videos: r"C:\Videos",
        installed: &|_| false,
    });
    let layout = Layout::new(vec![monitor(0, 0, 96)]).unwrap();
    let loupe = loupe::Loupe::new(&settings, &layout).unwrap();
    let mut o = Overlay::new(
        layout,
        purpose,
        Solid {
            crops: Cell::new(0),
            fail: Cell::new(false),
        },
        HWND::default(),
        &settings,
        AnnotatePrefs::default(),
    );
    o.loupe = loupe;
    o
}

fn ready() -> Overlay<Solid> {
    let o = fixture(Purpose::Capture(Selection::Toolbar));
    o.input(Input::Down(Point { x: 100, y: 100 }));
    o.input(Input::Up(Point { x: 300, y: 220 }));
    assert!(o.toolbar.get().is_some());
    o
}

fn click(o: &Overlay<impl Background>, button: Button) {
    assert!(o.enabled(button));
    o.pending.set(Some(button));
    o.after_input(&mut [0; 16]).unwrap();
}

#[test]
fn a_long_picture_takes_the_region_and_only_without_marks() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = ready();
    assert_eq!(o.scroll(), None);
    click(&o, Button::Tool(Tool::Rect));
    o.input(Input::Down(Point { x: 120, y: 120 }));
    o.input(Input::Up(Point { x: 200, y: 180 }));
    assert!(!o.enabled(Button::Scroll));
    // A press that was on its way when the mark appeared does nothing.
    o.pending.set(Some(Button::Scroll));
    o.after_input(&mut [0; 16]).unwrap();
    assert_eq!((o.scroll(), o.close.get()), (None, false));

    click(&o, Button::Undo);
    click(&o, Button::Scroll);
    let rect = o.region.borrow().rect().unwrap();
    assert_eq!(o.scroll(), Some((rect, o.topmost)));
    assert!(o.close.get());

    // Too low to compare one frame with the next.
    let o = fixture(Purpose::Capture(Selection::Toolbar));
    o.input(Input::Down(Point { x: 100, y: 100 }));
    o.input(Input::Up(Point { x: 300, y: 150 }));
    assert!(!o.enabled(Button::Scroll));
}

/// SC-REQ-1101 of the recording, SC-EDGE-1113.
#[test]
fn a_recording_takes_the_region_and_the_marks_along() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = ready();
    click(&o, Button::Tool(Tool::Rect));
    o.input(Input::Down(Point { x: 120, y: 120 }));
    o.input(Input::Up(Point { x: 200, y: 180 }));
    assert_eq!(o.record(), None);
    if !crate::scroll::can_leave_out() {
        assert!(!o.enabled(Button::Record));
        return;
    }
    let marks = o.annotate.borrow().active_marks().to_vec();
    assert_eq!(marks.len(), 1);
    click(&o, Button::Record);
    let rect = o.region.borrow().rect().unwrap();
    assert_eq!((o.record(), o.close.get()), (Some(rect), true));
    let mut taken = o.take_marks();
    assert!(taken.active_marks() == marks);
    // Nothing is at hand, and what was done can still be undone.
    assert_eq!((taken.selected_tool(), taken.selected()), (None, None));
    assert!(taken.undo() && taken.active_count() == 0);
}

#[test]
fn full_screen_grip_frees_the_covered_canvas_and_stays_on_screen() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = fixture(Purpose::Capture(Selection::Toolbar));
    let screen = o.region.borrow().layout().bounds();
    o.input(Input::SelectAll(Point { x: 100, y: 100 }));
    let bar = o.toolbar.get().unwrap();
    assert!(bar.rect.right <= screen.right && bar.rect.bottom < screen.bottom - 20);
    let covered = Point {
        x: 580,
        y: bar.rect.bottom - 5,
    };
    assert!(o.button(covered).is_some());
    let grip = bar.grip();
    assert!(o.grips(grip));
    assert_eq!(o.button(grip), None);
    click(&o, Button::Tool(Tool::Number));
    o.confirm_requested.set(true);
    o.input(Input::Down(grip));
    o.confirm_requested.set(false);
    o.pending.set(Some(Button::Undo));
    o.input(Input::Down(grip));
    o.pending.take();
    assert!(o.bar_drag.get().is_none());
    o.input(Input::Down(grip));
    o.input(Input::Move(Point { x: 80, y: 180 }));
    let top = 180 - (grip.y - bar.rect.top);
    assert_eq!(o.toolbar.get().unwrap().rect.top, top);
    o.input(Input::Up(Point { x: -50, y: -10 }));
    let moved = o.toolbar.get().unwrap();
    assert_eq!((moved.rect.left, moved.rect.top), (0, 0));
    assert_eq!(moved.rect.intersection(screen), Some(moved.rect));
    assert_eq!(o.button(covered), None);
    assert!(!o.grips(covered));
    assert_eq!(
        o.button(Point { x: 30, y: 5 }),
        Some(Button::Output(Selection::Copy))
    );
    assert!(o.bar_drag.get().is_none() && o.pending.get().is_none());
    assert_eq!(o.annotate.borrow().active_count(), 0);
    assert!(o
        .flatten(screen)
        .unwrap()
        .bgra
        .as_chunks::<4>()
        .0
        .iter()
        .all(|p| *p == [44, 80, 160, 255]));

    o.input(Input::Down(covered));
    click(&o, Button::Tool(Tool::Rect));
    o.input(Input::Down(covered));
    o.input(Input::Up(Point { x: 600, y: 450 }));
    click(&o, Button::Tool(Tool::Text));
    o.input(Input::Down(covered));
    let at = LocalPoint {
        x: covered.x,
        y: covered.y,
    };
    let session = o.annotate.borrow();
    assert!(
        matches!(session.active_marks(), [Mark::Number { center, .. }, Mark::Rect { .. }] if *center == at)
    );
    assert_eq!(session.text_editor().unwrap().origin, at);
    assert_eq!(o.toolbar.get().unwrap().rect, moved.rect);
}

#[test]
fn moved_bar_clamps_on_save_as_and_resets_when_selection_changes() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = fixture(Purpose::Capture(Selection::Toolbar));
    let mut m = monitor(-1000, -50, 96);
    m.rect.right = 0;
    o.region
        .replace(Region::new(Layout::new(vec![m]).unwrap(), o.purpose));
    o.input(Input::SelectAll(Point { x: -20, y: 0 }));
    let bar = o.toolbar.get().unwrap();
    let grip = bar.grip();
    o.input(Input::DoubleClick(grip));
    o.input(Input::Move(Point {
        x: 200,
        y: 50 + grip.y - bar.rect.top,
    }));
    o.input(Input::CaptureLost);
    assert!(o.bar_drag.get().is_none());
    o.recover(true);
    let wider = o.toolbar.get().unwrap();
    assert_eq!((wider.rect.top, wider.rect.right), (50, 0));
    assert!(wider.rect.width() > bar.rect.width());
    o.recover(false);
    assert_eq!(o.toolbar.get().unwrap().rect.left, wider.rect.left);
    o.key(VK_LEFT, false, true);
    let region = o.region.borrow();
    assert_ne!(region.rect(), Some(m.rect));
    assert_eq!(
        o.toolbar.get(),
        toolbar::for_purpose(region.layout(), region.rect().unwrap(), false, o.purpose)
    );
}

#[test]
fn ocr_has_no_toolbar_or_annotation_and_dialog_suppresses_aiming() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = fixture(Purpose::Ocr);
    assert!(o.allows_loupe());
    o.confirm_requested.set(true);
    assert!(!o.allows_loupe());
    assert!(o.merge_state(State::default()).dialog);
    o.confirm_requested.set(false);
    o.input(Input::SelectAll(Point { x: 100, y: 100 }));
    o.select_bar_for(o.region.borrow().rect());
    assert!(o.toolbar.get().is_none());
    assert!(!o.allows_loupe());
    assert!(!o.annotate.borrow().marks().tool_selected);
}

#[test]
fn double_click_numbers_lock_and_nudge_clears_redo_after_unlock() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = ready();
    let before = o.region.borrow().rect();
    assert!(!o.enabled(Button::Undo) && !o.enabled(Button::Redo));
    click(&o, Button::Tool(Tool::Number));
    assert!(!o.allows_loupe());
    o.input(Input::Down(Point { x: 0, y: 0 }));
    assert_eq!(o.region.borrow().rect(), before);
    let p = Point { x: 130, y: 150 };
    o.input(Input::Down(p));
    o.input(Input::DoubleClick(p));
    assert_eq!(o.annotate.borrow().active_number_count(), 2);
    assert_eq!(o.pending.get(), None);
    o.key(VK_RETURN, false, false);
    assert_eq!(o.pending.take(), Some(Button::Output(Selection::Copy)));
    click(&o, Button::Tool(Tool::Number));
    o.key(VK_RIGHT, false, false);
    o.input(Input::SelectAll(p));
    o.input(Input::Down(Point { x: 200, y: 160 }));
    o.input(Input::Up(Point { x: 230, y: 190 }));
    assert_eq!(o.region.borrow().rect(), before);
    o.key(VK_Z, true, false);
    o.key(VK_Y, true, false);
    assert_eq!(o.annotate.borrow().active_count(), 2);
    click(&o, Button::Undo);
    o.key(VK_Z, true, false);
    assert!(!o.annotate.borrow().marks().locked);
    assert!(o.enabled(Button::Redo));
    o.key(VK_RIGHT, false, false);
    assert_eq!(o.region.borrow().rect().unwrap().left, 101);
    o.key(VK_Z, true, true);
    assert!(!o.enabled(Button::Redo) && !o.enabled(Button::Undo));
    o.input(Input::Escape);
    assert!(o.close.get());
}

#[test]
fn cached_preview_and_output_match_replay_and_locked_frame() {
    use crate::annotate_win::gdi_text::GdiTextRasterizer;
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = ready();
    let m = monitor(0, 0, 96);
    let src = [44, 80, 160, 255].repeat(640 * 480);
    let mut frame = Frame::new(m, &src).unwrap();
    let rect = o.region.borrow().rect().unwrap();
    let start = Point { x: 112, y: 112 };
    let end = Point { x: 255, y: 184 };
    let mut session = o.annotate.borrow_mut();
    session.select_tool(Tool::Line);
    for i in 0..198 {
        session.pointer_down(LocalPoint { x: i, y: 40 }, (200, 120), false);
        session.pointer_up(LocalPoint { x: i, y: 90 }, false);
        // The next one starts on the line that was just drawn.
        session.deselect();
    }
    drop(session);
    for tool in [Tool::Mosaic, Tool::Blur] {
        click(&o, Button::Tool(tool));
        o.input(Input::Down(start));
        o.input(Input::Up(end));
    }
    let before = o.flatten(rect).unwrap();
    assert_eq!(o.annotate.borrow().active_count(), 200);
    assert_eq!(o.frozen.crops.get(), 1);
    click(&o, Button::Tool(Tool::Rect));
    o.input(Input::Down(start));
    for at in [end, Point { x: 399, y: 180 }, end] {
        o.input(Input::Move(at));
    }
    let mut canvas = o.canvas.borrow_mut();
    let session = o.annotate.borrow();
    let preview = canvas
        .render(rect, &session, |_| panic!())
        .unwrap()
        .unwrap()
        .to_vec();
    drop(session);
    drop(canvas);
    assert!(o.flatten(rect).unwrap().bgra == before.bgra);
    o.input(Input::Up(end));
    let shot = o.flatten(rect).unwrap();
    assert_eq!(o.frozen.crops.get(), 1);
    let replay = ft_screenshot::annotate::compose(
        200,
        120,
        &[44, 80, 160, 255].repeat(200 * 120),
        o.annotate.borrow().active_marks(),
        None,
        &GdiTextRasterizer,
    )
    .unwrap();
    assert!(preview == shot.bgra && replay == shot.bgra && before.bgra != replay);
    let region = o.region.borrow();
    frame
        .render(
            &src,
            region.layout(),
            None,
            Some(rect),
            Some(&shot.bgra),
            Outline::Locked,
        )
        .unwrap();
    assert_eq!(pixel(&frame, 98, 160), 0x162850);
    assert_eq!(pixel(&frame, 100, 160), 0xf0c828);
    for (x, y) in [(12, 12), (30, 40), (100, 61), (155, 90)] {
        let i = ((y * 200 + x) * 4) as usize;
        let p = &shot.bgra[i..i + 4];
        assert_eq!(
            pixel(&frame, 100 + x, 100 + y),
            u32::from_le_bytes([p[2], p[1], p[0], 0])
        );
    }
    frame
        .render(
            &src,
            region.layout(),
            Some(rect),
            Some(rect),
            None,
            Outline::Selection,
        )
        .unwrap();
    assert_eq!(pixel(&frame, 98, 160), 0xffffff);
}

#[test]
fn display_change_reports_unexported_text_and_preserves_incoming_dialog_flag() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    for (text, discarded_marks) in [("  ", false), ("XY", true)] {
        let o = ready();
        click(&o, Button::Tool(Tool::Text));
        o.input(Input::Down(Point { x: 120, y: 150 }));
        assert!(!o.allows_loupe());
        o.annotate.borrow_mut().insert_text(text);
        o.annotate.borrow_mut().ime_start_composition();
        assert!(!o.allows_loupe());
        let state = o.merge_state(State {
            dialog: true,
            ..State::default()
        });
        assert!(state.dialog);
        assert_eq!(state.unexported_marks, discarded_marks);
        o.check_layout.set(true);
        assert_eq!(
            o.finished(
                false,
                &mut Output::default(),
                &mut PinBoard::default(),
                &mut [0; 16]
            ),
            Err(Notice::DisplayChanged { discarded_marks })
        );
    }
}

#[test]
fn a_display_message_without_a_new_layout_keeps_the_capture() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let finish = |o: &Overlay<Solid>| {
        o.check_layout.set(true);
        o.finished(
            false,
            &mut Output::default(),
            &mut PinBoard::default(),
            &mut [0; 16],
        )
    };
    let changed = Err(Notice::DisplayChanged {
        discarded_marks: false,
    });
    let mut o = ready();
    assert_eq!(finish(&o), changed);
    let purpose = o.purpose;
    let real = snapshot().unwrap();
    *o.region.get_mut() = Region::new(real.clone(), purpose);
    assert_eq!(finish(&o), Ok(false));
    assert!(!o.check_layout.get());
    // One monitor scaled differently is a change even at the same place.
    let mut monitors = real.monitors().to_vec();
    monitors[0].dpi += 24;
    *o.region.get_mut() = Region::new(Layout::new(monitors).unwrap(), purpose);
    assert_eq!(finish(&o), changed);
}

#[test]
fn editor_commits_before_outputs_styles_and_discard_confirmation() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let owner = unsafe {
        Window(
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                None,
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        )
    };
    let editing = || {
        let mut o = ready();
        o.primary = owner.0;
        click(&o, Button::Tool(Tool::Text));
        o.input(Input::Down(Point { x: 110, y: 110 }));
        o.after_input(&mut [0; 16]).unwrap();
        let popup = o.editor.borrow().as_ref().unwrap().hwnd();
        unsafe {
            let edit = GetWindow(popup, GW_CHILD).unwrap();
            SetWindowTextW(edit, w!("XY")).unwrap();
        }
        o.after_input(&mut [0; 16]).unwrap();
        assert!(o.merge_state(State::default()).unexported_marks);
        (o, popup)
    };
    let (o, popup) = editing();
    o.input(Input::Down(o.toolbar.get().unwrap().grip()));
    o.after_input(&mut [0; 16]).unwrap();
    assert!(!unsafe { IsWindow(Some(popup)) }.as_bool());
    assert!(
        matches!(o.annotate.borrow().active_marks(), [Mark::Text { text, .. }] if text == "XY")
    );
    o.input(Input::Up(Point { x: 0, y: 0 }));
    assert_eq!(o.toolbar.get().unwrap().rect.top, 0);

    let (o, _) = editing();
    o.frozen.fail.set(true);
    o.queue(Button::SaveAs);
    o.after_input(&mut [0; 16]).unwrap();
    assert!(o.view_stale.get());
    assert_eq!(o.render_error.take(), Some(Notice::OutOfMemory));
    o.frozen.fail.set(false);
    assert_eq!(
        o.dispatch_output(&mut Output::default(), &mut PinBoard::default()),
        Ok(false)
    );
    assert!(!o.view_stale.get() && !o.busy());

    for button in [
        Button::Output(Selection::Save),
        Button::SaveAs,
        Button::Output(Selection::Pin),
        #[cfg(feature = "shot-test-actions")]
        Button::Output(Selection::Copy),
        Button::Swatch(Color::BLUE),
        Button::Undo,
        Button::Cancel,
    ] {
        let (o, popup) = editing();
        click(&o, button);
        assert!(!unsafe { IsWindow(Some(popup)) }.as_bool());
        assert!(o.editor.borrow().is_none());
        if button == Button::Undo {
            assert!(o.enabled(Button::Redo));
            click(&o, Button::Redo);
        }
        // The colour is still about the text that was being typed.
        let expected = match button {
            Button::Swatch(color) => color,
            _ => Color::RED,
        };
        assert!(
            matches!(o.annotate.borrow().active_marks(),[Mark::Text{text,color,font_px:28,..}] if text=="XY" && *color == expected)
        );
        match button {
            Button::Cancel => {
                assert!(o.merge_state(State::default()).dialog);
                let h = o.confirm_hwnd().unwrap();
                o.key(VK_Z, true, false);
                unsafe {
                    SendMessageW(h, WM_COMMAND, Some(WPARAM(2)), None);
                }
                o.after_input(&mut [0; 16]).unwrap();
                assert!(!o.close.get() && !o.dialog_open());
                assert_eq!(o.annotate.borrow().active_count(), 1);
                o.input(Input::Escape);
                o.after_input(&mut [0; 16]).unwrap();
                unsafe {
                    SendMessageW(
                        o.confirm_hwnd().unwrap(),
                        WM_COMMAND,
                        Some(WPARAM(101)),
                        None,
                    );
                }
                o.after_input(&mut [0; 16]).unwrap();
                assert!(o.close.get());
            }
            Button::Output(_) | Button::SaveAs => {
                assert_eq!(o.pending.get(), Some(button));
                let shot = o.flatten(o.region.borrow().rect().unwrap()).unwrap();
                assert!(shot.bgra.as_chunks::<4>().0.iter().any(|p| p[2] > 160));
            }
            Button::Swatch(color) => assert_eq!(o.prefs().color, color),
            _ => (),
        }
    }
}

#[test]
fn failed_mosaic_undo_blocks_export_until_repaint_and_reconfirmation() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = ready();
    let rect = o.region.borrow().rect().unwrap();
    let at = Point { x: 130, y: 130 };
    click(&o, Button::Tool(Tool::Rect));
    o.input(Input::Down(at));
    o.input(Input::Up(Point { x: 195, y: 188 }));
    let revealed = o.flatten(rect).unwrap();
    click(&o, Button::Tool(Tool::Mosaic));
    o.input(Input::Down(Point { x: 110, y: 110 }));
    o.input(Input::Up(Point { x: 220, y: 210 }));
    assert!(o.flatten(rect).unwrap().bgra != revealed.bgra);
    click(&o, Button::Tool(Tool::Mosaic));
    o.canvas.replace(canvas::Canvas::default());
    o.frozen.fail.set(true);
    o.key(VK_Z, true, false);
    assert_eq!(o.render_error.take(), Some(Notice::OutOfMemory));
    assert!(o.view_stale.get());
    let save = Button::Output(Selection::Save);
    for button in [
        save,
        Button::Output(Selection::Pin),
        Button::SaveAs,
        Button::Output(Selection::Copy),
    ] {
        o.queue(button);
        assert_eq!(o.pending.get(), None);
        assert_eq!(o.render_error.take(), Some(Notice::OutOfMemory));
        assert!(o.view_stale.get());
    }
    #[cfg(feature = "shot-test-actions")]
    {
        o.key(VK_RETURN, false, false);
        assert_eq!(o.render_error.take(), Some(Notice::OutOfMemory));
        o.input(Input::DoubleClick(at));
        assert_eq!(o.render_error.take(), Some(Notice::OutOfMemory));
        assert_eq!(o.pending.get(), None);
    }
    // A redraw can also fail between queuing and dispatch (editor commit).
    let mut output = Output::default();
    let mut board = PinBoard::default();
    o.pending.set(Some(save));
    assert_eq!(
        o.dispatch_output(&mut output, &mut board),
        Err(Notice::OutOfMemory)
    );
    assert!(o.view_stale.get() && !o.busy());
    o.frozen.fail.set(false);
    o.queue(save);
    assert!(!o.view_stale.get() && !o.busy());
    assert_eq!(o.dispatch_output(&mut output, &mut board), Ok(false));
    assert_eq!(output.merge_state(State::default()).results, 0);
    assert!(o.flatten(rect).unwrap().bgra == revealed.bgra);
    o.queue(save);
    assert_eq!(o.pending.get(), Some(save));
    #[cfg(feature = "shot-test-actions")]
    {
        assert_eq!(o.dispatch_output(&mut output, &mut board), Ok(true));
        assert_eq!(output.merge_state(State::default()).results, 1);
    }
}

#[test]
fn failed_render_and_cancelled_save_keep_selection_marks_and_redo() {
    use ft_screenshot::output::{
        capture::{SaveJob, Update},
        dialog::Action,
        Error,
    };
    struct Cancel;
    impl SaveJob for Cancel {
        type Owner = ();
        type Pixels = Vec<u8>;
        fn launch(
            _: &(),
            _: SaveOptions,
            _: Action,
            _: DesktopRect,
            pixels: Vec<u8>,
        ) -> std::io::Result<Self> {
            assert!(pixels.as_chunks::<4>().0.contains(&[0, 0, 255, 255]));
            Ok(Cancel)
        }
        fn poll(&self) -> Result<Result<(), Error>, std::sync::mpsc::TryRecvError> {
            Ok(Err(Error::Cancelled))
        }
    }
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = ready();
    let rect = o.region.borrow().rect().unwrap();
    click(&o, Button::Tool(Tool::Freehand));
    for x in [140, 160] {
        let p = Point { x, y: 125 };
        o.input(Input::Down(p));
        o.input(Input::Up(p));
    }
    click(&o, Button::Undo);
    let rev = o.annotate.borrow().revision();
    let mut controller = Capture::<Cancel>::new(
        (),
        SaveOptions {
            save_mode: ft_shot_core::settings::SaveMode::Ask,
            folder: r"C:\Pictures".into(),
            format: ft_shot_core::settings::Format::Png,
            quality: 85,
        },
        None,
    );
    for oom in [true, false] {
        o.canvas.replace(canvas::Canvas::default());
        o.frozen.fail.set(oom);
        let mut update =
            controller.handle(Effect::Selected(Selection::Save), &o.region.borrow(), |r| {
                o.flatten(r).ok().map(|s| s.bgra)
            });
        if !oom {
            assert_eq!(update, Update::Poll);
            update = controller.poll(0);
        }
        assert_eq!(
            update,
            Update::Recover {
                save_as: false,
                notice: oom.then_some(Notice::OutOfMemory)
            }
        );
        o.recover(false);
        assert_eq!(o.region.borrow().rect(), Some(rect));
        assert_eq!(o.annotate.borrow().revision(), rev);
        assert!(o.enabled(Button::Undo) && o.enabled(Button::Redo));
    }
}

/// Coordinates encoded as colours. Nothing exists outside the monitors.
struct Pattern(Layout);

impl Pattern {
    fn color(p: Point) -> [u8; 4] {
        [
            (p.x >> 8) as u8 ^ (p.y >> 4) as u8,
            p.y as u8,
            p.x as u8,
            255,
        ]
    }

    fn overlay(monitors: Vec<Monitor>, settings: &Settings) -> Overlay<Self> {
        let layout = Layout::new(monitors).unwrap();
        let loupe = loupe::Loupe::new(settings, &layout).unwrap();
        let mut o = Overlay::new(
            layout.clone(),
            Purpose::Capture(Selection::Toolbar),
            Pattern(layout),
            HWND::default(),
            settings,
            AnnotatePrefs::default(),
        );
        o.loupe = loupe;
        o
    }
}

impl Background for Pattern {
    fn pixel(&self, p: Point) -> Option<[u8; 4]> {
        self.0.at(p).map(|_| Self::color(p))
    }
    fn screens(&self) -> impl Iterator<Item = (DesktopRect, &[u8])> {
        std::iter::empty()
    }
    fn copy_rect(&self, _: DesktopRect) -> Result<capture::Shot, Notice> {
        Err(Notice::CaptureFailed)
    }
}

fn settings() -> Settings {
    Settings::defaults(&ft_shot_core::settings::Context {
        pictures: r"C:\Pictures",
        videos: r"C:\Videos",
        installed: &|_| false,
    })
}

/// A private bitmap in place of one window's paint DC.
struct Paint {
    dc: HDC,
    old: HGDIOBJ,
    _bitmap: windows::core::Owned<HBITMAP>,
}

impl Paint {
    fn new(size: DesktopRect) -> Self {
        unsafe {
            let dc = CreateCompatibleDC(None);
            assert!(!dc.is_invalid());
            let bitmap =
                windows::core::Owned::new(CreateBitmap(size.width(), size.height(), 1, 32, None));
            let old = SelectObject(dc, (*bitmap).into());
            assert!(!old.is_invalid());
            Paint {
                dc,
                old,
                _bitmap: bitmap,
            }
        }
    }

    /// The same order as WM_PAINT.
    fn run(&self, o: &Overlay<impl Background>, monitor: Monitor, frame: &Frame) {
        unsafe {
            let saved = SaveDC(self.dc);
            assert!(o.paint_loupe(self.dc, monitor));
            if let Some(bar) = o.toolbar.get() {
                assert!(toolbar::paint(self.dc, bar, frame, o));
            }
            assert!(frame.present(self.dc, frame::local(monitor.rect, monitor.rect)));
            assert!(RestoreDC(self.dc, saved).as_bool());
        }
    }

    fn at(&self, x: i32, y: i32) -> [u8; 3] {
        let [r, g, b, _] = unsafe { GetPixel(self.dc, x, y) }.0.to_le_bytes();
        [b, g, r]
    }
}

impl Drop for Paint {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteDC(self.dc);
        }
    }
}

fn visible(o: &Overlay<impl Background>) -> Option<loupe::View> {
    o.update_loupe().unwrap();
    o.loupe.as_ref()?.shown.get()
}

#[test]
fn loupe_paints_unshaded_blocks_only_on_the_monitor_under_the_cursor() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let a = monitor(-640, -40, 96);
    let b = monitor(0, 0, 192);
    let o = Pattern::overlay(vec![a, b], &settings());
    let gray = [200, 200, 200, 255].repeat(640 * 480);
    let panes = [a, b].map(|m| (m, Frame::new(m, &gray).unwrap(), Paint::new(m.rect)));
    for (x, y, screen) in [
        (-1, 200, a),
        (0, 200, b),
        (-640, -40, a),
        (-1, -40, a),
        (639, 479, b),
    ] {
        let target = Point { x, y };
        o.point_at(Some(target));
        let view = visible(&o).unwrap();
        assert_eq!((view.target, view.at.monitor), (target, screen));
        let side = if screen == a { 16 } else { 32 };
        for (m, frame, paint) in &panes {
            paint.run(&o, *m, frame);
            // The frozen background stays dark around the loupe, and comes
            // back in full on the monitor that the cursor has left.
            let r = frame::local(view.at.rect, m.rect);
            for (x, y) in [(r.left - 1, r.top), (r.right, r.top), (r.left, r.top - 1)] {
                if (0..640).contains(&x) && (0..480).contains(&y) {
                    assert_eq!(paint.at(x, y), [100; 3]);
                }
            }
            if *m != screen {
                for y in (0..480).step_by(7) {
                    for x in (0..640).step_by(7) {
                        assert_eq!(paint.at(x, y), [100; 3]);
                    }
                }
                continue;
            }
            for (i, at) in ft_shot_core::loupe::samples(target).enumerate() {
                let [b, g, r2, _] = o.frozen.pixel(at).unwrap_or([0, 0, 0, 255]);
                let (column, row) = (i as i32 % 15, i as i32 / 15);
                if (column == 7) != (row == 4) {
                    continue;
                }
                let x = r.left + column * side + side / 2;
                let y = r.top + row * side + side / 2;
                assert_eq!(paint.at(x, y), [b, g, r2], "{target:?} block {i}");
            }
            // The information row is opaque, not the darkened background.
            assert_eq!(paint.at(r.right - 1, r.bottom - 1), [0x30, 0x22, 0x1b]);
        }
    }
    // A cursor outside every monitor has no target pixel.
    o.point_at(Some(Point { x: 5, y: -20 }));
    assert_eq!(visible(&o), None);
}

#[test]
fn loupe_follows_the_aiming_phase_through_every_state_change() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = fixture(Purpose::Capture(Selection::Toolbar));
    assert_eq!(visible(&o), None);
    type Message = Option<fn(Point) -> Input>;
    let steps: [(&str, Message, i32, i32, bool); 11] = [
        ("hover", None, 40, 50, true),
        ("start", Some(Input::Down), 100, 100, true),
        ("drag", Some(Input::Move), 300, 220, true),
        ("release", Some(Input::Up), 300, 220, false),
        ("hover again", None, 400, 300, false),
        ("corner", Some(Input::Down), 300, 220, true),
        ("resize", Some(Input::Move), 310, 230, true),
        ("resized", Some(Input::Up), 310, 230, false),
        ("interior", Some(Input::Down), 200, 160, false),
        ("moving", Some(Input::Move), 210, 170, false),
        ("moved", Some(Input::Up), 210, 170, false),
    ];
    for (name, message, x, y, expected) in steps {
        let at = Point { x, y };
        o.point_at(Some(at));
        if let Some(message) = message {
            o.input(message(at));
        }
        // The outer pump updates the loupe after every dispatched message.
        let done = o.finished(
            false,
            &mut Output::default(),
            &mut PinBoard::default(),
            &mut [0; 16],
        );
        assert_eq!(done, Ok(false));
        let shown = o.loupe.as_ref().unwrap().shown.get();
        assert_eq!(shown.map(|v| v.target), expected.then_some(at), "{name}");
    }

    // The interior drag moved the lower right corner to (320, 240).
    let corner = Point { x: 320, y: 240 };
    let mark = Point { x: 150, y: 150 };
    click(&o, Button::Tool(Tool::Number));
    o.input(Input::Down(mark));
    o.input(Input::Up(mark));
    assert_eq!(visible(&o), None);
    click(&o, Button::Tool(Tool::Number));
    o.input(Input::Down(corner));
    assert_eq!(visible(&o), None, "marks lock the selection");
    o.input(Input::Up(corner));
    click(&o, Button::Undo);
    assert_eq!(visible(&o), None);
    o.input(Input::Down(corner));
    assert!(visible(&o).is_some());
    o.confirm_requested.set(true);
    assert_eq!(visible(&o), None);
    o.confirm_requested.set(false);
    assert!(visible(&o).is_some());
}

#[test]
fn loupe_never_reaches_the_output() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = ready();
    o.input(Input::Down(Point { x: 100, y: 100 }));
    o.point_at(Some(Point { x: 100, y: 100 }));
    let view = visible(&o).unwrap();
    let rect = o.region.borrow().rect().unwrap();
    assert!(view.at.rect.intersection(rect).is_some());
    let shot = o.flatten(rect).unwrap();
    let source = o.frozen.copy_rect(rect).unwrap();
    assert!(shot.bgra == source.bgra);
}

#[test]
fn loupe_settings_are_fixed_when_the_capture_opens() {
    use ft_shot_core::settings::ColorFormat;
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let target = Point { x: -640, y: 20 };
    let mut settings = settings();
    for (format, text) in [
        (ColorFormat::Hex, "#1A2B3C"),
        (ColorFormat::Rgb, "rgb(26, 43, 60)"),
        (ColorFormat::Numbers, "26, 43, 60"),
    ] {
        settings.color_format = format;
        let o = Pattern::overlay(vec![monitor(-640, 0, 96)], &settings);
        settings.color_format = ColorFormat::Hex;
        settings.loupe = false;
        let lines = o
            .loupe
            .as_ref()
            .unwrap()
            .lines(target, [0x3c, 0x2b, 0x1a, 255]);
        assert_eq!(lines, ["-640, 20", text]);

        let off = Pattern::overlay(vec![monitor(-640, 0, 96)], &settings);
        settings.loupe = true;
        off.point_at(Some(target));
        assert!(!off.allows_loupe());
        assert_eq!(visible(&off), None);
        o.point_at(Some(target));
        assert!(visible(&o).is_some());
    }
}

#[test]
fn loupe_information_row_fits_every_scale() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    for dpi in [96, 106, 120, 144, 168, 192, 288] {
        let mut m = monitor(-32768, -32768, dpi);
        m.rect.right += 1280;
        m.rect.bottom += 1280;
        let mut settings = settings();
        settings.color_format = ft_shot_core::settings::ColorFormat::Rgb;
        let o = Pattern::overlay(vec![m], &settings);
        // The most characters that either line can have.
        let target = Point {
            x: -32513,
            y: -32513,
        };
        let color = o.frozen.pixel(target).unwrap();
        assert_eq!(
            o.loupe.as_ref().unwrap().lines(target, color),
            ["-32513, -32513", "rgb(255, 255, 143)"]
        );
        o.point_at(Some(target));
        let rect = visible(&o).unwrap().at.rect;
        let frame = Frame::new(m, &vec![0; (m.rect.width() * m.rect.height() * 4) as usize]);
        let paint = Paint::new(m.rect);
        paint.run(&o, m, &frame.unwrap());
        let r = frame::local(rect, m.rect);
        let blocks = r.top + 9 * ft_shot_core::loupe::block_side(dpi);
        let pad = frame::px(dpi, 6);
        let mut text = 0;
        for y in blocks..r.bottom {
            for x in r.left..r.right {
                let margin = x < r.left + pad || x >= r.right - pad;
                let edge = y < blocks + pad || y >= r.bottom - pad;
                if paint.at(x, y) != [0x30, 0x22, 0x1b] {
                    assert!(!margin && !edge, "{dpi} dpi, text at {x}, {y}");
                    text += 1;
                }
            }
        }
        assert!(text > 100, "{dpi} dpi");
    }
}

#[test]
#[ignore = "manual release timing, no machine-dependent threshold"]
fn measure_loupe_update() {
    use std::time::Instant;
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    for dpi in [96, 192] {
        let mut m = monitor(0, 0, dpi);
        m.rect.right = 3840;
        m.rect.bottom = 2160;
        let o = Pattern::overlay(vec![m], &settings());
        let src = [200, 200, 200, 255].repeat(3840 * 2160);
        let frame = Frame::new(m, &src).unwrap();
        let paint = Paint::new(m.rect);
        let mut times = Vec::new();
        for i in 0..200 {
            let start = Instant::now();
            o.point_at(Some(Point {
                x: 100 + i * 17,
                y: 100 + i * 9,
            }));
            assert!(visible(&o).is_some());
            // An upper bound: a real update only repaints the two loupe areas.
            paint.run(&o, m, &frame);
            assert!(unsafe { GdiFlush() }.as_bool());
            times.push(start.elapsed());
        }
        times.sort_unstable();
        println!(
            "{dpi} dpi, 3840x2160, n=200: median {:?}, max {:?}",
            (times[99] + times[100]) / 2,
            times[199]
        );
    }
}

use ft_screenshot::output::copy::Attempt;
use ft_shot_core::{loupe::ColorCode, settings::ColorFormat};

/// Counts attempts. It never opens the clipboard.
fn stand_in(
    o: &Overlay<impl Background>,
    outcome: fn(ColorCode) -> Attempt<ColorCode>,
) -> Rc<RefCell<Vec<String>>> {
    let texts = Rc::new(RefCell::new(Vec::new()));
    let log = texts.clone();
    o.pick.borrow_mut().commit = Some(Box::new(move |color| {
        log.borrow_mut().push(color.text());
        outcome(color).into()
    }));
    texts
}

fn aim(settings: &Settings) -> Overlay<Pattern> {
    let o = Pattern::overlay(vec![monitor(0, 0, 96)], settings);
    o.point_at(Some(Point { x: 26, y: 43 }));
    o
}

#[test]
fn picking_copies_the_text_on_the_loupe_once() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut settings = settings();
    for (format, text) in [
        (ColorFormat::Hex, "#1A2B02"),
        (ColorFormat::Rgb, "rgb(26, 43, 2)"),
        (ColorFormat::Numbers, "26, 43, 2"),
    ] {
        settings.color_format = format;
        let o = aim(&settings);
        let texts = stand_in(&o, |_| Attempt::Committed);
        let view = visible(&o).unwrap();
        let pixel = o.frozen.pixel(view.target).unwrap();
        assert_eq!(o.loupe.as_ref().unwrap().lines(view.target, pixel)[1], text);
        assert!(o.pick_color(false, false));
        assert!(o.picking() && o.busy());
        // The second of two quick presses comes before the first attempt.
        assert!(!o.pick_color(false, false));
        let Some(Notice::ColorCopied { color }) = o.poll_pick(5) else {
            panic!("no success notice")
        };
        assert_eq!(color.text(), text);
        assert_eq!(*texts.borrow(), [text]);
        assert!(!o.picking());
        assert!(!o.pick_color(false, false));
        assert_eq!(o.poll_pick(20), None);
        assert_eq!(texts.borrow().len(), 1);
        // A colour is not a screenshot result.
        assert!(o.pending.get().is_none() && o.region.borrow().rect().is_none());
    }
}

#[test]
fn picking_needs_a_visible_loupe_and_a_fresh_press_without_a_mouse_button() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = aim(&settings());
    let texts = stand_in(&o, |_| Attempt::Committed);
    // Enabled, but not painted yet.
    assert!(!o.pick_color(false, false));
    o.update_loupe().unwrap();
    assert!(!o.pick_color(true, false));
    assert!(!o.pick_color(false, true));

    // The loupe is visible while a selection is dragged with the button down.
    o.input(Input::Down(Point { x: 100, y: 100 }));
    o.input(Input::Move(Point { x: 300, y: 220 }));
    assert!(visible(&o).is_some());
    assert!(!o.pick_color(false, true));
    let dragged = o.region.borrow().rect();
    assert!(dragged.is_some() && o.region.borrow().dragging());

    // The key can arrive before the outer pump hides the loupe.
    o.input(Input::Up(Point { x: 300, y: 220 }));
    assert!(!o.pick_color(false, false));
    o.update_loupe().unwrap();
    assert!(!o.pick_color(false, false));
    assert_eq!(o.region.borrow().rect(), dragged);

    // Text editing and composition, even if the key reached this window.
    click(&o, Button::Tool(Tool::Text));
    o.input(Input::Down(Point { x: 120, y: 150 }));
    o.annotate.borrow_mut().ime_start_composition();
    o.update_loupe().unwrap();
    assert!(!o.pick_color(false, false));
    assert!(o.annotate.borrow().marks().text_editing);
    assert_eq!(o.poll_pick(0), None);
    assert!(texts.borrow().is_empty() && !o.close.get());

    let mut settings = settings();
    settings.loupe = false;
    let off = aim(&settings);
    settings.loupe = true;
    let mut ocr = aim(&settings);
    ocr.purpose = Purpose::Ocr;
    let dialog = aim(&settings);
    for (o, shown) in [(&off, false), (&ocr, true), (&dialog, true)] {
        let texts = stand_in(o, |_| Attempt::Committed);
        assert_eq!(visible(o).is_some(), shown);
        o.confirm_requested.set(std::ptr::eq(o, &dialog));
        assert!(!o.pick_color(false, false));
        assert_eq!(o.poll_pick(0), None);
        assert!(texts.borrow().is_empty() && !o.close.get());
    }
}

#[test]
fn a_busy_clipboard_keeps_the_capture_open_for_another_press() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = aim(&settings());
    let texts = stand_in(&o, Attempt::Busy);
    o.update_loupe().unwrap();
    assert!(o.pick_color(false, false));
    // A timer may fire more often than one attempt every 10 ms.
    for now in (100..1_100).step_by(5) {
        assert_eq!(o.poll_pick(now), None, "{now}");
        // Moving on changes the loupe but not the colour being written, and
        // the screen takes no other input until the outcome is known.
        o.point_at(Some(Point { x: 200, y: 200 }));
        o.input(Input::Down(Point { x: 200, y: 200 }));
        o.input(Input::SelectAll(Point { x: 200, y: 200 }));
        assert!(!o.pick_color(false, false));
        assert!(visible(&o).is_some() && o.region.borrow().rect().is_none());
    }
    assert_eq!(o.poll_pick(1_100), Some(Notice::ColorFailed));
    assert_eq!(texts.borrow().len(), 100);
    assert!(texts.borrow().iter().all(|t| t == "#1A2B02"));
    assert!(!o.close.get() && !o.busy() && o.allows_loupe());
    assert_eq!(o.poll_pick(1_110), None);

    for (outcome, notice) in [
        (
            (|_| Attempt::OutOfMemory) as fn(ColorCode) -> Attempt<ColorCode>,
            Notice::OutOfMemory,
        ),
        (|_| Attempt::Failed, Notice::ColorFailed),
    ] {
        stand_in(&o, outcome);
        assert!(o.pick_color(false, false));
        assert_eq!(o.poll_pick(2_000), Some(notice));
        assert!(!o.close.get() && o.allows_loupe());
    }
    let texts = stand_in(&o, |_| Attempt::Committed);
    assert!(o.pick_color(false, false));
    assert!(matches!(
        o.poll_pick(3_000),
        Some(Notice::ColorCopied { .. })
    ));
    assert_eq!(*texts.borrow(), ["#C8C80C"]);
}

#[test]
fn escape_and_a_display_change_cancel_a_pending_pick() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let finish = |o: &Overlay<Pattern>| {
        o.finished(
            false,
            &mut Output::default(),
            &mut PinBoard::default(),
            &mut [0; 16],
        )
    };
    for escape in [true, false] {
        let o = aim(&settings());
        let texts = stand_in(&o, Attempt::Busy);
        o.update_loupe().unwrap();
        assert!(o.pick_color(false, false));
        assert_eq!(finish(&o), Ok(false));
        assert_eq!(texts.borrow().len(), 1);
        let expected = if escape {
            o.key(VK_ESCAPE, false, false);
            Ok(true)
        } else {
            o.check_layout.set(true);
            Err(Notice::DisplayChanged {
                discarded_marks: false,
            })
        };
        assert_eq!(finish(&o), expected);
        assert_eq!(texts.borrow().len(), 1);
    }
}

#[cfg(not(feature = "shot-test-actions"))]
#[test]
fn the_pick_key_stays_off_without_a_safe_clipboard_adapter() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = aim(&settings());
    assert!(visible(&o).is_some());
    assert!(!o.pick_color(false, false));
    assert!(!o.picking() && !o.busy() && !o.close.get());
    assert_eq!(o.poll_pick(0), None);
}

#[test]
fn a_cleared_clipboard_is_reported_and_another_press_can_succeed() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = aim(&settings());
    o.pick.borrow_mut().commit = Some(Box::new(|_| pick::Outcome::Cleared));
    o.update_loupe().unwrap();
    assert!(o.pick_color(false, false));
    assert_eq!(o.poll_pick(0), Some(Notice::ColorFailedCleared));
    // Emptied once. No automatic retry could bring the old contents back.
    assert_eq!(o.poll_pick(10), None);
    assert!(!o.close.get() && !o.busy() && o.allows_loupe());
    let texts = stand_in(&o, |_| Attempt::Committed);
    assert!(o.pick_color(false, false));
    assert!(matches!(o.poll_pick(20), Some(Notice::ColorCopied { .. })));
    assert_eq!(texts.borrow().len(), 1);
}

/// Acceptance builds show a preview instead of copying.
#[cfg(not(feature = "shot-test-actions"))]
#[test]
fn a_failed_copy_keeps_the_selection_and_the_toolbar_for_another_try() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let calls = Rc::new(Cell::new(0));
    for trigger in 0..3 {
        let o = ready();
        let rect = o.region.borrow().rect();
        calls.set(0);
        let counter = calls.clone();
        let options = SaveOptions::from(&settings());
        o.controller.replace(Capture::new(
            (HWND::default(), o.taken()),
            options,
            Some(Box::new(move |dib| {
                counter.set(counter.get() + 1);
                if counter.get() == 1 {
                    Attempt::Busy(dib)
                } else {
                    Attempt::Cleared
                }
            })),
        ));
        let dispatch = || o.dispatch_output(&mut Output::default(), &mut PinBoard::default());
        for _ in 0..2 {
            match trigger {
                0 => o.key(VK_RETURN, false, false),
                1 => o.input(Input::DoubleClick(Point { x: 200, y: 160 })),
                _ => o.queue(Button::Output(Selection::Copy)),
            }
            assert_eq!(o.pending.get(), Some(Button::Output(Selection::Copy)));
            assert_eq!(dispatch(), Ok(false));
            assert!(o.busy());
            let start = std::time::Instant::now();
            let notice = loop {
                match dispatch() {
                    Ok(done) => assert!(!done && o.busy()),
                    Err(notice) => break notice,
                }
                assert!(start.elapsed().as_secs() < 5);
                std::thread::sleep(std::time::Duration::from_millis(1));
            };
            assert_eq!(notice, Notice::CopyFailedCleared);
            assert!(!o.busy() && !o.close.get());
            assert_eq!(o.region.borrow().rect(), rect);
            assert!(o.toolbar.get().is_some());
        }
        assert_eq!(calls.get(), 3);
    }
}

/// Window detection on, over one monitor of 640 × 480.
fn detecting(purpose: Purpose, windows: &[DesktopRect]) -> Overlay<Solid> {
    use ft_shot_core::region::{Kind, TopLevel};
    let mut o = fixture(purpose);
    let kind = Kind::Window { maximized: false };
    let list: Vec<_> = windows
        .iter()
        .map(|&frame| TopLevel { frame, kind })
        .collect();
    o.detect_windows(&list).unwrap();
    o
}

const WINDOW: DesktopRect = DesktopRect {
    left: 200,
    top: 100,
    right: 400,
    bottom: 300,
};

/// The same steps as the window procedure and the outer loop.
fn mouse(o: &Overlay<Solid>, message: Option<fn(Point) -> Input>, x: i32, y: i32) {
    let at = Point { x, y };
    o.point_at(Some(at));
    o.detect.cursor.set(Some(at));
    if let Some(message) = message {
        o.input(message(at));
    }
    o.update_candidate();
}

#[test]
fn the_candidate_follows_the_cursor_until_a_selection_exists() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let toolbar = Purpose::Capture(Selection::Toolbar);
    let screen = monitor(0, 0, 96).rect;
    let o = detecting(toolbar, &[WINDOW]);
    o.update_candidate();
    assert_eq!(o.detect.shown.get(), None, "no cursor position yet");
    type Message = Option<fn(Point) -> Input>;
    let steps: [(&str, Message, i32, i32, Option<DesktopRect>); 13] = [
        ("window", None, 210, 110, Some(WINDOW)),
        ("desktop", None, 199, 110, Some(screen)),
        ("press", Some(Input::Down), 210, 110, Some(WINDOW)),
        ("still a click", Some(Input::Move), 213, 107, Some(WINDOW)),
        ("a drag", Some(Input::Move), 214, 110, None),
        ("back again", Some(Input::Move), 210, 110, None),
        ("nothing drawn", Some(Input::Up), 210, 110, Some(WINDOW)),
        ("press again", Some(Input::Down), 210, 110, Some(WINDOW)),
        ("picked", Some(Input::Up), 211, 111, None),
        ("selected", None, 20, 20, None),
        ("press outside", Some(Input::Down), 20, 20, Some(screen)),
        ("lost", Some(|_| Input::CaptureLost), 20, 20, Some(screen)),
        ("window again", None, 300, 200, Some(WINDOW)),
    ];
    for (name, message, x, y, expected) in steps {
        mouse(&o, message, x, y);
        assert_eq!(o.detect.shown.get(), expected, "{name}");
        let picked = (name == "picked" || name == "selected").then_some(WINDOW);
        assert_eq!(o.region.borrow().rect(), picked, "{name}");
        assert_eq!(o.toolbar.get().is_some(), picked.is_some(), "{name}");
    }

    let off = fixture(toolbar);
    mouse(&off, None, 210, 110);
    mouse(&off, Some(Input::Down), 210, 110);
    mouse(&off, Some(Input::Up), 210, 110);
    assert_eq!(off.detect.shown.get(), None);
    assert_eq!(off.region.borrow().rect(), None);
}

#[test]
fn marks_keep_candidates_away_and_the_output_has_none_of_it() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = detecting(Purpose::Capture(Selection::Toolbar), &[WINDOW]);
    mouse(&o, None, 210, 110);
    assert_eq!(o.detect.shown.get(), Some(WINDOW));
    mouse(&o, Some(Input::Down), 210, 110);
    mouse(&o, Some(Input::Up), 210, 110);
    let shot = o.flatten(WINDOW).unwrap();
    assert_eq!(shot.rect, WINDOW);
    let source = [44, 80, 160, 255];
    assert!(shot.bgra.as_chunks::<4>().0.iter().all(|p| *p == source));

    click(&o, Button::Tool(Tool::Number));
    mouse(&o, Some(Input::Down), 250, 150);
    mouse(&o, Some(Input::Up), 250, 150);
    click(&o, Button::Tool(Tool::Number));
    for (message, x, y) in [
        (Input::Down as fn(Point) -> Input, 20, 20),
        (Input::Up, 20, 20),
        (Input::Down, 400, 300),
        (Input::Move, 420, 320),
        (Input::Up, 420, 320),
    ] {
        mouse(&o, Some(message), x, y);
        assert_eq!(o.detect.shown.get(), None);
        assert_eq!(o.region.borrow().rect(), Some(WINDOW));
    }
    // Undone, a corner moves and snaps again. The screen ends at 480.
    click(&o, Button::Undo);
    mouse(&o, Some(Input::Down), 400, 300);
    mouse(&o, Some(Input::Up), 420, 476);
    let snapped = DesktopRect {
        right: 420,
        bottom: 480,
        ..WINDOW
    };
    assert_eq!(o.region.borrow().rect(), Some(snapped));
}

#[test]
fn a_direct_action_runs_once_for_one_click_and_ignores_a_second() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    for action in [Selection::Copy, Selection::Save, Selection::Pin] {
        let o = detecting(Purpose::Capture(action), &[WINDOW]);
        mouse(&o, Some(Input::Down), 210, 110);
        assert_eq!(o.pending.get(), None);
        mouse(&o, Some(Input::Up), 210, 110);
        assert_eq!(o.pending.get(), Some(Button::Output(action)));
        assert_eq!(o.region.borrow().rect(), Some(WINDOW));
        assert!(!o.double_click());
        mouse(&o, Some(Input::DoubleClick), 210, 110);
        assert_eq!(o.pending.get(), Some(Button::Output(action)));
    }
}

#[test]
fn a_double_click_on_a_candidate_copies_even_under_the_new_toolbar() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let toolbar = Purpose::Capture(Selection::Toolbar);
    let copy = Some(Button::Output(Selection::Copy));
    let pick = |x, y| {
        let o = detecting(toolbar, &[WINDOW]);
        mouse(&o, None, x, y);
        assert!(o.button(Point { x, y }).is_none());
        mouse(&o, Some(Input::Down), x, y);
        mouse(&o, Some(Input::Up), x, y);
        assert_eq!(o.pending.get(), None);
        o
    };
    // On the desktop the toolbar lands inside the full-screen selection.
    let bar = pick(20, 20).toolbar.get().unwrap();
    let button = Point {
        x: bar.rect.right - 20,
        y: bar.rect.top + 3,
    };
    for at in [button, bar.grip(), Point { x: 200, y: 100 }] {
        let o = pick(at.x, at.y);
        assert!(o.toolbar.get().is_some());
        assert!(o.double_click());
        assert_eq!(o.pending.get(), copy);
        assert!(o.bar_drag.get().is_none() && o.pressed.get().is_none());
        // Only the click right after the pick.
        assert!(!o.double_click());
    }
    // Anything in between ends it, and so does a selection by dragging.
    let o = pick(button.x, button.y);
    o.input(Input::Arrow {
        direction: Direction::Left,
        shift: false,
    });
    assert!(!o.double_click());
    assert_eq!(o.pending.get(), None);
    let o = detecting(toolbar, &[WINDOW]);
    mouse(&o, Some(Input::Down), 20, 20);
    mouse(&o, Some(Input::Move), 90, 90);
    mouse(&o, Some(Input::Up), 90, 90);
    assert!(o.toolbar.get().is_some());
    assert!(!o.double_click());
}

#[test]
fn the_candidate_border_is_thicker_and_leaves_nothing_behind() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let pixels = [44, 80, 160, 255].repeat(640 * 480);
    let (bright, dark, edge) = (0x2c50a0, 0x162850, 0xf0c828);
    for (dpi, thick) in [(96, 3), (144, 5), (192, 6)] {
        let m = monitor(0, 0, dpi);
        let layout = Layout::new(vec![m]).unwrap();
        let mut frame = Frame::new(m, &pixels).unwrap();
        let draw = |frame: &mut Frame, old, new, outline| {
            frame
                .render(&pixels, &layout, old, new, None, outline)
                .unwrap();
        };
        draw(&mut frame, None, Some(WINDOW), Outline::Candidate);
        for y in [150, 299] {
            assert_eq!(pixel(&frame, 199, y), dark);
            assert_eq!(pixel(&frame, 200, y), edge);
            assert_eq!(pixel(&frame, 200 + thick - 1, y), edge);
        }
        let expect = |frame: &Frame, points: &[(i32, i32, u32)]| {
            for &(x, y, color) in points {
                assert_eq!(pixel(frame, x, y), color, "{dpi} dpi at {x}, {y}");
            }
        };
        expect(
            &frame,
            &[
                (200 + thick, 150, bright),
                (399, 150, edge),
                (400 - thick, 150, edge),
                (400 - thick - 1, 150, bright),
                (400, 150, dark),
                (250, 300 - thick, edge),
                (250, 300 - thick - 1, bright),
                // No handles, neither at a corner nor along an edge.
                (198, 98, dark),
                (401, 200, dark),
                (300, 301, dark),
            ],
        );
        // Picked: the thick border turns into the usual one with handles.
        draw(&mut frame, Some(WINDOW), Some(WINDOW), Outline::Selection);
        expect(
            &frame,
            &[
                (200, 150, edge),
                (201, 150, bright),
                (398, 150, bright),
                (401, 200, 0xffffff),
            ],
        );
        draw(&mut frame, Some(WINDOW), Some(m.rect), Outline::Candidate);
        expect(
            &frame,
            &[
                (200, 150, bright),
                (401, 200, bright),
                (0, 200, edge),
                (639, 200, edge),
            ],
        );
        draw(&mut frame, Some(m.rect), None, Outline::Candidate);
        for y in (0..480).step_by(7) {
            for x in (0..640).step_by(7) {
                assert_eq!(pixel(&frame, x, y), dark);
            }
        }
    }
}

#[test]
fn a_candidate_border_has_no_gap_at_a_seam_between_scales() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let pixels = [44, 80, 160, 255].repeat(640 * 480);
    let (bright, dark, edge) = (0x2c50a0, 0x162850, 0xf0c828);
    let screens = [monitor(-640, 0, 96), monitor(0, 0, 192)];
    let layout = Layout::new(screens.to_vec()).unwrap();
    // One side of the window lies just before or after the seam at zero.
    for (left, right, border) in [
        (-5, 300, -5..-2),
        (-3, 300, -3..0),
        (-2, 300, -2..1),
        (0, 300, 0..6),
        (-300, 2, -4..2),
        (-300, 0, -3..0),
    ] {
        let window = DesktopRect {
            left,
            right,
            ..WINDOW
        };
        let frames = screens.map(|m| {
            let mut frame = Frame::new(m, &pixels).unwrap();
            frame
                .render(
                    &pixels,
                    &layout,
                    None,
                    Some(window),
                    None,
                    Outline::Candidate,
                )
                .unwrap();
            frame
        });
        let at = |x: i32, y| match x {
            ..0 => pixel(&frames[0], x + 640, y),
            _ => pixel(&frames[1], x, y),
        };
        for x in -20..20 {
            let expected = if border.contains(&x) {
                edge
            } else if (left..right).contains(&x) {
                bright
            } else {
                dark
            };
            assert_eq!(at(x, 200), expected, "{left}..{right} at {x}");
        }
        // Along the top, each monitor uses its own scale.
        for (x, thick) in [(left.max(-20), 3), (right.min(20) - 1, 6)] {
            if (x < 0) == (thick == 3) && !border.contains(&x) {
                assert_eq!(at(x, 100 + thick - 1), edge);
                assert_eq!(at(x, 100 + thick), bright);
            }
        }
    }
}

#[test]
#[ignore = "manual release timing, no machine-dependent threshold"]
fn measure_candidate_update() {
    use ft_shot_core::region::{Kind, TopLevel};
    use std::time::Instant;
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    for dpi in [96, 192] {
        let mut m = monitor(0, 0, dpi);
        m.rect.right = 3840;
        m.rect.bottom = 2160;
        let layout = Layout::new(vec![m]).unwrap();
        // 1,000 windows, with the one that is hit at the very back.
        let kind = Kind::Window { maximized: false };
        let mut list = vec![
            TopLevel {
                frame: DesktopRect {
                    right: 9,
                    bottom: 9,
                    ..m.rect
                },
                kind
            };
            999
        ];
        let back = DesktopRect {
            left: 20,
            top: 20,
            ..m.rect
        };
        list.push(TopLevel { frame: back, kind });
        let purpose = Purpose::Capture(Selection::Toolbar);
        let region = Region::with_windows(layout.clone(), purpose, &list).unwrap();
        let src = [200, 200, 200, 255].repeat(3840 * 2160);
        let mut frame = Frame::new(m, &src).unwrap();
        let paint = Paint::new(m.rect);
        let mut times = Vec::new();
        let mut old = None;
        // The worst case: nearly the whole screen, then the whole screen.
        for i in 0..200 {
            let at = 10 + 90 * (i % 2);
            let start = Instant::now();
            let new = region.candidate(Point { x: at, y: at });
            assert!(new.is_some() && new != old);
            let dirty = frame
                .render(&src, &layout, old, new, None, Outline::Candidate)
                .unwrap()
                .unwrap();
            assert!(frame.present(paint.dc, dirty));
            assert!(unsafe { GdiFlush() }.as_bool());
            times.push(start.elapsed());
            old = new;
        }
        times.sort_unstable();
        println!(
            "{dpi} dpi, 3840x2160, n=200: median {:?}, max {:?}",
            (times[99] + times[100]) / 2,
            times[199]
        );
    }
}

/// Down, move and up over the toolbar, as the window procedure does it.
fn slide(o: &Overlay<impl Background>, button: Button, at: Point) {
    assert!(o.enabled(button) && button.slides());
    o.pressed.set(Some(button));
    o.slide(button, at);
}

fn slot(o: &Overlay<impl Background>, button: Button) -> DesktopRect {
    let slots = toolbar::slots(o.toolbar.get().unwrap());
    let found = slots.into_iter().find(|(b, _)| *b == button);
    found.unwrap().1
}

fn middle(r: DesktopRect) -> Point {
    Point {
        x: r.left.midpoint(r.right),
        y: r.top.midpoint(r.bottom),
    }
}

fn has(o: &Overlay<impl Background>, button: Button) -> bool {
    let slots = toolbar::slots(o.toolbar.get().unwrap());
    slots.iter().any(|(b, _)| *b == button)
}

#[test]
fn the_second_row_is_about_the_tool_or_the_selected_layer() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = ready();
    assert!(!has(&o, Button::Size));
    click(&o, Button::Tool(Tool::Mosaic));
    assert!(has(&o, Button::Size) && !has(&o, Button::Color) && !has(&o, Button::LayerUp));
    o.input(Input::Down(Point { x: 120, y: 120 }));
    o.input(Input::Up(Point { x: 180, y: 160 }));
    assert!(has(&o, Button::LayerDelete));
    click(&o, Button::Tool(Tool::Rect));
    assert!(has(&o, Button::Color) && !has(&o, Button::LayerDelete));
    o.input(Input::Down(Point { x: 200, y: 120 }));
    o.input(Input::Up(Point { x: 280, y: 200 }));
    assert!(!o.enabled(Button::LayerUp) && o.enabled(Button::LayerDown));
    click(&o, Button::LayerDown);
    let first = |o: &Overlay<Solid>| o.annotate.borrow().active_marks()[0].is_mask();
    assert!(!first(&o) && o.enabled(Button::LayerUp));
    click(&o, Button::LayerUp);
    assert!(first(&o));

    // With the pointer a press takes hold of a layer, and beside them of
    // nothing: marks keep the selection in place.
    click(&o, Button::Pointer);
    assert!(!has(&o, Button::Size));
    let rect = o.region.borrow().rect();
    o.input(Input::Down(Point { x: 150, y: 140 }));
    o.input(Input::Up(Point { x: 160, y: 145 }));
    assert_eq!(o.annotate.borrow().selected(), Some(0));
    assert!(has(&o, Button::Size) && !has(&o, Button::Color));
    let bounds = |o: &Overlay<Solid>| {
        let session = o.annotate.borrow();
        let r = session.active_marks()[0].bounds(session.measure);
        (r.left, r.top, r.right, r.bottom)
    };
    assert_eq!(bounds(&o), (30, 25, 90, 65));
    o.key(VK_RIGHT, false, true);
    assert_eq!(bounds(&o), (40, 25, 100, 65));
    o.input(Input::Down(Point { x: 190, y: 210 }));
    o.input(Input::Up(Point { x: 195, y: 215 }));
    assert!(!has(&o, Button::Size));
    assert_eq!(o.region.borrow().rect(), rect);
    o.input(Input::Down(Point { x: 150, y: 140 }));
    o.input(Input::Up(Point { x: 150, y: 140 }));
    o.key(VK_DELETE, false, false);
    assert_eq!(o.annotate.borrow().active_count(), 1);
    click(&o, Button::Undo);
    assert_eq!(o.annotate.borrow().active_count(), 2);
}

#[test]
fn dragging_a_control_is_one_step_and_the_palette_closes_before_the_capture() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = ready();
    click(&o, Button::Tool(Tool::Rect));
    o.input(Input::Down(Point { x: 120, y: 120 }));
    o.input(Input::Up(Point { x: 180, y: 160 }));
    let size = slot(&o, Button::Size);
    for x in (size.left..size.right).step_by(5) {
        slide(&o, Button::Size, Point { x, y: size.top });
    }
    o.pressed.take();
    o.annotate.borrow_mut().end_change();
    assert_eq!(u8::from(o.prefs().thickness), 24);
    click(&o, Button::Color);
    let hue = slot(&o, Button::Hue);
    let shade = slot(&o, Button::Shade);
    slide(&o, Button::Hue, middle(hue));
    // Black has no hue of its own, but the palette keeps the one it had.
    let dark = Point {
        x: shade.left,
        y: shade.bottom,
    };
    slide(&o, Button::Shade, dark);
    assert_eq!(o.color_now(), Color::BLACK);
    let bright = Point {
        x: shade.right,
        y: shade.top,
    };
    slide(&o, Button::Shade, bright);
    let Color { r, g, b } = o.color_now();
    assert!(r == 0 && g > 240 && b > 240, "{r} {g} {b}");
    o.pressed.take();
    o.annotate.borrow_mut().end_change();
    assert!(
        matches!(o.annotate.borrow().active_marks(), [Mark::Rect { color, stroke: 24, .. }] if *color == o.color_now())
    );
    click(&o, Button::Undo);
    assert!(
        matches!(o.annotate.borrow().active_marks(), [Mark::Rect { color, stroke: 24, .. }] if *color == Color::RED)
    );
    click(&o, Button::Undo);
    assert!(matches!(
        o.annotate.borrow().active_marks(),
        [Mark::Rect { stroke: 6, .. }]
    ));
    assert!(has(&o, Button::Hue));
    o.key(VK_ESCAPE, false, false);
    assert!(!has(&o, Button::Hue) && !o.confirm_requested.get());
    click(&o, Button::Color);
    o.dismiss();
    assert!(!has(&o, Button::Hue) && !o.confirm_requested.get());
    // Marks would be lost, so the next one asks.
    o.dismiss();
    assert!(o.confirm_requested.get() && !o.close.get());

    for selected in [false, true] {
        let o = if selected {
            ready()
        } else {
            fixture(Purpose::Capture(Selection::Toolbar))
        };
        o.dismiss();
        assert!(o.close.get());
    }
}

#[test]
fn the_wheel_chooses_a_box_before_the_selection_and_a_size_after() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = detecting(Purpose::Capture(Selection::Toolbar), &[WINDOW]);
    let inner = DesktopRect {
        left: 220,
        top: 120,
        right: 320,
        bottom: 160,
    };
    o.region.borrow_mut().set_boxes(vec![inner]);
    mouse(&o, None, 230, 130);
    assert_eq!(o.detect.shown.get(), Some(inner));
    let screen = monitor(0, 0, 96).rect;
    for (delta, expected) in [
        (60, inner),
        (60, WINDOW),
        (120, screen),
        (120, screen),
        (-240, inner),
        (120, WINDOW),
    ] {
        o.turn_wheel(delta);
        o.update_candidate();
        assert_eq!(o.detect.shown.get(), Some(expected), "{delta}");
    }
    mouse(&o, Some(Input::Down), 230, 130);
    mouse(&o, Some(Input::Up), 230, 130);
    assert_eq!(o.region.borrow().rect(), Some(WINDOW));
    o.turn_wheel(120);
    assert_eq!(u8::from(o.prefs().thickness), 6);
    click(&o, Button::Tool(Tool::Line));
    o.turn_wheel(360);
    assert_eq!(u8::from(o.prefs().thickness), 9);
    click(&o, Button::Tool(Tool::Blur));
    o.turn_wheel(-360);
    assert_eq!(u8::from(o.prefs().mask), 6);
}

#[test]
fn a_redaction_has_a_border_while_it_is_stretched_but_not_in_the_result() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = ready();
    let rect = o.region.borrow().rect().unwrap();
    for tool in [Tool::Mosaic, Tool::Blur] {
        click(&o, Button::Tool(tool));
        o.input(Input::Down(Point { x: 120, y: 120 }));
        o.input(Input::Move(Point { x: 180, y: 160 }));
        let border = DesktopRect {
            left: 120,
            top: 120,
            right: 180,
            bottom: 160,
        };
        let shown = focus(rect, &o.annotate.borrow()).unwrap();
        assert_eq!((shown.bounds, shown.handles.len()), (Some(border), 0));
        o.input(Input::Up(Point { x: 180, y: 160 }));
        let shown = focus(rect, &o.annotate.borrow()).unwrap();
        assert_eq!((shown.bounds, shown.handles.len()), (Some(border), 8));

        let m = monitor(0, 0, 96);
        let src = [44, 80, 160, 255].repeat(640 * 480);
        let mut frame = Frame::new(m, &src).unwrap();
        frame.focus = Some(shown);
        let region = o.region.borrow();
        let shot = o.flatten(rect).unwrap();
        let mut draw = |old, new, focus| {
            frame.focus = focus;
            let image = Some(&shot.bgra[..]);
            frame
                .render(&src, region.layout(), old, new, image, Outline::Locked)
                .unwrap();
            [pixel(&frame, 130, 120), pixel(&frame, 180, 160)]
        };
        let focus = focus(rect, &o.annotate.borrow());
        let [edge, handle] = draw(None, Some(rect), focus);
        assert_eq!((edge, handle), (0xf0c828, 0xffffff));
        let plain = [0x2c50a0; 2];
        assert_eq!(draw(Some(rect), Some(rect), None), plain);
        drop(region);
        click(&o, Button::Undo);
    }
}

/// Everything the painter shows, from a tool without a layer to the palette.
#[test]
fn glass_is_painted_over_the_picture_and_follows_it() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let o = ready();
    let m = monitor(0, 0, 96);
    let paint = Paint::new(m.rect);
    let shown = |src: [u8; 4], x: i32, y: i32| {
        let frame = Frame::new(m, &src.repeat(640 * 480)).unwrap();
        paint.run(&o, m, &frame);
        paint.at(x, y)
    };
    let bar = o.toolbar.get().unwrap();
    // Between two icons, far from the light at the rim.
    let undo = slot(&o, Button::Undo);
    let glass = (undo.right, bar.rect.top.midpoint(bar.rect.bottom));
    let blue = shown([255, 0, 0, 255], glass.0, glass.1);
    let red = shown([0, 0, 255, 255], glass.0, glass.1);
    assert!(blue[0] > blue[2] && red[2] > red[0], "{blue:?} {red:?}");
    // The whole area belongs to the bar, and nothing beyond it.
    let area = bar.area();
    assert_eq!(shown([200; 4], area.left.max(1) - 1, 1), [100; 3]);
}

/// 15's REQ-1505.
#[test]
fn a_copy_is_told_with_the_program_of_its_own_capture() {
    use ft_shot_core::wire::{FromHelper, Made, Out};
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut o = ready();
    o.program = Some(ProgramName("Browser".into()));
    assert!(o.copied(Some(&Notice::Copied)).is_none());
    o.number = Box::new(|| Some(9));
    assert!(o.copied(None).is_none());
    let Some(FromHelper::Made(Made {
        kind: Kind::Shot,
        program,
        length_ms: None,
        out: Out::Copied(9),
        ..
    })) = o.copied(Some(&Notice::Copied))
    else {
        panic!("not told")
    };
    assert_eq!(program, o.program());
}

#[test]
fn controls_become_candidates_when_their_program_answers() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let button = DesktopRect {
        left: 220,
        top: 120,
        right: 300,
        bottom: 150,
    };
    let (program, reading) = crate::capture::controls::Reading::given();
    let mut o = detecting(Purpose::Capture(Selection::Toolbar), &[WINDOW]);
    o.detect.controls = Some(reading);
    let stopped = |o: &Overlay<Solid>| {
        o.take_controls();
        o.update_candidate();
        o.detect.controls.as_ref().unwrap().stopped()
    };
    mouse(&o, None, 230, 130);
    assert!(!stopped(&o));
    assert_eq!(o.detect.shown.get(), Some(WINDOW));
    program.send((0, vec![button])).unwrap();
    assert!(!stopped(&o));
    assert_eq!(o.detect.shown.get(), Some(button));

    // A selection on its way can still come to nothing.
    mouse(&o, Some(Input::Down), 320, 200);
    mouse(&o, Some(Input::Move), 360, 240);
    assert!(o.region.borrow().rect().is_some() && !stopped(&o));
    mouse(&o, Some(Input::Move), 320, 200);
    mouse(&o, Some(Input::Up), 320, 200);
    mouse(&o, None, 230, 130);
    assert!(!stopped(&o));
    mouse(&o, Some(Input::Down), 230, 130);
    mouse(&o, Some(Input::Up), 230, 130);
    assert_eq!(o.region.borrow().rect(), Some(button));
    assert!(stopped(&o));
    program.send((0, Vec::new())).unwrap();
    stopped(&o);
    assert_eq!(o.region.borrow().rect(), Some(button));
}
