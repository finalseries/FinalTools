//! "文字识别" on the real capture. Synthetic windows cover every screen before
//! each one, so nothing of the user's desktop gets into a picture. Only
//! `measure` and `real` fit a release helper. The others need its probes.
use super::*;
use windows::core::BOOL;
use windows::Win32::{
    Foundation::{COLORREF, LRESULT, POINT},
    Graphics::{
        Dwm::{DwmFlush, DwmGetWindowAttribute, DWMWA_CLOAKED},
        Gdi::*,
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::Input::KeyboardAndMouse::VK_A,
};

const HINT_COLOR: u32 = 0x30221b;
/// `overlay::probe`
const KEY: u32 = WM_APP + 41;
const CHANGE: u32 = WM_APP + 42;

/// White with one line of text in the upper left corner.
unsafe extern "system" fn paint(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if m != WM_PAINT {
            return DefWindowProcW(h, m, w, l);
        }
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        FillRect(dc, &ps.rcPaint, HBRUSH(GetStockObject(WHITE_BRUSH).0));
        let font = CreateFontW(
            -48,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            w!("Segoe UI"),
        );
        let old = SelectObject(dc, font.into());
        let text: Vec<_> = "Clean Room 2026".encode_utf16().collect();
        assert!(TextOutW(dc, 120, 120, &text).as_bool());
        SelectObject(dc, old);
        let _ = DeleteObject(font.into());
        let _ = EndPaint(h, &ps);
        LRESULT(0)
    }
}

/// One window for each screen. The first one is on the primary screen.
pub struct Backdrop(Vec<HWND>);

impl Drop for Backdrop {
    fn drop(&mut self) {
        for h in &self.0 {
            let _ = unsafe { DestroyWindow(*h) };
        }
    }
}

impl Backdrop {
    pub fn new() -> Self {
        unsafe extern "system" fn add(_: HMONITOR, _: HDC, r: *mut RECT, list: LPARAM) -> BOOL {
            // SAFETY: both pointers are valid during the enumeration below.
            unsafe { (*(list.0 as *mut Vec<RECT>)).push(*r) };
            true.into()
        }
        let mut screens: Vec<RECT> = Vec::new();
        let list = LPARAM(std::ptr::from_mut(&mut screens) as isize);
        assert!(unsafe { EnumDisplayMonitors(None, None, Some(add), list) }.as_bool());
        screens.sort_by_key(|r| (r.left, r.top) != (0, 0));
        let class = w!("FinalTools.ShotOcrBackdrop");
        let window = |r: &RECT| unsafe {
            let style = WS_POPUP | WS_VISIBLE;
            let (width, height) = (r.right - r.left, r.bottom - r.top);
            let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
            let title = w!("shot-ocr backdrop");
            CreateWindowExW(
                ex, class, title, style, r.left, r.top, width, height, None, None, None, None,
            )
            .unwrap()
        };
        unsafe {
            RegisterClassW(&WNDCLASSW {
                hInstance: GetModuleHandleW(None).unwrap().into(),
                lpfnWndProc: Some(paint),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap(),
                lpszClassName: class,
                ..Default::default()
            })
        };
        let backdrop = Self(screens.iter().map(window).collect());
        backdrop.ready();
        backdrop
    }

    /// In the foreground, painted, and over everything else.
    #[track_caller]
    fn ready(&self) {
        activate(self.0[0]);
        for &h in &self.0 {
            assert!(unsafe { UpdateWindow(h) }.as_bool());
        }
        pump();
        for _ in 0..2 {
            unsafe { DwmFlush() }.unwrap();
        }
        for &h in &self.0 {
            covers(h);
        }
    }
}

/// Nothing that could show may lie over any part of this window.
#[track_caller]
fn covers(h: HWND) {
    let r = rect(h);
    let mut above = unsafe { GetWindow(h, GW_HWNDPREV) }.ok();
    while let Some(other) = above {
        above = unsafe { GetWindow(other, GW_HWNDPREV) }.ok();
        let mut cloaked = 0u32;
        let size = size_of::<u32>() as u32;
        // https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute
        let known = unsafe {
            let value = std::ptr::from_mut(&mut cloaked).cast();
            DwmGetWindowAttribute(other, DWMWA_CLOAKED, value, size)
        };
        if !visible(other) || known.is_ok() && cloaked != 0 {
            continue;
        }
        let (mut o, mut common) = (RECT::default(), RECT::default());
        // One that went away in the meantime covers nothing.
        if unsafe { GetWindowRect(other, &mut o) }.is_ok() {
            let meets = unsafe { IntersectRect(&mut common, &o, &r) }.as_bool();
            assert!(!meets, "another window is over the backdrop at {common:?}");
        }
    }
    let (x, y) = (r.left.midpoint(r.right), r.top.midpoint(r.bottom));
    for (x, y) in [
        (r.left, r.top),
        (r.right - 1, r.top),
        (r.left, r.bottom - 1),
        (r.right - 1, r.bottom - 1),
        (x, y),
    ] {
        assert_eq!(unsafe { WindowFromPoint(POINT { x, y }) }, h, "{x} {y}");
    }
}

fn exists(h: HWND) -> bool {
    unsafe { IsWindow(Some(h)) }.as_bool()
}

impl Host {
    /// Reports before it may be missing. A notice must not be.
    #[track_caller]
    fn reach(&self, overlay: bool, recognizing: bool, results: u32) -> State {
        loop {
            let FromHelper::State(s) = self.next() else {
                panic!("a notice instead of {overlay} {recognizing} {results}")
            };
            if (s.overlay, s.recognizing, s.results) == (overlay, recognizing, results) {
                return s;
            }
        }
    }

    #[track_caller]
    fn next_notice(&self) -> Notice {
        loop {
            if let FromHelper::Notice(n) = self.next() {
                return n;
            }
        }
    }

    /// The overlay over the first window of the backdrop.
    #[track_caller]
    fn open(&mut self, backdrop: &Backdrop) -> (HWND, Instant) {
        backdrop.ready();
        let start = self.recognize(None);
        let state = self.reach(true, false, 0);
        let h = HWND(state.overlay_window.unwrap() as *mut _);
        assert_eq!(front(), h);
        (h, start)
    }
}

fn mouse(h: HWND, m: u32, x: i32, y: i32) {
    let held = usize::from(m != WM_LBUTTONUP);
    let at = LPARAM(((y as u16 as isize) << 16) | x as u16 as isize);
    unsafe { SendMessageW(h, m, Some(WPARAM(held)), Some(at)) };
}

fn drag(h: HWND, from: (i32, i32), to: (i32, i32)) -> Instant {
    mouse(h, WM_LBUTTONDOWN, from.0, from.1);
    mouse(h, WM_MOUSEMOVE, to.0, to.1);
    let start = Instant::now();
    mouse(h, WM_LBUTTONUP, to.0, to.1);
    start
}

/// Around the text of the backdrop.
fn select(h: HWND) -> Instant {
    drag(h, (90, 100), (620, 220))
}

/// On the helper's own window only.
fn pixel(h: HWND, x: i32, y: i32) -> u32 {
    unsafe {
        let _ = UpdateWindow(h);
        let dc = GetDC(Some(h));
        let COLORREF(color) = GetPixel(dc, x, y);
        ReleaseDC(Some(h), dc);
        color
    }
}

pub fn run() {
    let backdrop = Backdrop::new();
    let user = backdrop.0[0];
    let mut host = Host::new(&["--ocr=late", "--ocr-capture"]);
    let (h, _) = host.open(&backdrop);
    let under = (92, 222);
    assert_ne!(pixel(h, under.0, under.1), HINT_COLOR);
    select(h);
    host.reach(true, true, 0);
    assert_eq!(pixel(h, under.0, under.1), HINT_COLOR);
    // None of this does anything now, and neither does a second capture.
    for action in [Action::Ocr, Action::Capture] {
        host.run(action, user, None);
    }
    send(h, WM_KEYDOWN, VK_RETURN.0 as usize);
    mouse(h, WM_LBUTTONDBLCLK, 200, 150);
    drag(h, (300, 150), (400, 300));
    assert_eq!(pixel(h, under.0, under.1), HINT_COLOR);
    host.reach(false, false, 1);
    let result = host.windows(RESULT)[0];
    assert!(!exists(h) && visible(result));
    wait_front(result);
    finish(&host, result);
    wait_front(user);

    // The whole screen, and the user is elsewhere by the end.
    let (h, _) = host.open(&backdrop);
    unsafe { SendMessageW(h, KEY, Some(WPARAM(VK_A.0 as usize)), Some(LPARAM(1))) };
    host.reach(true, true, 0);
    unsafe { PostMessageW(Some(h), CHANGE, WPARAM(0), LPARAM(0)) }.unwrap();
    let changed = Notice::DisplayChanged {
        discarded_marks: false,
    };
    assert_eq!(host.next_notice(), changed);
    host.reach(false, false, 0);
    wait_front(user);
    host.quiet(2_500);
    assert!(host.windows(RESULT).is_empty());
    drop(host);
    println!("run: hint, locked, result, focus back, display change");

    let mut host = Host::new(&["--ocr=slow", "--ocr-capture"]);
    let mut times = Vec::new();
    for _ in 0..5 {
        let (h, _) = host.open(&backdrop);
        select(h);
        host.reach(true, true, 0);
        let start = Instant::now();
        unsafe { PostMessageW(Some(h), WM_KEYDOWN, WPARAM(VK_ESCAPE.0.into()), LPARAM(1)) }
            .unwrap();
        host.reach(false, false, 0);
        assert!(!exists(h));
        times.push(ms(start));
        wait_front(user);
        // At most four engines may ignore the request to stop.
        if times.len() == 3 {
            host = Host::new(&["--ocr=slow", "--ocr-capture"]);
        }
    }
    println!("run: Esc during a recognition {times:.1?} ms");
    assert!(times.iter().all(|t| *t <= 500.0));
    assert!(host.windows(RESULT).is_empty());

    for (engine, notice) in [
        ("--ocr=failed", Notice::OcrFailed),
        ("--ocr=memory", Notice::OutOfMemory),
    ] {
        let mut host = Host::new(&[engine, "--ocr-capture"]);
        let (h, _) = host.open(&backdrop);
        for _ in 0..2 {
            select(h);
            assert_eq!(host.next_notice(), notice);
            wait("hint gone", || pixel(h, under.0, under.1) != HINT_COLOR);
            assert!(exists(h) && front() == h);
        }
        send(h, WM_KEYDOWN, VK_ESCAPE.0 as usize);
        host.reach(false, false, 0);
        wait_front(user);
    }
    let mut host = Host::new(&["--ocr=empty", "--ocr-capture"]);
    let (h, _) = host.open(&backdrop);
    select(h);
    assert_eq!(host.next_notice(), Notice::OcrNoText);
    assert!(!exists(h));
    wait_front(user);
    let mut host = Host::new(&["--ocr=none", "--ocr-capture"]);
    for _ in 0..2 {
        backdrop.ready();
        host.recognize(None);
        host.notice(Notice::OcrNoLanguage);
        // The host waits for this before it passes the key on again.
        host.state(false, 0, 0);
        assert_eq!(front(), user);
    }
    println!("run: failures start over, no text closes, no language never opens");
}

/// The host waits for a state before it passes the same key on again, so
/// every press needs one, also without a capture.
pub fn refused() {
    let backdrop = Backdrop::new();
    let user = backdrop.0[0];
    let mut host = Host::new(&["--ocr-capture", "--capture-fails"]);
    for action in [Action::Capture, Action::Ocr] {
        for _ in 0..2 {
            backdrop.ready();
            host.run(action, user, None);
            host.notice(Notice::CaptureFailed);
            host.state(false, 0, 0);
        }
    }
    host.quiet(300);
    println!("refused: every press is answered");
}

pub fn timeout() {
    let backdrop = Backdrop::new();
    let mut host = Host::new(&["--ocr=stuck", "--ocr-capture"]);
    let (h, _) = host.open(&backdrop);
    let start = select(h);
    host.reach(true, true, 0);
    let next = host.replies.recv_timeout(Duration::from_secs(22)).unwrap();
    let time = ms(start);
    assert_eq!(next, FromHelper::Notice(Notice::OcrTimeout));
    host.reach(true, false, 0);
    assert!(exists(h) && front() == h);
    select(h);
    host.reach(true, true, 0);
    send(h, WM_KEYDOWN, VK_ESCAPE.0 as usize);
    host.reach(false, false, 0);
    wait_front(backdrop.0[0]);
    println!("timeout: after {time:.0} ms, then another selection and Esc");
    assert!((20_000.0..20_400.0).contains(&time));
}

fn print(what: &str, mut times: Vec<f64>) {
    times.sort_by(f64::total_cmp);
    let (count, worst) = (times.len(), times[times.len() - 1]);
    let median = times[count / 2];
    println!("{what}: {count} runs, median {median:.0} ms, slowest {worst:.0} ms");
    assert!(worst <= 500.0);
}

/// With the languages of this computer. `engine` is ignored by a release helper.
pub fn measure() {
    let backdrop = Backdrop::new();
    let (mut cold, mut warm) = (Vec::new(), Vec::new());
    for _ in 0..10 {
        let mut host = Host::new(&["--ocr=real", "--ocr-capture"]);
        for times in [&mut cold, &mut warm] {
            let (h, start) = host.open(&backdrop);
            times.push(ms(start));
            covers(h);
            send(h, WM_KEYDOWN, VK_ESCAPE.0 as usize);
            host.reach(false, false, 0);
            wait_front(backdrop.0[0]);
        }
    }
    print("request to full cover, first in a helper", cold);
    print("request to full cover, later", warm);
    if std::env::var_os("SHOT_HELPER").is_some() {
        return;
    }
    let mut times = Vec::new();
    for _ in 0..10 {
        let mut host = Host::new(&["--ocr=large", "--ocr-capture"]);
        let (h, _) = host.open(&backdrop);
        let start = select(h);
        host.reach(false, false, 1);
        wait_front(host.windows(RESULT)[0]);
        times.push(ms(start));
    }
    print("selection to focused result, 110,000 characters", times);
}

/// The installed engine on the text and on an empty part of the backdrop.
pub fn real() {
    let backdrop = Backdrop::new();
    let mut host = Host::new(&["--ocr=real", "--ocr-capture"]);
    backdrop.ready();
    host.recognize(None);
    let first = host.next();
    if first == FromHelper::Notice(Notice::OcrNoLanguage) {
        println!("real: NOT RUN, no recognition language");
        return;
    }
    let FromHelper::State(State {
        overlay_window: Some(h),
        ..
    }) = first
    else {
        panic!("overlay")
    };
    let start = select(HWND(h as *mut _));
    host.reach(false, false, 1);
    let time = ms(start);
    let result = host.windows(RESULT)[0];
    wait_front(result);
    finish(&host, result);
    wait_front(backdrop.0[0]);
    for to in [(560, 460), (301, 401)] {
        let (h, _) = host.open(&backdrop);
        drag(h, (300, 400), to);
        assert_eq!(host.next_notice(), Notice::OcrNoText);
        host.reach(false, false, 0);
        wait_front(backdrop.0[0]);
    }
    println!("real: text after {time:.0} ms, nothing in a blank area and in one pixel");
}

/// Whole screens through the installed engine, one after the other.
pub fn memory() {
    let backdrop = Backdrop::new();
    let mut host = Host::new(&["--ocr=real", "--ocr-capture"]);
    let private = |pid: u32| {
        let command = format!("(Get-Process -Id {pid}).PrivateMemorySize64");
        let out = Command::new("powershell")
            .args(["-NoProfile", "-Command", &command])
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        text.trim().parse::<u64>().unwrap() / 1024 / 1024
    };
    let mut seen = Vec::new();
    for run in 1..=30 {
        let (h, _) = host.open(&backdrop);
        unsafe { SendMessageW(h, KEY, Some(WPARAM(VK_A.0 as usize)), Some(LPARAM(1))) };
        host.reach(false, false, 1);
        let result = host.windows(RESULT)[0];
        wait_front(result);
        finish(&host, result);
        if run % 10 == 0 {
            seen.push(private(host.child.id()));
        }
    }
    println!("memory: private MB after 10, 20 and 30 whole screens {seen:?}");
}
