//! Desktop acceptance of recognition results. Run beside the matching helper
//! under the desktop lock. All pictures are synthetic, no walk writes the
//! clipboard, and every message goes to the helper started here.
use ft_shot_core::{
    notice::Notice,
    ocr::Recognition,
    settings::{Context, Settings},
    wire::{body_len, Action, FromHelper, State, ToHelper, VERSION},
};
use std::{
    io::{Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        System::DataExchange::GetClipboardSequenceNumber,
        UI::{
            HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
            Input::KeyboardAndMouse::{VK_DOWN, VK_ESCAPE, VK_RETURN},
            WindowsAndMessaging::*,
        },
    },
};

mod ocr_capture;
#[allow(dead_code)]
mod picture_files;
mod pin_file;
mod pin_source;

const RESULT: PCWSTR = w!("FinalTools.Screenshot.OcrResult");
const PIN: PCWSTR = w!("FinalTools.Screenshot.PinWindow");
const HINT: PCWSTR = w!("FinalTools.Screenshot.OcrHint");
/// https://learn.microsoft.com/en-us/windows/win32/winmsg/about-window-classes#system-classes
const MENU: PCWSTR = w!("#32768");
const CONFIRM: PCWSTR = w!("FinalTools.Screenshot.OcrConfirm");
/// `acceptance::ocr::CANCEL`
const CANCEL: u32 = WM_APP + 60;
const DISCARD: usize = 101;

struct Host {
    child: Child,
    replies: Receiver<FromHelper>,
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Host {
    fn new(args: &[&str]) -> Self {
        let exe = std::env::current_exe().unwrap();
        let folder = exe.parent().unwrap().parent().unwrap();
        let helper = std::env::var_os("SHOT_HELPER")
            .map_or_else(|| folder.join("ft-screenshot.exe"), Into::into);
        let mut child = Command::new(helper)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut pipe = child.stdout.take().unwrap();
        let (tx, replies) = mpsc::channel();
        std::thread::spawn(move || {
            let mut header = [0; 4];
            while pipe.read_exact(&mut header).is_ok() {
                let mut bytes = vec![0; 4 + body_len(&header).unwrap()];
                bytes[..4].copy_from_slice(&header);
                pipe.read_exact(&mut bytes[4..]).unwrap();
                if tx.send(FromHelper::decode(&bytes).unwrap()).is_err() {
                    break;
                }
            }
        });
        let mut host = Self { child, replies };
        host.send(ToHelper::Hello { version: VERSION });
        assert_eq!(host.next(), FromHelper::Ready {});
        host
    }

    fn send(&mut self, message: ToHelper) {
        let pipe = self.child.stdin.as_mut().unwrap();
        pipe.write_all(&message.encode().unwrap()).unwrap();
    }

    fn next(&self) -> FromHelper {
        self.replies.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    fn quiet(&self, millis: u64) {
        let next = self.replies.recv_timeout(Duration::from_millis(millis));
        assert_eq!(next, Err(mpsc::RecvTimeoutError::Timeout));
    }

    /// As the host does it: this process has the foreground right and passes it on.
    fn recognize(&mut self, language: Option<&str>) -> Instant {
        let trigger = unsafe {
            let _ = AllowSetForegroundWindow(self.child.id());
            GetForegroundWindow()
        };
        self.run(Action::Ocr, trigger, language)
    }

    fn language(&mut self, tag: Option<&str>) {
        self.send(ToHelper::Recognition(Recognition {
            language: tag.map(str::to_owned),
            ..Recognition::default()
        }));
    }

    fn run(&mut self, action: Action, trigger: HWND, language: Option<&str>) -> Instant {
        let mut settings = Settings::defaults(&Context {
            pictures: r"C:\Pictures",
            videos: r"C:\Videos",
            installed: &|_| true,
        });
        // Exact coordinates must not depend on other windows.
        settings.detect_windows = false;
        self.language(language);
        let start = Instant::now();
        self.send(ToHelper::Run {
            action,
            trigger_window: trigger.0 as u64,
            settings: Box::new(settings),
            ends: Vec::new(),
            program: None,
        });
        start
    }

    fn state(&self, recognizing: bool, results: u32, dirty_results: u32) {
        let expected = State {
            recognizing,
            results,
            dirty_results,
            ..State::default()
        };
        assert_eq!(self.next(), FromHelper::State(expected));
    }

    fn notice(&self, notice: Notice) {
        assert_eq!(self.next(), FromHelper::Notice(notice));
    }

    /// Reports before it may be missing: two changes can share one report.
    fn opened(&self, results: u32) {
        while !matches!(self.next(), FromHelper::State(s) if s.results == results) {}
    }

    /// Reports before it may be missing: two changes can share one report.
    fn pinned(&self, pins: u32, recognizing: bool, results: u32) {
        loop {
            let FromHelper::State(s) = self.next() else {
                panic!("state")
            };
            if (s.pins, s.recognizing, s.results) == (pins, recognizing, results) {
                return;
            }
        }
    }

    /// "识别文字" is the third item of the real menu.
    fn choose(&self, pin: HWND) {
        let post = |m, w: usize, l| unsafe {
            PostMessageW(Some(pin), m, WPARAM(w), LPARAM(l)).unwrap();
        };
        let _ = unsafe { AllowSetForegroundWindow(self.child.id()) };
        post(WM_CONTEXTMENU, pin.0 as usize, -1);
        wait("menu", || self.windows(MENU).iter().any(|h| visible(*h)));
        for _ in 0..3 {
            post(WM_KEYDOWN, VK_DOWN.0 as usize, 1);
        }
        post(WM_KEYDOWN, VK_RETURN.0 as usize, 1);
        wait("menu closed", || {
            !self.windows(MENU).iter().any(|h| visible(*h))
        });
    }

    fn hint(&self) -> HWND {
        wait("hint", || self.windows(HINT).iter().any(|h| visible(*h)));
        self.windows(HINT)[0]
    }

    /// The helper's own windows only.
    fn windows(&self, class: PCWSTR) -> Vec<HWND> {
        let (mut found, mut after) = (Vec::new(), None);
        while let Ok(h) = unsafe { FindWindowExW(None, after, class, None) } {
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
            if pid == self.child.id() {
                found.push(h);
            }
            after = Some(h);
        }
        found
    }
}

fn send(h: HWND, m: u32, w: usize) {
    unsafe { SendMessageW(h, m, Some(WPARAM(w)), Some(LPARAM(1))) };
}

fn child(h: HWND, class: PCWSTR) -> HWND {
    unsafe { FindWindowExW(Some(h), None, class, None) }.unwrap()
}

fn front() -> HWND {
    unsafe { GetForegroundWindow() }
}

fn visible(h: HWND) -> bool {
    unsafe { IsWindowVisible(h) }.as_bool()
}

#[track_caller]
fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        pump();
        assert!(start.elapsed() < Duration::from_secs(2), "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The foreground changes a moment after the request.
#[track_caller]
fn wait_front(h: HWND) {
    let start = Instant::now();
    while front() != h {
        pump();
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "foreground is {:?}",
            front()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn pump() {
    let mut msg = MSG::default();
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&msg);
        }
    }
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

/// Two plain windows stand for the user's programs.
fn program(title: PCWSTR, x: i32) -> HWND {
    unsafe {
        let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
        let ex = WINDOW_EX_STYLE::default();
        CreateWindowExW(
            ex,
            w!("STATIC"),
            title,
            style,
            x,
            80,
            420,
            300,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    }
}

#[track_caller]
fn activate(h: HWND) {
    let _ = unsafe { SetForegroundWindow(h) };
    wait_front(h);
}

fn above(upper: HWND, lower: HWND) -> bool {
    let mut at = Some(upper);
    while let Some(h) = at {
        at = unsafe { GetWindow(h, GW_HWNDNEXT) }.ok();
        if at == Some(lower) {
            return true;
        }
    }
    false
}

fn finish(host: &Host, h: HWND) {
    send(h, WM_CLOSE, 0);
    host.state(false, 0, 0);
    assert!(!unsafe { IsWindow(Some(h)) }.as_bool());
}

fn focus(user: HWND, other: HWND) {
    let mut host = Host::new(&["--ocr=late"]);
    activate(user);
    host.recognize(None);
    host.state(true, 0, 0);
    // A second request for the same source starts nothing.
    host.recognize(None);
    host.state(false, 1, 0);
    let h = host.windows(RESULT)[0];
    wait_front(h);
    finish(&host, h);
    wait_front(user);

    // The user has moved on, so the result waits behind that window.
    host.recognize(None);
    host.state(true, 0, 0);
    activate(other);
    host.state(false, 1, 0);
    let h = host.windows(RESULT)[0];
    assert_eq!(front(), other);
    assert!(unsafe { IsWindowVisible(h) }.as_bool());
    assert!(above(other, h) && above(h, user));
    finish(&host, h);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(front(), other);
    println!("focus: taken, left alone, given back");
}

fn edits(user: HWND) {
    let mut host = Host::new(&["--ocr=text"]);
    activate(user);
    // The first result is in the foreground when the second one is asked for.
    for results in 1..=2 {
        host.recognize(None);
        host.opened(results);
        wait_front(host.windows(RESULT)[0]);
    }
    let all = host.windows(RESULT);
    assert_eq!(all.len(), 2);
    let edit = child(all[0], w!("EDIT"));
    send(edit, WM_CHAR, '字' as usize);
    host.state(false, 2, 1);
    let copy = child(all[0], w!("BUTTON"));
    send(copy, BM_CLICK, 0);
    host.notice(Notice::Copied);
    host.state(false, 2, 0);
    send(edit, WM_CHAR, '字' as usize);
    host.state(false, 2, 1);

    send(edit, WM_KEYDOWN, VK_ESCAPE.0 as usize);
    let start = Instant::now();
    while host.windows(CONFIRM).is_empty() {
        assert!(start.elapsed() < Duration::from_secs(2));
    }
    let prompt = host.windows(CONFIRM)[0];
    send(prompt, WM_CLOSE, 0);
    host.quiet(300);
    assert_eq!(host.windows(RESULT).len(), 2);
    send(edit, WM_KEYDOWN, VK_ESCAPE.0 as usize);
    let start = Instant::now();
    while host.windows(CONFIRM).is_empty() {
        assert!(start.elapsed() < Duration::from_secs(2));
    }
    send(host.windows(CONFIRM)[0], WM_COMMAND, DISCARD);
    host.state(false, 1, 0);
    finish(&host, all[1]);
    println!("edits: copy, prompt, separate windows");
}

fn faults(user: HWND) {
    activate(user);
    for (args, notice) in [
        (&["--ocr=failed"][..], Notice::OcrFailed),
        (&["--ocr=memory"], Notice::OutOfMemory),
        (&["--ocr=empty"], Notice::OcrNoText),
    ] {
        let mut host = Host::new(args);
        host.recognize(None);
        // Starting and ending may fall between two reports.
        let mut next = host.next();
        if matches!(next, FromHelper::State(s) if s.recognizing) {
            next = host.next();
        }
        assert_eq!(next, FromHelper::Notice(notice));
        while host
            .replies
            .recv_timeout(Duration::from_millis(300))
            .is_ok()
        {}
        assert!(host.windows(RESULT).is_empty());
    }
    for (args, language, notices) in [
        (&["--ocr=none"][..], None, &[Notice::OcrNoLanguage][..]),
        (&["--ocr=broken"], None, &[Notice::OcrUnavailable]),
        (
            &["--ocr=none"],
            Some("ja"),
            &[Notice::OcrLanguageInvalid, Notice::OcrNoLanguage],
        ),
        (
            &["--ocr=text", "--ocr-picture=over"],
            None,
            &[Notice::OcrTooLarge { max: 10_000 }],
        ),
    ] {
        let mut host = Host::new(args);
        host.recognize(language);
        for notice in notices {
            assert_eq!(host.next(), FromHelper::Notice(notice.clone()));
        }
        host.quiet(300);
    }

    for (copy, notice, wait) in [
        ("busy", Notice::CopyFailed, 1_000.0),
        ("refused", Notice::CopyFailed, 0.0),
        ("cleared", Notice::CopyFailedCleared, 0.0),
    ] {
        let mut host = Host::new(&["--ocr=text", &format!("--ocr-copy={copy}")]);
        host.recognize(None);
        host.opened(1);
        let h = host.windows(RESULT)[0];
        let start = Instant::now();
        send(child(h, w!("BUTTON")), BM_CLICK, 0);
        while host.next() != FromHelper::Notice(notice.clone()) {}
        assert!((wait..wait + 300.0).contains(&ms(start)), "{}", ms(start));
    }

    let mut host = Host::new(&["--ocr=slow"]);
    host.recognize(None);
    host.state(true, 0, 0);
    let control = host.windows(w!("FinalTools.Screenshot"))[0];
    let start = Instant::now();
    unsafe { PostMessageW(Some(control), CANCEL, WPARAM(0), LPARAM(0)) }.unwrap();
    host.state(false, 0, 0);
    println!("faults: every notice, cancel after {:.1} ms", ms(start));
    // The engine finishes later, and nothing comes of it.
    host.quiet(11_000);
    assert!(host.windows(RESULT).is_empty());

    let mut host = Host::new(&["--ocr=stuck"]);
    let start = host.recognize(None);
    host.state(true, 0, 0);
    let next = host.replies.recv_timeout(Duration::from_secs(22)).unwrap();
    assert_eq!(next, FromHelper::Notice(Notice::OcrTimeout));
    println!("faults: time limit after {:.0} ms", ms(start));
    assert!((20_000.0..20_400.0).contains(&ms(start)));
    host.state(false, 0, 0);
    // Leaving does not wait for the engine either.
    let start = Instant::now();
    drop(host.child.stdin.take());
    host.child.wait().unwrap();
    println!("faults: exit with a stuck engine after {:.1} ms", ms(start));
}

fn measure(user: HWND) {
    let mut times = Vec::new();
    for _ in 0..10 {
        let mut host = Host::new(&["--ocr=large"]);
        activate(user);
        let start = host.recognize(None);
        host.opened(1);
        wait_front(host.windows(RESULT)[0]);
        times.push(ms(start));
    }
    times.sort_by(f64::total_cmp);
    println!("request to focused window, 110,000 characters, 10 cold runs: {times:.0?} ms");
    assert!(times[9] <= 500.0);
}

/// The installed engine. The content is checked by the ignored unit test, as
/// no walk reads text out of another process.
fn real(user: HWND) {
    for (picture, notice) in [
        ("text", None),
        ("tiny", Some(Notice::OcrNoText)),
        ("blank", Some(Notice::OcrNoText)),
    ] {
        let mut host = Host::new(&["--ocr=real", &format!("--ocr-picture={picture}")]);
        activate(user);
        let start = host.recognize(None);
        let mut next = host.next();
        if next == FromHelper::Notice(Notice::OcrNoLanguage) {
            println!("real: NOT RUN, no recognition language");
            return;
        }
        while matches!(next, FromHelper::State(s) if s.recognizing) {
            next = host.next();
        }
        match notice {
            Some(notice) => assert_eq!(next, FromHelper::Notice(notice)),
            None => assert!(matches!(next, FromHelper::State(s) if s.results == 1)),
        }
        println!("real: {picture} after {:.0} ms", ms(start));
    }
}

fn rect(h: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r) }.unwrap();
    r
}

fn pin(user: HWND, other: HWND) {
    let mut host = Host::new(&["--ocr=late", "--ocr-pins=text"]);
    host.pinned(1, false, 0);
    let pin = host.windows(PIN)[0];
    let place = rect(pin);
    activate(user);
    host.choose(pin);
    let hint = host.hint();
    host.pinned(1, true, 0);
    wait_front(pin);
    assert!(above(hint, pin) && rect(hint).top >= place.bottom);
    // The item is disabled now, so a second try changes nothing.
    host.choose(pin);
    host.quiet(200);
    assert_eq!(host.windows(HINT), [hint]);
    host.pinned(1, false, 1);
    let result = host.windows(RESULT)[0];
    wait_front(result);
    assert!(host.windows(HINT).is_empty());
    assert_eq!(rect(pin), place);
    send(result, WM_CLOSE, 0);
    host.pinned(1, false, 0);
    wait_front(pin);

    // The user hides the pin and moves on. The result waits behind.
    host.choose(pin);
    let hint = host.hint();
    host.pinned(1, true, 0);
    host.run(Action::TogglePins, user, None);
    wait("hint hidden", || !visible(hint) && !visible(pin));
    wait_front(user);
    activate(other);
    host.pinned(1, false, 1);
    let result = host.windows(RESULT)[0];
    assert!(visible(result) && front() == other);
    assert!(above(other, result) && above(result, user));
    send(result, WM_CLOSE, 0);
    host.pinned(1, false, 0);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(front(), other);
    host.run(Action::TogglePins, other, None);
    wait("pin back", || visible(pin));

    // Cancelling leaves the foreground alone, and the late text opens nothing.
    host.choose(pin);
    let hint = host.hint();
    host.pinned(1, true, 0);
    wait_front(pin);
    let r = rect(hint);
    // Inside the button at any scale.
    let middle = (r.bottom - r.top) / 2;
    let at = (r.right - r.left - middle) | (middle << 16);
    let start = Instant::now();
    for m in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
        unsafe { SendMessageW(hint, m, Some(WPARAM(1)), Some(LPARAM(at as isize))) };
    }
    host.pinned(1, false, 0);
    let cancelled = ms(start);
    assert!(host.windows(HINT).is_empty() && visible(pin));
    assert_eq!(front(), pin);
    host.quiet(2_500);
    host.choose(pin);
    host.hint();
    host.pinned(1, true, 0);
    send(pin, WM_CLOSE, 0);
    host.pinned(0, false, 0);
    host.quiet(2_500);
    assert!(host.windows(RESULT).is_empty() && host.windows(HINT).is_empty());
    println!("pin: result, focus, one at a time, cancel after {cancelled:.1} ms, close");

    // The language arrives by itself, with no Run before it.
    let mut host = Host::new(&["--ocr=none", "--ocr-pins=text"]);
    host.pinned(1, false, 0);
    let pin = host.windows(PIN)[0];
    activate(user);
    for (tag, invalid) in [(Some("ja"), true), (None, false)] {
        host.language(tag);
        // A message from the host closes an open menu, so let it arrive first.
        host.quiet(200);
        host.choose(pin);
        if invalid {
            host.notice(Notice::OcrLanguageInvalid);
        }
        host.notice(Notice::OcrNoLanguage);
    }
    println!("pin: a changed language counts at once");
}

/// The installed engine and its real limit, from the menu of a pin.
fn pin_real(user: HWND) {
    let mut host = Host::new(&["--ocr=real", "--ocr-pins=text"]);
    host.send(ToHelper::Languages {});
    let installed = loop {
        if let FromHelper::Languages { list } = host.next() {
            break list.expect("languages");
        }
    };
    if installed.iter().next().is_none() {
        println!("pin-real: NOT RUN, no recognition language");
        return;
    }
    wait("pin", || !host.windows(PIN).is_empty());
    let pin = host.windows(PIN)[0];
    activate(user);
    host.choose(pin);
    host.pinned(1, false, 1);
    wait_front(host.windows(RESULT)[0]);
    drop(host);
    let host = Host::new(&["--ocr=real", "--ocr-pins=over"]);
    host.pinned(1, false, 0);
    activate(user);
    host.choose(host.windows(PIN)[0]);
    let FromHelper::Notice(Notice::OcrTooLarge { max }) = host.next() else {
        panic!("limit")
    };
    assert!(host.windows(HINT).is_empty());
    host.quiet(300);
    println!("pin-real: text, and one pixel over {max} refused");
}

fn main() {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }.unwrap();
    let clipboard = unsafe { GetClipboardSequenceNumber() };
    let user = program(w!("shot-ocr user"), 80);
    let other = program(w!("shot-ocr other"), 560);
    let walks = std::env::args().skip(1).collect::<Vec<_>>();
    // A release helper knows neither the stand-ins nor the probes.
    let release = std::env::var_os("SHOT_HELPER").is_some();
    let fits = |walk: &String| matches!(walk.as_str(), "capture-measure" | "capture-real");
    assert!(
        !release || walks.iter().all(fits),
        "not for a release helper"
    );
    for walk in walks {
        match walk.as_str() {
            "focus" => focus(user, other),
            "edits" => edits(user),
            "faults" => faults(user),
            "measure" => measure(user),
            "real" => real(user),
            "pin" => pin(user, other),
            "pin-real" => pin_real(user),
            "pin-source" => pin_source::run(user),
            "pin-file" => pin_file::run(user, other),
            "capture" => ocr_capture::run(),
            "capture-refused" => ocr_capture::refused(),
            "capture-timeout" => ocr_capture::timeout(),
            "capture-measure" => ocr_capture::measure(),
            "capture-real" => ocr_capture::real(),
            "capture-memory" => ocr_capture::memory(),
            _ => panic!("unknown walk"),
        }
    }
    let after = unsafe { GetClipboardSequenceNumber() };
    println!("clipboard unchanged: {}", clipboard == after);
}
