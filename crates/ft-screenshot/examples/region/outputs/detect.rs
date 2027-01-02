//! Window detection against the real desktop. All windows that this walk
//! shows, moves or looks at are its own. It never moves the real cursor.
use super::*;
use ft_screenshot::pin::BORDER_PX;
use std::cell::{Cell, RefCell};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};

type Area = [i32; 4];
const MANY: usize = 1000;

struct Stage {
    pattern: Fixture,
    _windows: Fixture,
    list: Vec<HWND>,
    /// Back to front.
    shown: RefCell<Vec<usize>>,
    /// The monitor that shows the overlay window under test.
    screen: Area,
    dpi: i32,
    /// From the request to the first complete frame of the last capture.
    opened: Cell<f64>,
}

impl Stage {
    fn new() -> Self {
        let pattern = fixture();
        let (windows, list) = launch(&["--windows", &MANY.to_string()]);
        let dpi = unsafe { GetDpiForWindow(pattern.1) } as i32;
        Self {
            screen: bounds(pattern.1),
            pattern,
            _windows: windows,
            list,
            shown: RefCell::default(),
            dpi,
            opened: Cell::default(),
        }
    }

    /// Offsets are in physical pixels from the corner of the monitor.
    fn area(&self, [left, top, right, bottom]: Area) -> Area {
        let [x, y, ..] = self.screen;
        [x + left, y + top, x + right, y + bottom]
    }

    /// In front of everything placed before.
    fn place(&self, i: usize, area: Area) -> Area {
        let [left, top, right, bottom] = area;
        unsafe {
            SetWindowPos(
                self.list[i],
                Some(HWND_TOPMOST),
                left,
                top,
                right - left,
                bottom - top,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
            .unwrap();
        }
        // Paints before it returns.
        assert_eq!(send(self.list[i], WM_APP, 0, 0), 1);
        let mut shown = self.shown.borrow_mut();
        shown.retain(|&other| other != i);
        shown.push(i);
        area
    }

    fn hide(&self, i: usize) {
        let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_HIDEWINDOW;
        unsafe { SetWindowPos(self.list[i], None, 0, 0, 0, 0, flags) }.unwrap();
        self.shown.borrow_mut().retain(|&other| other != i);
    }

    /// The end of a capture activates the pattern, and that also raises it.
    fn lower_pattern(&self) {
        if let Some(&i) = self.shown.borrow().first() {
            let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
            let behind = Some(self.list[i]);
            unsafe { SetWindowPos(self.pattern.1, behind, 0, 0, 0, 0, flags) }.unwrap();
        }
    }

    fn capture(&self, host: &mut Host, selection: Selection, detect: bool, hide: bool) -> HWND {
        let mut settings = Settings::defaults(&Context {
            pictures: r"C:\Pictures",
            videos: r"C:\Videos",
            installed: &|_| false,
        });
        settings.selection = selection;
        settings.detect_windows = detect;
        // Only windows made here are looked at.
        settings.detect_controls = false;
        settings.hide_pins = hide;
        self.lower_pattern();
        unsafe {
            DwmFlush().unwrap();
            DwmFlush().unwrap();
            assert_eq!(GetForegroundWindow(), self.pattern.1);
        }
        let start = Instant::now();
        let h = open(host, settings);
        self.opened.set(ms(start));
        assert_eq!(bounds(h), self.screen);
        h
    }

    fn cancel(&self, host: &Host, h: HWND) {
        post(h, WM_KEYDOWN, VK_ESCAPE.0 as usize, 0);
        state(host, 0, 0, 0);
        let end = Instant::now();
        while unsafe { GetForegroundWindow() } != self.pattern.1 {
            assert!(ms(end) < 500.);
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// Posted like real input, because the overlay marks a candidate only
    /// after a message that its own loop has taken from the queue.
    fn button(&self, h: HWND, m: u32, [x, y]: [i32; 2]) {
        let held = usize::from(matches!(m, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK));
        self.at(h, m, held, [x, y]);
    }

    fn at(&self, h: HWND, m: u32, w: usize, [x, y]: [i32; 2]) {
        let (x, y) = (x - self.screen[0], y - self.screen[1]);
        post(h, m, w, ((y as u16 as isize) << 16) | x as u16 as isize);
    }

    fn click(&self, h: HWND, at: [i32; 2]) {
        self.button(h, WM_LBUTTONDOWN, at);
        self.button(h, WM_LBUTTONUP, at);
    }

    fn drag(&self, h: HWND, from: [i32; 2], to: [i32; 2]) -> Option<Area> {
        self.button(h, WM_LBUTTONDOWN, from);
        self.at(h, WM_MOUSEMOVE, 1, to);
        self.button(h, WM_LBUTTONUP, to);
        until("a toolbar", || read(h, 13) != read(h, 15));
        selection(h)
    }

    /// Milliseconds until the mark is right. The system can add a message for
    /// the real cursor right after this one, and the mark then follows that.
    /// Only such an attempt is made again. Failures never print a rectangle,
    /// because it could be one of the user's windows.
    fn hover(&self, h: HWND, at: [i32; 2], expected: Option<Area>) -> f64 {
        for _ in 0..10 {
            // Only a position that arrives now shows that the mark is new.
            if cursor(h) == at {
                self.at(h, WM_MOUSEMOVE, 0, [at[0] + 1, at[1]]);
                until("another position", || cursor(h) != at);
            }
            let start = Instant::now();
            self.at(h, WM_MOUSEMOVE, 0, at);
            while ms(start) < 200. {
                if cursor(h) == at && marked(h) == expected {
                    return ms(start);
                }
                thread::sleep(Duration::from_millis(1));
            }
            let seen = cursor(h);
            assert_ne!(seen, at, "a wrong mark for this position");
            let mut real = POINT::default();
            unsafe { GetCursorPos(&mut real) }.unwrap();
            assert_eq!(seen, [real.x, real.y], "a mouse message was late or lost");
        }
        panic!("the real cursor always came in between");
    }
}

fn post(h: HWND, m: u32, w: usize, l: isize) {
    unsafe { PostMessageW(Some(h), m, WPARAM(w), LPARAM(l)) }.unwrap();
}

fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(ms(start) < 2000., "no {what}");
        thread::sleep(Duration::from_millis(1));
    }
}

fn bounds(h: HWND) -> Area {
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r) }.unwrap();
    [r.left, r.top, r.right, r.bottom]
}

fn marked(h: HWND) -> Option<Area> {
    (read(h, 33) == 1).then(|| rect(h, 34))
}

/// Where the last mouse message was that the helper has handled.
fn cursor(h: HWND) -> [i32; 2] {
    [38, 39].map(|i| read(h, i) as i32)
}

fn selection(h: HWND) -> Option<Area> {
    (read(h, 0) == 1).then(|| rect(h, 1))
}

/// The shared check prints both rectangles when they differ, and a wrong one
/// could be a window of the user. So this compares them first.
fn picked(stage: &Stage, host: &Host, action: isize, expected: Area) {
    let window = || {
        find_window(host, w!("FinalTools.Screenshot.Result"))
            .filter(|&h| unsafe { IsWindowVisible(h) }.as_bool())
    };
    until("a result", || window().is_some());
    let h = window().unwrap();
    let mut r = RECT::default();
    unsafe { GetClientRect(h, &mut r) }.unwrap();
    let [x, y] = origin(h);
    assert!(
        [x, y, x + r.right, y + r.bottom] == expected,
        "the result has another place or size"
    );
    result(host, &stage.pattern, action, expected, 0);
}

fn candidates(stage: &Stage, host: &mut Host) {
    use Selection::Toolbar;
    let a = stage.place(0, stage.area([150, 120, 450, 320]));
    let b = stage.place(1, stage.area([350, 200, 600, 420]));
    let in_a = [a[0] + 20, a[1] + 20];
    let in_both = [b[0] + 10, b[1] + 10];
    let desktop = [a[0] - 40, a[1] - 40];
    let screen = Some(stage.screen);

    let h = stage.capture(host, Toolbar, true, false);
    assert_eq!(read(h, 9), 0, "test windows must look like the pattern");
    assert!(marked(h).is_some(), "the first frame already has a mark");
    stage.hover(h, in_a, Some(a));
    stage.hover(h, in_both, Some(b));
    stage.hover(h, desktop, screen);
    let times = (0..20).map(|i| match i % 2 {
        0 => stage.hover(h, in_a, Some(a)),
        _ => stage.hover(h, desktop, screen),
    });
    stats("mark", times.collect(), 50.);
    // Moved, hidden and shown windows change nothing until the next capture.
    let moved = stage.place(0, stage.area([700, 300, 1000, 500]));
    stage.hide(1);
    stage.hover(h, in_a, Some(a));
    stage.hover(h, in_both, Some(b));
    stage.hover(h, [moved[0] + 20, moved[1] + 20], screen);
    stage.cancel(host, h);
    // Neither did the capture change them.
    assert_eq!(bounds(stage.list[0]), moved);
    let h = stage.capture(host, Toolbar, true, false);
    stage.hover(h, in_a, screen);
    stage.hover(h, [moved[0] + 20, moved[1] + 20], Some(moved));
    stage.cancel(host, h);

    // Nothing that clicks pass through, and nothing below three pixels.
    let a = stage.place(0, a);
    stage.place(3, stage.screen);
    stage.place(4, stage.screen);
    let [x, y] = in_a;
    stage.place(5, [x, y, x + 2, y + 2]);
    let small = stage.place(6, [x + 5, y, x + 8, y + 3]);
    let h = stage.capture(host, Toolbar, true, false);
    stage.hover(h, in_a, Some(a));
    stage.hover(h, [x + 6, y + 1], Some(small));
    stage.cancel(host, h);
    for i in 3..=6 {
        stage.hide(i);
    }

    // The frame of a window with a shadow and invisible borders.
    stage.hide(0);
    let outer = stage.place(2, stage.area([200, 150, 700, 450]));
    let mut r = RECT::default();
    unsafe {
        DwmGetWindowAttribute(
            stage.list[2],
            DWMWA_EXTENDED_FRAME_BOUNDS,
            std::ptr::addr_of_mut!(r).cast(),
            size_of::<RECT>() as u32,
        )
        .unwrap();
    }
    let frame = [r.left, r.top, r.right, r.bottom];
    assert_ne!(frame, outer);
    let h = stage.capture(host, Toolbar, true, false);
    stage.hover(h, [frame[0], frame[3] - 1], Some(frame));
    stage.hover(h, [frame[0] - 1, frame[3] - 1], screen);
    stage.cancel(host, h);
    stage.hide(2);
    println!("candidates passed");
}

fn clicks(stage: &Stage, host: &mut Host) {
    use Selection::*;
    let a = stage.place(0, stage.area([150, 120, 450, 320]));
    let at = [a[0] + 100, a[1] + 100];
    let double = |h: HWND, at| {
        stage.click(h, at);
        stage.button(h, WM_LBUTTONDBLCLK, at);
    };
    let h = stage.capture(host, Toolbar, true, false);
    stage.hover(h, at, Some(a));
    double(h, at);
    picked(stage, host, 1, a);
    for (action, id) in [(Copy, 1), (Save, 2), (Pin, 3)] {
        let h = stage.capture(host, action, true, false);
        stage.hover(h, at, Some(a));
        stage.click(h, at);
        picked(stage, host, id, a);
    }

    // On the desktop the toolbar comes up inside the selection.
    let desktop = [a[0] - 40, a[1] - 40];
    let h = stage.capture(host, Toolbar, true, false);
    stage.click(h, desktop);
    until("a selection", || selection(h) == Some(stage.screen));
    until("a toolbar", || read(h, 13) != read(h, 15));
    let bar = rect(h, 13);
    stage.cancel(host, h);
    let h = stage.capture(host, Toolbar, true, false);
    double(h, [bar[2] - 5, bar[1].midpoint(bar[3])]);
    picked(stage, host, 1, stage.screen);

    // Exactly three logical pixels are still a click, one more is a drag.
    let limit = 3 * stage.dpi / 96;
    let h = stage.capture(host, Toolbar, true, false);
    let moved = stage.drag(h, at, [at[0] + limit, at[1] - limit]);
    assert!(moved == Some(a));
    stage.click(h, desktop);
    until("another pick", || selection(h) == Some(stage.screen));
    stage.cancel(host, h);
    let h = stage.capture(host, Toolbar, true, false);
    let drawn = stage.drag(h, at, [at[0] + limit + 1, at[1] - limit - 1]);
    let [left, top, right, bottom] = drawn.unwrap();
    let most = limit + 1 + reach(stage);
    assert!(right - left <= most && bottom - top <= most);
    assert!(marked(h).is_none());
    stage.cancel(host, h);

    let h = stage.capture(host, Toolbar, false, false);
    assert!(marked(h).is_none());
    stage.click(h, at);
    stage.at(h, WM_MOUSEMOVE, 0, at);
    thread::sleep(Duration::from_millis(100));
    assert!(marked(h).is_none() && selection(h).is_none());
    stage.cancel(host, h);
    stage.hide(0);
    println!("clicks passed");
}

fn reach(stage: &Stage) -> i32 {
    5 * stage.dpi / 96
}

/// Every other window on this desktop is a target as well, even a hidden one
/// behind the pattern, and this walk does not look at those. One of them can
/// be closer, so a miss moves on to another place.
fn snapping(stage: &Stage, host: &mut Host) {
    let from = stage.area([60, 60, 0, 0]);
    for i in 0..6 {
        let left = 300 + 61 * i;
        let a = stage.place(0, stage.area([left, 200, left + 200, 400]));
        let mut right = |distance| {
            let h = stage.capture(host, Selection::Toolbar, true, false);
            let to = [a[0] + distance, stage.screen[1] + 110];
            let drawn = stage.drag(h, [from[0], from[1]], to).unwrap();
            stage.cancel(host, h);
            drawn[2]
        };
        let reach = reach(stage);
        if right(reach) == a[0] && right(reach + 1) == a[0] + reach + 1 {
            stage.hide(0);
            println!("snapping passed at place {}", i + 1);
            return;
        }
    }
    panic!("no place where the test window alone decides");
}

fn many(stage: &Stage, host: &mut Host) {
    let mut open = |label: &str| {
        let mut times = Vec::new();
        for _ in 0..20 {
            let h = stage.capture(host, Selection::Toolbar, true, false);
            times.push(stage.opened.get());
            stage.cancel(host, h);
        }
        stats(label, times, 500.);
    };
    open("open, no test windows");
    let mut last = [0; 4];
    for i in 0..MANY as i32 {
        let (x, y) = (100 + 14 * (i % 40), 100 + 14 * (i / 40));
        last = stage.place(5 + i as usize, stage.area([x, y, x + 12, y + 12]));
    }
    open("open, 1000 test windows");
    let h = stage.capture(host, Selection::Toolbar, true, false);
    assert_eq!(read(h, 9), 0);
    let inside = [last[0] + 1, last[1] + 1];
    let outside = [stage.screen[0] + 50, stage.screen[1] + 50];
    let times = (0..20).map(|i| match i % 2 {
        0 => stage.hover(h, inside, Some(last)),
        _ => stage.hover(h, outside, Some(stage.screen)),
    });
    stats("mark, 1000 test windows", times.collect(), 50.);
    stage.cancel(host, h);
}

/// The release helper answers no questions, but a new pin shows exactly what
/// was selected. Never copies: that would replace the user's clipboard.
fn release(stage: &Stage, host: &mut Host) {
    let picture = |h: HWND| {
        let [left, top, right, bottom] = bounds(h);
        [
            left + BORDER_PX,
            top + BORDER_PX,
            right - BORDER_PX,
            bottom - BORDER_PX,
        ]
    };
    let mut pick = |at: [i32; 2], detect, hide, before: u32| {
        let h = stage.capture(host, Selection::Pin, detect, hide);
        stage.click(h, at);
        if !detect {
            thread::sleep(Duration::from_millis(100));
            post(h, WM_KEYDOWN, VK_ESCAPE.0 as usize, 0);
        }
        state(host, before + u32::from(detect), 0, 0);
        let pin = (before > 0 || detect).then(|| {
            // The newest is in front of the older ones.
            own_window(host, w!("FinalTools.Screenshot.PinWindow"))
        });
        until("the old foreground", || {
            stage.pattern.1 == unsafe { GetForegroundWindow() }
        });
        pin
    };
    let a = stage.place(0, stage.area([150, 120, 450, 320]));
    let at = [a[0] + 100, a[1] + 100];
    assert_eq!(pick(at, false, false, 0), None);
    let first = pick(at, true, false, 0).unwrap();
    assert!(picture(first) == a);
    stage.hide(0);
    // The pin is now the only window there. Its border is not part of it.
    let raise = || unsafe {
        let flags = SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE;
        SetWindowPos(first, Some(HWND_TOPMOST), 0, 0, 0, 0, flags).unwrap();
    };
    raise();
    let second = pick(at, true, false, 1).unwrap();
    assert_ne!(second, first);
    assert!(picture(second) == a);
    raise();
    let third = pick(at, true, true, 2).unwrap();
    assert!(third != first && third != second);
    assert!(
        picture(third) == stage.screen,
        "hidden pins are no candidates"
    );
    println!("release picks passed");
}

pub(crate) fn verify(is_release: bool) {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }.unwrap();
    let before = unsafe { GetClipboardSequenceNumber() };
    let stage = Stage::new();
    let mut host = Host::ready();
    if is_release {
        release(&stage, &mut host);
    } else {
        candidates(&stage, &mut host);
        clicks(&stage, &mut host);
        snapping(&stage, &mut host);
        many(&stage, &mut host);
    }
    assert_eq!(unsafe { GetClipboardSequenceNumber() }, before);
    println!("windows release={is_release}, clipboard sequence unchanged");
}
