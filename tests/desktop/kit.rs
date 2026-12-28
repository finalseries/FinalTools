//! Desktop test helpers. Every launcher runs on a temporary data folder with injected source folders and the
//! hotkey Ctrl+Alt+Shift+F9; the foreground window and the pointer are put back when a test ends.
//!
//! Input is injected system-wide, so before every key it checks that the foreground window belongs to a process
//! this test drives (its launchers, the editor probe, or a probe copy in a test folder), and before every click
//! or drag that the window under the point does. When a check fails the test fails and nothing more is
//! injected. Every process a test starts is killed by a guard on every way out. File manager windows are
//! closed only when they were opened by the test and show one of its own folders, matched by full path.

use std::collections::BTreeMap;
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ft_launcher_core::persist::{encode_settings, SETTINGS_FILE};
use ft_launcher_core::settings::{Hotkey, Settings};
use ft_launcher_win::windows::core::{w, HSTRING, PCWSTR, PWSTR};
use ft_launcher_win::windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, POINT, WAIT_TIMEOUT, WPARAM};
use ft_launcher_win::windows::Win32::Graphics::Gdi::ClientToScreen;
use ft_launcher_win::windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use ft_launcher_win::windows::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
};
use ft_launcher_win::windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use ft_launcher_win::windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::*;
use ft_launcher_win::windows::Win32::UI::Shell::{AppVisibility, IAppVisibility};
use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::*;

pub const HOTKEY: Hotkey = Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: 0x78 };
/// The history hotkey of the tests, Ctrl+Alt+Shift+F11: an unusual chord, not the default Alt+Shift+V.
pub const HISTORY_HOTKEY: Hotkey = Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: 0x7A };
pub const WAIT: Duration = Duration::from_secs(5);
/// The class GPUI registers for its windows (`gpui_platform_windows` 0.3.0): the input window and the management centre.
pub const GPUI_CLASS: &str = "Zed::Window";

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

pub struct Serial {
    _lock: MutexGuard<'static, ()>,
}

impl Drop for Serial {
    fn drop(&mut self) {
        // Helpers launched indirectly have no ChildGuard. Retire them before releasing the desktop.
        allowed().clear();
    }
}

/// Desktop tests share one keyboard, pointer and foreground: they run one at a time. The test process sees
/// physical pixels, as the launcher does.
pub fn serial() -> Serial {
    static AWARE: std::sync::Once = std::sync::Once::new();
    AWARE.call_once(|| {
        // SAFETY: set once for the test process, before it creates any window.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
    });
    com();
    let guard = ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner());
    REFUSED.store(false, Ordering::SeqCst);
    Serial { _lock: guard }
}

pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(name: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let p = std::env::temp_dir().join(format!("ft-desktop-{name}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
    pub fn dir(&self, rel: &str) -> PathBuf {
        let p = self.0.join(rel);
        std::fs::create_dir_all(&p).unwrap();
        p
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// COM for the current thread, left when the thread ends: one initialisation, one matching uninitialisation.
struct ComThread(bool);

impl Drop for ComThread {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the successful initialisation of this thread.
            unsafe { CoUninitialize() };
        }
    }
}

thread_local! {
    // SAFETY: initialising COM once on this thread; balanced when the thread ends.
    static COM: ComThread = ComThread(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok());
}

pub fn com() {
    COM.with(|_| {});
}

/// A process started by a test, killed when this goes out of scope unless it has ended.
pub struct ChildGuard(pub Child);

impl ChildGuard {
    pub fn spawn(cmd: &mut Command) -> ChildGuard {
        let g = ChildGuard(cmd.spawn().unwrap());
        let handle = g.0.as_handle().try_clone_to_owned().expect("retain the test child");
        allowed().insert(g.0.id(), handle);
        g
    }

    /// Waits up to `within` for the process to end; its exit code, or `None` while it runs.
    pub fn wait_for(&mut self, within: Duration) -> Option<i32> {
        let end = Instant::now() + within;
        loop {
            if let Ok(Some(status)) = self.0.try_wait() {
                return status.code();
            }
            if Instant::now() >= end {
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        allowed().remove(&self.0.id());
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

// ------------------------------------------------------------------------------------------ input guard

// Retain the process object so its PID cannot be recycled while registered.
static ALLOWED: Mutex<BTreeMap<u32, OwnedHandle>> = Mutex::new(BTreeMap::new());
/// Single windows of another process this test drives: a file manager window it opened on its own folder.
static ALLOWED_WINDOWS: Mutex<Vec<isize>> = Mutex::new(Vec::new());
/// Set when a check failed: no more input is injected in this test.
static REFUSED: AtomicBool = AtomicBool::new(false);
/// The editor probe of the current desk, which a test may click to the front.
static DESK_EDITOR: AtomicIsize = AtomicIsize::new(0);

/// A copy of the probe executable at `path`, standing in for an installed app or for a program of the desk (a
/// full-screen program, a program on the do-not-summon list), told apart by its file name.
pub fn probe_copy(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_ft-probe"), path).unwrap();
}

fn allowed() -> MutexGuard<'static, BTreeMap<u32, OwnedHandle>> {
    ALLOWED.lock().unwrap_or_else(|p| p.into_inner())
}

/// A helper started by the launcher.
pub fn allow_process(pid: u32) {
    // SAFETY: transfer the newly opened handle to its sole owner.
    let handle = unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, false, pid).expect("open the test helper");
        OwnedHandle::from_raw_handle(process.0)
    };
    allowed().insert(pid, handle);
}

/// Only an unregistered process can fall back to the probe image check.
fn registered_process_alive(pid: u32) -> Option<bool> {
    allowed().get(&pid).map(|handle| {
        // SAFETY: the map lock keeps the handle open. Exit and wait errors both deny input.
        unsafe { WaitForSingleObject(HANDLE(handle.as_raw_handle()), 0) == WAIT_TIMEOUT }
    })
}

pub fn pid_of(h: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: plain query.
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
    }
    pid
}

pub fn image_of(pid: u32) -> Option<PathBuf> {
    // SAFETY: a limited query handle, closed below; the buffer outlives the call.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(h);
        ok.then(|| PathBuf::from(String::from_utf16_lossy(&buf[..n as usize])))
    }
}

/// Values from a person's screen while a test of 03's small tools runs: `Some` while its [`Withholding`] lives, with
/// the values it named. `None` for every other test, whose output is as it always was.
static WITHHELD: Mutex<Option<Vec<String>>> = Mutex::new(None);

/// Counts the guards installed. The foreground watcher notes the count it prepared an entry under, and an entry
/// prepared before the latest [`withhold`] is dropped, so a caption formatted without a guard never reaches a
/// guarded timeline.
static GUARDS: AtomicU64 = AtomicU64::new(0);

fn withholding() -> bool {
    WITHHELD.lock().unwrap_or_else(|p| p.into_inner()).is_some()
}

/// `text` with every withheld value, as written and as `Debug` escapes it, replaced; unchanged when nothing is
/// withheld.
pub fn redacted(text: &str) -> String {
    let Some(mut values) = WITHHELD.lock().unwrap_or_else(|p| p.into_inner()).clone() else { return text.to_string() };
    values.sort_by_key(|v| std::cmp::Reverse(v.len()));
    let mut out = text.to_string();
    for v in &values {
        out = out.replace(v.as_str(), "(withheld)");
        let escaped = v.escape_debug().to_string();
        if escaped != *v {
            out = out.replace(escaped.as_str(), "(withheld)");
        }
    }
    out
}

/// The launcher's log for a timeout message. While withholding, a line holding a notice (which can quote a path or
/// text) or a path is withheld; otherwise the log as it is.
fn launcher_log(path: &Path) -> String {
    let log = std::fs::read_to_string(path).unwrap_or_default();
    if !withholding() {
        return log;
    }
    let path_like = |l: &str| l.contains(":\\") || l.contains("\\\\");
    let lines: Vec<&str> = log.lines().map(|l| if l.contains("notice:") || path_like(l) { "(line withheld)" } else { l }).collect();
    redacted(&lines.join("\n"))
}

/// Whether `h` is 03's window info or one of its boxes: their text is a value of the window it describes.
fn in_window_info(h: HWND) -> bool {
    // SAFETY: plain query.
    let root = unsafe { GetAncestor(h, GA_ROOT) };
    class_of(if root.is_invalid() { h } else { root }) == ft_launcher_win::info::CLASS
}

/// A window for a failure message: handle, process id and image name, class, title, and whether it is shown.
pub fn describe_window(h: HWND) -> String {
    if h.is_invalid() {
        return "none".into();
    }
    let pid = pid_of(h);
    let image = image_of(pid).and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
    // Only a window this test drives is named by its title; another window's title stays private, and so does the
    // text of window info and its boxes, which holds another window's values. While withholding, no caption at all.
    let title = if !driven(h) {
        "(not shown: not a test window)".into()
    } else if withholding() {
        "(withheld)".into()
    } else if in_window_info(h) {
        "(withheld: window info's text)".into()
    } else {
        format!("{:?}", title_of(h))
    };
    redacted(&format!("{:?} pid {pid} {image} class {:?} title {title} shown {}", h.0, class_of(h), is_shown(h)))
}

/// What the desk looks like now, for a failure message: the foreground window and the window under the pointer.
pub fn desk_report() -> String {
    let mut p = POINT::default();
    // SAFETY: plain query.
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    redacted(&format!(
        "foreground: {}; pointer at ({}, {}) over: {}",
        describe_window(foreground()),
        p.x,
        p.y,
        describe_window(window_at(p.x, p.y))
    ))
}

/// Whether a window belongs to a process this test drives: one it registered, or a probe copy in one of the
/// test folders (an app the launcher opened).
pub fn driven(h: HWND) -> bool {
    if h.is_invalid() {
        return false;
    }
    // SAFETY: plain query.
    let root = unsafe { GetAncestor(h, GA_ROOT) };
    let root = if root.is_invalid() { h } else { root };
    let pid = pid_of(root);
    if let Some(alive) = registered_process_alive(pid) {
        return alive;
    }
    if ALLOWED_WINDOWS.lock().unwrap_or_else(|p| p.into_inner()).contains(&(root.0 as isize)) {
        return true;
    }
    let temp = std::env::temp_dir().to_string_lossy().to_lowercase();
    image_of(pid).is_some_and(|p| {
        let p = p.to_string_lossy().to_lowercase();
        p.starts_with(&temp) && p.contains("ft-desktop-")
    })
}

fn refuse(what: &str, h: HWND) -> ! {
    REFUSED.store(true, Ordering::SeqCst);
    panic!(
        "{what}: the window is {}, not one this test drives; no input was injected, and none will be
{}
timeline:
{}",
        describe_window(h),
        person_report(),
        timeline()
    );
}

/// Before a key: the foreground window is one this test drives.
fn check_keys() {
    assert!(!REFUSED.load(Ordering::SeqCst), "an earlier check refused input; nothing more is injected");
    let fg = foreground();
    if !driven(fg) {
        refuse("before a key", fg);
    }
}

pub fn window_at(x: i32, y: i32) -> HWND {
    // SAFETY: plain query.
    unsafe { WindowFromPoint(POINT { x, y }) }
}

/// Before a click or drag: the window under the point is one this test drives.
fn check_point(x: i32, y: i32) {
    assert!(!REFUSED.load(Ordering::SeqCst), "an earlier check refused input; nothing more is injected");
    let h = window_at(x, y);
    if !driven(h) {
        refuse("before a click", h);
    }
}

// ------------------------------------------------------------------------------------------------ watch

/// What happened on the desk since the current desk was set up, for failure messages: every foreground change,
/// every key and button event with whether it was injected or came from a person's device, and the kit's own
/// steps. Recorded by a thread of this process with out-of-context hooks; nothing here changes any input.
static TIMELINE: Mutex<Vec<String>> = Mutex::new(Vec::new());
static TIMELINE_START: Mutex<Option<Instant>> = Mutex::new(None);
static PHYSICAL_MOVE_AT: Mutex<Option<Instant>> = Mutex::new(None);

/// Input from a person's own keyboard and mouse since the current desk was set up, and what they hold now.
struct Person {
    events: u32,
    keys: u32,
    first_ms: Option<u128>,
    last: Option<Instant>,
    /// The keys a person holds down now, by virtual key; kept in memory only, never written anywhere.
    keys_down: Vec<u32>,
    /// The mouse buttons a person holds down now, one bit per button message pair.
    buttons_down: u32,
}

static PERSON: Mutex<Person> = Mutex::new(Person { events: 0, keys: 0, first_ms: None, last: None, keys_down: Vec::new(), buttons_down: 0 });

fn since_start_ms() -> u128 {
    TIMELINE_START.lock().unwrap_or_else(|p| p.into_inner()).map_or(0, |t| t.elapsed().as_millis())
}

/// What a person's device just did.
enum Held {
    Nothing,
    Key { vk: u32, down: bool },
    Button { bit: u32, down: bool },
}

/// Counts one event from a person's device and keeps what they hold down.
fn person_input(key: bool, held: Held) {
    let at = since_start_ms();
    let mut p = PERSON.lock().unwrap_or_else(|p| p.into_inner());
    p.events += 1;
    p.keys += u32::from(key);
    p.first_ms.get_or_insert(at);
    p.last = Some(Instant::now());
    match held {
        Held::Nothing => {}
        Held::Key { vk, down: true } => {
            if !p.keys_down.contains(&vk) {
                p.keys_down.push(vk);
            }
        }
        Held::Key { vk, down: false } => p.keys_down.retain(|k| *k != vk),
        Held::Button { bit, down: true } => p.buttons_down |= bit,
        Held::Button { bit, down: false } => p.buttons_down &= !bit,
    }
}

/// How long a person must have left the keyboard and mouse alone before the kit injects anything.
const QUIET: Duration = Duration::from_millis(1500);
/// How long the kit waits for that before it gives up.
const QUIET_WAIT: Duration = Duration::from_secs(300);

/// Waits until a person has left the keyboard and mouse alone for [`QUIET`] and holds no key or button, so
/// the test's injected input does not interleave with theirs (a person's pointer move between the kit's
/// pointer placement and its click sent the click to another window). Fails the test, injecting nothing
/// more, when that does not happen within [`QUIET_WAIT`].
pub fn quiet_desk() {
    start_watch();
    let started = Instant::now();
    let mut said = false;
    loop {
        let busy = {
            let p = PERSON.lock().unwrap_or_else(|p| p.into_inner());
            !p.keys_down.is_empty() || p.buttons_down != 0 || p.last.is_some_and(|t| t.elapsed() < QUIET)
        };
        if !busy {
            if said {
                note(&format!("kit: the desk is quiet after {} ms", started.elapsed().as_millis()));
            }
            return;
        }
        if !said {
            note("kit: a person is using the keyboard or mouse; waiting until they stop");
            said = true;
        }
        if started.elapsed() > QUIET_WAIT {
            REFUSED.store(true, Ordering::SeqCst);
            panic!("a person kept using the keyboard or mouse for {QUIET_WAIT:?}; nothing more is injected\ntimeline:\n{}", timeline());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Keys the test has pressed and not yet released: no waiting in the middle of its own chord.
static KIT_HELD: Mutex<Vec<u16>> = Mutex::new(Vec::new());

/// For a failure message: whether a person used the keyboard or mouse during this test.
pub fn person_report() -> String {
    let p = PERSON.lock().unwrap_or_else(|p| p.into_inner());
    match p.first_ms {
        None => "No input from a person's keyboard or mouse during this test.".into(),
        Some(first) => format!(
            "A PERSON used the keyboard or mouse during this test: {} events ({} of them keys), the first at +{first} ms. A person's input and the test's injected input share one keyboard state, one pointer and one foreground; see the timeline.",
            p.events, p.keys
        ),
    }
}

/// Whether a person typed during this test: then text the launcher shows may be theirs, and is not printed.
pub fn person_typed() -> bool {
    PERSON.lock().unwrap_or_else(|p| p.into_inner()).keys > 0
}

pub fn note(what: &str) {
    note_prepared(None, what);
}

/// Appends `what` unless it was prepared under a guard count (`prepared`) that is no longer the current one. The
/// count is read under the timeline's lock, so a [`withhold`] either clears the entry or makes it stale.
fn note_prepared(prepared: Option<u64>, what: &str) {
    let ms = since_start_ms();
    let mut t = TIMELINE.lock().unwrap_or_else(|p| p.into_inner());
    if prepared.is_some_and(|g| g != GUARDS.load(Ordering::SeqCst)) {
        return;
    }
    if t.len() < 2000 {
        t.push(format!("+{ms:>6} ms {what}"));
    }
}

/// The recorded timeline, one event per line.
pub fn timeline() -> String {
    redacted(&TIMELINE.lock().unwrap_or_else(|p| p.into_inner()).join("
"))
}

fn restart_timeline() {
    start_watch();
    *TIMELINE_START.lock().unwrap_or_else(|p| p.into_inner()) = Some(Instant::now());
    TIMELINE.lock().unwrap_or_else(|p| p.into_inner()).clear();
    let mut p = PERSON.lock().unwrap_or_else(|p| p.into_inner());
    (p.events, p.keys, p.first_ms) = (0, 0, None);
}

unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, hwnd: HWND, _: i32, _: i32, _: u32, _: u32) {
    // The count is read before the description is formatted: a guard installed in between makes the entry stale.
    let guards = GUARDS.load(Ordering::SeqCst);
    note_prepared(Some(guards), &format!("foreground -> {}", describe_window(hwnd)));
}

unsafe extern "system" fn on_key(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: the system passes a KBDLLHOOKSTRUCT for this hook.
        let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        let dir = if matches!(wp.0 as u32, WM_KEYUP | WM_SYSKEYUP) { "up" } else { "down" };
        if k.flags.0 & LLKHF_INJECTED.0 != 0 {
            note(&format!("key injected vk {:#04x} scan {:#x} {dir}", k.vkCode, k.scanCode));
        } else {
            // Which key a person pressed is not recorded, only that one was.
            person_input(true, Held::Key { vk: k.vkCode, down: dir == "down" });
            note(&format!("key PHYSICAL {dir}"));
        }
    }
    // SAFETY: passing the event on unchanged.
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

unsafe extern "system" fn on_mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: the system passes an MSLLHOOKSTRUCT for this hook.
        let m = unsafe { &*(lp.0 as *const MSLLHOOKSTRUCT) };
        let injected = m.flags & LLMHF_INJECTED != 0;
        let msg = wp.0 as u32;
        if msg == WM_MOUSEMOVE {
            if !injected {
                person_input(false, Held::Nothing);
                let mut at = PHYSICAL_MOVE_AT.lock().unwrap_or_else(|p| p.into_inner());
                if at.is_none_or(|t| t.elapsed() > Duration::from_millis(250)) {
                    *at = Some(Instant::now());
                    drop(at);
                    note(&format!("pointer PHYSICAL move to ({}, {})", m.pt.x, m.pt.y));
                }
            }
        } else {
            let source = if injected { "injected" } else { "PHYSICAL" };
            if !injected {
                let held = match msg {
                    WM_LBUTTONDOWN => Held::Button { bit: 1, down: true },
                    WM_LBUTTONUP => Held::Button { bit: 1, down: false },
                    WM_RBUTTONDOWN => Held::Button { bit: 2, down: true },
                    WM_RBUTTONUP => Held::Button { bit: 2, down: false },
                    WM_MBUTTONDOWN => Held::Button { bit: 4, down: true },
                    WM_MBUTTONUP => Held::Button { bit: 4, down: false },
                    WM_XBUTTONDOWN => Held::Button { bit: 8, down: true },
                    WM_XBUTTONUP => Held::Button { bit: 8, down: false },
                    _ => Held::Nothing,
                };
                person_input(false, held);
            }
            note(&format!("button {source} message {msg:#x} at ({}, {})", m.pt.x, m.pt.y));
        }
    }
    // SAFETY: passing the event on unchanged.
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

type WatchReady = SyncSender<Result<(), String>>;

fn confirm_watch(
    tx: WatchReady,
    keyboard: &ft_launcher_win::windows::core::Result<HHOOK>,
    mouse: &ft_launcher_win::windows::core::Result<HHOOK>,
) -> bool {
    let status = match (keyboard, mouse) {
        (Err(e), _) => Err(format!("keyboard hook: {e}")),
        (_, Err(e)) => Err(format!("mouse hook: {e}")),
        (Ok(_), Ok(_)) => Ok(()),
    };
    let installed = status.is_ok();
    tx.send(status).is_ok() && installed
}

fn watch(tx: WatchReady) {
    // SAFETY: this thread owns the hooks and removes them even after a partial or late start.
    unsafe {
        let foreground = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT);
        let keyboard = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0);
        let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), None, 0);
        if confirm_watch(tx, &keyboard, &mouse) {
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if !foreground.is_invalid() {
            let _ = UnhookWinEvent(foreground);
        }
        if let Ok(hook) = mouse {
            let _ = UnhookWindowsHookEx(hook);
        }
        if let Ok(hook) = keyboard {
            let _ = UnhookWindowsHookEx(hook);
        }
    }
}

fn launch_watch(within: Duration, run: impl FnOnce(WatchReady) + Send + 'static) -> Result<JoinHandle<()>, String> {
    // A late sender must see the receiver disappear instead of starting an unattended message loop.
    let (tx, rx) = sync_channel(0);
    let thread = std::thread::spawn(move || run(tx));
    rx.recv_timeout(within).map_err(|e| format!("startup: {e}"))??;
    Ok(thread)
}

fn watch_status(worker: &Result<JoinHandle<()>, String>) -> Result<(), &str> {
    match worker {
        Ok(thread) if !thread.is_finished() => Ok(()),
        Ok(_) => Err("thread exited"),
        Err(e) => Err(e),
    }
}

/// A failed start stays failed across tests, even when serial() resets REFUSED.
fn start_watch() {
    static WATCH: OnceLock<Result<JoinHandle<()>, String>> = OnceLock::new();
    if let Err(reason) = watch_status(WATCH.get_or_init(|| launch_watch(Duration::from_secs(2), watch))) {
        REFUSED.store(true, Ordering::SeqCst);
        panic!("desktop input monitor unavailable ({reason}); refusing input");
    }
}

#[cfg(test)]
mod guard_tests {
    use super::*;
    use ft_launcher_win::windows::Win32::Foundation::E_FAIL;
    use ft_launcher_win::windows::Win32::System::Threading::CREATE_NO_WINDOW;
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;

    #[test]
    fn child_exit_denies_input_before_the_guard_drops() {
        let _one = serial();
        let mut child = ChildGuard::spawn(
            Command::new("cmd").args(["/d", "/c", "set /p x="]).creation_flags(CREATE_NO_WINDOW.0).stdin(Stdio::piped()),
        );
        let pid = child.0.id();
        assert_eq!(registered_process_alive(pid), Some(true));
        drop(child.0.stdin.take());
        assert!(child.wait_for(WAIT).is_some());
        assert_eq!(registered_process_alive(pid), Some(false));
        drop(child);
        assert_eq!(registered_process_alive(pid), None);
    }

    #[test]
    fn helper_permission_ends_with_the_case_even_if_the_process_lives() {
        let pid = std::process::id();
        {
            let _one = serial();
            allow_process(pid);
            assert_eq!(registered_process_alive(pid), Some(true));
        }
        let _next = serial();
        assert_eq!(registered_process_alive(pid), None);
    }

    #[test]
    fn either_missing_hook_prevents_startup() {
        for missing in ["keyboard", "mouse"] {
            let worker = launch_watch(WAIT, move |tx| {
                let failed = Err(ft_launcher_win::windows::core::Error::from_hresult(E_FAIL));
                let installed = Ok(HHOOK::default());
                if missing == "keyboard" {
                    confirm_watch(tx, &failed, &installed);
                } else {
                    confirm_watch(tx, &installed, &failed);
                }
            });
            assert!(watch_status(&worker).unwrap_err().contains(missing));
        }
    }

    #[test]
    fn timeout_rejects_a_late_start() {
        let (release, wait) = sync_channel(0);
        let (result, late) = sync_channel(0);
        let worker = launch_watch(Duration::ZERO, move |tx| {
            wait.recv().unwrap();
            result.send(confirm_watch(tx, &Ok(HHOOK::default()), &Ok(HHOOK::default()))).unwrap();
        });
        assert!(worker.is_err());
        release.send(()).unwrap();
        assert!(!late.recv_timeout(WAIT).unwrap());
    }

    #[test]
    fn only_a_ready_and_running_monitor_can_pass() {
        assert!(launch_watch(WAIT, drop).is_err());
        let (stop, wait) = sync_channel(0);
        let worker = launch_watch(WAIT, move |tx| {
            if confirm_watch(tx, &Ok(HHOOK::default()), &Ok(HHOOK::default())) {
                wait.recv().unwrap();
            }
        });
        assert_eq!(watch_status(&worker), Ok(()));
        stop.send(()).unwrap();
        assert!(wait_until(WAIT, || watch_status(&worker).is_err()));
        worker.unwrap().join().unwrap();
    }
}

/// The key [`Rival`] keeps, 0 while there is none, and the presses it kept.
static RIVAL_KEY: AtomicU64 = AtomicU64::new(0);
static RIVAL_KEPT: AtomicU64 = AtomicU64::new(0);

/// Another program's keyboard hook that keeps one key from everyone whose hook is not before it.
pub struct Rival {
    thread: u32,
}

unsafe extern "system" fn on_rival_key(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: the system passes a KBDLLHOOKSTRUCT for this hook.
        let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        if u64::from(k.vkCode) == RIVAL_KEY.load(Ordering::SeqCst) {
            RIVAL_KEPT.fetch_add(1, Ordering::SeqCst);
            return LRESULT(1);
        }
    }
    // SAFETY: passing the event on unchanged.
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

impl Rival {
    pub fn start(vk: VIRTUAL_KEY) -> Rival {
        RIVAL_KEPT.store(0, Ordering::SeqCst);
        RIVAL_KEY.store(u64::from(vk.0), Ordering::SeqCst);
        Rival { thread: hook_until_told(on_rival_key) }
    }

    /// The key's events it kept.
    pub fn kept(&self) -> u64 {
        RIVAL_KEPT.load(Ordering::SeqCst)
    }
}

impl Drop for Rival {
    fn drop(&mut self) {
        RIVAL_KEY.store(0, Ordering::SeqCst);
        // SAFETY: a message with no pointers to a thread this value started.
        let _ = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}

/// The events that came to [`WinKeysToSystem`], by virtual key and whether it is a release, for failure messages.
static WIN_KEYS_SEEN: Mutex<Vec<(u32, bool)>> = Mutex::new(Vec::new());

/// The Win keys the test puts in go to the system past the hooks that were in before this one: another program of the desk may use
/// the Win key itself, and Start would then stay closed whatever the launcher does. A launcher started after it is asked first,
/// as at any desk. A person's own keys go the way they always did.
pub struct WinKeysToSystem {
    thread: u32,
}

unsafe extern "system" fn on_win_key(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: the system passes a KBDLLHOOKSTRUCT for this hook.
        let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        if k.flags.contains(LLKHF_INJECTED) && k.vkCode == 0xFF && k.dwExtraInfo == 0 {
            // Neither the test's nor the launcher's: another program that goes before this hook meanwhile puts it in while Win is
            // down, and keeps Start closed with it.
            return LRESULT(1);
        }
        if k.flags.contains(LLKHF_INJECTED) && [VK_LWIN.0, VK_RWIN.0, ft_launcher_win::wintap::MASK].map(u32::from).contains(&k.vkCode) {
            // Not handed on to the next hook, and not kept from the system.
            WIN_KEYS_SEEN.lock().unwrap_or_else(|p| p.into_inner()).push((k.vkCode, k.flags.contains(LLKHF_UP)));
            return LRESULT(0);
        }
    }
    // SAFETY: passing the event on unchanged.
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

impl WinKeysToSystem {
    pub fn start() -> WinKeysToSystem {
        WinKeysToSystem { thread: hook_until_told(on_win_key) }
    }
}

impl Drop for WinKeysToSystem {
    fn drop(&mut self) {
        // SAFETY: a message with no pointers to a thread this value started.
        let _ = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}

/// A keyboard hook on a thread of its own, in until that thread gets WM_QUIT.
fn hook_until_told(on_key: unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT) -> u32 {
    // Handed over from hand to hand: with nobody there to take it, and to end it later, the hook does not stay.
    let (tx, rx) = std::sync::mpsc::sync_channel(0);
    std::thread::spawn(move || {
        // SAFETY: a hook owned by this thread, which pumps messages for it until it is told to end.
        unsafe {
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0).expect("the test's hook");
            let mut msg = MSG::default();
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            if tx.send(GetCurrentThreadId()).is_ok() {
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
            }
            let _ = UnhookWindowsHookEx(hook);
        }
    });
    rx.recv_timeout(Duration::from_secs(2)).expect("the test's hook is in")
}

// ------------------------------------------------------------------------------------------------ input

pub fn key_input(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: 0 } },
    }
}

pub fn unicode_input(u: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: u,
                dwFlags: if up { KEYEVENTF_UNICODE | KEYEVENTF_KEYUP } else { KEYEVENTF_UNICODE },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Injects `inputs`; returns how many events Windows accepted.
fn send_raw(inputs: &[INPUT]) -> u32 {
    start_watch();
    // SAFETY: injecting input structures built here.
    let n = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    if n as usize != inputs.len() {
        note(&format!("SendInput injected {n} of {} events", inputs.len()));
    }
    n
}

/// Keys, after a quiet desk (unless the test is in the middle of its own chord) and checking the foreground
/// window.
pub fn send_keys(inputs: &[INPUT]) {
    if KIT_HELD.lock().unwrap_or_else(|p| p.into_inner()).is_empty() {
        quiet_desk();
    }
    check_keys();
    send_raw(inputs);
    let mut held = KIT_HELD.lock().unwrap_or_else(|p| p.into_inner());
    for i in inputs {
        // SAFETY: every input this kit builds for keys is a keyboard input.
        let ki = unsafe { i.Anonymous.ki };
        if i.r#type != INPUT_KEYBOARD || ki.dwFlags.contains(KEYEVENTF_UNICODE) {
            continue;
        }
        if ki.dwFlags.contains(KEYEVENTF_KEYUP) {
            held.retain(|v| *v != ki.wVk.0);
        } else if !held.contains(&ki.wVk.0) {
            held.push(ki.wVk.0);
        }
    }
}

const MODIFIERS: [VIRTUAL_KEY; 3] = [VK_CONTROL, VK_MENU, VK_SHIFT];

/// Ctrl+Alt+Shift with `vk`, paced like a person presses it; returns right after the last key is released.
fn chord_keys(vk: VIRTUAL_KEY) {
    note(&format!("kit: chord Ctrl+Alt+Shift+{:#04x}, foreground {}", vk.0, describe_window(foreground())));
    let mut down: Vec<INPUT> = MODIFIERS.iter().map(|m| key_input(*m, false)).collect();
    down.push(key_input(vk, false));
    send_keys(&down);
    std::thread::sleep(Duration::from_millis(30));
    send_keys(&[key_input(vk, true)]);
    std::thread::sleep(Duration::from_millis(10));
    let up: Vec<INPUT> = MODIFIERS.iter().map(|m| key_input(*m, true)).collect();
    send_keys(&up);
}

/// The test hotkey, paced like a person presses it.
pub fn hotkey() {
    chord_keys(VK_F9);
    std::thread::sleep(Duration::from_millis(30));
}

/// Another Ctrl+Alt+Shift chord (a changed hotkey).
pub fn hotkey_with(vk: VIRTUAL_KEY) {
    chord_keys(vk);
    std::thread::sleep(Duration::from_millis(30));
}

pub fn press(vk: VIRTUAL_KEY) {
    tap(vk);
    std::thread::sleep(Duration::from_millis(30));
}

/// A Win key pressed and let go, paced like a person does it.
pub fn win_tap(vk: VIRTUAL_KEY) {
    send_keys(&[key_input(vk, false)]);
    std::thread::sleep(Duration::from_millis(30));
    send_keys(&[key_input(vk, true)]);
    std::thread::sleep(Duration::from_millis(30));
}

/// The Start menu is open.
pub fn start_open() -> bool {
    com();
    // SAFETY: a system object asked one question; COM is initialised on this thread.
    let open = unsafe { CoCreateInstance::<_, IAppVisibility>(&AppVisibility, None, CLSCTX_INPROC_SERVER).and_then(|v| v.IsLauncherVisible()) };
    open.expect("whether Start is open").as_bool()
}

/// Start opened, and Esc closes it again: `h`, a window of this test's, is in front once more. Esc goes in only while Start is open
/// with the foreground.
pub fn start_opened(what: &str, h: HWND) {
    let in_front = || image_of(pid_of(foreground())).and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase())).is_some_and(|n| n == "searchhost.exe" || n == "startmenuexperiencehost.exe");
    assert!(wait_until(WAIT, || start_open() && in_front()), "{what}: Start opens; {}; the Win keys that came to the test's hook: {:x?}", desk_report(), WIN_KEYS_SEEN.lock().unwrap_or_else(|p| p.into_inner()));
    // Its window stays over the desk while it fades.
    let mut p = POINT { x: 200, y: 100 };
    // SAFETY: plain conversion.
    let _ = unsafe { ClientToScreen(h, &mut p) };
    // Once more where the first came too early in its opening for it to take.
    let closed = (0..3).any(|_| {
        if start_open() && in_front() {
            send_raw(&[key_input(VK_ESCAPE, false), key_input(VK_ESCAPE, true)]);
        }
        wait_until(Duration::from_millis(1500), || !start_open() && foreground() == h && driven(window_at(p.x, p.y)))
    });
    assert!(closed, "Start closed again; {}", desk_report());
}

/// Start does not open: watched for as long as it may take to come up.
pub fn start_stays_closed(what: &str) {
    assert!(!wait_until(Duration::from_millis(1200), start_open), "{what}: Start stays closed; {}", desk_report());
}

/// One key, returning as soon as it is injected.
pub fn tap(vk: VIRTUAL_KEY) {
    send_keys(&[key_input(vk, false), key_input(vk, true)]);
}

/// Text as Unicode characters, paced.
pub fn type_text(s: &str) {
    for u in s.encode_utf16() {
        send_keys(&[unicode_input(u, false), unicode_input(u, true)]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn mouse(flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

/// A button event that first moves the pointer to the screen point (x, y). Sent in one `SendInput` batch,
/// nothing a person does with their mouse can come between the move and the button: the system does not
/// intersperse other input with a batch.
fn mouse_at(x: i32, y: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    // SAFETY: plain queries.
    let (left, top, width, height) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
            GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
        )
    };
    // The smallest normalised value whose pixel is the wanted one.
    let norm = |v: i32, origin: i32, size: i32| (((i64::from(v - origin) << 16) + i64::from(size) - 1) / i64::from(size)) as i32;
    let mut i = mouse(flags | MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK);
    i.Anonymous.mi.dx = norm(x, left, width);
    i.Anonymous.mi.dy = norm(y, top, height);
    i
}

/// The pointer to (x, y), with no press.
pub fn point_at(x: i32, y: i32) {
    quiet_desk();
    send_raw(&[mouse_at(x, y, MOUSE_EVENT_FLAGS(0))]);
    std::thread::sleep(Duration::from_millis(30));
}

pub fn click_at(x: i32, y: i32, right: bool) {
    quiet_desk();
    note(&format!("kit: click at ({x}, {y}) over {}", describe_window(window_at(x, y))));
    check_point(x, y);
    // SAFETY: moving the pointer.
    unsafe {
        let _ = SetCursorPos(x, y);
    }
    std::thread::sleep(Duration::from_millis(30));
    check_point(x, y);
    if right {
        send_raw(&[mouse_at(x, y, MOUSEEVENTF_RIGHTDOWN), mouse_at(x, y, MOUSEEVENTF_RIGHTUP)]);
    } else {
        send_raw(&[mouse_at(x, y, MOUSEEVENTF_LEFTDOWN), mouse_at(x, y, MOUSEEVENTF_LEFTUP)]);
    }
    std::thread::sleep(Duration::from_millis(50));
}

pub fn click_client(hwnd: HWND, x: i32, y: i32, right: bool) {
    let mut p = POINT { x, y };
    // SAFETY: plain conversion.
    unsafe {
        let _ = ClientToScreen(hwnd, &mut p);
    }
    click_at(p.x, p.y, right);
}

// ---------------------------------------------------------------------------------------------- windows

pub fn foreground() -> HWND {
    // SAFETY: plain query.
    unsafe { GetForegroundWindow() }
}

pub fn find(class: &str, title: &str) -> Option<HWND> {
    // SAFETY: plain query.
    unsafe { FindWindowW(&HSTRING::from(class), &HSTRING::from(title)).ok().filter(|h| !h.is_invalid()) }
}

pub fn title_of(h: HWND) -> String {
    let mut buf = [0u16; 512];
    // SAFETY: the buffer outlives the call.
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

pub fn class_of(h: HWND) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: the buffer outlives the call.
    let n = unsafe { GetClassNameW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

pub fn edit_of(top: HWND) -> HWND {
    // SAFETY: plain query.
    unsafe { FindWindowExW(Some(top), None, w!("EDIT"), PCWSTR::null()).unwrap_or_default() }
}

pub fn close(h: HWND) {
    // SAFETY: asking a window to close.
    unsafe {
        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

pub fn is_shown(h: HWND) -> bool {
    // SAFETY: plain query.
    unsafe { IsWindowVisible(h).as_bool() }
}

pub fn wait_until(within: Duration, mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + within;
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    f()
}

/// Sends a message to a window and waits for its answer, at most a few seconds.
pub fn send_to(h: HWND, msg: u32, wp: usize) -> isize {
    let mut out = 0usize;
    // SAFETY: a message to a window of a process this test started; the result is ours.
    unsafe {
        let _ = SendMessageTimeoutW(h, msg, WPARAM(wp), LPARAM(0), SMTO_ABORTIFHUNG, 5_000, Some(&mut out));
    }
    out as isize
}

/// Top-level windows of a class whose title contains `part`.
pub fn windows_of(class: &str, part: &str) -> Vec<HWND> {
    struct Find<'a> {
        class: &'a str,
        part: &'a str,
        out: Vec<HWND>,
    }
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> ft_launcher_win::windows::core::BOOL {
        // SAFETY: `l` is the address of the `Find` below, alive for the whole enumeration.
        let f = unsafe { &mut *(l.0 as *mut Find) };
        if class_of(h) == f.class && title_of(h).contains(f.part) {
            f.out.push(h);
        }
        true.into()
    }
    let mut f = Find { class, part, out: Vec::new() };
    // SAFETY: the callback only reads window facts and pushes into `f`.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut f as *mut _ as isize));
    }
    f.out
}

/// Top-level windows of a class that belong to a process.
pub fn windows_of_process(class: &str, pid: u32) -> Vec<HWND> {
    windows_of(class, "").into_iter().filter(|h| pid_of(*h) == pid).collect()
}

// ---------------------------------------------------------------------------------------- file manager

// ------------------------------------------------------------------------------------------------ desk

/// The desk a test works on: an editor probe in front, and on drop the operator's foreground window and
/// pointer put back.
pub struct Desk {
    saved_window: HWND,
    saved_pointer: POINT,
    _editor_child: ChildGuard,
    pub editor: HWND,
}

impl Desk {
    pub fn new() -> Desk {
        let mut saved_pointer = POINT::default();
        // SAFETY: plain query.
        unsafe {
            let _ = GetCursorPos(&mut saved_pointer);
        }
        let saved_window = foreground();
        restart_timeline();
        note(&format!("desk: foreground {}", describe_window(saved_window)));
        let title = format!("ft-probe editor {}", std::process::id());
        // Guarded from the start: a failed wait below still ends the editor.
        let editor_child = ChildGuard::spawn(Command::new(env!("CARGO_BIN_EXE_ft-probe")).args(["editor", &title, "120", "120"]));
        let mut editor = HWND::default();
        assert!(
            wait_until(WAIT, || {
                editor = find("FtProbe", &title).unwrap_or_default();
                !editor.is_invalid() && !edit_of(editor).is_invalid()
            }),
            "the editor probe window"
        );
        DESK_EDITOR.store(editor.0 as isize, Ordering::SeqCst);
        let desk = Desk { saved_window, saved_pointer, _editor_child: editor_child, editor };
        desk.focus_editor();
        desk
    }

    /// Clicks the editor to the front.
    pub fn focus_editor(&self) {
        click_client(self.editor, 200, 100, false);
        assert!(
            wait_until(WAIT, || foreground() == self.editor),
            "the editor probe in front; {}
editor {}; {}
timeline:
{}",
            person_report(),
            describe_window(self.editor),
            desk_report(),
            timeline()
        );
    }

}

/// Brings the current desk's editor to the front when the foreground is not a window the test drives.
pub fn front_editor_if_needed() {
    if driven(foreground()) {
        return;
    }
    let editor = HWND(DESK_EDITOR.load(Ordering::SeqCst) as *mut _);
    if !editor.is_invalid() {
        note("kit: the foreground is not driven; clicking the editor");
        click_client(editor, 200, 100, false);
        let front = wait_until(WAIT, || foreground() == editor);
        note(&format!("kit: editor in front {front}"));
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        // For a series run: one line per test saying whether a person's input arrived during it.
        if let Ok(path) = std::env::var("FT_DESKTOP_PERSON_LOG") {
            let name = std::thread::current().name().unwrap_or("?").to_string();
            let line = format!("{name}: {}
", person_report());
            let _ = std::fs::OpenOptions::new().create(true).append(true).open(path).and_then(|mut f| std::io::Write::write_all(&mut f, line.as_bytes()));
        }
        // Only when the editor is really under the point: a drop must never click the operator's windows.
        let mut p = POINT { x: 200, y: 100 };
        // SAFETY: plain conversion.
        unsafe {
            let _ = ClientToScreen(self.editor, &mut p);
        }
        if !std::thread::panicking() && !REFUSED.load(Ordering::SeqCst) && driven(window_at(p.x, p.y)) {
            // SAFETY: moving the pointer and clicking the editor.
            unsafe {
                let _ = SetCursorPos(p.x, p.y);
            }
            std::thread::sleep(Duration::from_millis(30));
            if driven(window_at(p.x, p.y)) {
                send_raw(&[mouse_at(p.x, p.y, MOUSEEVENTF_LEFTDOWN), mouse_at(p.x, p.y, MOUSEEVENTF_LEFTUP)]);
                wait_until(Duration::from_secs(2), || foreground() == self.editor);
            }
        }
        // SAFETY: asking the editor (now in front) to hand the foreground back, then putting the pointer back.
        unsafe {
            let _ = SendMessageW(self.editor, WM_APP + 1, Some(WPARAM(self.saved_window.0 as usize)), Some(LPARAM(0)));
        }
        wait_until(Duration::from_secs(2), || foreground() == self.saved_window);
        DESK_EDITOR.store(0, Ordering::SeqCst);
        close(self.editor);
        // SAFETY: putting the pointer back.
        unsafe {
            let _ = SetCursorPos(self.saved_pointer.x, self.saved_pointer.y);
        }
    }
}

// -------------------------------------------------------------------------------------------- launcher

/// Where one launcher keeps its data and finds its sources.
pub struct Setup {
    /// The temporary folder, deleted with the setup.
    pub root: Temp,
    pub data: PathBuf,
    pub start_menu: PathBuf,
    pub desktop: PathBuf,
    /// The public desktop source; not scanned when `None`.
    pub desktop_common: Option<PathBuf>,
    pub settings: Settings,
    pub packaged: bool,
    pub detach_input_method: bool,
    pub record: PathBuf,
    /// The history hotkey written to `clipboard.json`: an unusual chord, never the default Alt+Shift+V.
    pub history_hotkey: Hotkey,
    /// The summon gate refuses while this file exists (`--gate-file`).
    pub gate: PathBuf,
    /// Every work area cut to this size (`--work-area`).
    pub work_area: Option<(i32, i32)>,
    /// 默认取用动作 is 仅复制 (02's REQ-278, CP-06).
    pub copy_only: bool,
    /// 记录剪贴板历史 is off (02's REQ-208; 03's REQ-327).
    pub recording_off: bool,
    /// 03: the only files a terminal start really starts (`FT_TEST_HELPERS`): the test's own copies of the probe.
    /// Every other start is recorded and starts nothing.
    pub helpers: Vec<PathBuf>,
    /// 03: the clipboard history's engine never starts (`FT_TEST_ENGINE_FAIL`), so copy path writes directly.
    pub engine_fail: bool,
    /// 04: started as the system's startup entry starts it (`--autostart`): no window shown, a silent hand-over.
    pub autostart: bool,
}

impl Setup {
    pub fn new(name: &str) -> Setup {
        let root = Temp::new(name);
        let data = root.dir("data");
        let start_menu = root.dir("menu");
        let desktop = root.dir("desktop");
        let record = root.0.join("probe-record.txt");
        let settings = Settings { hotkey: HOTKEY, ..Settings::default() };
        let gate = root.0.join("gate");
        Setup {
            root,
            data,
            start_menu,
            desktop,
            desktop_common: None,
            settings,
            packaged: false,
            detach_input_method: true,
            record,
            history_hotkey: HISTORY_HOTKEY,
            gate,
            work_area: None,
            copy_only: false,
            recording_off: false,
            helpers: Vec::new(),
            engine_fail: false,
            autostart: false,
        }
    }

    pub fn write_settings(&self) {
        std::fs::write(self.data.join(SETTINGS_FILE), encode_settings(&self.settings)).unwrap();
        self.write_clip_settings(self.history_hotkey);
    }

    /// `clipboard.json` with this history hotkey and every other setting at its default, written as the file's
    /// own JSON so the tests read the format from outside.
    pub fn write_clip_settings(&self, hk: Hotkey) {
        let mut take = if self.copy_only { r#", "default_take": "CopyOnly""# } else { "" }.to_string();
        if self.recording_off {
            take.push_str(r#", "record": false"#);
        }
        let text = format!(
            r#"{{ "v": 1, "data": {{ "hotkey": {{ "ctrl": {}, "alt": {}, "shift": {}, "win": {}, "virtual_key": {} }}{take} }} }}"#,
            hk.ctrl, hk.alt, hk.shift, hk.win, hk.virtual_key
        );
        std::fs::write(self.data.join("clipboard.json"), text).unwrap();
    }

    pub fn state_file(&self) -> PathBuf {
        self.data.join("test-state.txt")
    }

    /// The launcher command for this setup.
    pub fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_finaltools"));
        cmd.arg("--data-dir").arg(&self.data);
        cmd.arg("--state-file").arg(self.state_file());
        cmd.arg("--start-menu-user").arg(&self.start_menu);
        cmd.args(["--start-menu-common", "none"]);
        cmd.arg("--desktop-user").arg(&self.desktop);
        match &self.desktop_common {
            Some(d) => cmd.arg("--desktop-common").arg(d),
            None => cmd.args(["--desktop-common", "none"]),
        };
        if !self.packaged {
            cmd.arg("--no-packaged");
        }
        if self.detach_input_method {
            cmd.arg("--no-ime");
        }
        if self.autostart {
            cmd.arg(ft_launcher_win::startup::ARG);
        }
        cmd.arg("--gate-file").arg(&self.gate);
        if let Some((w, h)) = self.work_area {
            cmd.arg("--work-area").arg(format!("{w}x{h}"));
        }
        cmd.env("FT_PROBE_RECORD", &self.record);
        match self.helpers.is_empty() {
            true => cmd.env_remove("FT_TEST_HELPERS"),
            false => cmd.env("FT_TEST_HELPERS", std::env::join_paths(&self.helpers).expect("helper paths join")),
        };
        match self.engine_fail {
            true => cmd.env("FT_TEST_ENGINE_FAIL", "1"),
            false => cmd.env_remove("FT_TEST_ENGINE_FAIL"),
        };
        cmd
    }

    /// Starts a launcher and waits until its window exists, without waiting for its sources.
    pub fn launch(&self) -> Launcher {
        self.write_settings();
        self.spawn()
    }

    /// [`Setup::start`] on the files as the test left them in the data folder: nothing is written first.
    pub fn start_as_written(&self) -> Launcher {
        let l = self.spawn();
        l.wait("the catalog scanned", |s| s.all_scanned);
        l
    }

    /// The launcher started on the data folder as it is, found by its message window.
    fn spawn(&self) -> Launcher {
        let _ = std::fs::remove_file(self.state_file());
        let child = ChildGuard::spawn(&mut self.command());
        let mut l = Launcher { child: Some(child), state: self.state_file(), hwnd: HWND::default(), log: self.data.join("launcher.log") };
        let title = ft_launcher_win::instance::window_title(&self.data);
        let mut hwnd = HWND::default();
        assert!(
            wait_until(WAIT, || {
                hwnd = find(ft_launcher_win::instance::CLASS, &title).unwrap_or_default();
                !hwnd.is_invalid()
            }),
            "the launcher window"
        );
        l.hwnd = hwnd;
        l
    }

    pub fn start(&self) -> Launcher {
        let l = self.launch();
        l.wait("the catalog scanned", |s| s.all_scanned);
        l
    }

    /// [`Setup::start`], then, before any input, proof that this is a desktop-tests build: only such a build writes
    /// its state, and it names itself in it. A normal build, which holds the power calls, never gets the input.
    pub fn start_test_build(&self) -> Launcher {
        let l = self.start();
        let s = l.state();
        assert_eq!(s.build.as_deref(), Some("desktop-tests"), "not a desktop-tests build: no input is sent");
        l
    }

}

#[derive(Clone, Debug, Default)]
pub struct Row {
    pub name: String,
}

/// What the launcher reports about its view. Whether the window is shown is read from the real window, never
/// from here.
#[derive(Clone, Default)]
pub struct State {
    pub text: String,
    pub rect: (i32, i32, i32, i32),
    pub selected: Option<usize>,
    pub rows: Vec<Row>,
    pub status: Option<String>,
    pub headers: Vec<String>,
    pub menu: Option<Vec<String>>,
    pub notice: Option<String>,
    pub all_scanned: bool,
    pub entries: usize,
    /// hidden, launcher or history.
    pub mode: String,
    /// The window the focus goes back to (02's REQ-287), as a handle value.
    pub origin: Option<isize>,
    pub htext: String,
    /// The rows wait for the answer to the current query; until it comes they are the previous query's.
    pub hsearching: bool,
    pub hfilter: String,
    pub hselected: Option<usize>,
    pub htop: usize,
    pub hstatus: Option<String>,
    /// Monitor, x, y, width, height, rows, preview shown.
    pub hplace: Vec<i32>,
    /// Item id, info, and what the preview holds.
    pub hpreview: Option<String>,
    /// REQ-298's counts: total, text, image, files, pinned.
    pub hreadouts: Vec<u32>,
    /// The preview's first piece shown, its number of pieces, and the last piece's length.
    pub hscroll: Vec<usize>,
    /// The clear dialog while it is open, by the command that opened it.
    pub dialog: Option<String>,
    /// 03: the action lines, in line order.
    pub actions: Vec<ActionLine>,
    /// 03: the selected pick, by its list (`row` or `action`) and its index there.
    pub pick: Option<(String, usize)>,
    /// 03: every address the test build was handed instead of a browser, oldest first.
    pub opened: Vec<String>,
    /// 03: every network path the test build was handed instead of Explorer, oldest first.
    pub explorer: Vec<String>,
    /// 03: `desktop-tests` when a desktop-tests build wrote this state; a normal build writes none.
    pub build: Option<String>,
    /// 03: the confirm step while it shows: the action's id and the selected choice (`cancel` or `proceed`).
    pub confirm: Option<(String, String)>,
    /// 03: the confirm step was reported on the screen: input made after this chooses (REQ-311).
    pub step_shown: bool,
    /// 03: every power action the test build recorded instead of running it, by id, oldest first.
    pub ran: Vec<String>,
    /// 03: the kind of every line of the view in order (`header`, `status`, `row`, `action` or `note`), from the first.
    pub lines: Vec<String>,
    /// 03: what is attached, as the chip shows it.
    pub attached: Option<AttachedLine>,
    /// 03: the window in front at summon: its program, and its folder, why it has none, or `-` for no file manager.
    pub front: Option<(String, String)>,
    /// 03: whether a frame displayed the front copy path row, and the front terminal row.
    pub front_shown: (bool, bool),
    /// 03: how many times copy path's direct write found the clipboard held by another program.
    pub direct_opens_failed: u32,
    /// 03: whether the direct write's own window owned the clipboard right after the text was set.
    pub direct_owner_ok: Option<bool>,
    /// 03: every terminal start the test build recorded instead of making it, oldest first.
    pub started: Vec<StartedLine>,
    /// 03: how many screenshots the test build recorded instead of starting the snipping tool.
    pub snipped: u32,
    /// 03: window info is up.
    pub info_up: bool,
    /// 03: window info's lines while it is up: label and value, in order.
    pub info: Vec<(String, String)>,
    /// 03: the colour picker's phase while one runs: `starting` or `up`.
    pub picker: Option<String>,
    /// 04: what each settings group runs, by group (`launcher`, `clipboard`, `actions`, `preferences`), as compact
    /// JSON.
    pub settings: BTreeMap<String, String>,
    /// 04: the tray icon's line (PR 3, 2.5), once the launcher has a tray.
    pub tray: Option<TrayLine>,
    /// 04: the labels of the tray menu, after the seam asked for the context menu.
    pub tray_menu: Option<Vec<String>>,
}

/// 04: the tray icon as the launcher reports it: shown, the shell adds, the resyncs after `TaskbarCreated`, the
/// failed shell calls, and what the last press saw (`shown`, `hidden` or `none`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayLine {
    pub shown: bool,
    pub adds: u32,
    pub resyncs: u32,
    pub fails: u32,
    pub mark: String,
}

/// 03's colour notice begins with this; the value after it is a picked colour.
const PICKED: &str = "已复制颜色值";

/// Withholds what came from a person's screen: window info's values (a title, a program's path) and a picked colour
/// show as withheld, the labels and the rest as they are; while a [`Withholding`] lives, also the history's texts,
/// the attached label and every value it names. Tests compare the fields themselves.
impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let shown = if f.alternate() { format!("{:#?}", StateFields(self)) } else { format!("{:?}", StateFields(self)) };
        f.write_str(&redacted(&shown))
    }
}

/// [`State`]'s fields for its `Debug`.
struct StateFields<'a>(&'a State);

impl std::fmt::Debug for StateFields<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let this = self.0;
        let private = withholding();
        let hpreview = this.hpreview.as_ref().map(|p| if private { "(withheld)".to_string() } else { p.clone() });
        let attached = this.attached.as_ref().map(|a| if private { AttachedLine { label: "(withheld)".into(), ..a.clone() } } else { a.clone() });
        let notice = this.notice.as_deref().map(|n| {
            if private {
                "(withheld)".to_string()
            } else if n.starts_with(PICKED) {
                format!("{PICKED} (value withheld)")
            } else {
                n.to_string()
            }
        });
        let actions: Vec<ActionLine> =
            this.actions.iter().map(|a| if private { ActionLine { target: "(withheld)".into(), ..a.clone() } } else { a.clone() }).collect();
        let front = this.front.as_ref().map(|(program, folder)| (program.clone(), if private { "(withheld)".to_string() } else { folder.clone() }));
        let addresses = |v: &Vec<String>| -> Vec<String> { if private { vec!["(withheld)".to_string(); v.len()] } else { v.clone() } };
        let (opened, explorer) = (addresses(&this.opened), addresses(&this.explorer));
        let info: Vec<String> = this.info.iter().map(|(label, _)| format!("{label}: (withheld)")).collect();
        // Edit contents can be pasted without a key being typed, so a guard withholds both whatever was seen.
        let edit = |t: &String| if private { "(withheld)".to_string() } else { t.clone() };
        let (text, htext) = (edit(&this.text), edit(&this.htext));
        f.debug_struct("State")
            .field("text", &text)
            .field("rect", &this.rect)
            .field("selected", &this.selected)
            .field("rows", &this.rows)
            .field("status", &this.status)
            .field("headers", &this.headers)
            .field("menu", &this.menu)
            .field("notice", &notice)
            .field("all_scanned", &this.all_scanned)
            .field("entries", &this.entries)
            .field("mode", &this.mode)
            .field("origin", &this.origin)
            .field("htext", &htext)
            .field("hsearching", &this.hsearching)
            .field("hfilter", &this.hfilter)
            .field("hselected", &this.hselected)
            .field("htop", &this.htop)
            .field("hstatus", &this.hstatus)
            .field("hplace", &this.hplace)
            .field("hpreview", &hpreview)
            .field("hreadouts", &this.hreadouts)
            .field("hscroll", &this.hscroll)
            .field("dialog", &this.dialog)
            .field("actions", &actions)
            .field("pick", &this.pick)
            .field("opened", &opened)
            .field("explorer", &explorer)
            .field("build", &this.build)
            .field("confirm", &this.confirm)
            .field("step_shown", &this.step_shown)
            .field("ran", &this.ran)
            .field("lines", &this.lines)
            .field("attached", &attached)
            .field("front", &front)
            .field("front_shown", &this.front_shown)
            .field("direct_opens_failed", &this.direct_opens_failed)
            .field("direct_owner_ok", &this.direct_owner_ok)
            .field("started", &this.started)
            .field("snipped", &this.snipped)
            .field("info_up", &this.info_up)
            .field("info", &info)
            .field("picker", &this.picker)
            .finish()
    }
}

/// A terminal start the test build recorded. Its `Debug` prints only whether it was the custom command and how many
/// arguments it had; tests compare its fields.
#[derive(Clone, Default, PartialEq)]
pub struct StartedLine {
    pub custom: bool,
    pub exe: String,
    pub dir: String,
    pub args: Vec<String>,
}

impl std::fmt::Debug for StartedLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StartedLine").field("custom", &self.custom).field("args", &self.args.len()).finish_non_exhaustive()
    }
}

/// 03's attached content as the state file reports it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AttachedLine {
    /// `text` or `files`.
    pub kind: String,
    /// Characters of the text, or the number of files.
    pub count: usize,
    /// The chip's label.
    pub label: String,
    /// The age, in ms, the tap gave the copy at its summon; `None` for a paste.
    pub age_ms: Option<u32>,
}

/// One action line as the state file reports it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActionLine {
    /// Recognized or WebSearch.
    pub section: String,
    pub name: String,
    /// The action's id, such as `open-url`.
    pub kind: String,
    /// What the line shows under the name: the address, the path, or the searched text.
    pub target: String,
}

/// A value the test build escaped to keep it one field of one line: `\\`, `\t`, `\n` and `\r`.
fn unescaped(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

fn parse(text: &str) -> Option<State> {
    let mut s = State::default();
    let mut complete = false;
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if matches!(f[0], "header" | "status" | "row" | "action" | "note") {
            s.lines.push(f[0].to_string());
        }
        match f[0] {
            "text" => s.text = f.get(1).unwrap_or(&"").to_string(),
            "rect" => {
                let n: Vec<i32> = f[1..].iter().map(|x| x.parse().unwrap()).collect();
                s.rect = (n[0], n[1], n[2], n[3]);
            }
            "selected" => s.selected = f.get(1).and_then(|x| x.parse().ok()),
            "row" => s.rows.push(Row { name: f[2].to_string() }),
            "status" => s.status = Some(f[1..].join("\t")),
            "header" => s.headers.push(f[1].to_string()),
            "menu" => s.menu = Some(f[1..].iter().map(|x| x.to_string()).collect()),
            "notice" => s.notice = Some(f[1..].join("\t")),
            "mode" => s.mode = f[1].to_string(),
            "origin" => s.origin = f[1].parse().ok(),
            "htext" => s.htext = f.get(1).unwrap_or(&"").to_string(),
            "hsearching" => s.hsearching = f[1] == "1",
            "hfilter" => s.hfilter = f[1].to_string(),
            "hselected" => s.hselected = f[1].parse().ok(),
            "htop" => s.htop = f[1].parse().unwrap_or(0),
            "hstatus" => s.hstatus = (f[1] != "-").then(|| f[1].to_string()),
            "hplace" => s.hplace = f[1..].iter().filter_map(|x| x.parse().ok()).collect(),
            "hpreview" => s.hpreview = (f[1] != "-").then(|| f[1..].join("\t")),
            "hscroll" => s.hscroll = f[1..].iter().filter_map(|x| x.parse().ok()).collect(),
            "hreadouts" => s.hreadouts = f[1..].iter().filter_map(|x| x.parse().ok()).collect(),
            "dialog" => s.dialog = f.get(2).map(|x| x.to_string()),
            "action" => s.actions.push(ActionLine {
                section: f[1].to_string(),
                name: f[2].to_string(),
                kind: f[3].to_string(),
                target: f[4..].join("	"),
            }),
            "pick" => s.pick = f.get(2).and_then(|i| Some((f[1].to_string(), i.parse().ok()?))),
            "opened" => s.opened.push(f[1..].join("	")),
            "explorer" => s.explorer.push(f[1..].join("	")),
            "build" => s.build = f.get(1).map(|x| x.to_string()),
            "confirm" => {
                s.confirm = f.get(2).map(|c| (f[1].to_string(), c.to_string()));
                s.step_shown = f.get(3) == Some(&"shown");
            }
            "ran" => s.ran.push(f[1..].join("\t")),
            "attached" => {
                s.attached = Some(AttachedLine {
                    kind: f[1].to_string(),
                    count: f[2].parse().unwrap_or(0),
                    label: f[3].to_string(),
                    age_ms: f.get(4).and_then(|a| a.parse().ok()),
                });
            }
            "front" => s.front = Some((f[1].to_string(), f[2..].join("\t"))),
            "front_shown" => s.front_shown = (f.get(1) == Some(&"1"), f.get(2) == Some(&"1")),
            "direct_opens_failed" => s.direct_opens_failed = f[1].parse().unwrap_or(0),
            "direct_owner_ok" => {
                s.direct_owner_ok = match f[1] {
                    "1" => Some(true),
                    "0" => Some(false),
                    _ => None,
                }
            }
            "started" => s.started.push(StartedLine {
                custom: f[1] == "custom",
                exe: f[2].to_string(),
                dir: f[3].to_string(),
                args: if f.len() == 5 && f[4].is_empty() { Vec::new() } else { f[4..].iter().map(|x| x.to_string()).collect() },
            }),
            "snipped" => s.snipped += 1,
            "info" => s.info_up = f.get(1) == Some(&"up"),
            "info_line" => s.info.push((f.get(1).unwrap_or(&"").to_string(), unescaped(f.get(2).unwrap_or(&"")))),
            "picker" => s.picker = f.get(1).map(|x| x.to_string()),
            // A shorter row, such as a piece of a notice split by a line break, falls to the arm for unknown lines.
            "settings" if f.len() >= 3 => {
                s.settings.insert(f[1].to_string(), f[2..].join("\t"));
            }
            "tray" if f.len() >= 6 => {
                s.tray = Some(TrayLine {
                    shown: f[1] == "1",
                    adds: f[2].parse().unwrap_or(0),
                    resyncs: f[3].parse().unwrap_or(0),
                    fails: f[4].parse().unwrap_or(0),
                    mark: f[5].to_string(),
                })
            }
            "tray_menu" => s.tray_menu = Some(f[1..].iter().map(|x| x.to_string()).collect()),
            "catalog" => {
                s.entries = f[1].parse().unwrap_or(0);
                s.all_scanned = f.get(2) == Some(&"1");
                // The last line the launcher writes.
                complete = true;
            }
            _ => {}
        }
    }
    complete.then_some(s)
}

pub struct Launcher {
    child: Option<ChildGuard>,
    state: PathBuf,
    log: PathBuf,
    pub hwnd: HWND,
}

impl Launcher {
    /// The launcher's log as written so far.
    pub fn log_text(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// The reported view; `None` when it cannot be read (yet).
    pub fn try_state(&self) -> Option<State> {
        std::fs::read_to_string(&self.state).ok().and_then(|t| parse(&t))
    }

    /// The reported view; a state that cannot be read fails the test.
    pub fn state(&self) -> State {
        let mut s = None;
        wait_until(WAIT, || {
            s = self.try_state();
            s.is_some()
        });
        s.expect("the launcher's state could not be read")
    }

    /// Whether the launcher window is shown, from the window itself.
    pub fn shown(&self) -> bool {
        self.input_window().is_some()
    }

    /// The input window drawn by GPUI, while it is shown: a visible window of GPUI's class in the launcher's process
    /// with no title (the management centre's carries the program's name). The input window and the history window
    /// are never both shown (02's REQ-255), and these tests never show the history.
    pub fn input_window(&self) -> Option<HWND> {
        windows_of_process(GPUI_CLASS, self.pid()).into_iter().find(|h| is_shown(*h) && title_of(*h).is_empty())
    }

    pub fn pid(&self) -> u32 {
        self.child.as_ref().map_or(0, |c| c.0.id())
    }

    /// Whether the launcher's notice window is on screen.
    pub fn notice_shown(&self) -> bool {
        windows_of_process("FinalTools.Notice", self.pid()).into_iter().any(is_shown)
    }

    /// Waits for a reported state; panics with the last state seen. A state that cannot be read never passes.
    pub fn wait(&self, what: &str, pred: impl Fn(&State) -> bool) -> State {
        self.wait_for(WAIT, what, pred)
    }

    /// Waits for a notice containing `part`.
    pub fn wait_notice(&self, what: &str, part: &str) -> State {
        self.wait(what, |s| s.notice.as_deref().is_some_and(|n| n.contains(part)))
    }

    pub fn wait_for(&self, within: Duration, what: &str, pred: impl Fn(&State) -> bool) -> State {
        let mut last = None;
        let ok = wait_until(within, || {
            last = self.try_state();
            last.as_ref().is_some_and(&pred)
        });
        let log = launcher_log(&self.log);
        let shown_state = match &last {
            Some(s) if person_typed() => {
                let mut s = s.clone();
                s.text = "(withheld: a person typed during this test)".into();
                format!("{s:#?}")
            }
            other => format!("{other:#?}"),
        };
        assert!(ok, "{what}: not reached within {within:?}; {}
last state {shown_state}
launcher window: {}
{}
timeline:
{}
launcher log:
{log}", person_report(), describe_window(self.hwnd), desk_report(), timeline());
        last.unwrap()
    }

    /// Waits until the window is shown and the reported state passes `pred`.
    pub fn wait_shown(&self, what: &str, pred: impl Fn(&State) -> bool) -> State {
        self.wait(what, |s| self.shown() && pred(s))
    }

    pub fn summon(&self) -> State {
        front_editor_if_needed();
        hotkey();
        let s = self.wait_shown("summoned", |_| true);
        assert!(wait_until(WAIT, || self.input_window().is_some_and(|h| foreground() == h)), "the launcher in front; {}
{}
timeline:
{}", person_report(), desk_report(), timeline());
        s
    }

    /// Types a query into a shown launcher and waits for the view of exactly that text.
    pub fn search(&self, q: &str) -> State {
        type_text(q);
        self.wait(&format!("results for {q:?}"), |s| s.text == q)
    }

    /// Whether the launcher's process still runs; once it does not, the window handle is retired (04-preferences PR
    /// 3, 7.6), and the child stays so `pid` still answers. A poll that errs counts as not running.
    pub fn alive(&mut self) -> bool {
        let running = self.child.as_mut().is_some_and(|c| matches!(c.0.try_wait(), Ok(None)));
        if !running {
            self.hwnd = HWND::default();
        }
        running
    }

    pub fn quit(mut self) {
        self.stop();
    }

    /// Closes the launcher as [`Launcher::quit`] does and requires it to have exited 0 within 15 s: an abnormal
    /// exit (a panic on the way out, the guard's kill of a process that hung) fails the test instead of passing
    /// unseen.
    pub fn quit_clean(mut self) {
        let code = self.stop_within(Duration::from_secs(15));
        assert_eq!(code, Some(0), "the launcher exits 0 after WM_CLOSE; launcher log:\n{}", launcher_log(&self.log));
    }

    /// Sends a test command to this test's own launcher (04-preferences' 10.2). Refuses a handle that is gone or
    /// belongs to another process.
    pub fn command(&self, msg: u32, wp: usize) -> isize {
        // SAFETY: a plain query.
        let alive = unsafe { ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(self.hwnd)).as_bool() };
        assert!(alive && pid_of(self.hwnd) == self.pid(), "not this test's launcher");
        send_to(self.hwnd, msg, wp)
    }

    /// The tray seam (04-preferences PR 3, 2.5; K-416): `cmd` is 2 press or 3 select (a left click is both); the
    /// answer is 1 handled, 2 refused because a nested loop of ours runs, 0 when the tray is not shown.
    pub fn tray(&self, cmd: usize) -> isize {
        self.command(ft_launcher_win::app::WM_TEST_TRAY, cmd)
    }

    /// Posts `WM_CLOSE` to the input window only while the child was just polled as running and the handle is a
    /// window of that very process (04-preferences PR 3, 7.6); otherwise only the child is waited for.
    fn stop(&mut self) {
        self.stop_within(Duration::from_secs(5));
    }

    /// [`Launcher::stop`], waiting `within` for the exit: its code, or `None` when it had not ended by then (the
    /// guard kills it) or there was no child to stop.
    fn stop_within(&mut self, within: Duration) -> Option<i32> {
        let mut c = self.child.take()?;
        let running = matches!(c.0.try_wait(), Ok(None));
        let hwnd = std::mem::take(&mut self.hwnd);
        // SAFETY: a plain query.
        if running && !hwnd.is_invalid() && unsafe { IsWindow(Some(hwnd)) }.as_bool() && pid_of(hwnd) == c.0.id() {
            close(hwnd);
        }
        c.wait_for(within)
    }
}

impl Drop for Launcher {
    fn drop(&mut self) {
        self.stop();
    }
}

// ------------------------------------------------------------------------------------------------ history

// ------------------------------------------------------------------------------------- history actions

// ------------------------------------------------------------------------------------------ 03's copier

/// v3 finding 6, with no window: a notice split by a line break into a line that is just `settings`, or into one
/// shaped like a whole row, neither stops the state being read nor wins over the genuine row after it.
#[test]
fn the_settings_arm_ignores_a_short_row() {
    let genuine = r#"{"v":1,"data":{"bring_in":10}}"#;
    let text = format!("notice\tFinalTools：引擎 a\nsettings\nb 无法打开\nsettings\tactions\t{genuine}\ncatalog\t3\t1\n");
    let s = parse(&text).expect("the state is read to its end");
    assert_eq!(s.notice.as_deref(), Some("FinalTools：引擎 a"));
    assert_eq!(s.settings.get("actions").map(String::as_str), Some(genuine));
    assert_eq!(s.settings.len(), 1);
    assert_eq!(s.entries, 3);

    let text = format!("notice\tFinalTools：引擎 a\nsettings\tactions\tnot json\nsettings\tactions\t{genuine}\ncatalog\t3\t1\n");
    let s = parse(&text).expect("the state is read to its end");
    assert_eq!(s.settings.get("actions").map(String::as_str), Some(genuine), "the genuine row comes later and wins");
}
