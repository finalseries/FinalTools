//! Box detection on pictures drawn here, and the levels a click can mean.
use ft_shot_core::{
    region::{
        boxes, exposed, DesktopRect,
        Input::{Down, Up},
        Kind, Layout, Marks, Monitor, Point, Purpose, Region, TopLevel,
    },
    settings::Selection,
};

const PAGE: [u8; 3] = [240, 240, 240];
const CARD: [u8; 3] = [255, 255, 255];
const INK: [u8; 3] = [30, 30, 30];

fn r(left: i32, top: i32, right: i32, bottom: i32) -> DesktopRect {
    DesktopRect {
        left,
        top,
        right,
        bottom,
    }
}

struct Picture {
    screen: DesktopRect,
    bgra: Vec<u8>,
}

impl Picture {
    fn new(screen: DesktopRect) -> Self {
        let mut new = Self {
            screen,
            bgra: vec![0; (screen.width() * screen.height() * 4) as usize],
        };
        new.fill(screen, |_, _| PAGE);
        new
    }

    fn fill(&mut self, area: DesktopRect, color: impl Fn(i32, i32) -> [u8; 3]) {
        for y in area.top..area.bottom {
            for x in area.left..area.right {
                let i = (y - self.screen.top) * self.screen.width() + x - self.screen.left;
                self.bgra[i as usize * 4..][..3].copy_from_slice(&color(x, y));
            }
        }
    }

    fn frame(&mut self, a: DesktopRect, color: [u8; 3]) {
        self.fill(a, |_, _| color);
        self.fill(
            r(a.left + 1, a.top + 1, a.right - 1, a.bottom - 1),
            |_, _| PAGE,
        );
    }

    fn found(&self, dpi: u32) -> Vec<DesktopRect> {
        boxes(self.screen, &self.bgra, dpi).unwrap()
    }
}

/// Different at every pixel, the same at every run.
fn noise(x: i32, y: i32) -> [u8; 3] {
    let n = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77);
    let n = (n ^ (n >> 15)).wrapping_mul(0x2c1b_3c6d);
    [(n >> 8) as u8, (n >> 16) as u8, (n >> 24) as u8]
}

#[test]
fn cards_buttons_and_fields_are_boxes_with_exact_edges() {
    let mut picture = Picture::new(r(0, 0, 600, 400));
    let (card, button, field) = (
        r(50, 40, 450, 300),
        r(70, 240, 150, 270),
        r(470, 60, 580, 90),
    );
    picture.fill(card, |_, _| CARD);
    picture.fill(button, |_, _| [200, 90, 20]);
    picture.frame(field, INK);
    let found = picture.found(96);
    for wanted in [card, button, field] {
        assert!(found.contains(&wanted), "{wanted:?} in {found:?}");
    }
    let area = |r: &DesktopRect| r.width() * r.height();
    assert!(found.is_sorted_by_key(area));
}

#[test]
fn a_photo_is_one_box() {
    let mut picture = Picture::new(r(0, 0, 400, 300));
    let photo = r(100, 80, 300, 220);
    picture.fill(photo, noise);
    assert!(picture.found(96).contains(&photo));
}

#[test]
fn a_slow_gradient_stays_whole() {
    let mut picture = Picture::new(r(0, 0, 400, 300));
    let panel = r(40, 40, 360, 200);
    picture.fill(panel, |_, y| [(40 + y / 2) as u8, 60, 90]);
    assert!(picture.found(96).contains(&panel));
}

#[test]
fn letters_are_no_boxes() {
    let mut picture = Picture::new(r(0, 0, 400, 200));
    for i in 0..30 {
        let left = 40 + i * 9;
        picture.fill(r(left, 80, left + 2, 94), |_, _| INK);
        picture.fill(r(left, 86, left + 6, 88), |_, _| INK);
    }
    let inner = |r: &DesktopRect| r.width() < 400;
    assert!(!picture.found(96).iter().any(inner));
}

#[test]
fn the_smallest_box_grows_with_the_scale() {
    let mut picture = Picture::new(r(0, 0, 300, 200));
    let icon = r(100, 100, 140, 124);
    picture.fill(icon, |_, _| INK);
    assert!(picture.found(96).contains(&icon));
    assert!(!picture.found(192).contains(&icon));
}

#[test]
fn boxes_are_in_desktop_coordinates() {
    let mut picture = Picture::new(r(-500, -300, -100, 0));
    let card = r(-450, -250, -200, -100);
    picture.fill(card, |_, _| CARD);
    assert!(picture.found(96).contains(&card));
}

#[test]
fn noise_and_wrong_sizes_find_nothing() {
    let screen = r(0, 0, 1600, 900);
    let mut picture = Picture::new(screen);
    picture.fill(screen, noise);
    assert!(picture.found(96).iter().all(|b| *b == screen));
    assert!(boxes(screen, &[0; 16], 96).unwrap().is_empty());
    assert!(boxes(r(0, 0, 0, 0), &[], 96).unwrap().is_empty());
}

const MARKS: Marks = Marks {
    locked: false,
    text_editing: false,
    composing: false,
    tool_selected: false,
    unexported: false,
};
const WINDOW: DesktopRect = DesktopRect {
    left: 100,
    top: 100,
    right: 900,
    bottom: 700,
};
const PANEL: DesktopRect = DesktopRect {
    left: 200,
    top: 200,
    right: 600,
    bottom: 500,
};
const FIELD: DesktopRect = DesktopRect {
    left: 250,
    top: 250,
    right: 400,
    bottom: 280,
};

fn region(kind: Kind) -> Region {
    let monitor = Monitor {
        rect: r(0, 0, 1920, 1080),
        dpi: 96,
    };
    let window = TopLevel {
        frame: WINDOW,
        kind,
    };
    let mut region = Region::with_windows(
        Layout::new(vec![monitor]).unwrap(),
        Purpose::Capture(Selection::Toolbar),
        &[window],
    )
    .unwrap();
    // The last two: the frame of the window once more, and another window's.
    let twin = r(102, 101, 899, 699);
    region.set_boxes(vec![FIELD, PANEL, r(50, 220, 700, 400), twin]);
    region
}

/// What a click here selects.
fn click(region: &mut Region, at: Point) -> Option<DesktopRect> {
    region.input(Down(at), MARKS);
    region.input(Up(at), MARKS);
    region.rect()
}

#[test]
fn a_click_takes_the_smallest_box() {
    for (at, wanted) in [
        (Point { x: 300, y: 260 }, FIELD),
        (Point { x: 300, y: 450 }, PANEL),
        (Point { x: 800, y: 600 }, WINDOW),
        (Point { x: 1500, y: 900 }, r(0, 0, 1920, 1080)),
    ] {
        let mut region = region(Kind::Window { maximized: false });
        assert_eq!(click(&mut region, at), Some(wanted));
    }
}

#[test]
fn levels_go_out_to_the_monitor_and_back_in() {
    let at = Point { x: 300, y: 260 };
    let screen = r(0, 0, 1920, 1080);
    let after = |steps: &[bool]| {
        let mut region = region(Kind::Window { maximized: false });
        for &out in steps {
            region.change_level(at, out);
        }
        click(&mut region, at)
    };
    assert_eq!(after(&[true]), Some(PANEL));
    assert_eq!(after(&[true; 2]), Some(WINDOW));
    assert_eq!(after(&[true; 3]), Some(screen));
    assert_eq!(after(&[true; 9]), Some(screen));
    assert_eq!(after(&[true, true, false]), Some(PANEL));
    assert_eq!(after(&[false; 3]), Some(FIELD));
}

#[test]
fn a_chosen_level_ends_where_its_box_does() {
    let at = Point { x: 300, y: 260 };
    let mut region = region(Kind::Window { maximized: false });
    region.change_level(at, true);
    // Still inside the panel, beside the field, and back.
    region.hover(Point { x: 550, y: 450 });
    region.hover(at);
    assert_eq!(click(&mut region, at), Some(PANEL));

    region.reset();
    region.change_level(at, true);
    region.hover(Point { x: 800, y: 600 });
    region.hover(at);
    assert_eq!(click(&mut region, at), Some(FIELD));
}

#[test]
fn the_wallpaper_has_no_boxes() {
    let mut region = region(Kind::Backdrop);
    let whole = Some(r(0, 0, 1920, 1080));
    assert_eq!(click(&mut region, Point { x: 300, y: 260 }), whole);
}

/// Two windows, the first one in front of the right half of the other.
const FRONT: DesktopRect = DesktopRect {
    left: 500,
    top: 50,
    right: 1000,
    bottom: 800,
};

fn told(dpi: u32, told: &[DesktopRect]) -> Region {
    let rect = r(0, 0, 1920, 1080);
    let layout = Layout::new(vec![Monitor { rect, dpi }]).unwrap();
    let kind = Kind::Window { maximized: false };
    let windows = [FRONT, WINDOW].map(|frame| TopLevel { frame, kind });
    let mut region =
        Region::with_windows(layout, Purpose::Capture(Selection::Toolbar), &windows).unwrap();
    region.set_controls(1, told);
    region
}

/// Every level here, from the smallest on.
fn levels(region: &mut Region, at: Point) -> Vec<DesktopRect> {
    region.reset();
    let mut all = vec![region.candidate(at).unwrap()];
    loop {
        region.change_level(at, true);
        let next = region.candidate(at).unwrap();
        if all.contains(&next) {
            return all;
        }
        all.push(next);
    }
}

#[test]
fn controls_are_levels_of_their_own_window_only() {
    let screen = r(0, 0, 1920, 1080);
    let (button, list) = (r(150, 150, 270, 190), r(120, 120, 800, 600));
    let mut region = told(96, &[list, button]);
    let at = Point { x: 200, y: 170 };
    assert_eq!(levels(&mut region, at), [button, list, WINDOW, screen]);
    // The list goes on behind the other window, whose levels it is not.
    let covered = Point { x: 700, y: 300 };
    assert_eq!(levels(&mut region, covered), [FRONT, screen]);
    // A later answer takes the place of the first. Other windows are unknown.
    region.set_controls(1, &[list]);
    region.set_controls(7, &[button]);
    assert_eq!(levels(&mut region, at), [list, WINDOW, screen]);
}

#[test]
fn controls_are_cut_to_the_window_and_small_ones_left_out() {
    let screen = r(0, 0, 1920, 1080);
    let at = Point { x: 110, y: 110 };
    let odd = [
        r(i32::MIN, i32::MIN, i32::MAX, i32::MAX),
        r(0, 0, 0, 0),
        r(300, 300, 200, 200),
        r(1200, 900, 1500, 1000),
    ];
    assert_eq!(levels(&mut told(96, &odd), at), [WINDOW, screen]);
    let cut = told(96, &[r(-50, -50, 200, 200)]).candidate(at);
    assert_eq!(cut, Some(r(100, 100, 200, 200)));
    for (dpi, width, height, found) in [
        (96, 28, 18, true),
        (96, 27, 18, false),
        (96, 28, 17, false),
        (192, 56, 36, true),
        (192, 55, 36, false),
    ] {
        let small = r(105, 105, 105 + width, 105 + height);
        let first = told(dpi, &[small]).candidate(at);
        assert_eq!(
            first,
            Some(if found { small } else { WINDOW }),
            "{dpi} {width}x{height}"
        );
    }
}

#[test]
fn areas_that_are_almost_the_same_are_one_level() {
    let screen = r(0, 0, 1920, 1080);
    let at = Point { x: 200, y: 170 };
    let (inner, outer) = (r(152, 152, 272, 192), r(150, 150, 274, 194));
    assert_eq!(
        levels(&mut told(96, &[outer, inner]), at),
        [inner, WINDOW, screen]
    );
    let far = r(148, 152, 272, 192);
    assert_eq!(
        levels(&mut told(96, &[far, inner]), at),
        [inner, far, WINDOW, screen]
    );
    // 4 pixels are less than 3 logical ones on the larger scale.
    assert_eq!(
        levels(&mut told(192, &[far, inner]), at),
        [inner, WINDOW, screen]
    );

    // The box is the exact one, whichever is found first.
    let panel = r(151, 153, 273, 191);
    let mut region = told(96, &[inner]);
    region.set_boxes(vec![panel]);
    assert_eq!(levels(&mut region, at), [panel, WINDOW, screen]);
    region.set_controls(1, &[outer, inner]);
    assert_eq!(levels(&mut region, at), [panel, WINDOW, screen]);
}

#[test]
fn what_is_found_later_changes_no_choice() {
    let screen = r(0, 0, 1920, 1080);
    let at = Point { x: 200, y: 170 };
    let (button, list) = (r(150, 150, 270, 190), r(120, 120, 480, 600));
    // Nothing chosen: the smallest, as soon as it is there.
    let mut region = told(96, &[]);
    assert_eq!(region.candidate(at), Some(WINDOW));
    region.set_controls(1, &[button]);
    assert_eq!(region.candidate(at), Some(button));
    // Chosen with the wheel.
    region.reset();
    region.set_controls(1, &[]);
    region.change_level(at, true);
    region.set_controls(1, &[button, list]);
    assert_eq!(region.candidate(at), Some(screen));
    for wanted in [WINDOW, list, button, button] {
        region.change_level(at, false);
        assert_eq!(region.candidate(at), Some(wanted));
    }
    // Chosen, and then a box is found in its place.
    region.change_level(at, true);
    let twin = r(121, 121, 481, 601);
    region.set_boxes(vec![twin]);
    assert_eq!(region.candidate(at), Some(list));
    region.change_level(at, false);
    assert_eq!(region.candidate(at), Some(button));
    region.change_level(at, true);
    assert_eq!(region.candidate(at), Some(twin));
    // Pressed already.
    region.reset();
    region.set_controls(1, &[]);
    region.set_boxes(Vec::new());
    region.input(Down(at), MARKS);
    region.set_controls(1, &[button]);
    region.input(Up(at), MARKS);
    assert_eq!(region.rect(), Some(WINDOW));
    region.set_controls(1, &[list]);
    assert_eq!(region.rect(), Some(WINDOW));
}

#[test]
fn only_windows_with_a_part_on_screen_are_exposed() {
    let monitor = |rect| Monitor { rect, dpi: 96 };
    // The second one is lower, so there is a gap above it.
    let layout = Layout::new(vec![
        monitor(r(0, 0, 1000, 800)),
        monitor(r(1000, 200, 2000, 800)),
    ])
    .unwrap();
    let window = |frame| TopLevel {
        frame,
        kind: Kind::Window { maximized: false },
    };
    let seen = |frames: &[DesktopRect]| {
        exposed(
            &layout,
            &frames.iter().map(|f| window(*f)).collect::<Vec<_>>(),
        )
    };
    let (left, right) = (r(0, 0, 500, 800), r(500, 0, 1000, 800));
    assert!(seen(&[]).is_empty());
    assert_eq!(seen(&[left, r(100, 100, 400, 400)]), [true, false]);
    assert_eq!(
        seen(&[left, right, r(100, 100, 900, 700)]),
        [true, true, false]
    );
    assert_eq!(seen(&[left, right, r(100, 100, 1001, 700)]), [true; 3]);
    assert_eq!(
        seen(&[left, r(501, 0, 1000, 800), r(100, 100, 900, 700)]),
        [true; 3]
    );
    assert_eq!(seen(&[r(1100, 0, 1500, 150), r(-90, 0, 0, 90)]), [false; 2]);
}
