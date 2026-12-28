use super::{
    super::{
        over::{Layers, Of, Sheet},
        tests::{gdi, screen},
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
const STRIP: DesktopRect = DesktopRect {
    left: -20_100,
    top: -19_692,
    right: -19_500,
    bottom: -19_644,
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

fn go(this: &mut Annotate, heard: &[Heard]) {
    heard.iter().copied().for_each(note);
    this.poll(false, &mut [0; 16]).unwrap();
}

fn drag(this: &mut Annotate, from: (i32, i32), to: (i32, i32)) {
    let (from, to) = (at(from.0, from.1), at(to.0, to.1));
    go(
        this,
        &[
            Heard::Down(On::Region, from, false),
            Heard::Move(On::Region, to, false),
            Heard::Up(On::Region, to, false),
            Heard::Lost,
        ],
    );
}

fn click(this: &mut Annotate, button: Button) {
    let slots = toolbar::slots(this.bar.unwrap());
    let r = slots.into_iter().find(|(b, _)| *b == button).unwrap().1;
    let at = Point {
        x: r.left.midpoint(r.right),
        y: r.top.midpoint(r.bottom),
    };
    let on = On::Tools;
    let shift = false;
    go(
        this,
        &[
            Heard::Down(on, at, shift),
            Heard::Up(on, at, shift),
            Heard::Lost,
        ],
    );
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
    assert!(!visible(&this.catcher) && !visible(&this.tools));
    drag(&mut this, (10, 10), (60, 60));
    assert!(over.marks().is_empty() && this.rect().is_none());
    this.open(STRIP).unwrap();
    assert!(visible(&this.catcher) && visible(&this.tools) && !visible(&this.marks));
    click(&mut this, Button::Tool(Tool::Arrow));
    let (from, to) = (at(20, 30), at(200, 120));
    go(
        &mut this,
        &[
            Heard::Down(On::Region, from, false),
            Heard::Move(On::Region, to, false),
        ],
    );
    // The film has it on its way already.
    assert!(matches!(over.marks()[..], [Mark::Arrow { .. }]));
    assert!(visible(&this.marks));
    go(&mut this, &[Heard::Up(On::Region, to, false)]);
    click(&mut this, Button::Tool(Tool::Rect));
    drag(&mut this, (50, 50), (90, 90));
    assert_eq!(over.marks().len(), 2);
    click(&mut this, Button::Clear);
    assert!(over.marks().is_empty() && !this.unexported());
    click(&mut this, Button::Undo);
    let both = over.marks();
    assert_eq!(both.len(), 2);
    go(&mut this, &[Heard::Right]);
    assert!(!this.is_open() && !visible(&this.catcher) && !visible(&this.tools));
    assert!(visible(&this.marks) && over.marks() == both && this.unexported());
    // What is done on the way to the program below changes nothing.
    drag(&mut this, (50, 50), (200, 200));
    assert!(over.marks() == both);
    this.open(STRIP).unwrap();
    click(&mut this, Button::End);
    assert!(!this.is_open() && over.marks() == both);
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
    this.open(STRIP).unwrap();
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
    this.open(STRIP).unwrap();
    click(&mut this, Button::Tool(Tool::Text));
    let place = at(100, 80);
    go(&mut this, &[Heard::Down(On::Region, place, false)]);
    assert!(this.types());
    let windows = [&this.marks, &this.catcher, &this.tools].map(Window::hwnd);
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

/// SC-REQ-1120.
#[test]
fn everything_is_on_the_bar() {
    let bar = toolbar::for_film(ON, REGION, STRIP);
    let buttons: Vec<_> = toolbar::slots(bar).into_iter().map(|(b, _)| b).collect();
    let tools = [
        Tool::Arrow,
        Tool::Rect,
        Tool::Ellipse,
        Tool::Line,
        Tool::Freehand,
        Tool::Text,
        Tool::Number,
        Tool::Mosaic,
        Tool::Blur,
    ];
    let mut want: Vec<_> = tools.map(Button::Tool).to_vec();
    want.extend([
        Button::Undo,
        Button::Redo,
        Button::Clear,
        Button::Pointer,
        Button::End,
    ]);
    assert_eq!(buttons, want);
}

/// SC-REQ-1111, SC-SAFE-11.
#[test]
fn the_bar_leaves_the_other_one_free() {
    let part = DesktopRect {
        left: 500,
        top: 300,
        right: 1300,
        bottom: 700,
    };
    let strip = |left, top| DesktopRect {
        left,
        top,
        right: left + 700,
        bottom: top + 48,
    };
    for (on, region) in [
        (screen(1920, 1080, 96), part),
        (screen(2560, 1440, 144), part),
        (screen(1920, 1080, 96), screen(1920, 1080, 96).rect),
        (screen(1280, 720, 96), screen(1280, 720, 96).rect),
        (screen(1920, 1080, 192), screen(1920, 1080, 192).rect),
    ] {
        // Below or above it, next to the other one if there is room for both.
        let near = |bar: Bar, other: DesktopRect| {
            let apart = (bar.rect.top - other.bottom).max(other.top - bar.rect.bottom);
            apart == 8 * on.dpi as i32 / 96
        };
        let below = strip(600, region.bottom + 8);
        let above = strip(600, region.top - 56);
        let inside = strip(300, region.bottom - 56);
        let strips = [below, above, inside];
        for other in strips
            .into_iter()
            .filter(|r| r.intersection(on.rect) == Some(*r))
        {
            let mut bar = toolbar::for_film(on, region, other);
            // In the region only next to one that the user has put there.
            let room = region != on.rect && other.intersection(region).is_none();
            // The dots per inch are fewer where the bar would be too wide.
            assert!(on.dpi != 96 || near(bar, other), "{bar:?} {other:?}");
            for sub in [
                None,
                Some(Sub {
                    mask: false,
                    layer: true,
                }),
            ] {
                bar.sub = sub;
                for (button, r) in toolbar::slots(bar) {
                    assert_eq!(r.intersection(on.rect), Some(r), "{button:?} {on:?}");
                    assert_eq!(r.intersection(other), None, "{button:?} {on:?}");
                    assert!(!room || r.intersection(region).is_none(), "{button:?}");
                }
            }
        }
    }
}

/// A click beside the plates goes to what is below.
#[test]
fn nothing_is_between_the_plates() {
    let _guard = gdi();
    let mut session = AnnotateSession::default();
    session.set_tool(Some(Tool::Rect));
    let mut bar = toolbar::for_film(ON, REGION, STRIP);
    bar.sub = Some(Sub {
        mask: false,
        layer: false,
    });
    bar.palette = true;
    let shown = Shown {
        session: &session,
        pressed: None,
        enabled: &|_| true,
        hsv: Hsv::default(),
    };
    let (area, pixels) = toolbar::plates(&mut Cache::default(), bar, &shown).unwrap();
    assert_eq!(area, bar.area());
    let alpha = |p: Point| {
        let Point { x, y } = area.local(p);
        pixels[(y as usize * area.width() as usize + x as usize) * 4 + 3]
    };
    let gap = Point {
        x: bar.rect.left + 60,
        y: bar.rect.bottom + 3,
    };
    assert_eq!(alpha(gap), 0);
    for (_, r) in toolbar::slots(bar) {
        let middle = Point {
            x: r.left.midpoint(r.right),
            y: r.top.midpoint(r.bottom),
        };
        assert_eq!(alpha(middle), 255);
    }
}

/// SC-REQ-1127, 1128, and 05 SC-REQ-507.
#[test]
fn a_look_is_kept_for_what_comes_next() {
    let _guard = gdi();
    let Some((mut this, over)) = annotate(AnnotateSession::default()) else {
        return;
    };
    this.open(STRIP).unwrap();
    click(&mut this, Button::Tool(Tool::Rect));
    drag(&mut this, (20, 20), (100, 100));
    // Half a turn, and the rest of it.
    go(&mut this, &[Heard::Wheel(60), Heard::Wheel(60)]);
    click(&mut this, Button::Color);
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
    this.open(STRIP).unwrap();
    // The bar can be moved, and stays there.
    let grip = this.bar.unwrap().grip();
    let to = Point {
        x: grip.x + 50,
        y: grip.y + 30,
    };
    let before = this.bar.unwrap().rect;
    go(
        &mut this,
        &[
            Heard::Down(On::Tools, grip, false),
            Heard::Move(On::Tools, to, false),
            Heard::Up(On::Tools, to, false),
        ],
    );
    let moved = this.bar.unwrap().rect;
    assert_eq!((moved.left, moved.top), (before.left + 50, before.top + 30));
    this.close();
    this.open(STRIP).unwrap();
    assert_eq!(this.bar.unwrap().rect, moved);
}

/// The messages Windows has for these windows, as the outer loop hands them on.
fn pump(this: &mut Annotate) {
    unsafe {
        let mut m = MSG::default();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    go(this, &[]);
}

/// SC-REQ-1124: the press that ends a text is also one on the bar.
#[test]
fn the_first_press_after_a_text_counts() {
    let _guard = gdi();
    let Some((mut this, over)) = annotate(AnnotateSession::default()) else {
        return;
    };
    this.open(STRIP).unwrap();
    click(&mut this, Button::Tool(Tool::Text));
    drag(&mut this, (30, 40), (30, 40));
    pump(&mut this);
    let Some(editor) = this.editor.as_ref().map(TextEdit::hwnd) else {
        eprintln!("NOT RUN: another program came to the front");
        return;
    };
    unsafe {
        let edit = GetWindow(editor, GW_CHILD).unwrap();
        SendMessageW(edit, WM_CHAR, Some(WPARAM('字' as usize)), Some(LPARAM(1)));
    }
    pump(&mut this);
    if unsafe { GetForegroundWindow() } != editor {
        eprintln!("NOT RUN: the box may not come to the front here");
    }
    let bar = this.bar.unwrap();
    let slots = toolbar::slots(bar);
    let pen = Button::Tool(Tool::Freehand);
    let r = slots.into_iter().find(|(b, _)| *b == pen).unwrap().1;
    let (x, y) = (
        r.left.midpoint(r.right) - bar.area().left,
        r.top.midpoint(r.bottom) - bar.area().top,
    );
    let at = LPARAM((y << 16 | x) as isize);
    let tools = this.tools.hwnd();
    unsafe { SendMessageW(tools, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(at)) };
    go(&mut this, &[]);
    assert!(this.editor.is_none() && this.pressed == Some(pen));
    pump(&mut this);
    // Another program in front would have taken the mouse by now.
    assert_eq!(this.pressed, Some(pen));
    unsafe { SendMessageW(tools, WM_LBUTTONUP, None, Some(at)) };
    go(&mut this, &[]);
    assert!(!this.owed && this.session.selected_tool() == Some(Tool::Freehand));
    assert!(matches!(&over.marks()[..], [Mark::Text { text, .. }] if text == "字"));
    this.leave();
}

/// While the film is saved nothing comes back, not even over a redaction.
#[test]
fn nothing_is_shown_after_the_end() {
    let _guard = gdi();
    let Some((mut this, over)) = annotate(AnnotateSession::default()) else {
        return;
    };
    this.open(STRIP).unwrap();
    click(&mut this, Button::Tool(Tool::Mosaic));
    drag(&mut this, (20, 20), (120, 90));
    click(&mut this, Button::Tool(Tool::Rect));
    // It ends in the middle of one more.
    go(
        &mut this,
        &[
            Heard::Down(On::Region, at(150, 100), false),
            Heard::Move(On::Region, at(200, 160), false),
        ],
    );
    let marks = over.marks();
    assert_eq!(marks.len(), 2);
    this.leave();
    this.next = 0;
    go(&mut this, &[Heard::Lost]);
    this.open(STRIP).unwrap();
    go(&mut this, &[]);
    for window in [&this.marks, &this.catcher, &this.tools] {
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
    this.open(STRIP).unwrap();
    let ask = |this: &mut Annotate| {
        note(Heard::Lost);
        this.poll(true, &mut [0; 16]).unwrap();
    };
    click(&mut this, Button::Tool(Tool::Rect));
    go(
        &mut this,
        &[
            Heard::Down(On::Region, at(20, 20), false),
            Heard::Move(On::Region, at(60, 60), false),
        ],
    );
    assert_eq!(over.marks().len(), 1);
    ask(&mut this);
    go(&mut this, &[Heard::Move(On::Region, at(90, 90), false)]);
    assert!(over.marks().is_empty());
    let (before, grip) = (this.bar.unwrap().rect, this.bar.unwrap().grip());
    go(&mut this, &[Heard::Down(On::Tools, grip, false)]);
    ask(&mut this);
    let away = Point {
        x: grip.x + 40,
        ..grip
    };
    go(&mut this, &[Heard::Move(On::Tools, away, false)]);
    assert_eq!(this.bar.unwrap().rect, before);
    this.leave();
}

/// Both bars are together, and go together.
#[test]
fn the_bars_stay_together() {
    let _guard = gdi();
    let Some((mut this, _)) = annotate(AnnotateSession::default()) else {
        return;
    };
    let gap = |this: &Annotate, strip: DesktopRect| {
        let bar = this.bar.unwrap().rect;
        (bar.top - strip.bottom).max(strip.top - bar.bottom)
    };
    let to = |left: i32, top: i32| DesktopRect {
        left,
        top,
        right: left + STRIP.width(),
        bottom: top + STRIP.height(),
    };
    this.open(STRIP).unwrap();
    this.follow(STRIP, None);
    let first = this.bar.unwrap().rect;
    assert_eq!(gap(&this, STRIP), 8);
    assert!(first.top > STRIP.bottom);
    // A note makes the other one wider. Nothing jumps.
    let wide = DesktopRect {
        right: STRIP.right + 90,
        ..STRIP
    };
    this.follow(wide, None);
    assert_eq!(this.bar.unwrap().rect, first);
    // The user moves it.
    let there = to(STRIP.left - 60, STRIP.top + 20);
    this.follow(STRIP, None);
    let dragged = |r: DesktopRect| {
        Some(Point {
            x: r.left,
            y: r.top,
        })
    };
    this.follow(there, dragged(there));
    let along = this.bar.unwrap().rect;
    assert_eq!((along.left, along.top), (first.left - 60, first.top + 20));
    // There is no room below any more.
    let low = to(there.left, ON.rect.bottom - STRIP.height());
    this.follow(low, dragged(low));
    assert_eq!(gap(&this, low), 8);
    assert!(this.bar.unwrap().rect.bottom < low.top);
    // Above the region they are the other way round, and neither is in it.
    let high = to(STRIP.left, REGION.top - 12 - STRIP.height());
    this.follow(high, dragged(high));
    assert_eq!(gap(&this, high), 8);
    let bar = this.bar.unwrap();
    assert!(bar.rect.bottom < high.top);
    assert_eq!(bar.rows().intersection(REGION), None);
    this.follow(low, dragged(low));
    // One that the user has put elsewhere stays there.
    let grip = this.bar.unwrap().grip();
    let away = Point {
        x: grip.x + 30,
        y: grip.y - 90,
    };
    go(
        &mut this,
        &[
            Heard::Down(On::Tools, grip, false),
            Heard::Move(On::Tools, away, false),
            Heard::Up(On::Tools, away, false),
        ],
    );
    let own = this.bar.unwrap().rect;
    this.follow(STRIP, dragged(STRIP));
    assert_eq!(this.bar.unwrap().rect, own);
    this.leave();
}

/// The palette and the names have the other bar right beside them.
#[test]
fn nothing_of_it_is_under_the_other_bar() {
    for (on, height) in [(ON, 1080), (screen(1920, 1080, 144), 1080)] {
        for bottom in (300..height).step_by(60) {
            let region = DesktopRect {
                left: on.rect.left + 500,
                top: on.rect.top + 200,
                right: on.rect.left + 1300,
                bottom: on.rect.top + bottom,
            };
            let size = (700 * on.dpi as i32 / 96, 48 * on.dpi as i32 / 96);
            let Some((strip, _)) = crate::scroll::bar::beside(on, region, size) else {
                panic!("no room")
            };
            let room = toolbar::room_for_film(on);
            let strip = super::super::bar::with_tools(strip, on, region, room);
            let mut bar = toolbar::for_film(on, region, strip);
            for sub in [
                None,
                Some(Sub {
                    mask: false,
                    layer: true,
                }),
            ] {
                (bar.sub, bar.palette, bar.hover) = (sub, false, None);
                for (button, _) in toolbar::slots(bar) {
                    (bar.palette, bar.hover) = (false, Some(button));
                    for r in bar.plates_at() {
                        assert_eq!(r.intersection(strip), None, "{button:?} {region:?}");
                        assert_eq!(r.intersection(on.rect), Some(r), "{button:?} {region:?}");
                    }
                }
                bar.palette = sub.is_some();
                for r in bar.plates_at() {
                    assert_eq!(r.intersection(strip), None, "{region:?} {bar:?}");
                }
            }
        }
    }
}

/// The number of the layer, and what can be undone, are of the last mark.
#[test]
fn the_bar_is_drawn_again_with_every_mark() {
    let _guard = gdi();
    let Some((mut this, _)) = annotate(AnnotateSession::default()) else {
        return;
    };
    this.open(STRIP).unwrap();
    click(&mut this, Button::Tool(Tool::Rect));
    drag(&mut this, (20, 30), (80, 90));
    let sub = this.bar.unwrap().sub;
    // The same tool and again a layer, so the rows stay as they are.
    for heard in [
        Heard::Down(On::Region, at(120, 30), false),
        Heard::Up(On::Region, at(180, 90), false),
    ] {
        this.draw().unwrap();
        assert!(!this.worn);
        this.hear(heard, [0; 16]).unwrap();
        assert!(this.worn, "{heard:?}");
        let to = Heard::Move(On::Region, at(180, 90), false);
        this.hear(to, [0; 16]).unwrap();
    }
    this.poll(false, &mut [0; 16]).unwrap();
    assert_eq!((this.over.marks().len(), this.bar.unwrap().sub), (2, sub));
    // Letting go of one that is not finished takes it away.
    let from = Heard::Down(On::Region, at(220, 30), false);
    this.hear(from, [0; 16]).unwrap();
    this.draw().unwrap();
    this.hear(Heard::Lost, [0; 16]).unwrap();
    assert!(this.worn);
}
