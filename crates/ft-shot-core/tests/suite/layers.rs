//! Marks as layers: taking hold of them, changing them and undoing that.
use ft_shot_core::annotate::{
    AnnotateSession, Color, Grip, LocalPoint, LocalRect, Mark, Thickness, Tool,
};

const SIZE: (u32, u32) = (400, 300);
const fn p(x: i32, y: i32) -> LocalPoint {
    LocalPoint { x, y }
}

fn draw(s: &mut AnnotateSession, tool: Tool, a: LocalPoint, b: LocalPoint) {
    s.set_tool(Some(tool));
    assert!(s.pointer_down(a, SIZE, false));
    s.pointer_up(b, false);
}

fn drag(s: &mut AnnotateSession, a: LocalPoint, b: LocalPoint) -> bool {
    let used = s.pointer_down(a, SIZE, false);
    s.pointer_up(b, false);
    used
}

fn bounds(s: &AnnotateSession, at: usize) -> (i32, i32, i32, i32) {
    let LocalRect {
        left,
        top,
        right,
        bottom,
    } = s.active_marks()[at].bounds(s.measure);
    (left, top, right, bottom)
}

#[test]
fn a_new_shape_can_be_stretched_at_once_and_undone_in_one_step() {
    for tool in [Tool::Rect, Tool::Ellipse, Tool::Mosaic, Tool::Blur] {
        let mut s = AnnotateSession::default();
        draw(&mut s, tool, p(50, 50), p(150, 120));
        assert_eq!(s.selected(), Some(0));
        assert_eq!(s.grip_at(p(150, 120)), Some((0, Grip::Side { x: 1, y: 1 })));
        assert_eq!(s.grip_at(p(100, 50)), Some((0, Grip::Side { x: 0, y: -1 })));
        // The inside belongs to the next mark.
        assert_eq!(s.grip_at(p(100, 85)), None);
        s.pointer_down(p(152, 118), SIZE, false);
        for (x, y) in [(170, 140), (50, 48), (20, 200)] {
            s.pointer_move(p(x, y), false);
            assert!(s.dragging() && s.adjusting().is_some());
            // Nothing is final before the button is up.
            assert_eq!(bounds(&s, 0), (50, 50, 150, 120), "{tool:?}");
        }
        s.pointer_up(p(20, 200), false);
        assert_eq!(bounds(&s, 0), (18, 50, 50, 202), "{tool:?}");
        assert!(s.undo());
        assert_eq!(bounds(&s, 0), (50, 50, 150, 120));
        assert!(s.redo());
        assert_eq!(bounds(&s, 0), (18, 50, 50, 202));
        // An edge moves on its own axis only.
        assert!(drag(&mut s, p(50, 126), p(80, 10)));
        assert_eq!(bounds(&s, 0), (18, 50, 80, 202));
        s.set_tool(None);
        assert_eq!(s.selected(), None);
    }
}

#[test]
fn the_pointer_takes_the_top_layer_and_prefers_a_line_to_an_inside() {
    let mut s = AnnotateSession::default();
    draw(&mut s, Tool::Line, p(100, 100), p(200, 100));
    draw(&mut s, Tool::Rect, p(50, 50), p(250, 150));
    draw(&mut s, Tool::Mosaic, p(180, 80), p(240, 140));
    s.set_tool(None);
    assert_eq!(s.grip_at(p(130, 101)), Some((0, Grip::Move)));
    assert_eq!(s.grip_at(p(130, 130)), Some((1, Grip::Move)));
    assert_eq!(s.grip_at(p(190, 100)), Some((2, Grip::Move)));
    assert_eq!(s.grip_at(p(300, 200)), None);
    assert!(!s.pointer_down(p(300, 200), SIZE, false));
    assert!(drag(&mut s, p(130, 101), p(140, 121)));
    assert!(matches!(
        s.active_marks()[0],
        Mark::Line { start, end, .. } if (start, end) == (p(110, 120), p(210, 120))
    ));
    // The end of a line that is selected, before the layers above it.
    assert_eq!(s.grip_at(p(210, 120)), Some((0, Grip::End)));
    assert!(drag(&mut s, p(210, 120), p(230, 60)));
    assert!(matches!(
        s.active_marks()[0],
        Mark::Line { start, end, .. } if (start, end) == (p(110, 120), p(230, 60))
    ));
    // A click without travel selects and leaves the history alone.
    let revision = s.revision();
    assert!(drag(&mut s, p(130, 140), p(130, 140)));
    assert_eq!((s.selected(), s.revision()), (Some(1), revision));
    assert!(!drag(&mut s, p(300, 200), p(310, 210)));
    assert_eq!(s.selected(), None);
}

#[test]
fn order_deletion_and_undo_keep_every_layer_in_its_place() {
    let mut s = AnnotateSession::default();
    for (i, tool) in [Tool::Rect, Tool::Mosaic, Tool::Ellipse]
        .into_iter()
        .enumerate()
    {
        let at = 20 + 100 * i as i32;
        draw(&mut s, tool, p(at, 20), p(at + 60, 80));
    }
    let before = s.active_marks().to_vec();
    assert!(!s.reorder(true) && s.can_reorder(false));
    assert!(s.reorder(false) && s.reorder(false));
    assert!(!s.reorder(false));
    assert_eq!(s.selected(), Some(0));
    assert!(matches!(
        s.active_marks(),
        [Mark::Ellipse { .. }, Mark::Rect { .. }, Mark::Mosaic { .. }]
    ));
    assert!(s.delete_selected() && !s.delete_selected());
    assert_eq!(s.active_marks(), &before[..2]);
    assert!(s.undo());
    assert_eq!(s.selected(), Some(0));
    assert!(s.undo() && s.undo());
    assert_eq!(s.active_marks(), before);
    assert!(s.redo() && s.redo() && s.redo());
    assert_eq!(s.active_marks(), &before[..2]);
}

#[test]
fn deleting_every_layer_unlocks_the_selection_and_its_move_ends_the_history() {
    let mut s = AnnotateSession::default();
    draw(&mut s, Tool::Rect, p(20, 20), p(80, 80));
    assert!(s.marks().locked);
    assert!(s.delete_selected());
    assert!(!s.marks().locked && !s.marks().unexported && s.can_undo());
    s.on_selection_changed();
    assert!(!s.can_undo() && !s.can_redo());
}

#[test]
fn a_style_change_reaches_the_selected_layer_as_one_step() {
    let mut s = AnnotateSession::default();
    draw(&mut s, Tool::Rect, p(20, 20), p(80, 80));
    for n in 7..=20 {
        s.set_size(Thickness::clamped(n));
    }
    s.end_change();
    s.set_color(Color::BLUE);
    s.end_change();
    assert!(matches!(
        s.active_marks(),
        [Mark::Rect {
            color: Color::BLUE,
            stroke: 20,
            ..
        }]
    ));
    assert!(s.undo() && s.undo());
    assert!(matches!(
        s.active_marks(),
        [Mark::Rect {
            color: Color::RED,
            stroke: 6,
            ..
        }]
    ));
    assert!(s.undo() && !s.undo());
    // The next mark uses what was chosen last.
    assert_eq!(s.prefs().thickness, Thickness::clamped(20));
    assert_eq!(s.prefs().color, Color::BLUE);
}

#[test]
fn redactions_have_a_size_of_their_own_and_no_colour() {
    let mut s = AnnotateSession::default();
    assert_eq!(s.style(), None);
    draw(&mut s, Tool::Mosaic, p(20, 20), p(80, 80));
    let style = s.style().unwrap();
    assert!(style.mask && style.color.is_none());
    s.set_size(Thickness::MAX);
    s.set_color(Color::GREEN);
    assert!(matches!(
        s.active_marks(),
        [Mark::Mosaic {
            size: Thickness::MAX,
            ..
        }]
    ));
    assert_eq!(s.prefs().thickness, Thickness::MEDIUM);
    s.set_tool(Some(Tool::Line));
    assert_eq!(s.style().unwrap().size, Thickness::MEDIUM);
    // Never finer than it always was.
    for n in 1..=6 {
        assert_eq!(Thickness::clamped(n).mosaic_px(), 12);
        assert_eq!(Thickness::clamped(n).blur_px(), 18);
    }
    assert_eq!(Thickness::MAX.mosaic_px(), 48);
}

#[test]
fn numbers_go_on_after_the_highest_one_left() {
    let mut s = AnnotateSession::default();
    s.set_tool(Some(Tool::Number));
    for x in [50, 150, 250] {
        s.pointer_down(p(x, 100), SIZE, false);
    }
    s.set_tool(None);
    assert!(drag(&mut s, p(150, 100), p(150, 100)));
    assert!(s.delete_selected());
    s.set_tool(Some(Tool::Number));
    s.pointer_down(p(150, 100), SIZE, false);
    assert!(matches!(
        s.active_marks(),
        [
            Mark::Number { value: 1, .. },
            Mark::Number { value: 3, .. },
            Mark::Number { value: 4, .. }
        ]
    ));
}

#[test]
fn arrow_keys_move_a_layer_in_one_step_and_a_text_by_its_painted_box() {
    let mut s = AnnotateSession::default();
    s.measure = |_, _| (90, 30);
    s.set_tool(Some(Tool::Text));
    s.pointer_down(p(40, 40), SIZE, false);
    s.insert_text("XY");
    s.set_tool(None);
    assert!(!s.nudge(1, 0));
    assert!(drag(&mut s, p(125, 65), p(125, 65)));
    for _ in 0..5 {
        assert!(s.nudge(1, 0));
    }
    assert_eq!(bounds(&s, 0), (45, 40, 135, 70));
    assert!(s.undo());
    assert_eq!(bounds(&s, 0), (40, 40, 130, 70));
}
