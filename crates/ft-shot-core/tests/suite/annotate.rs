use ft_shot_core::{
    annotate::{
        constrain_line, constrain_rect, AnnotatePrefs, AnnotateSession, Color, Draft, Key,
        KeyRoute, LocalPoint, LocalRect, Mark, Thickness, Tool,
    },
    region::{DesktopRect, Direction, Effect, Input, Layout, Monitor, Point, Purpose, Region},
    settings::Selection,
};

const SIZE: (u32, u32) = (400, 300);
const START: LocalPoint = p(100, 100);
const fn p(x: i32, y: i32) -> LocalPoint {
    LocalPoint { x, y }
}
fn rect(left: i32, top: i32, right: i32, bottom: i32) -> LocalRect {
    LocalRect {
        left,
        top,
        right,
        bottom,
    }
}

fn selected(tool: Tool) -> AnnotateSession {
    let mut s = AnnotateSession::default();
    s.select_tool(tool);
    s
}

/// A new mark, even where the last one can be taken hold of.
fn drag(s: &mut AnnotateSession, end: LocalPoint, shift: bool) {
    s.deselect();
    s.pointer_down(START, SIZE, shift);
    s.pointer_up(end, shift);
}

#[test]
fn tools_toggle_and_only_start_inside() {
    let mut s = AnnotateSession::default();
    drag(&mut s, p(120, 120), false);
    for tool in [
        Tool::Rect,
        Tool::Ellipse,
        Tool::Line,
        Tool::Arrow,
        Tool::Freehand,
        Tool::Text,
        Tool::Number,
        Tool::Mosaic,
        Tool::Blur,
    ] {
        s.select_tool(tool);
        assert_eq!(s.selected_tool(), Some(tool));
        assert!(s.marks().tool_selected);
        for at in [
            p(-1, 0),
            p(0, -1),
            p(400, 1),
            p(2, 300),
            p(i32::MIN, i32::MAX),
        ] {
            s.pointer_down(at, SIZE, false);
            assert!(s.draft().is_none() && !s.marks().text_editing);
            s.pointer_up(START, false);
        }
        s.select_tool(tool);
        assert_eq!(s.selected_tool(), None);
        assert!(!s.marks().tool_selected);
        assert_eq!(s.active_count(), 0);
    }
}

#[test]
fn prefs_are_captured_per_mark() {
    assert_eq!(
        Color::PALETTE,
        [
            Color::RED,
            Color::YELLOW,
            Color::GREEN,
            Color::BLUE,
            Color::BLACK,
            Color::WHITE
        ]
    );
    for (t, stroke, font, badge, digit) in [
        (Thickness::THIN, 3, 18, 26, 16),
        (Thickness::MEDIUM, 6, 28, 36, 22),
        (Thickness::THICK, 12, 40, 48, 30),
    ] {
        assert_eq!(
            (
                t.stroke_px(),
                t.font_px(),
                t.badge_diameter_px(),
                t.badge_font_px()
            ),
            (stroke, font, badge, digit)
        );
    }
    let mut s = selected(Tool::Line);
    let end = p(130, 100);
    drag(&mut s, end, false);
    let color = Color {
        r: 42,
        g: 100,
        b: 13,
    };
    s.deselect();
    s.set_color(color);
    s.set_size(Thickness::THICK);
    drag(&mut s, end, false);
    assert_eq!(
        s.active_marks(),
        [
            Mark::Line {
                start: START,
                end,
                color: Color::RED,
                stroke: 6
            },
            Mark::Line {
                start: START,
                end,
                color,
                stroke: 12
            },
        ]
    );
    assert_eq!(
        AnnotateSession::new(s.prefs()).prefs(),
        AnnotatePrefs {
            color,
            thickness: Thickness::THICK,
            mask: Thickness::MEDIUM,
        }
    );
}

#[test]
fn squares_keep_anchor_across_reversals_and_axis_drags() {
    for tool in [Tool::Rect, Tool::Ellipse] {
        let mut s = selected(tool);
        s.pointer_down(START, SIZE, false);
        for (end, bounds) in [
            (p(125, 100), rect(100, 100, 125, 125)),
            (p(100, 80), rect(100, 80, 120, 100)),
            (p(70, 115), rect(70, 100, 100, 130)),
            (p(88, 96), rect(88, 88, 100, 100)),
        ] {
            s.pointer_move(end, true);
            let shape = match tool {
                Tool::Rect => Mark::Rect {
                    bounds,
                    color: Color::RED,
                    stroke: 6,
                },
                _ => Mark::Ellipse {
                    bounds,
                    color: Color::RED,
                    stroke: 6,
                },
            };
            assert_eq!(s.draft(), Some(&Draft::Shape(shape)));
            assert!(!s.marks().locked && !s.marks().unexported && !s.undo());
        }
        s.pointer_up(p(88, 96), false);
        assert!(
            matches!(s.active_marks(), [Mark::Rect { bounds, .. } | Mark::Ellipse { bounds, .. }]
                if *bounds == rect(88, 96, 100, 100))
        );
        drag(&mut s, p(100, 87), true);
        assert!(
            matches!(s.active_marks()[1], Mark::Rect { bounds, .. } | Mark::Ellipse { bounds, .. }
                if bounds == rect(100, 87, 113, 100))
        );
    }
}

#[test]
fn arrows_and_lines_snap_to_eight_exact_directions() {
    for tool in [Tool::Line, Tool::Arrow] {
        let mut s = selected(tool);
        for (raw, end) in [
            (p(120, 104), p(120, 100)),
            (p(130, 117), p(124, 124)),
            (p(98, 120), p(100, 120)),
            (p(89, 120), p(84, 116)),
            (p(80, 101), p(80, 100)),
            (p(92, 84), p(88, 88)),
            (p(102, 80), p(100, 80)),
            (p(116, 90), p(113, 87)),
            (p(101, 101), p(101, 101)),
        ] {
            drag(&mut s, raw, true);
            let expected = if tool == Tool::Line {
                Mark::Line {
                    start: START,
                    end,
                    color: Color::RED,
                    stroke: 6,
                }
            } else {
                Mark::Arrow {
                    start: START,
                    end,
                    color: Color::RED,
                    stroke: 6,
                }
            };
            assert_eq!(s.active_marks().last(), Some(&expected));
        }
        assert_eq!(s.active_count(), 9);
    }
}

#[test]
fn clip_and_projection_handle_extreme_coordinates() {
    let (lo, hi) = (i32::MIN, i32::MAX);
    let full = rect(lo, lo, hi, hi);
    assert_eq!((full.width(), full.height()), (u32::MAX, u32::MAX));
    assert_eq!(full.clip(u32::MAX, 300), Some(rect(0, 0, hi, 300)));
    assert_eq!(full.clip(0, 1), None);
    assert_eq!(rect(-10, 0, 0, 50).clip(100, 100), None);
    assert_eq!(
        rect(4, 7, 110, 105).clip(100, 100),
        Some(rect(4, 7, 100, 100))
    );
    assert_eq!(
        rect(hi - 13, hi - 5, hi, hi).mosaic_blocks(12).last(),
        Some(rect(hi - 1, hi - 5, hi, hi))
    );
    for x in [lo, -1, 0, hi - 1, hi] {
        for y in [lo, -1, 0, hi - 1, hi] {
            let start = p(x, y);
            for end in [
                p(lo, hi),
                p(hi, lo),
                p(lo, lo),
                p(hi, hi),
                p(hi, y),
                p(x, lo),
            ] {
                if start == end {
                    continue;
                }
                let square = constrain_rect(start, end, true).unwrap();
                assert!(square.width() > 0 && square.width() == square.height());
                let snapped = constrain_line(start, end, true).unwrap();
                let (dx, dy) = (x.abs_diff(snapped.x), y.abs_diff(snapped.y));
                assert!(snapped != start && (dx == 0 || dy == 0 || dx == dy));
            }
        }
    }
}

#[test]
fn redaction_grid_has_partial_right_and_bottom_edges() {
    let mut s = selected(Tool::Mosaic);
    drag(&mut s, p(70, 80), true);
    s.select_tool(Tool::Blur);
    drag(&mut s, p(70, 80), true);
    let bounds = rect(70, 80, 100, 100);
    assert_eq!(
        s.active_marks(),
        [
            Mark::Mosaic {
                bounds,
                size: Thickness::MEDIUM
            },
            Mark::Blur {
                bounds,
                size: Thickness::MEDIUM
            }
        ]
    );
    assert_eq!(
        bounds.mosaic_blocks(12).collect::<Vec<_>>(),
        [
            rect(70, 80, 82, 92),
            rect(82, 80, 94, 92),
            rect(94, 80, 100, 92),
            rect(70, 92, 82, 100),
            rect(82, 92, 94, 100),
            rect(94, 92, 100, 100),
        ]
    );
    let small = rect(5, 6, 13, 11);
    assert_eq!(small.mosaic_blocks(12).collect::<Vec<_>>(), [small]);
    assert_eq!(rect(1, 2, 9, 26).mosaic_blocks(12).count(), 2);
}

#[test]
fn empty_drags_preserve_redo_and_revision() {
    for tool in [
        Tool::Rect,
        Tool::Ellipse,
        Tool::Arrow,
        Tool::Line,
        Tool::Mosaic,
        Tool::Blur,
    ] {
        let mut s = selected(tool);
        drag(&mut s, p(101, 101), false);
        assert!(s.undo());
        for shift in [false, true] {
            s.pointer_down(START, SIZE, shift);
            assert_eq!(s.draft(), Some(&Draft::PendingClick { tool, start: START }));
            s.pointer_move(p(80, 90), shift);
            s.pointer_up(START, shift);
            drag(&mut s, START, shift);
        }
        if !matches!(tool, Tool::Line | Tool::Arrow) {
            drag(&mut s, p(120, 100), false);
            drag(&mut s, p(100, 120), false);
        }
        assert!(s.draft().is_none() && !s.undo());
        assert_eq!(s.revision(), 2);
        assert!(s.redo());
    }
}

#[test]
fn freehand_keeps_dots_and_nonadjacent_repeats() {
    let mut s = selected(Tool::Freehand);
    drag(&mut s, START, false);
    s.pointer_down(START, SIZE, false);
    let outside = p(-5, 500);
    for at in [START, outside, outside, START] {
        s.pointer_move(at, false);
    }
    s.pointer_up(p(0, 0), false);
    assert_eq!(
        s.active_marks(),
        [
            Mark::Freehand {
                points: vec![START],
                color: Color::RED,
                stroke: 6
            },
            Mark::Freehand {
                points: vec![START, outside, START, p(0, 0)],
                color: Color::RED,
                stroke: 6
            }
        ]
    );
}

#[test]
fn numbers_follow_only_active_numbers() {
    let mut s = selected(Tool::Number);
    for _ in 0..3 {
        s.pointer_down(START, SIZE, false);
    }
    assert!(s.undo());
    s.pointer_down(p(0, 0), SIZE, false);
    assert!(matches!(s.active_marks(), [
            Mark::Number { value: 1, .. },
            Mark::Number { value: 2, .. },
            Mark::Number { value: 3, center, .. }
        ] if *center == p(0, 0)));
    s.select_tool(Tool::Rect);
    drag(&mut s, p(150, 150), false);
    s.select_tool(Tool::Number);
    s.pointer_down(START, SIZE, false);
    assert!(s.undo());
    assert_eq!(s.active_number_count(), 3);
    s.pointer_down(p(399, 299), SIZE, false);
    assert!(matches!(s.active_marks()[4], Mark::Number { value: 4, .. }));
    assert!(!s.redo());
}

#[test]
fn all_205_marks_replay_in_order() {
    let mut s = AnnotateSession::default();
    for i in 0..205 {
        s.select_tool(
            [
                Tool::Mosaic,
                Tool::Line,
                Tool::Blur,
                Tool::Freehand,
                Tool::Number,
            ][i % 5],
        );
        drag(&mut s, p(i as i32 + 101, 150), false);
    }
    let before = s.active_marks().to_vec();
    assert_eq!(before.len(), 205);
    for n in (0..205).rev() {
        assert!(s.undo());
        assert_eq!(s.active_marks(), &before[..n]);
    }
    assert!(!s.undo() && !s.marks().locked && !s.marks().unexported);
    for _ in 0..205 {
        assert!(s.redo());
    }
    assert_eq!(s.active_marks(), before);
    assert!(!s.redo());
    assert_eq!(s.revision(), 615);
    for key in [Key::CtrlY, Key::CtrlShiftZ] {
        assert_eq!(s.key(Key::CtrlZ), KeyRoute::Handled);
        assert_eq!(s.active_count(), 204);
        assert_eq!(s.key(key), KeyRoute::Handled);
        assert_eq!(s.active_count(), 205);
    }
}

fn editing() -> AnnotateSession {
    let mut s = selected(Tool::Text);
    s.pointer_down(START, SIZE, false);
    s
}

#[test]
fn text_freezes_style_and_hides_content_from_debug() {
    let mut s = editing();
    assert!(s.marks().text_editing && !s.marks().locked && !s.marks().unexported);
    s.set_color(Color::BLUE);
    s.set_size(Thickness::THICK);
    s.insert_text("AB");
    assert_eq!(s.key(Key::Enter), KeyRoute::Handled);
    s.insert_text("CD");
    assert!(s.marks().unexported && !s.marks().locked);
    assert_eq!(s.key(Key::Escape), KeyRoute::Handled);
    assert!(!s.marks().text_editing && s.marks().locked);
    assert_eq!(
        s.active_marks(),
        [Mark::Text {
            origin: START,
            text: "AB\nCD".into(),
            color: Color::RED,
            font_px: 28
        }]
    );
    s.pointer_down(p(1, 2), SIZE, false);
    s.insert_text(" 私密日本語한글 ");
    assert_eq!(s.key(Key::CtrlEnter), KeyRoute::Handled);
    assert_eq!(
        s.active_marks()[1],
        Mark::Text {
            origin: p(1, 2),
            text: " 私密日本語한글 ".into(),
            color: Color::BLUE,
            font_px: 40
        }
    );
    for debug in [
        format!("{:?}", s.active_marks()),
        format!("{:#?}", s.active_marks()),
    ] {
        assert!(!debug.contains("私密") && !debug.contains("AB"));
    }
}

#[test]
fn text_history_and_select_all_are_local() {
    let mut region = ready();
    let original = region.rect();
    let mut s = selected(Tool::Rect);
    drag(&mut s, p(110, 110), false);
    s.select_tool(Tool::Text);
    s.pointer_down(START, SIZE, false);
    s.insert_text("A");
    s.set_text("AB".into());
    assert_eq!(s.key(Key::CtrlA), KeyRoute::Handled);
    assert!(s.text_editor().unwrap().all_selected());
    for (key, text) in [
        (Key::CtrlZ, "A"),
        (Key::CtrlZ, ""),
        (Key::CtrlZ, ""),
        (Key::CtrlY, "A"),
        (Key::CtrlShiftZ, "AB"),
        (Key::CtrlY, "AB"),
    ] {
        assert_eq!(s.key(key), KeyRoute::Handled);
        assert_eq!(s.text_editor().unwrap().text(), text);
        assert!(!s.text_editor().unwrap().all_selected());
    }
    s.key(Key::CtrlA);
    s.insert_text("字");
    assert_eq!(s.text_editor().unwrap().text(), "字");
    s.key(Key::CtrlZ);
    s.insert_text("C");
    s.key(Key::CtrlY);
    assert_eq!(s.text_editor().unwrap().text(), "ABC");
    assert!(!s.undo() && !s.redo());
    assert_eq!(s.revision(), 1);
    assert!(matches!(s.active_marks(), [Mark::Rect { .. }]));
    assert_eq!(
        region.input(Input::SelectAll(INSIDE), s.marks()),
        Effect::None
    );
    assert_eq!(region.rect(), original);
}

#[test]
fn ime_owns_keys_until_end_and_only_final_text_commits() {
    let mut s = editing();
    s.insert_text("A");
    assert_eq!(s.key(Key::ProcessKey), KeyRoute::Ime);
    s.ime_start_composition();
    s.set_text("preedit".into());
    for key in [
        Key::Enter,
        Key::Space,
        Key::CtrlShiftC,
        Key::CtrlA,
        Key::CtrlZ,
        Key::CtrlEnter,
        Key::Escape,
    ]
    .into_iter()
    .chain((0..=9).map(Key::Digit))
    {
        assert_eq!(s.key(key), KeyRoute::Ime);
        assert!(s.marks().composing && s.marks().text_editing);
        assert_eq!(s.text_editor().unwrap().text(), "A");
        assert_eq!(s.active_count(), 0);
    }
    s.ime_end_composition();
    assert!(!s.marks().composing && s.marks().text_editing);
    assert_eq!(s.key(Key::CtrlShiftC), KeyRoute::Handled);
    assert_eq!(s.key(Key::Space), KeyRoute::Editor);
    s.ime_start_composition();
    assert_eq!(s.key(Key::Enter), KeyRoute::Ime);
    s.ime_end_composition();
    s.set_text("A中".into());
    s.pointer_down(p(5, 5), SIZE, false);
    assert!(!s.marks().composing && !s.marks().text_editing);
    assert!(matches!(s.active_marks(), [Mark::Text { text, .. }] if text == "A中"));
    s.ime_start_composition();
    assert!(!s.marks().composing);
}

#[test]
fn blank_edits_do_not_destroy_redo() {
    let mut s = editing();
    s.insert_text("XY");
    assert!(s.commit_text_edit());
    assert!(!s.commit_text_edit());
    assert!(s.undo());
    for input in ["", " \t\r\n", "　"] {
        s.pointer_down(START, SIZE, false);
        s.insert_text(input);
        assert!(!s.marks().unexported);
        assert!(!s.commit_text_edit());
        assert!(!s.marks().text_editing && !s.marks().locked);
    }
    assert!(s.redo());
    assert!(matches!(s.active_marks(), [Mark::Text { text, .. }] if text == "XY"));
}

const INSIDE: Point = Point { x: 200, y: 150 };
const CORNER: Point = Point { x: 50, y: 50 };
fn ready() -> Region {
    let layout = Layout::new(vec![Monitor {
        rect: DesktopRect {
            left: 0,
            top: 0,
            right: 800,
            bottom: 600,
        },
        dpi: 96,
    }])
    .unwrap();
    let mut r = Region::new(layout, Purpose::Capture(Selection::Toolbar));
    r.input(Input::Down(CORNER), Default::default());
    assert_eq!(
        r.input(Input::Up(Point { x: 450, y: 350 }), Default::default()),
        Effect::Selected(Selection::Toolbar)
    );
    r
}

#[test]
fn region_locks_then_move_or_resize_invalidates_redo() {
    for shift in [false, true] {
        let mut r = ready();
        let before = r.rect();
        let mut s = selected(Tool::Number);
        for _ in 0..2 {
            s.pointer_down(START, SIZE, false);
        }
        s.select_tool(Tool::Number);
        assert!(s.undo());
        s.on_selection_changed();
        assert!(s.marks().locked && s.redo() && s.undo());
        let arrow = Input::Arrow {
            direction: Direction::Right,
            shift,
        };
        for input in [
            arrow,
            Input::SelectAll(INSIDE),
            Input::Down(INSIDE),
            Input::Move(CORNER),
            Input::Up(CORNER),
            Input::Down(CORNER),
            Input::Up(INSIDE),
        ] {
            assert_eq!(r.input(input, s.marks()), Effect::None);
            assert!(!r.dragging());
            assert_eq!(r.rect(), before);
        }
        assert!(s.undo());
        assert!(!s.marks().locked);
        r.input(arrow, s.marks());
        assert_ne!(r.rect(), before);
        s.on_selection_changed();
        assert!(!s.redo());
    }
}

#[test]
fn aiming_resumes_on_handle_drag_after_undo_and_deselect() {
    let mut r = ready();
    let mut s = AnnotateSession::default();
    r.input(Input::Down(CORNER), s.marks());
    assert!(r.aiming(s.marks()));
    s.select_tool(Tool::Number);
    assert!(!r.aiming(s.marks()));
    r.input(Input::Up(CORNER), s.marks());
    s.pointer_down(START, SIZE, false);
    s.select_tool(Tool::Number);
    r.input(Input::Down(CORNER), s.marks());
    assert!(!r.dragging());
    assert!(!r.aiming(s.marks()));
    assert!(s.undo());
    r.input(Input::Down(CORNER), s.marks());
    assert!(r.aiming(s.marks()));
    let mut text = editing();
    assert!(!r.aiming(text.marks()));
    text.ime_start_composition();
    assert!(!r.aiming(text.marks()));
    assert_eq!(r.input(Input::Escape, text.marks()), Effect::None);
    assert_eq!(r.input(Input::Enter, text.marks()), Effect::None);
}

#[test]
fn region_copy_and_discard_follow_current_marks() {
    let mut r = ready();
    let mut s = selected(Tool::Rect);
    assert_eq!(r.input(Input::Escape, s.marks()), Effect::Close);
    drag(&mut s, p(150, 150), false);
    assert_eq!(s.key(Key::Enter), KeyRoute::Region);
    let copy = Effect::Selected(Selection::Copy);
    assert_eq!(r.input(Input::Enter, s.marks()), copy);
    assert_eq!(r.input(Input::DoubleClick(INSIDE), s.marks()), Effect::None);
    s.select_tool(Tool::Rect);
    assert_eq!(r.input(Input::DoubleClick(INSIDE), s.marks()), copy);
    for input in [Input::Escape, Input::Cancel] {
        assert_eq!(r.input(input, s.marks()), Effect::ConfirmDiscard);
        assert_eq!(s.active_count(), 1);
    }
    assert!(s.undo());
    for input in [Input::Escape, Input::Cancel] {
        assert_eq!(r.input(input, s.marks()), Effect::Close);
    }
}

#[test]
fn toolbar_commits_before_output_or_cancel() {
    let mut r = ready();
    for (text, expected) in [("XY", Effect::ConfirmDiscard), (" \n", Effect::Close)] {
        let mut s = editing();
        s.insert_text(text);
        assert_eq!(s.marks().unexported, expected == Effect::ConfirmDiscard);
        assert_eq!(r.input(Input::Cancel, s.marks()), expected);
        assert_eq!(r.input(Input::Escape, s.marks()), Effect::None);
        s.commit_text_edit();
        assert!(!s.marks().text_editing);
        assert_eq!(r.input(Input::Cancel, s.marks()), expected);
        assert_eq!(r.input(Input::Escape, s.marks()), expected);
    }
    let mut s = editing();
    s.insert_text("XY");
    assert!(s.commit_text_edit());
    assert_eq!(
        r.input(Input::Enter, s.marks()),
        Effect::Selected(Selection::Copy)
    );
    assert!(matches!(s.active_marks(), [Mark::Text { text, .. }] if text == "XY"));
}

/// SC-REQ-1127.
#[test]
fn clearing_all_is_one_step() {
    let mut s = selected(Tool::Rect);
    assert!(!s.clear() && !s.can_undo());
    drag(&mut s, p(150, 150), false);
    s.set_tool(Some(Tool::Number));
    s.pointer_down(p(20, 20), SIZE, false);
    let before = s.active_marks().to_vec();
    assert_eq!(before.len(), 2);
    assert!(s.clear());
    assert_eq!((s.active_count(), s.selected()), (0, None));
    assert_eq!(s.selected_tool(), Some(Tool::Number));
    assert!(s.undo());
    assert!(s.active_marks() == before);
    assert!(s.redo());
    assert_eq!(s.active_count(), 0);
    assert!(s.undo() && s.undo());
    assert_eq!(s.active_count(), 1);
    // What is being typed goes with the others, and comes back with them.
    let mut s = editing();
    s.insert_text("AB");
    assert!(s.clear());
    assert!(s.text_editor().is_none() && s.active_count() == 0);
    assert!(s.undo());
    assert!(matches!(s.active_marks(), [Mark::Text { text, .. }] if text == "AB"));
}

/// SC-REQ-1124, 1125.
#[test]
fn a_mark_is_seen_while_it_is_made_and_moved() {
    let mut s = selected(Tool::Mosaic);
    assert!(s.seen().is_empty());
    s.pointer_down(p(10, 10), SIZE, false);
    assert!(s.seen().is_empty());
    s.pointer_move(p(40, 50), false);
    let bounds = |s: &AnnotateSession| match s.seen()[..] {
        [Mark::Mosaic { bounds, .. }] => bounds,
        _ => panic!("{:?}", s.seen()),
    };
    assert_eq!((bounds(&s).right, bounds(&s).bottom), (40, 50));
    s.pointer_up(p(60, 70), false);
    assert!(s.seen() == s.active_marks());
    s.set_tool(None);
    s.pointer_down(p(30, 30), SIZE, false);
    s.pointer_move(p(35, 30), false);
    assert_eq!((bounds(&s).left, bounds(&s).right), (15, 65));
    assert_eq!(s.active_count(), 1);
    s.cancel_drag();
    assert_eq!(bounds(&s).left, 10);
    let mut s = editing();
    assert!(s.seen().is_empty());
    s.insert_text(" ");
    assert!(s.seen().is_empty());
    s.insert_text("A");
    assert!(matches!(&s.seen()[..], [Mark::Text { text, .. }] if text == " A"));
    let typed = s.seen();
    s.commit_text_edit();
    assert!(s.seen() == typed);
}

#[test]
fn the_wheel_changes_the_size_of_what_is_at_hand() {
    let mut s = AnnotateSession::default();
    assert!(!s.turn_size(1));
    s.set_tool(Some(Tool::Mosaic));
    assert!(s.turn_size(-3));
    assert_eq!(s.prefs().mask, Thickness::MEDIUM);
    assert!(s.turn_size(2));
    assert_eq!(u8::from(s.prefs().mask), 8);
    s.set_tool(Some(Tool::Rect));
    assert!(s.turn_size(-100));
    assert_eq!(s.prefs().thickness, Thickness::MIN);
    s.pointer_down(p(10, 10), SIZE, false);
    assert!(!s.turn_size(1));
}
