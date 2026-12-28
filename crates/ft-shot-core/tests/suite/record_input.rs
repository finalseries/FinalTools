//! specs/screenshot/11, 按鍵與滑鼠.
use ft_common::summon::Hotkey;
use ft_shot_core::{
    record::*,
    region::{DesktopRect, Point},
};

const SHIFT: u16 = 0xA0;
const CTRL: u16 = 0x11;
const ALT: u16 = 0x12;
const WIN: u16 = 0x5B;
const TAB: u16 = 0x09;
const ENTER: u16 = 0x0D;

/// A German keyboard: Q and 7 have a character with AltGr, and 0xBA is an ü.
fn keyboard() -> Keyboard<'static> {
    Keyboard {
        types: &|code, _| matches!(code, 0x51 | 0x37),
        letter: &|code| (code == 0xBA).then_some('ü'),
    }
}

struct Board {
    keys: Keys,
    now: u64,
}

impl Board {
    fn new(shown: Shown) -> Self {
        Self { keys: Keys::new(shown, Vec::new()), now: SECOND }
    }

    fn down(&mut self, code: u16) {
        self.now += SECOND / 100;
        self.keys.press(Key::new(code, false), self.now, &keyboard());
    }

    fn up(&mut self, code: u16) {
        self.now += SECOND / 100;
        self.keys.release(Key::new(code, false), self.now);
    }

    /// All of them down in this order, then up again.
    fn stroke(&mut self, codes: &[u16]) {
        codes.iter().for_each(|code| self.down(*code));
        codes.iter().rev().for_each(|code| self.up(*code));
    }

    fn text(&self) -> Option<String> {
        let seen = self.keys.seen(self.now)?;
        let times = if seen.times > 1 { format!(" ×{}", seen.times) } else { String::new() };
        Some(seen.names.join(" + ") + &times)
    }

    /// What is seen after a stroke with nothing before it.
    fn alone(shown: Shown, codes: &[u16]) -> Option<String> {
        let mut board = Self::new(shown);
        board.stroke(codes);
        board.text()
    }
}

/// The acceptance of SC-REQ-1129 and 1130.
#[test]
fn a_password_is_not_shown_and_the_shortcuts_after_it_are() {
    let mut board = Board::new(Shown::Shortcuts);
    let letter = |c: char| c.to_ascii_uppercase() as u16;
    board.stroke(&[SHIFT, letter('p')]);
    for c in "ass123".chars() {
        board.stroke(&[letter(c)]);
        assert_eq!(board.text(), None);
    }
    board.stroke(&[CTRL, letter('s')]);
    assert_eq!(board.text().unwrap(), "Ctrl + S");
    board.down(CTRL);
    for text in ["Ctrl + Z", "Ctrl + Z ×2", "Ctrl + Z ×3"] {
        board.stroke(&[letter('z')]);
        assert_eq!(board.text().unwrap(), text);
    }
    // Something was typed in between, and nobody sees what.
    board.up(CTRL);
    board.stroke(&[letter('a')]);
    assert_eq!(board.text().unwrap(), "Ctrl + Z ×3");
    board.stroke(&[CTRL, letter('z')]);
    assert_eq!(board.text().unwrap(), "Ctrl + Z");
}

#[test]
fn what_types_a_character_is_not_shown_unless_all_keys_are() {
    use Shown::{All, Shortcuts};
    let right_alt = |shown, code| {
        let mut board = Board::new(shown);
        board.keys.press(Key::new(0xA5, true), board.now, &keyboard());
        board.stroke(&[code]);
        board.text()
    };
    for (codes, shown) in [
        (&[ENTER][..], Some("Enter")),
        (&[TAB], Some("Tab")),
        (&[0x26], Some("↑")),
        (&[0x7B], Some("F12")),
        (&[0x87], Some("F24")),
        (&[WIN, 0x44], Some("Win + D")),
        (&[SHIFT, CTRL, 0x53], Some("Ctrl + Shift + S")),
        (&[CTRL, ALT, 0x2E], Some("Ctrl + Alt + Delete")),
        (&[ALT, TAB], Some("Alt + Tab")),
        (&[CTRL, 0xBA], Some("Ctrl + Ü")),
        (&[CTRL, 0x61], Some("Ctrl + Num 1")),
        (&[0x20], None),
        (&[0x14], None),
        (&[0x61], None),
        (&[0xBA], None),
        (&[SHIFT, 0x31], None),
        (&[SHIFT, TAB], None),
        (&[CTRL], None),
        (&[WIN], None),
        // Characters by AltGr, and by their number.
        (&[CTRL, ALT, 0x51], None),
        (&[ALT, 0x66], None),
        (&[ALT, 0x27], None),
    ] {
        assert_eq!(Board::alone(Shortcuts, codes).as_deref(), shown, "{codes:?}");
    }
    assert_eq!(right_alt(Shortcuts, 0x51), None);
    assert_eq!(right_alt(Shortcuts, 0x46).as_deref(), Some("Alt + F"));
    assert_eq!(right_alt(All, 0x51).as_deref(), Some("Alt + Q"));
    for (codes, shown) in [
        (&[0x41][..], "A"),
        (&[SHIFT, 0x31], "Shift + 1"),
        (&[SHIFT, TAB], "Shift + Tab"),
        (&[0x20], "Space"),
        (&[0xBA], "Ü"),
        (&[SHIFT], "Shift"),
        (&[CTRL, SHIFT], "Ctrl + Shift"),
        (&[CTRL, 0x53], "Ctrl + S"),
    ] {
        assert_eq!(Board::alone(All, codes).as_deref(), Some(shown));
    }
    assert_eq!(Board::alone(All, &[0xE7]), None);
}

/// SC-REQ-1129.
#[test]
fn a_hint_stays_for_a_second_and_a_half_after_its_key_is_up() {
    let mut board = Board::new(Shown::Shortcuts);
    board.down(CTRL);
    board.down(0x53);
    // It repeats while it is held, and is one press.
    for _ in 0..50 {
        board.down(0x53);
    }
    let strength = |board: &Board, after| board.keys.seen(board.now + after).map(|seen| (seen.times, seen.strength));
    assert_eq!(strength(&board, 60 * SECOND), Some((1, 1.)));
    board.up(0x53);
    assert_eq!(strength(&board, SECOND * 3 / 2), Some((1, 1.)));
    let (_, going) = strength(&board, SECOND * 3 / 2 + SECOND / 10).unwrap();
    assert!(going > 0.5 && going < 0.8);
    assert_eq!(strength(&board, SECOND * 2), None);
    // Too late to be counted with it.
    board.now += 2 * SECOND;
    board.down(0x53);
    assert_eq!(strength(&board, 0), Some((1, 1.)));
}

/// SC-REQ-1135.
#[test]
fn the_shortcut_that_ends_the_recording_is_not_shown() {
    let end = Hotkey { ctrl: true, alt: false, shift: true, win: false, virtual_key: 0x78 };
    for shown in Shown::ALL {
        let mut board = Board::new(shown);
        board.keys = Keys::new(shown, vec![end]);
        board.stroke(&[CTRL, SHIFT, 0x78]);
        assert_eq!(board.text(), None);
        board.stroke(&[CTRL, 0x78]);
        assert_eq!(board.text().unwrap(), "Ctrl + F9");
    }
}

/// SC-EDGE-1111. A window with more rights took the end of Ctrl + S, and the
/// next Ctrl went down there.
#[test]
fn keys_that_went_up_unseen_are_let_go_of() {
    let mut board = Board::new(Shown::Shortcuts);
    board.down(CTRL);
    board.down(0x53);
    board.keys.sync(board.now, |_| false);
    assert_eq!(board.keys.seen(board.now + 2 * SECOND), None);
    board.now += 2 * SECOND;
    board.stroke(&[0x41]);
    assert_eq!(board.text(), None);
    board.keys.sync(board.now, |code| code == 0xA2);
    board.stroke(&[0x41]);
    assert_eq!(board.text().unwrap(), "Ctrl + A");
}

/// It was down before the recording began. Were it still held after that, what
/// is typed would be shown as shortcuts.
#[test]
fn a_modifier_on_either_side_goes_up_again() {
    for (side, code, second) in [(0xA2, CTRL, false), (0xA3, CTRL, true), (0xA4, ALT, false), (0xA5, ALT, true), (0xA1, SHIFT, true), (WIN, WIN, true), (0x5C, 0x5C, true)] {
        for shown in Shown::ALL {
            let mut board = Board::new(shown);
            board.keys.sync(board.now, |asked| asked == side);
            board.keys.release(Key::new(code, second), board.now);
            assert_eq!(board.text(), None, "it was not pressed in the film");
            board.stroke(&[0x50]);
            let typed = (shown == Shown::All).then(|| "P".to_owned());
            assert_eq!(board.text(), typed, "{side:x}");
        }
    }
    // Gone unseen, and then its end comes all the same.
    let mut board = Board::new(Shown::All);
    board.down(CTRL);
    board.keys.sync(board.now, |_| false);
    board.up(CTRL);
    assert_eq!(board.text(), None);
}

const REGION: DesktopRect = DesktopRect { left: -300, top: 100, right: 500, bottom: 700 };

fn at(x: i32, y: i32) -> Point {
    Point { x, y }
}

/// The pixel at a place, if it is painted.
fn pixel(marks: &mut Marks, now: u64, place: Point) -> [u8; 4] {
    let Some(area) = marks.bounds(now).filter(|area| area.contains(place)) else { return [0; 4] };
    let pixels = marks.paint(area, now);
    let index = (place.y - area.top) * area.width() + place.x - area.left;
    pixels.as_chunks::<4>().0[index as usize]
}

/// SC-REQ-1132.
#[test]
fn a_ring_stays_until_its_button_is_up() {
    for press in Press::ALL {
        let mut marks = Marks::new(REGION, 96);
        marks.press(press, at(0, 300), false, SECOND);
        let late = 9 * SECOND;
        let [b, g, r, a] = pixel(&mut marks, late, at(24, 300));
        assert_eq!((a, [b, g, r]), (255, press.color()), "{press:?}");
        marks.release(press, late);
        assert_eq!(pixel(&mut marks, late, at(24, 300))[3], 255);
        let going = pixel(&mut marks, late + SECOND / 8, at(24, 300))[3];
        assert!(going > 60 && going < 200, "{going}");
        assert_eq!(marks.bounds(late + SECOND / 2), None);
    }
    // They differ without their colours: in the middle, and between it and the ring.
    let shape = |press| {
        let mut marks = Marks::new(REGION, 96);
        marks.press(press, at(0, 300), false, SECOND);
        [0, 13].map(|x| pixel(&mut marks, 2 * SECOND, at(x, 300))[3] > 200)
    };
    assert_eq!(Press::ALL.map(shape), [[false, false], [false, true], [true, false]]);
}

/// A click that is over before the next picture is seen all the same.
#[test]
fn a_short_click_has_a_whole_ring() {
    let mut marks = Marks::new(REGION, 144);
    marks.press(Press::Left, at(0, 300), false, SECOND);
    marks.release(Press::Left, SECOND + 1);
    let small = marks.bounds(SECOND).unwrap();
    assert!(small.contains(at(0, 300)));
    assert_eq!(pixel(&mut marks, SECOND + SECOND * 35 / 100, at(36, 300))[3], 255);
    assert_eq!(marks.bounds(2 * SECOND), None);
}

/// SC-REQ-1133.
#[test]
fn each_point_of_the_trail_is_there_for_half_a_second() {
    let mut marks = Marks::new(REGION, 96);
    for n in 0..100 {
        marks.moved(at(n * 4, 300), SECOND + n as u64 * SECOND / 100);
    }
    let end = 2 * SECOND;
    assert_eq!(pixel(&mut marks, end, at(180, 300)), [0; 4]);
    let strength = [220, 300, 380].map(|x| pixel(&mut marks, end, at(x, 300))[3]);
    assert!(strength[0] > 0 && strength[0] < strength[1] && strength[1] < strength[2], "{strength:?}");
    assert!(marks.bounds(end).unwrap().left > 180);
    assert_eq!(marks.bounds(end + SECOND / 2), None);
    // While a button is down it is wider and has the colour of its ring.
    let wide = |held: Option<Press>| {
        let mut marks = Marks::new(REGION, 96);
        if let Some(press) = held {
            marks.press(press, at(0, 200), false, 1);
        }
        for n in 0..10 {
            marks.moved(at(100 + n * 10, 300), SECOND);
        }
        let row = |y| pixel(&mut marks, SECOND, at(150, y));
        ((290..310).map(row).filter(|p| p[3] > 200).count(), pixel(&mut marks, SECOND, at(150, 300)))
    };
    let ((thin, plain), (thick, blue)) = (wide(None), wide(Some(Press::Left)));
    assert!(thick > thin + 2, "{thin} {thick}");
    assert!(blue[0] > 200 && blue[2] < 80 && plain[0].abs_diff(plain[2]) < 80, "{blue:?} {plain:?}");
}

/// SC-REQ-1134, 1135. Outside of the region nothing is drawn, for it would not
/// be in the film, and nothing for what is done on the recorder's own windows.
#[test]
fn marks_are_only_in_the_region_and_not_for_the_bar() {
    let mut marks = Marks::new(REGION, 96);
    marks.press(Press::Left, at(600, 300), false, SECOND);
    marks.turned(Way::Up, at(600, 300), false, SECOND);
    assert_eq!(marks.bounds(SECOND), None);
    marks.release(Press::Left, SECOND);
    marks.press(Press::Left, at(0, 690), true, SECOND);
    marks.moved(at(50, 600), SECOND);
    marks.moved(at(90, 500), SECOND);
    marks.turned(Way::Up, at(0, 300), true, SECOND);
    assert_eq!(marks.bounds(SECOND), None);
    marks.release(Press::Left, SECOND);
    marks.press(Press::Right, at(499, 100), false, SECOND);
    let area = marks.bounds(SECOND).unwrap();
    assert_eq!(area.intersection(REGION), Some(area));
    // It left the region and came back somewhere else: no line between them.
    let mut marks = Marks::new(REGION, 96);
    for place in [at(0, 200), at(0, 210), at(0, 99), at(200, 200), at(200, 210)] {
        marks.moved(place, SECOND);
    }
    assert_eq!(pixel(&mut marks, SECOND, at(100, 200)), [0; 4]);
    assert!(pixel(&mut marks, SECOND, at(200, 205))[3] > 200);
}

#[test]
fn the_wheel_shows_its_way() {
    let sign = |way, place| {
        let mut marks = Marks::new(REGION, 96);
        marks.turned(way, place, false, SECOND);
        let area = marks.bounds(SECOND + 1).unwrap();
        let pixels = marks.paint(area, SECOND + 1);
        assert_eq!(marks.bounds(SECOND * 3 / 2), None);
        (area, pixels)
    };
    let ways = [Way::Up, Way::Down, Way::Left, Way::Right].map(|way| sign(way, at(0, 300)).1);
    for (n, one) in ways.iter().enumerate() {
        assert!(ways[..n].iter().all(|other| other != one));
    }
    // On the other side of the pointer where the region ends.
    let (area, _) = sign(Way::Up, at(495, 300));
    assert!(area.right < 495);
}
