//! 04-preferences' settings window, the real window, off the operator's desktop. Each test runs its body in a child
//! process of this test binary that creates an unnamed window station and a desktop of its own, joins them, and
//! only then makes a window; it drives the window with messages posted to its own controls and pumped through the
//! window's `pre_translate`, as the program's loop does. No input reaches any desktop, no clipboard is touched, and
//! the operator's windows never see a message.
//!
//! An unnamed station is named after the logon session, so these children share it with ft-clip-win's headless
//! children: a child runs only while it holds the same session-wide mutex those take. These tests belong to
//! ft-launcher-win's suite and so run only under the desktop lock.
//!
//! What each test settles is said on it; the answers go to the PR (sketch section 15).

use std::cell::{Cell, RefCell};
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ft_launcher_core::settings::Settings;
use ft_launcher_win::settings::{self, Current, Hooks, Look};
use ft_launcher_win::theme::{Palette, Rgb};
use windows::core::{w, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GENERIC_ALL, HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetPixel, InvalidateRect, ReleaseDC, SelectObject,
    UpdateWindow, HDC,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, CloseWindowStation, CreateDesktopW, CreateWindowStationW, EnumDesktopsW, GetProcessWindowStation, GetThreadDesktop,
    GetUserObjectInformationW, OpenWindowStationW, SetProcessWindowStation, SetThreadDesktop, DESKTOP_CONTROL_FLAGS, HDESK, HWINSTA,
    UOI_NAME,
};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId, ReleaseMutex, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetActiveWindow, SetFocus, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_SPACE, VK_TAB};
use windows::Win32::UI::WindowsAndMessaging::*;

// ------------------------------------------------------------------------------------------------- the station

/// `WINSTA_ALL_ACCESS`.
const WINSTA_ALL_ACCESS: u32 = 0x37F;
/// `WINSTA_ENUMDESKTOPS`.
const WINSTA_ENUMDESKTOPS: u32 = 0x0001;
const DESKTOP: &str = "ft-settings-w";
const ENV_CHILD: &str = "FT_SETTINGS_W_CHILD";
const ENV_FORCE: &str = "FT_SETTINGS_W_FORCE";
const CHILD_LIMIT: Duration = Duration::from_secs(120);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn object_name(h: HANDLE) -> Option<String> {
    let mut buf = [0u16; 256];
    let mut needed = 0u32;
    // SAFETY: the buffer and its size in bytes are given together.
    unsafe {
        GetUserObjectInformationW(h, UOI_NAME, Some(buf.as_mut_ptr().cast()), (buf.len() * 2) as u32, Some(&mut needed)).ok()?;
    }
    let end = buf.iter().position(|&u| u == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

/// The child's private station and desktop, joined by the test thread. Dropping it, at the end of the body or while
/// a panic unwinds, destroys the settings window, puts the thread and the process back on the station and desktop
/// they started on, and closes both handles, so the desktop goes with its last handle.
struct Station {
    ws: HWINSTA,
    desk: HDESK,
    old_ws: HWINSTA,
    old_desk: HDESK,
    name: String,
}

impl Station {
    fn enter() -> Station {
        // SAFETY: plain object creation and joins; the thread has no window yet.
        unsafe {
            let old_ws = GetProcessWindowStation().expect("the starting station");
            let old_desk = GetThreadDesktop(GetCurrentThreadId()).expect("the starting desktop");
            let ws = CreateWindowStationW(PCWSTR::null(), 0, WINSTA_ALL_ACCESS, None).expect("an unnamed window station");
            SetProcessWindowStation(ws).expect("the private station set for the process");
            let desk = CreateDesktopW(&HSTRING::from(DESKTOP), PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), GENERIC_ALL.0, None)
                .expect("a desktop in the private station");
            SetThreadDesktop(desk).expect("the test thread on the private desktop");
            let name = object_name(HANDLE(ws.0)).expect("the station's name");
            assert!(!name.eq_ignore_ascii_case("WinSta0"), "the private station is not the interactive one");
            assert_eq!(object_name(HANDLE(GetThreadDesktop(GetCurrentThreadId()).unwrap().0)).as_deref(), Some(DESKTOP));
            // The parent reads this line to check the desktop is gone after the child.
            println!("station\t{name}");
            Station { ws, desk, old_ws, old_desk, name }
        }
    }
}

impl Drop for Station {
    fn drop(&mut self) {
        settings::close_exit();
        pump();
        // SAFETY: the thread's windows are gone; the handles this child opened are closed once.
        unsafe {
            let _ = SetThreadDesktop(self.old_desk);
            let _ = SetProcessWindowStation(self.old_ws);
            let _ = CloseDesktop(self.desk);
            let _ = CloseWindowStation(self.ws);
        }
        println!("station released\t{}", self.name);
    }
}

/// The turn of one child on the session's private station, shared with ft-clip-win's headless children.
struct Turn(HANDLE);

impl Turn {
    fn take() -> Turn {
        // SAFETY: a named mutex of this logon session, waited for, released and closed by `Drop` on this thread.
        unsafe {
            let h = CreateMutexW(None, false, w!("Local\\FinalTools-clip-h-station")).expect("the station's mutex");
            let _ = WaitForSingleObject(h, INFINITE);
            Turn(h)
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        // SAFETY: owned by this thread since `take`.
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

/// How a child ended: its exit status, whether it was killed at the limit, and what it printed.
struct Ran {
    success: bool,
    killed: bool,
    text: String,
}

/// Runs this test binary again with only `name`, `env` set, and waits for it, killing it past the limit. The child
/// has ended when this returns, whatever happened.
fn run_child(name: &str, env: &[(&str, &str)]) -> Ran {
    let exe = std::env::current_exe().expect("the test binary");
    let mut cmd = Command::new(exe);
    cmd.args([name, "--exact", "--nocapture", "--test-threads=1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().expect("start the child");
    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    let o = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = out.read_to_string(&mut s);
        s
    });
    let e = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = err.read_to_string(&mut s);
        s
    });
    let start = Instant::now();
    let (status, killed) = loop {
        if let Some(s) = child.try_wait().expect("the child's state") {
            break (Some(s), false);
        }
        if start.elapsed() > CHILD_LIMIT {
            let _ = child.kill();
            break (child.wait().ok(), true);
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let text = format!("{}{}", o.join().unwrap_or_default(), e.join().unwrap_or_default());
    Ran { success: status.is_some_and(|s| s.success()) && !killed, killed, text }
}

/// Whether a desktop named [`DESKTOP`] still exists in station `name`. A station that cannot be opened is gone, and
/// its desktops with it.
fn desktop_left_in(name: &str) -> bool {
    unsafe extern "system" fn found(desk: windows::core::PCWSTR, lp: LPARAM) -> BOOL {
        // SAFETY: the name the system hands the callback, read during it; the flag outlives the enumeration.
        unsafe {
            if desk.to_string().is_ok_and(|d| d.eq_ignore_ascii_case(DESKTOP)) {
                *(lp.0 as *mut bool) = true;
            }
        }
        BOOL(1)
    }
    // SAFETY: a station opened for enumeration and closed here; the flag lives on this stack for the call.
    unsafe {
        let Ok(ws) = OpenWindowStationW(&HSTRING::from(name), false, WINSTA_ENUMDESKTOPS) else { return false };
        let mut left = false;
        let _ = EnumDesktopsW(Some(ws), Some(found), LPARAM(&mut left as *mut bool as isize));
        let _ = CloseWindowStation(ws);
        left
    }
}

/// The station the child named. The line may follow the harness's own `test … ` on the same line.
fn station_of(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.find("station\t").map(|i| l[i + "station\t".len()..].trim().to_string()))
}

/// Runs `body` in a child on a private station; in the child itself, runs it.
fn isolated(name: &str, body: impl FnOnce()) {
    match std::env::var(ENV_CHILD) {
        Ok(n) if n == name => {
            let _station = Station::enter();
            body();
        }
        Ok(_) => {}
        Err(_) => {
            let ran = {
                let _turn = Turn::take();
                run_child(name, &[(ENV_CHILD, name)])
            };
            assert!(ran.success, "{name}: the child failed (killed at the limit: {})\n{}", ran.killed, ran.text);
            assert!(ran.text.contains("1 passed"), "{name}: the child ran no test\n{}", ran.text);
            if std::env::var_os("FT_SETTINGS_W_SHOW").is_some() {
                println!("{}", ran.text);
            }
            let st = station_of(&ran.text).expect("the child named its station");
            assert!(!desktop_left_in(&st), "{name}: the child's desktop outlived it");
        }
    }
}

macro_rules! isolated {
    ($($(#[$m:meta])* fn $name:ident() $body:block)*) => {
        $(
            $(#[$m])*
            #[test]
            fn $name() {
                isolated(stringify!($name), || $body)
            }
        )*
    };
}

// ------------------------------------------------------------------------------------------------- the window

thread_local! {
    /// The values in effect, as the app's session would hold them.
    static NOW: RefCell<Settings> = RefCell::new(Settings::default());
    /// Values applied by the hub, each one save.
    static APPLIED: Cell<usize> = const { Cell::new(0) };
}

fn now() -> Settings {
    NOW.with(|n| n.borrow().clone())
}

/// The hub as the app's: the values in effect from `NOW`, one apply per value, then the pages refreshed.
fn run() {
    settings::run_queue(
        || {},
        || Some(now()),
        |s| {
            NOW.with(|n| *n.borrow_mut() = s.clone());
            APPLIED.with(|a| a.set(a.get() + 1));
            settings::changed(&Current { launcher: s });
        },
    );
}

fn current() -> Option<Current> {
    Some(Current { launcher: now() })
}

/// A hand edit applied from outside, as the app's link would: the values change and the pages are told.
fn hand_edit(f: impl FnOnce(&mut Settings)) {
    NOW.with(|n| f(&mut n.borrow_mut()));
    settings::changed(&Current { launcher: now() });
}

fn dark() -> Palette {
    Palette {
        background: Rgb(0x20, 0x20, 0x20),
        text: Rgb(0xF2, 0xF2, 0xF2),
        secondary: Rgb(0xA8, 0xA8, 0xA8),
        mark: Rgb(0x60, 0xCD, 0xFF),
        selected_background: Rgb(0x3A, 0x3A, 0x3A),
        selected_text: Rgb(0xFF, 0xFF, 0xFF),
        border: Rgb(0x50, 0x50, 0x50),
        placeholder: Rgb(0x6A, 0x6A, 0x6A),
        warning: Rgb(0xFF, 0x99, 0x80),
    }
}

/// Opens the window with the default settings in the dark palette, makes it the thread's active window and puts the
/// focus on its first control, as activation would.
fn open() -> settings::Snapshot {
    NOW.with(|n| *n.borrow_mut() = Settings::default());
    APPLIED.with(|a| a.set(0));
    let look = Look { palette: dark(), work: RECT { left: 0, top: 0, right: 1920, bottom: 1040 }, dpi: 96 };
    let started = settings::start(look, Hooks { run, current });
    println!("start\t{started:?}");
    let s = settings::snapshot().expect("the window is up");
    // SAFETY: our own window, on this thread.
    unsafe {
        let _ = SetActiveWindow(s.hwnd);
        let _ = SetFocus(Some(s.position_list));
    }
    pump();
    s
}

/// The program's loop, until no message is left: the window's keys first, then translation and dispatch.
fn pump() {
    let mut msg = MSG::default();
    // SAFETY: this thread's messages.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if settings::pre_translate(&msg) {
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn focus() -> HWND {
    // SAFETY: a plain query.
    unsafe { GetFocus() }
}

/// A key press posted to the control with the focus, then pumped.
fn key(vk: u16) {
    // SAFETY: posting to our own control.
    unsafe {
        let _ = PostMessageW(Some(focus()), WM_KEYDOWN, WPARAM(usize::from(vk)), LPARAM(1));
        let _ = PostMessageW(Some(focus()), WM_KEYUP, WPARAM(usize::from(vk)), LPARAM(1 | (3 << 30)));
    }
    pump();
}

/// Text typed into the control with the focus, over its whole text, one character message at a time.
fn type_over(text: &str) {
    // SAFETY: messages to our own control.
    unsafe {
        SendMessageW(focus(), windows::Win32::UI::Controls::EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        for u in text.encode_utf16() {
            let _ = PostMessageW(Some(focus()), WM_CHAR, WPARAM(usize::from(u)), LPARAM(1));
        }
    }
    pump();
}

fn snap() -> settings::Snapshot {
    settings::snapshot().expect("the window is up")
}

// What the page host receives, recorded by a subclass the tests put on it.
thread_local! {
    static OLD_PROC: Cell<isize> = const { Cell::new(0) };
    static SEEN: RefCell<Vec<(u32, u32, HWND)>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn recording(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let code = if msg == WM_COMMAND { ((wp.0 >> 16) & 0xFFFF) as u32 } else { 0 };
    if matches!(msg, WM_COMMAND | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX) {
        SEEN.with(|s| s.borrow_mut().push((msg, code, HWND(lp.0 as *mut _))));
    }
    // SAFETY: the procedure this subclass replaced, with the message as it came.
    unsafe {
        let old: WNDPROC = std::mem::transmute(OLD_PROC.with(|o| o.get()));
        CallWindowProcW(old, hwnd, msg, wp, lp)
    }
}

fn record_host(host: HWND) {
    SEEN.with(|s| s.borrow_mut().clear());
    // SAFETY: subclassing our own window on this thread; the old procedure is kept for every call.
    unsafe {
        let old = SetWindowLongPtrW(host, GWLP_WNDPROC, recording as *const () as isize);
        OLD_PROC.with(|o| o.set(old));
    }
}

fn seen(msg: u32, code: Option<u32>, from: HWND) -> usize {
    SEEN.with(|s| s.borrow().iter().filter(|(m, c, h)| *m == msg && code.is_none_or(|x| x == *c) && *h == from).count())
}

fn msg_name(m: u32) -> &'static str {
    match m {
        WM_CTLCOLORSTATIC => "WM_CTLCOLORSTATIC",
        WM_CTLCOLORBTN => "WM_CTLCOLORBTN",
        WM_CTLCOLOREDIT => "WM_CTLCOLOREDIT",
        WM_CTLCOLORLISTBOX => "WM_CTLCOLORLISTBOX",
        _ => "other",
    }
}

/// The check box drawn into a memory bitmap through `WM_PRINT`; the share of bright pixels in its box, the square at
/// its left as high as the system's check mark.
fn bright_share_of_box(check: HWND) -> (f64, usize) {
    let mut r = RECT::default();
    // SAFETY: a memory DC and bitmap made, used and deleted here; our own control paints into it.
    unsafe {
        let _ = GetClientRect(check, &mut r);
        let (w, h) = (r.right, r.bottom);
        let screen: HDC = GetDC(Some(check));
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bmp.into());
        SendMessageW(check, WM_PRINT, Some(WPARAM(mem.0 as usize)), Some(LPARAM((PRF_CLIENT | PRF_ERASEBKGND | PRF_NONCLIENT) as isize)));
        let side = GetSystemMetrics(SM_CXMENUCHECK).max(13);
        let top = (h - side) / 2;
        let (mut bright, mut all) = (0usize, 0usize);
        for y in top.max(0)..(top + side).min(h) {
            for x in 0..side.min(w) {
                let c = GetPixel(mem, x, y).0;
                let (r, g, b) = (c & 0xFF, (c >> 8) & 0xFF, (c >> 16) & 0xFF);
                if 299 * r + 587 * g + 114 * b > 200_000 {
                    bright += 1;
                }
                all += 1;
            }
        }
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(Some(check), screen);
        (if all == 0 { 0.0 } else { bright as f64 / all as f64 }, all)
    }
}

// ------------------------------------------------------------------------------------------------- the tests

isolated! {
    /// 2.1 and section 15: Tab moves through the window's controls in the sketch's order and back to the page list,
    /// through `pre_translate` and the dialog manager. Enter and Esc on a list are taken and do nothing.
    fn the_tab_order_runs_through_pre_translate() {
        let s = open();
        assert_eq!(focus(), s.position_list, "the page's first control has the focus");
        let order = [s.retention_list, s.search_check, s.recents_check, s.pinned_field, s.recents_field, s.pages, s.position_list];
        for (i, want) in order.iter().enumerate() {
            key(VK_TAB.0);
            assert_eq!(focus(), *want, "Tab {} lands on the next control", i + 1);
        }
        key(VK_RETURN.0);
        key(VK_ESCAPE.0);
        assert_eq!(focus(), s.position_list);
        assert_eq!(now(), Settings::default(), "Enter and Esc on a list change nothing");
        assert!(snap().waiting.is_empty());
        println!("answer\ttab order: page list, 呼出位置, 输入保留时间, 搜索本机应用, 显示最近区, 固定区显示数量, 最近区显示数量, page list");
    }

    /// Section 15: a keyboard selection in an owner-drawn list sends `LBN_SELCHANGE`, and the choice is applied at
    /// once, one save per step.
    fn a_keyboard_selection_in_a_list_sends_lbn_selchange() {
        let s = open();
        record_host(s.host);
        key(VK_DOWN.0);
        let changes = seen(WM_COMMAND, Some(LBN_SELCHANGE), s.position_list);
        println!("answer\tLBN_SELCHANGE on Down in an owner-drawn list: {changes}");
        assert_eq!(changes, 1, "Down sends one LBN_SELCHANGE");
        assert_eq!(now().summon_position, ft_prefs_core::fields::POSITIONS[1]);
        assert_eq!(APPLIED.with(|a| a.get()), 1);
        assert_eq!(snap().position, Some(1));
    }

    /// Section 15: the window's own text write sends `EN_CHANGE` inside the call, and the flag around it keeps that
    /// from filling the typed slot: a refresh never makes a change.
    fn en_change_arrives_inside_the_windows_own_text_write() {
        let s = open();
        record_host(s.host);
        hand_edit(|n| n.pinned_limit = 33);
        let inside = seen(WM_COMMAND, Some(EN_CHANGE), s.pinned_field);
        println!("answer\tEN_CHANGE inside the window's own SetWindowTextW: {}", inside > 0);
        assert!(inside > 0, "EN_CHANGE came during the call");
        let t = snap();
        assert_eq!(t.pinned_text, "33");
        assert!(t.waiting.is_empty(), "the refresh made no change: {:?}", t.waiting);
        pump();
        assert_eq!(APPLIED.with(|a| a.get()), 0);
    }

    /// Section 8 and Q4: which colour message a classic check box sends its parent, and whether its box follows a
    /// dark palette, measured from a `WM_PRINT` of a classic box made here beside the page's own switch. Nothing on
    /// a desktop of a non-interactive station is visible, so a repaint paints nothing there; `WM_PRINT` paints. The box
    /// stays light, so the page ships owner-drawn switches (the ruling's fallback); the switch is measured the same
    /// way and must follow the palette.
    fn a_classic_check_box_is_light_in_dark_so_the_page_draws_switches() {
        let s = open();
        let mut r = RECT::default();
        // SAFETY: a classic check box made in our own page host, for this measure only, at the switch's size.
        let classic = unsafe {
            let _ = GetClientRect(s.search_check, &mut r);
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("BUTTON"),
                w!("classic"),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE((BS_AUTOCHECKBOX | BS_NOTIFY) as u32),
                0,
                0,
                r.right,
                r.bottom,
                Some(s.host),
                None,
                None,
                None,
            )
            .expect("a classic check box")
        };
        record_host(s.host);
        // SAFETY: repainting our own control now.
        let visible = unsafe {
            let _ = InvalidateRect(Some(classic), None, true);
            let _ = UpdateWindow(classic);
            IsWindowVisible(classic).as_bool()
        };
        pump();
        let kinds = |h: HWND| -> Vec<&str> {
            [WM_CTLCOLORSTATIC, WM_CTLCOLORBTN].into_iter().filter(|m| seen(*m, None, h) > 0).map(msg_name).collect()
        };
        let painted = kinds(classic);
        let (classic_share, pixels) = bright_share_of_box(classic);
        let printed = kinds(classic);
        println!("answer\tclassic check box colour message: on a repaint {painted:?} (visible {visible}); after WM_PRINT {printed:?}");
        println!("answer\tclassic check box: bright share of its box in the dark palette: {classic_share:.2} of {pixels} pixels");
        let (off, _) = bright_share_of_box(s.search_check);
        // SAFETY: the switch's own click, through its message.
        unsafe {
            SendMessageW(s.search_check, BM_CLICK, None, None);
        }
        pump();
        let (on, _) = bright_share_of_box(s.search_check);
        println!("answer\tswitch: bright share of the same square, off {off:.2}, on {on:.2}");
        assert!(off < 0.25 && on < 0.25, "the switch follows the dark palette: off {off:.2}, on {on:.2}");
        assert_eq!(now().search_local_apps, !Settings::default().search_local_apps, "the click turned the switch over");
    }

    /// Space on a switch turns it over and applies at once, as a click does.
    fn space_turns_a_switch_over() {
        let s = open();
        // SAFETY: our own control.
        unsafe {
            let _ = SetFocus(Some(s.recents_check));
        }
        key(VK_SPACE.0);
        assert_eq!(now().show_recents, !Settings::default().show_recents);
        assert_eq!(snap().show_recents, now().show_recents, "the switch shows the value in effect");
        key(VK_SPACE.0);
        assert_eq!(now().show_recents, Settings::default().show_recents);
        assert_eq!(APPLIED.with(|a| a.get()), 2);
    }

    /// REQ-404, REQ-405: Enter commits, leaving the field commits through the posted message, a refused value keeps
    /// the old one with the reason beside the field, Esc puts the shown value back, and ` 12 ` is saved as 12.
    fn the_number_fields_commit_refuse_and_revert() {
        let s = open();
        // SAFETY: our own control.
        unsafe {
            let _ = SetFocus(Some(s.pinned_field));
        }
        type_over("7");
        assert_eq!(snap().waiting.len(), 1, "typed text waits");
        key(VK_RETURN.0);
        assert_eq!(now().pinned_limit, 7);
        assert_eq!(focus(), s.pinned_field, "Enter keeps the focus");
        type_over("8");
        key(VK_TAB.0);
        assert_eq!(focus(), s.recents_field);
        assert_eq!(now().pinned_limit, 8, "leaving the field committed it");
        // SAFETY: our own control.
        unsafe {
            let _ = SetFocus(Some(s.pinned_field));
        }
        type_over("51");
        key(VK_RETURN.0);
        let t = snap();
        assert_eq!(now().pinned_limit, 8);
        assert_eq!(t.pinned_text, "8", "the field shows the value in effect");
        assert_eq!(t.reasons[0], "「51」超出范围，请填 1～50 的整数");
        type_over("a&b");
        key(VK_RETURN.0);
        assert_eq!(snap().reasons[0], "「a&b」不是整数，请填 1～50 的整数", "an & shows as typed");
        type_over("9");
        key(VK_ESCAPE.0);
        let t = snap();
        assert_eq!(t.pinned_text, "8", "Esc put the value in effect back");
        assert!(t.waiting.is_empty());
        type_over(" 12 ");
        key(VK_RETURN.0);
        let t = snap();
        assert_eq!((now().pinned_limit, t.pinned_text.as_str(), t.reasons[0].as_str()), (12, "12", ""), "a valid value clears the reason");
        assert_eq!(APPLIED.with(|a| a.get()), 3, "7, 8 and 12: one apply each");
    }

    /// REQ-406 and 5.5 row 1: a hand edit while a field holds typed text refreshes the other fields and leaves the
    /// typed text; the commit then lands over the hand edit.
    fn a_refresh_while_text_waits_keeps_the_typed_field() {
        let s = open();
        // SAFETY: our own control.
        unsafe {
            let _ = SetFocus(Some(s.pinned_field));
        }
        type_over("20");
        hand_edit(|n| {
            n.show_recents = false;
            n.pinned_limit = 30;
        });
        let t = snap();
        assert!(!t.show_recents, "the check box follows the hand edit");
        assert_eq!(t.pinned_text, "20", "the typed text stays");
        key(VK_RETURN.0);
        let n = now();
        assert_eq!((n.pinned_limit, n.show_recents), (20, false));
    }

    /// A check box applies at once; a number field left by clicking it runs first (FIFO).
    fn a_check_box_applies_at_once_after_the_field_left_for_it() {
        let s = open();
        // SAFETY: our own controls.
        unsafe {
            let _ = SetFocus(Some(s.recents_field));
        }
        type_over("5");
        // SAFETY: the button's own click, through its message; it takes the focus as a click would.
        unsafe {
            let _ = SetFocus(Some(s.search_check));
            SendMessageW(s.search_check, BM_CLICK, None, None);
        }
        pump();
        let n = now();
        assert_eq!((n.recents_limit, n.search_local_apps), (5, !Settings::default().search_local_apps));
        assert_eq!(APPLIED.with(|a| a.get()), 2);
    }

    /// 1.6 and Q6: a close with a refused value keeps the window open with the reason; a second close closes. The
    /// window counts as another window once up (D9) and holds its controls.
    fn a_close_with_a_refused_value_stays_open() {
        let s = open();
        assert!(settings::is_other(s.hwnd) && settings::holds(s.pinned_field));
        // SAFETY: our own control.
        unsafe {
            let _ = SetFocus(Some(s.pinned_field));
        }
        type_over("0");
        // SAFETY: our own window.
        unsafe {
            SendMessageW(s.hwnd, WM_CLOSE, None, None);
        }
        pump();
        // SAFETY: a plain query.
        assert!(unsafe { IsWindow(Some(s.hwnd)).as_bool() }, "the refusal keeps the window");
        assert_eq!(snap().reasons[0], "「0」超出范围，请填 1～50 的整数");
        // SAFETY: our own window.
        unsafe {
            SendMessageW(s.hwnd, WM_CLOSE, None, None);
        }
        pump();
        // SAFETY: a plain query.
        assert!(!unsafe { IsWindow(Some(s.hwnd)).as_bool() }, "a second close closes");
        assert!(settings::snapshot().is_none() && !settings::is_other(s.hwnd));
    }

    /// 1.5: `WM_DPICHANGED` applies the suggested rectangle and a font at the new DPI.
    fn a_dpi_change_applies_the_suggested_rectangle() {
        let s = open();
        assert_eq!(s.font_px, 15);
        let mut r = RECT::default();
        // SAFETY: a plain query; the rectangle lives on this stack for the whole send.
        unsafe {
            let _ = GetWindowRect(s.hwnd, &mut r);
            let want = RECT { left: r.left + 10, top: r.top + 10, right: r.left + 10 + (r.right - r.left) * 3 / 2, bottom: r.top + 10 + (r.bottom - r.top) * 3 / 2 };
            SendMessageW(s.hwnd, WM_DPICHANGED, Some(WPARAM(144 | (144 << 16))), Some(LPARAM(&want as *const RECT as isize)));
            let mut got = RECT::default();
            let _ = GetWindowRect(s.hwnd, &mut got);
            assert_eq!(got, want);
        }
        let t = snap();
        assert_eq!((t.dpi, t.font_px), (144, 23));
    }

    /// The child this test's parent runs with [`ENV_FORCE`] set: it opens the window and panics with it open.
    fn a_forced_failure_child() {
        if std::env::var_os(ENV_FORCE).is_some() {
            let s = open();
            println!("forced\t{}", s.hwnd.0 as usize);
            panic!("forced failure with the settings window open");
        }
    }
}

/// Condition (1) of the owner's approval: a child that panics with the window open still ends, and its private
/// desktop is gone once it has: the station guard released its handles while the panic unwound.
#[test]
fn a_failing_child_leaves_no_process_and_no_desktop() {
    if std::env::var_os(ENV_CHILD).is_some() {
        return;
    }
    let ran = {
        let _turn = Turn::take();
        run_child("a_forced_failure_child", &[(ENV_CHILD, "a_forced_failure_child"), (ENV_FORCE, "1")])
    };
    assert!(!ran.success && !ran.killed, "the child failed by itself, not at the limit\n{}", ran.text);
    assert!(ran.text.contains("forced failure with the settings window open"), "{}", ran.text);
    let st = station_of(&ran.text).expect("the child named its station");
    assert!(ran.text.contains("station released"), "the guard ran during the panic\n{}", ran.text);
    assert!(!desktop_left_in(&st), "the forced failure left its desktop behind");
}
