use super::{
    super::{
        over::{Layers, Of, Sheet},
        tests::gdi,
    },
    *,
};
use ft_shot_core::annotate::{Mark, Thickness, Tool};

/// Far away from the screen of whoever runs this.
const REGION: DesktopRect = DesktopRect {
    left: -20_000,
    top: -20_000,
    right: -19_600,
    bottom: -19_700,
};
const ON: Monitor = Monitor {
    rect: DesktopRect {
        left: -20_500,
        top: -20_400,
        right: -18_580,
        bottom: -19_320,
    },
    dpi: 96,
};
/// None where Windows can not leave a window out.
fn annotate(session: AnnotateSession) -> Option<(Annotate, Arc<Over>)> {
    if !crate::scroll::can_leave_out() {
        eprintln!("NOT RUN: Windows can not leave a window out here");
        return None;
    }
    let over = Arc::new(Over::default());
    let this = Annotate::new(REGION, ON, session, over.clone(), HWND::default());
    Some((this.unwrap(), over))
}

fn at(x: i32, y: i32) -> Point {
    REGION.desktop(Point { x, y })
}

/// As the recording hands on what the mouse did over the region.
fn go(this: &mut Annotate, heard: &[Heard]) {
    for heard in heard {
        if !this.held_up(false, *heard) {
            this.hear(*heard).unwrap();
        }
    }
    this.poll(&mut [0; 16]).unwrap();
}

fn drag(this: &mut Annotate, from: (i32, i32), to: (i32, i32)) {
    let (from, to) = (at(from.0, from.1), at(to.0, to.1));
    go(
        this,
        &[
            Heard::Down(from, false),
            Heard::Move(to, false),
            Heard::Up(to, false),
            Heard::Lost,
        ],
    );
}

/// As the recording does it for a click on the bar.
fn click(this: &mut Annotate, button: Button) {
    this.press(button.styles());
    this.release();
    this.act(button, [0; 16]).unwrap();
    go(this, &[Heard::Lost]);
}

fn visible(window: &Window) -> bool {
    unsafe { IsWindowVisible(window.hwnd()) }.as_bool()
}

/// SC-REQ-1120 to 1122, 1127.
#[test]
fn marks_are_made_with_the_mouse_and_stay_when_the_bar_goes() {
    let _guard = gdi();
    let Some((mut this, over)) = annotate(AnnotateSession::default()) else {
        return;
    };
    // The mouse is for the program below.
    assert!(!visible(&this.catcher) && this.shown().is_none());
    drag(&mut this, (10, 10), (60, 60));
    assert!(over.marks().is_empty());
    this.open().unwrap();
    assert!(visible(&this.catcher) && !visible(&this.marks));
    // The next press draws (SC-REQ-1120).
    assert_eq!(this.shown().unwrap().tool, Some(Tool::Arrow));
    let (from, to) = (at(20, 30), at(200, 120));
    go(
        &mut this,
        &[Heard::Down(from, false), Heard::Move(to, false)],
    );
    // The film has it on its way already.
    assert!(matches!(over.marks()[..], [Mark::Arrow { .. }]));
    assert!(visible(&this.marks));
    go(&mut this, &[Heard::Up(to, false)]);
    click(&mut this, Button::Tool(Tool::Rect));
    drag(&mut this, (50, 50), (90, 90));
    assert_eq!(over.marks().len(), 2);
    click(&mut this, Button::Clear);
    assert!(over.marks().is_empty() && !this.unexported());
    click(&mut this, Button::Undo);
    let both = over.marks();
    assert_eq!(both.len(), 2);
    go(&mut this, &[Heard::Right]);
    assert!(!this.is_open() && !visible(&this.catcher));
    assert!(visible(&this.marks) && over.marks() == both && this.unexported());
    // What is done on the way to the program below changes nothing.
    drag(&mut this, (50, 50), (200, 200));
    assert!(over.marks() == both);
    this.open().unwrap();
    assert_eq!(this.shown().unwrap().tool, Some(Tool::Rect));
    click(&mut this, Button::Pointer);
    this.close();
    assert!(!this.is_open() && over.marks() == both);
    // The tool, and not what takes hold of the marks.
    this.open().unwrap();
    assert_eq!(this.shown().unwrap().tool, Some(Tool::Rect));
    this.leave();
    assert!(!visible(&this.marks) && over.marks() == both);
}

/// SC-REQ-1101.
#[test]
fn the_marks_of_the_screenshot_go_on() {
    let _guard = gdi();
    let mut session = AnnotateSession::default();
    session.set_tool(Some(Tool::Number));
    for x in [30, 90] {
        session.pointer_down(LocalPoint { x, y: 40 }, (400, 300), false);
    }
    let marks = session.active_marks().to_vec();
    let Some((mut this, over)) = annotate(session) else {
        return;
    };
    assert!(over.marks() == marks && visible(&this.marks) && !this.is_open());
    // Also what was done before can be undone.
    this.open().unwrap();
    click(&mut this, Button::Undo);
    assert!(over.marks() == marks[..1]);
}

/// SC-REQ-1114, SC-SAFE-13.
#[test]
fn no_window_of_it_is_in_the_film() {
    let _guard = gdi();
    let Some((mut this, over)) = annotate(AnnotateSession::default()) else {
        return;
    };
    this.open().unwrap();
    click(&mut this, Button::Tool(Tool::Text));
    let place = at(100, 80);
    go(&mut this, &[Heard::Down(place, false)]);
    assert!(this.types());
    let windows = [&this.marks, &this.catcher].map(Window::hwnd);
    let editor = this.editor.as_ref().unwrap().hwnd();
    for window in windows.into_iter().chain([editor]) {
        let mut affinity = 0;
        unsafe { GetWindowDisplayAffinity(window, &mut affinity) }.unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
    }
    // The text is, while it is typed (SC-REQ-1124).
    let edit = unsafe { GetWindow(editor, GW_CHILD) }.unwrap();
    let typed = w!("字");
    unsafe { SendMessageW(edit, WM_SETTEXT, None, Some(LPARAM(typed.0 as isize))) };
    go(&mut this, &[]);
    assert!(matches!(&over.marks()[..], [Mark::Text { text, .. }] if text == "字"));
    assert!(this.types());
    // The right button commits it, and ends the annotating (SC-REQ-1122).
    go(&mut this, &[Heard::Right]);
    assert!(!this.types() && !this.is_open());
    assert_eq!(over.marks().len(), 1);
}

/// SC-REQ-1125, 1126, 1134.
#[test]
fn a_redaction_is_in_every_picture_with_the_hints_above_it() {
    let _guard = gdi();
    let size = (REGION.width() as usize, REGION.height() as usize);
    let screen = |turn: u32| -> Vec<u8> {
        let pixel = |i: u32| {
            let [a, b, c, _] = (i + 1)
                .wrapping_mul(0x9E37_79B1 ^ (turn << 8))
                .to_le_bytes();
            [a, b, c, 255]
        };
        (0..(size.0 * size.1) as u32).flat_map(pixel).collect()
    };
    let over = Arc::new(Over::default());
    let mask = Mark::Mosaic {
        bounds: LocalRect {
            left: 40,
            top: 40,
            right: 280,
            bottom: 160,
        },
        size: Thickness::MEDIUM,
    };
    over.mark(vec![mask]);
    let mut layers = Layers::new(over.clone(), REGION);
    assert!(layers.follow().unwrap());
    assert!(!layers.follow().unwrap());
    let one = |pixels: &[u8], x: usize, y: usize| {
        let at = (y * size.0 + x) * 4;
        <[u8; 4]>::try_from(&pixels[at..at + 4]).unwrap()
    };
    for turn in 0..3 {
        let clean = screen(turn);
        let mut picture = clean.clone();
        layers.paint(&mut picture).unwrap();
        for y in 40..160 {
            for x in 40..280 {
                let block = (40 + (x - 40) / 12 * 12, 40 + (y - 40) / 12 * 12);
                assert_eq!(one(&picture, x, y), one(&picture, block.0, block.1));
            }
        }
        assert_eq!(one(&picture, 39, 40), one(&clean, 39, 40));
    }
    let blue = [255, 0, 0, 255];
    over.lay(
        Of::Keys,
        Some(Sheet {
            at: DesktopRect {
                left: REGION.left + 100,
                top: REGION.top + 100,
                right: REGION.left + 110,
                bottom: REGION.top + 110,
            },
            pixels: blue.repeat(100),
            strength: 255,
        }),
    );
    assert!(layers.follow().unwrap());
    let mut picture = screen(9);
    layers.paint(&mut picture).unwrap();
    assert_eq!(one(&picture, 100, 100), blue);
    assert_ne!(one(&picture, 110, 110), blue);
    over.lay(Of::Keys, None);
    assert!(layers.follow().unwrap());
    // There is nothing to take away twice.
    over.lay(Of::Keys, None);
    assert!(!layers.follow().unwrap());
}

/// SC-REQ-1127, 1128, and 05 SC-REQ-507.
#[test]
fn a_look_is_kept_for_what_comes_next() {
    let _guard = gdi();
    let Some((mut this, over)) = annotate(AnnotateSession::default()) else {
        return;
    };
    this.open().unwrap();
    click(&mut this, Button::Tool(Tool::Rect));
    drag(&mut this, (20, 20), (100, 100));
    // Half a turn, and the rest of it.
    go(&mut this, &[Heard::Wheel(60), Heard::Wheel(60)]);
    click(&mut this, Button::Swatch(Color::BLUE));
    let blue = |stroke| Mark::Rect {
        bounds: LocalRect {
            left: 20,
            top: 20,
            right: 100,
            bottom: 100,
        },
        color: Color::BLUE,
        stroke,
    };
    assert!(over.marks() == [blue(7)]);
    assert_eq!(u8::from(this.prefs().thickness), 7);
    assert_eq!(this.prefs().color, Color::BLUE);
    // What the panel shows of it (SC-REQ-1120).
    let style = this.style().unwrap();
    assert_eq!(u8::from(style.size), 7);
    assert_eq!(style.color.map(|(color, _)| color), Some(Color::BLUE));
    let layer = style.layer.unwrap();
    assert_eq!(
        (layer.at, layer.of, layer.up, layer.down),
        (1, 1, false, false)
    );
    this.close();
    assert!(this.style().is_none());
}

/// While the film is saved nothing comes back, not even over a redaction.
#[test]
fn nothing_is_shown_after_the_end() {
    let _guard = gdi();
    let Some((mut this, over)) = annotate(AnnotateSession::default()) else {
        return;
    };
    this.open().unwrap();
    click(&mut this, Button::Tool(Tool::Mosaic));
    drag(&mut this, (20, 20), (120, 90));
    click(&mut this, Button::Tool(Tool::Rect));
    // It ends in the middle of one more.
    go(
        &mut this,
        &[
            Heard::Down(at(150, 100), false),
            Heard::Move(at(200, 160), false),
        ],
    );
    let marks = over.marks();
    assert_eq!(marks.len(), 2);
    this.leave();
    this.next = 0;
    go(&mut this, &[Heard::Lost]);
    this.open().unwrap();
    go(&mut this, &[]);
    for window in [&this.marks, &this.catcher] {
        assert!(!visible(window));
    }
    assert!(over.marks() == marks);
}

/// A question takes the mouse, and no release comes after it.
#[test]
fn a_question_lets_go_of_what_is_held() {
    let _guard = gdi();
    let Some((mut this, over)) = annotate(AnnotateSession::default()) else {
        return;
    };
    this.open().unwrap();
    let ask = |this: &mut Annotate| {
        assert!(this.held_up(true, Heard::Lost));
        this.poll(&mut [0; 16]).unwrap();
    };
    click(&mut this, Button::Tool(Tool::Rect));
    go(
        &mut this,
        &[
            Heard::Down(at(20, 20), false),
            Heard::Move(at(60, 60), false),
        ],
    );
    assert_eq!(over.marks().len(), 1);
    ask(&mut this);
    go(&mut this, &[Heard::Move(at(90, 90), false)]);
    assert!(over.marks().is_empty());
    this.leave();
}
