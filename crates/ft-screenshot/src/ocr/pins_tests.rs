use super::{
    engine::{Engine, Failure, Installed, Picture, Stop},
    fake::{page, Fake},
    pins::Entries,
};
use crate::pin_window::{MenuProvider, PinBoard, NATIVE_TEST};
use ft_screenshot::{output::copy::Attempt, pin::PinImage};
use ft_shot_core::{
    notice::Notice,
    ocr::{Page, Recognition, TIMEOUT},
    pin::PinId,
    region::DesktopRect,
    wire::{Action, State},
};
use std::{
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, RECT, WPARAM},
    UI::WindowsAndMessaging::*,
};

struct Seen {
    language: String,
    size: (u32, u32),
    bgra: Vec<u8>,
}

/// Records what it was given and answers once for every `Desk::finish`.
struct Probe {
    limits: Fake,
    seen: Mutex<Vec<Seen>>,
    go: Mutex<Receiver<&'static str>>,
}

impl Engine for Probe {
    fn installed(&self) -> Option<Installed> {
        self.limits.installed()
    }

    fn recognize(&self, language: &str, p: Picture, _: &Arc<Stop>) -> Result<Page, Failure> {
        self.seen.lock().unwrap().push(Seen {
            language: language.to_owned(),
            size: p.size(),
            bgra: p.bgra().to_vec(),
        });
        let text = self.go.lock().unwrap().recv();
        text.map(page).map_err(|_| Failure::Failed)
    }
}

/// Real pins and hints, a stand-in engine, and results that are never shown.
struct Desk {
    engine: Arc<Probe>,
    go: Sender<&'static str>,
    board: PinBoard,
    pins: Entries,
    menu: Box<dyn MenuProvider>,
    notices: Vec<Notice>,
    late: u64,
    _guard: MutexGuard<'static, ()>,
}

impl Desk {
    fn new(limits: Fake) -> Self {
        let guard = NATIVE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let (go, wait) = mpsc::channel();
        let engine = Arc::new(Probe {
            limits,
            seen: Mutex::default(),
            go: Mutex::new(wait),
        });
        let commit = Box::new(|_: &[u16]| Attempt::Failed);
        let pins = Entries::new(engine.clone(), commit, HWND::default()).patient();
        let mut board = PinBoard::default();
        board.set_menu_provider(pins.provider());
        Self {
            engine,
            go,
            menu: pins.provider(),
            board,
            pins,
            notices: Vec::new(),
            late: 0,
            _guard: guard,
        }
    }

    fn pin(&mut self, width: u32, height: u32) -> PinId {
        let image = PinImage::from_vec(width, height, pixels(width, height)).unwrap();
        self.board.create_centered(image, None, true).unwrap()
    }

    fn poll_with(&mut self, language: Option<&str>) {
        let notices = &mut self.notices;
        self.board.drain_inputs();
        let now = crate::now() + self.late;
        self.pins.set_prefs(Recognition {
            language: language.map(str::to_owned),
            ..Recognition::default()
        });
        self.pins.poll(&self.board, now, &mut |n| notices.push(n));
    }

    fn poll(&mut self) {
        self.poll_with(None);
    }

    fn select(&mut self, id: PinId) {
        self.menu.selected(id, 1);
        self.poll();
    }

    /// The engine has taken this many pictures so far.
    fn started(&self, count: usize) {
        wait(|| self.engine.seen.lock().unwrap().len() == count);
    }

    fn finish(&self, text: &'static str) {
        self.go.send(text).unwrap();
    }

    fn state(&self) -> (bool, u32) {
        let state = self.pins.merge_state(State::default());
        (state.recognizing, state.results)
    }

    fn until(&mut self, state: (bool, u32)) {
        wait(|| {
            self.poll();
            self.state() == state
        });
    }

    /// As the menu of the pin has it.
    fn enabled(&self, id: PinId) -> bool {
        let [item] = self.board.menu_options(id).extensions else {
            panic!("one item")
        };
        assert_eq!(item.label, "识别文字");
        item.enabled
    }

    fn window(&self, id: PinId) -> HWND {
        self.board.place(id).unwrap().window
    }

    fn hint(&self, id: PinId) -> HWND {
        self.pins.hint(id).unwrap()
    }
}

fn pixels(width: u32, height: u32) -> Vec<u8> {
    (0..width * height)
        .flat_map(|i| [i as u8, (i / 251) as u8, 31, 255])
        .collect()
}

fn wait(mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn send(h: HWND, m: u32, w: usize, l: isize) {
    unsafe { SendMessageW(h, m, Some(WPARAM(w)), Some(LPARAM(l))) };
}

fn rect(h: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r) }.unwrap();
    r
}

fn visible(h: HWND) -> bool {
    unsafe { IsWindowVisible(h) }.as_bool()
}

fn exists(h: HWND) -> bool {
    unsafe { IsWindow(Some(h)) }.as_bool()
}

fn wheel(pin: HWND, notches: i32, ctrl: bool) {
    let r = rect(pin);
    let at = (r.left & 0xffff) | (r.top << 16);
    let keys = if ctrl { 0x0008 } else { 0 };
    let w = ((notches * 120) << 16) as u32 as usize | keys;
    send(pin, WM_MOUSEWHEEL, w, at as isize);
}

/// The button is at the right end. Half the height from there is inside it at
/// any scale.
fn click(hint: HWND, release_on_button: bool) {
    let r = rect(hint);
    let middle = (r.bottom - r.top) / 2;
    let at = |x: i32| (x | middle << 16) as isize;
    let button = at(r.right - r.left - middle);
    send(hint, WM_LBUTTONDOWN, 1, button);
    send(
        hint,
        WM_LBUTTONUP,
        0,
        if release_on_button { button } else { at(4) },
    );
}

#[test]
fn the_original_is_recognised_whatever_the_pin_looks_like() {
    let mut d = Desk::new(Fake::default());
    let id = d.pin(400, 300);
    let pin = d.window(id);
    let full = d.board.place(id).unwrap().content;
    for _ in 0..40 {
        if d.board.place(id).unwrap().content.width() * 2 <= full.width() {
            break;
        }
        wheel(pin, -1, false);
        d.board.drain_inputs();
    }
    for _ in 0..7 {
        wheel(pin, -1, true);
    }
    d.board.drain_inputs();
    let before = d.board.view(id);
    assert!(before.content_rect().width() * 2 <= full.width());
    assert_eq!(before.opacity_percent, 30);

    assert!(d.enabled(id));
    d.select(id);
    d.started(1);
    assert!(!d.enabled(id));
    assert_eq!(d.state(), (true, 0));
    assert_eq!(d.board.view(id), before);
    d.finish("字");
    d.until((false, 1));
    assert!(d.enabled(id));
    assert!(d.pins.hint(id).is_none());
    assert_eq!(d.board.view(id), before);
    assert_eq!(d.notices, []);

    let seen = d.engine.seen.lock().unwrap();
    assert_eq!(seen[0].size, (400, 300));
    assert!(seen[0].bgra == pixels(400, 300));
}

#[test]
fn the_hint_belongs_to_the_pin_and_cancels_without_a_word() {
    let mut d = Desk::new(Fake::default());
    let id = d.pin(300, 200);
    let pin = d.window(id);
    d.select(id);
    let hint = d.hint(id);
    unsafe {
        assert_eq!(GetWindow(hint, GW_OWNER).unwrap(), pin);
        let style = GetWindowLongW(hint, GWL_EXSTYLE) as u32;
        for bit in [WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST] {
            assert_ne!(style & bit.0, 0);
        }
        let answer = SendMessageW(hint, WM_MOUSEACTIVATE, None, None);
        assert_eq!(answer.0 as u32, MA_NOACTIVATE);
    }
    assert!(visible(hint));

    // Released elsewhere, the button does nothing.
    click(hint, false);
    d.poll();
    assert_eq!(d.state(), (true, 0));
    let before = d.board.view(id);
    click(hint, true);
    d.poll();
    assert_eq!(d.state(), (false, 0));
    assert!(!exists(hint) && visible(pin));
    assert!(d.enabled(id));
    assert_eq!(d.board.view(id), before);

    // The late text opens nothing, and the pin can be recognised again.
    d.started(1);
    d.select(id);
    d.started(2);
    d.finish("旧");
    d.finish("新");
    d.until((false, 1));
    std::thread::sleep(Duration::from_millis(50));
    d.poll();
    assert_eq!(d.state(), (false, 1));
    assert_eq!(d.notices, []);
}

#[test]
fn closing_the_pin_cancels_and_a_result_outlives_it() {
    let mut d = Desk::new(Fake::default());
    let (first, second) = (d.pin(300, 200), d.pin(200, 300));
    d.select(second);
    d.started(1);
    d.finish("留下");
    d.until((false, 1));
    d.select(first);
    d.started(2);
    let hint = d.hint(first);
    for id in [first, second] {
        send(d.window(id), WM_CLOSE, 0, 0);
    }
    d.poll();
    assert!(!exists(hint));
    assert_eq!(d.state(), (false, 1));
    d.finish("不要");
    std::thread::sleep(Duration::from_millis(50));
    // Selected just before the pin went.
    d.select(first);
    assert_eq!(d.state(), (false, 1));
    assert_eq!(d.notices, []);
    d.started(2);
}

#[test]
fn a_pin_runs_once_and_two_pins_side_by_side() {
    let mut d = Desk::new(Fake::default());
    let (first, second) = (d.pin(300, 200), d.pin(200, 300));
    d.menu.selected(first, 1);
    d.menu.selected(first, 1);
    d.poll();
    let hint = d.hint(first);
    d.select(first);
    assert_eq!(d.hint(first), hint);
    assert!(d.enabled(second));
    d.select(second);
    d.started(2);
    assert_ne!(d.hint(second), hint);
    d.finish("一");
    d.until((true, 1));
    assert_ne!(d.pins.hint(first).is_some(), d.pins.hint(second).is_some());
    d.finish("二");
    d.until((false, 2));
    d.started(2);
    assert_eq!(d.notices, []);
}

#[test]
fn the_hint_follows_and_hides_with_the_pin() {
    let mut d = Desk::new(Fake::default());
    let id = d.pin(300, 200);
    d.select(id);
    let (hint, pin) = (d.hint(id), d.window(id));
    let beside = |d: &Desk| {
        let (r, content): (_, DesktopRect) = (rect(hint), d.board.place(id).unwrap().content);
        assert!(r.top >= content.bottom);
        (r.left.midpoint(r.right) - content.left.midpoint(content.right)).abs() <= 1
    };
    assert!(beside(&d));
    let before = rect(hint);
    wheel(pin, -2, false);
    d.poll();
    assert!(beside(&d));
    assert_ne!(rect(hint), before);

    // Hidden by the shortcut, and even without a poll by a capture.
    d.board.handle_run(Action::TogglePins, 0, false);
    d.poll();
    assert!(!visible(hint));
    d.board.handle_run(Action::TogglePins, 0, false);
    d.poll();
    assert!(visible(hint) && beside(&d));
    let ids = d.board.hide_visible_for_capture();
    d.pins.follow(&d.board);
    assert!(!visible(hint));
    // A result does not wait for the pin to come back.
    d.started(1);
    d.finish("字");
    d.until((false, 1));
    d.board.restore_after_capture(&ids);
    d.poll();
    assert!(visible(pin) && !exists(hint));
}

#[test]
fn whatever_ends_without_text_leaves_the_pin_and_one_notice() {
    let mut d = Desk::new(Fake {
        max: 300,
        ..Fake::default()
    });
    let id = d.pin(301, 2);
    d.select(id);
    assert!(d.pins.hint(id).is_none() && d.enabled(id));
    assert_eq!(d.notices, [Notice::OcrTooLarge { max: 300 }]);
    assert_eq!(d.state(), (false, 0));

    // Exactly the limit is fine.
    let id = d.pin(300, 2);
    d.notices.clear();
    d.select(id);
    d.started(1);
    d.finish("");
    d.until((false, 0));
    assert_eq!(d.notices, [Notice::OcrNoText]);
    d.notices.clear();
    d.select(id);
    d.started(2);
    d.late = TIMEOUT;
    d.poll();
    assert_eq!(d.notices, [Notice::OcrTimeout]);
    assert_eq!(d.state(), (false, 0));
    assert!(d.pins.hint(id).is_none() && d.enabled(id));
    assert!(visible(d.window(id)));
}

#[test]
fn a_changed_language_counts_from_the_next_recognition() {
    let mut d = Desk::new(Fake::default());
    let id = d.pin(30, 20);
    for (n, language) in [Some("en-US"), None, Some("ja")].into_iter().enumerate() {
        d.menu.selected(id, 1);
        d.poll_with(language);
        d.started(n + 1);
        d.finish("字");
        d.until((false, n as u32 + 1));
    }
    let seen = d.engine.seen.lock().unwrap();
    let used: Vec<_> = seen.iter().map(|s| s.language.as_str()).collect();
    assert_eq!(used, ["en-US", "zh-Hans-CN", "zh-Hans-CN"]);
    assert_eq!(d.notices, [Notice::OcrLanguageInvalid]);
}

#[test]
fn without_a_language_nothing_starts() {
    let mut d = Desk::new(Fake {
        tags: Some(&[]),
        preferred: None,
        ..Fake::default()
    });
    let id = d.pin(30, 20);
    d.select(id);
    assert!(d.pins.hint(id).is_none() && d.enabled(id));
    assert_eq!(d.notices, [Notice::OcrNoLanguage]);
    d.started(0);
}

#[test]
fn an_open_result_is_read_again_until_it_is_closed() {
    let mut d = Desk::new(Fake::default());
    let id = d.pin(30, 20);
    d.select(id);
    d.started(1);
    d.finish("a");
    d.until((false, 1));

    // From the picture that the result shows, without the pin.
    d.board.handle_run(Action::ClosePins, 0, false);
    d.pins.results.ask(Some("en-US"));
    d.poll();
    d.started(2);
    assert_eq!(d.state(), (true, 1));
    d.finish("b");
    d.until((false, 1));
    {
        let seen = d.engine.seen.lock().unwrap();
        assert_eq!(seen[1].language, "en-US");
        assert!(seen[1].size == (30, 20) && seen[1].bgra == seen[0].bgra);
    }

    // Nobody waits for the answer once the window is gone.
    d.pins.results.ask(None);
    d.poll();
    d.started(3);
    d.pins.results.close_all();
    d.poll();
    assert_eq!(d.state(), (false, 0));
    d.finish("c");
    d.poll();
    assert_eq!(d.state(), (false, 0));
    assert!(d.notices.is_empty());
}
