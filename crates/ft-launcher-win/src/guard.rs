//! PR 6's platform side (shape): the window events, the reads of the foreground and its program, and the callback.
//! The decisions are `ft_prefs_core::dnd`'s; this file only reads and installs.
//!
//! Every function used here is behind a `windows` feature this crate already enables: `Win32_UI_Accessibility`
//! (SetWinEventHook, UnhookWinEvent), `Win32_UI_WindowsAndMessaging`, `Win32_Graphics_Dwm`, `Win32_Graphics_Gdi`,
//! `Win32_System_Threading`, `Win32_Foundation`.

use std::cell::{Cell, RefCell};

use ft_prefs_core::dnd::{Candidate, EventKind, Front, Geometry, Guard, HookId, HookKind, Object, Platform, Program, Rect, Seen, WinEvent};
pub use ft_prefs_core::dnd::Hosted;
use windows::core::BOOL;
use windows::Win32::Foundation::{GetLastError, SetLastError, HWND, LPARAM, POINT, RECT, WIN32_ERROR, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MapWindowPoints, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetWindow, IsWindow, IsWindowVisible, GetClassNameW, GetClientRect, GetForegroundWindow, GetShellWindow, GetWindowLongPtrW, GetWindowThreadProcessId, IsIconic,
    IsZoomed, PostMessageW, CHILDID_SELF, EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, GW_OWNER, GWL_STYLE, OBJID_WINDOW, WINEVENT_OUTOFCONTEXT,
    WM_APP, WS_CAPTION, WS_THICKFRAME,
};

/// Posted to the launcher's window: run one evaluation. wParam and lParam are 0: an evaluation reads everything fresh,
/// and no post is matched to a request (sketch v4 section 3.5, candidate B).
pub const WM_GUARD: u32 = WM_APP + 24;

thread_local! {
    /// The guard, apart from the app state: the callback can run inside any wait of this thread, and must never need
    /// the app's borrow.
    pub static GUARD: RefCell<Guard> = RefCell::new(Guard::new());
    /// The launcher's window, where evaluations are posted.
    static TARGET: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    /// Set by `close` before it borrows the guard: the callback reads it without the guard (W15).
    static CLOSED: Cell<bool> = const { Cell::new(false) };
    /// A WM_GUARD reached a handler that could not run it (the app state was in use: a nested loop inside a `with`),
    /// and nobody has asked again since. Written without borrowing the guard; the next borrow of the guard by an
    /// entry point takes it in `finish` (R1's "a dropped one waiting to be settled").
    static DROPPED: Cell<bool> = const { Cell::new(false) };
}

pub fn set_target(hwnd: HWND) {
    TARGET.with(|t| t.set(hwnd));
}

/// Posts one evaluation; false when PostMessage failed (named limit L5).
fn post() -> bool {
    let hwnd = TARGET.with(|t| t.get());
    // SAFETY: posting our own message to our own window.
    unsafe { PostMessageW(Some(hwnd), WM_GUARD, WPARAM(0), LPARAM(0)) }.is_ok()
}

/// What a borrow of the guard leaves to do once it has ended.
enum Ask {
    Nothing,
    /// The guard asked for an evaluation: post it, and tell the guard if the post fails (L5).
    Request,
    /// The guard was in use: post without asking it (nothing to tell if the post fails).
    Busy,
}

fn post_asked(ask: Ask) {
    match ask {
        Ask::Nothing => {}
        Ask::Busy => {
            let _ = post();
        }
        Ask::Request => {
            if !post() {
                GUARD.with(|g| {
                    if let Ok(mut g) = g.try_borrow_mut() {
                        g.post_failed();
                    }
                });
            }
        }
    }
}

/// The end of a borrow by an entry point: a noted drop is taken, then the entry point's own request (`Guard::finish`).
fn finish(g: &mut Guard, wants: bool) -> Ask {
    if g.finish(DROPPED.with(|d| d.replace(false)), wants) {
        Ask::Request
    } else {
        Ask::Nothing
    }
}

/// WinEventProc for every hook of the guard. It reads nothing and changes no row: it asks the guard whether to post
/// an evaluation. After `close`, nothing (N8). An event that fails the guard's entry filter (a foreground event, or a
/// window event about a window itself, `OBJID_WINDOW` and `CHILDID_SELF`) is dropped before the guard is borrowed.
/// If the guard is in use (an evaluation or a press is reading and this thread is waiting inside it), an event that
/// passed the entry filter posts anyway, under no request (0): no hook id, tracked window or pending flag is checked,
/// and nothing is marked pending. Such a post can add an evaluation, possibly from a hook whose removal was refused
/// (still possibly live); it never changes a row by itself, and a failed one is not told to the guard (it asked
/// nothing of it).
unsafe extern "system" fn on_win_event(hook: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, child: i32, _thread: u32, _time: u32) {
    if CLOSED.with(|c| c.get()) {
        return;
    }
    if event != EVENT_SYSTEM_FOREGROUND && !(object == OBJID_WINDOW.0 && child == CHILDID_SELF as i32) {
        return;
    }
    let e = WinEvent {
        hook: hook.0 as usize as HookId,
        kind: if event == EVENT_SYSTEM_FOREGROUND { EventKind::Foreground } else { EventKind::Window },
        window: hwnd.0 as usize as u64,
        object: if object == OBJID_WINDOW.0 { Object::Window } else { Object::Other },
        child_self: child == CHILDID_SELF as i32,
    };
    let ask = GUARD.with(|g| match g.try_borrow_mut() {
        Ok(mut g) => {
            // A noted drop first: the event's own request then coalesces with it.
            let again = finish(&mut g, false);
            if g.event(&e) {
                Ask::Request
            } else {
                again
            }
        }
        Err(_) => Ask::Busy,
    });
    post_asked(ask);
}

/// The window thread's reads and hooks.
pub struct Desk;

fn rect(r: RECT) -> Rect {
    Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

fn hwnd_of(id: u64) -> HWND {
    HWND(id as usize as *mut core::ffi::c_void)
}

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: plain query.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// The program's file name: `front::program_of`'s full path (limited rights, the longest path Windows has), cut to
/// its last part; unreadable when the read fails. Process 0 is no program (W4): never opened.
pub fn program_of(pid: u32) -> Program {
    if pid == 0 {
        return Program::Unreadable;
    }
    match crate::front::program_of(pid) {
        Some(path) => match path.rsplit('\\').next() {
            Some(base) if !base.is_empty() => Program::Name(base.to_string()),
            _ => Program::Unreadable,
        },
        None => Program::Unreadable,
    }
}

/// D12: a Store app's frame belongs to the frame host's process; the app's own window is a child owned by another
/// process. OPEN-CLAIM: no page documents this structure or the host's file name; P4's step S checks it.
pub const FRAME_HOST: &str = "ApplicationFrameHost.exe";

/// The window exists and its process can be read: a closed origin is told apart from a live, unreadable one (B6).
pub fn alive(hwnd: HWND) -> bool {
    // SAFETY: plain query.
    let exists = unsafe { IsWindow(Some(hwnd)).as_bool() };
    exists && pid_of(hwnd) != 0
}

pub fn hosted(hwnd: HWND) -> Hosted {
    let pid = pid_of(hwnd);
    if pid == 0 {
        // Gone: no program, and not a frame host whose app was not found.
        return Hosted::Plain(Program::Unreadable);
    }
    let own = program_of(pid);
    if !matches!(&own, Program::Name(n) if n.eq_ignore_ascii_case(FRAME_HOST)) {
        return Hosted::Plain(own);
    }
    struct Find {
        frame: u32,
        found: u32,
    }
    unsafe extern "system" fn each(child: HWND, lp: LPARAM) -> BOOL {
        // SAFETY: lp is the &mut Find below, alive for the enumeration.
        let f = unsafe { &mut *(lp.0 as *mut Find) };
        let pid = pid_of(child);
        // A child whose process cannot be read (0: gone) is no hosted app (B16).
        if pid != 0 && pid != f.frame {
            f.found = pid;
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut f = Find { frame: pid, found: 0 };
    // SAFETY: the callback only reads the child's process id; `f` outlives the call.
    unsafe {
        let _ = EnumChildWindows(Some(hwnd), Some(each), LPARAM(&mut f as *mut Find as isize));
    }
    if f.found == 0 {
        Hosted::NotFound
    } else {
        Hosted::App(program_of(f.found))
    }
}

/// The 免打扰 page's menu (REQ-422: 从当前有窗口的程序中选择): the file name of each program that has a top-level
/// window now. A window counts when it is visible, not cloaked (a cloaked window "still exists, but is invisible to the
/// user"; a failed cloak read leaves it out), not the desktop or a taskbar, and of a live process other than ours.
/// Owned windows count too (B11: a program whose only visible window is owned still has a window; Q10 asks the owner).
/// A frame host's window gives the hosted app's name (D12); one whose app is not found, or an unreadable program,
/// gives nothing. Names may repeat: `settings::quiet::menu` keeps each program once. `EnumWindows` lists "only
/// top-level windows of desktop apps" on Windows 8 and later; whether Store apps' frames appear is OPEN-CLAIM OC11.
pub fn candidates() -> Vec<String> {
    unsafe extern "system" fn each(hwnd: HWND, lp: LPARAM) -> BOOL {
        // SAFETY: lp is the &mut Vec below, alive for the enumeration.
        let out = unsafe { &mut *(lp.0 as *mut Vec<String>) };
        // SAFETY: plain queries of a top-level window.
        let visible = unsafe { IsWindowVisible(hwnd).as_bool() };
        if !visible {
            return BOOL(1);
        }
        let mut cloaked = 0u32;
        // SAFETY: a u32 for DWMWA_CLOAKED, as the attribute's page gives.
        let read = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4) };
        let pid = pid_of(hwnd);
        // The facts are read in this order, and the rest only once the cheap ones pass (the decision is
        // `dnd::candidate`'s): a hosted lookup is not made for a window that is left out anyway.
        let mut facts = Candidate {
            visible,
            cloaked: read.is_ok().then_some(cloaked != 0),
            shell: shell(hwnd),
            pid,
            // SAFETY: plain query.
            ours: pid == unsafe { GetCurrentProcessId() },
            // SAFETY: plain query; a failed read is no owner.
            owned: unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok_and(|o| !o.is_invalid()),
            program: Some(String::new()),
        };
        if ft_prefs_core::dnd::candidate(&facts).is_none() {
            return BOOL(1);
        }
        // A frame host whose app's file cannot be read gives nothing, as one whose app was not found (finding 8).
        facts.program = ft_prefs_core::dnd::listed(&hosted(hwnd)).name().map(str::to_string);
        if let Some(n) = ft_prefs_core::dnd::candidate(&facts) {
            out.push(n.to_string());
        }
        BOOL(1)
    }
    let mut out = Vec::new();
    // SAFETY: the callback only reads each window; `out` outlives the call. A failed enumeration gives what it found.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut out as *mut Vec<String> as isize));
    }
    out
}

/// The events and the process a hook of `kind` asks for. The window hook takes location changes only (probe run 3:
/// every geometry or style change in place raised one); a window cloaked or uncloaked in place raises only
/// EVENT_OBJECT_CLOAKED or EVENT_OBJECT_UNCLOAKED and is not seen until something else evaluates (named limit L3).
/// SetWinEventHook's idProcess 0 means every process: never asked for (W4).
fn hook_range(kind: HookKind) -> Option<(u32, u32, u32)> {
    match kind {
        HookKind::Foreground => Some((EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, 0)),
        HookKind::Window(0) => None,
        HookKind::Window(pid) => Some((EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, pid)),
    }
}

/// The desktop (the shell window's own thread) or a taskbar. OPEN-CLAIM: the taskbar class names are on no page;
/// P4's step D checks what the watcher logs for them.
const TASKBARS: [&str; 2] = ["Shell_TrayWnd", "Shell_SecondaryTrayWnd"];

/// `Some(true)`: the desktop's thread or a taskbar class; `Some(false)`: known to be neither; `None`: the thread did
/// not match and the class could not be read ("If the function fails, the return value is zero."; a class name is
/// never empty), so whether it is a taskbar is not known (finding 12 of review round 2).
pub(crate) fn shell(hwnd: HWND) -> Option<bool> {
    // SAFETY: plain queries.
    unsafe {
        let desktop = GetShellWindow();
        // Thread 0 is a failed read of either window: never a match (B16).
        let shell_thread = if desktop.is_invalid() { 0 } else { GetWindowThreadProcessId(desktop, None) };
        if shell_thread != 0 && shell_thread == GetWindowThreadProcessId(hwnd, None) {
            return Some(true);
        }
        let mut name = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut name);
        if n <= 0 {
            return None;
        }
        let class = String::from_utf16_lossy(&name[..n as usize]);
        Some(TASKBARS.contains(&class.as_str()))
    }
}

/// The facts the rule needs, or None when a required read fails ("not known", which the rule counts as not full
/// screen: B9, W3). The minimized check comes first; a minimized window needs no other fact.
fn geometry(hwnd: HWND) -> Option<Geometry> {
    const NONE: Rect = Rect { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: plain queries of another program's window; each can fail and then nothing is claimed.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            return Some(Geometry {
                client: NONE,
                frame: NONE,
                monitor: NONE,
                caption: false,
                sizing_border: false,
                maximized: false,
                minimized: true,
                cloaked: false,
            });
        }
        let mut client = RECT::default();
        GetClientRect(hwnd, &mut client).ok()?;
        // The client rectangle as two points: MapWindowPoints may swap left and right for a mirrored window
        // (WS_EX_LAYOUTRTL); the rectangle is normalized after it either way (W10.1). It returns 0 on failure only
        // when the offset is also 0, so the error is read after SetLastError(0).
        let mut pts = [POINT { x: client.left, y: client.top }, POINT { x: client.right, y: client.bottom }];
        SetLastError(WIN32_ERROR(0));
        if MapWindowPoints(Some(hwnd), None, &mut pts) == 0 && GetLastError() != WIN32_ERROR(0) {
            return None;
        }
        let client = Rect {
            left: pts[0].x.min(pts[1].x),
            top: pts[0].y.min(pts[1].y),
            right: pts[0].x.max(pts[1].x),
            bottom: pts[0].y.max(pts[1].y),
        };
        let mut frame = RECT::default();
        DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut frame as *mut RECT as *mut _, std::mem::size_of::<RECT>() as u32).ok()?;
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4).ok()?;
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        // GetWindowLongPtrW returns 0 on failure; a window can also have style 0, so the error decides.
        SetLastError(WIN32_ERROR(0));
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        if style == 0 && GetLastError() != WIN32_ERROR(0) {
            return None;
        }
        Some(Geometry {
            client,
            frame: rect(frame),
            monitor: rect(info.rcMonitor),
            caption: style & WS_CAPTION.0 == WS_CAPTION.0,
            sizing_border: style & WS_THICKFRAME.0 != 0,
            maximized: IsZoomed(hwnd).as_bool(),
            minimized: false,
            cloaked: cloaked != 0,
        })
    }
}

impl Platform for Desk {
    /// The raw read: the handle, and its process id, 0 when the window is already gone. A process id of 0 is kept
    /// here, not turned into None: the settled read compares two raw reads, and two different gone windows must not
    /// compare equal (the model found it; mutant V5). The guard gives such a read no facts and no hook (`live`).
    fn foreground(&mut self) -> Option<Seen> {
        // SAFETY: plain query.
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.is_invalid() {
            return None;
        }
        Some(Seen { window: hwnd.0 as usize as u64, pid: pid_of(hwnd) })
    }

    fn front(&mut self, seen: Seen) -> Front {
        let hwnd = hwnd_of(seen.window);
        // SAFETY: plain query.
        if seen.pid == unsafe { GetCurrentProcessId() } || crate::app::is_shot_process(seen.pid) {
            return Front::Ours;
        }
        let shell = shell(hwnd);
        if shell == Some(true) {
            // Not full screen (REQ-421), but the list still judges its program (REQ-422).
            return Front::Shell { program: program_of(seen.pid) };
        }
        // A frame host's window whose app was not found is no program the list can name: never listed (the frame
        // host's own name would otherwise stand for every Store app).
        let program = match hosted(hwnd) {
            Hosted::Plain(p) | Hosted::App(p) => p,
            Hosted::NotFound => Program::Unreadable,
        };
        // A failed class read: whether the exclusion applies is not known, so the full-screen rule gets no facts (not
        // full screen, as for any failed required read); the list still judges the program.
        let geometry = if shell.is_none() { None } else { geometry(hwnd) };
        Front::Other { program, geometry }
    }

    fn install(&mut self, kind: HookKind) -> Option<HookId> {
        let (first, last, pid) = hook_range(kind)?;
        // SAFETY: an out-of-context hook on this thread, which runs a message loop; removed on this thread.
        let h = unsafe { SetWinEventHook(first, last, None, Some(on_win_event), pid, 0, WINEVENT_OUTOFCONTEXT) };
        (!h.is_invalid()).then_some(h.0 as usize as HookId)
    }

    fn remove(&mut self, hook: HookId) -> bool {
        // SAFETY: a hook this thread installed.
        let ok = unsafe { UnhookWinEvent(HWINEVENTHOOK(hook as usize as *mut core::ffi::c_void)) }.as_bool();
        if !ok {
            // Read at once, before any other call. The page names three common causes and does not say the function
            // sets the last error, so the code logged may be stale; the line's facts are the refusal and the kind.
            // SAFETY: plain query.
            LAST_REFUSAL.with(|c| c.set(unsafe { GetLastError() }.0));
        }
        ok
    }

    /// One `launcher.log` line at each first refusal (finding 6 of review round 3); retries are not logged again.
    fn refused(&mut self, hook: HookId, kind: HookKind) {
        let kind = match kind {
            HookKind::Foreground => "foreground".to_string(),
            HookKind::Window(pid) => format!("window (process {pid})"),
        };
        let code = LAST_REFUSAL.with(|c| c.get());
        crate::util::log(&format!("guard: UnhookWinEvent refused for the {kind} hook {hook:#x}: last error {code}; kept and tried again"));
    }
}

thread_local! {
    /// GetLastError right after the last refused UnhookWinEvent, for `refused`'s line.
    static LAST_REFUSAL: Cell<u32> = const { Cell::new(0) };
}

/// The two settings as the guard reads them.
pub fn quiet(prefs: &ft_prefs_core::prefs::Prefs) -> ft_prefs_core::dnd::Quiet<'_> {
    ft_prefs_core::dnd::Quiet { dnd: prefs.fullscreen_dnd, list: &prefs.no_summon }
}

/// The rule as P4 leaves it (fork F4); `BEFORE_P4` until then.
pub const RULE: ft_prefs_core::dnd::Rule = ft_prefs_core::dnd::Rule::BEFORE_P4;

/// WM_HOTKEY's check (bar lines 1 and 2). When the press was dropped by the foreground, one evaluation is posted.
pub fn press(
    prefs: &ft_prefs_core::prefs::Prefs,
    table: &ft_prefs_core::table::HotkeyTable,
    wparam: i32,
    hk: ft_common::summon::Hotkey,
) -> ft_prefs_core::dnd::Press {
    checked(|g| g.press(&quiet(prefs), RULE, table, &mut Desk, wparam, hk))
}

/// The same check for a press the take-back hook kept: no id of the table names it.
pub fn taken(prefs: &ft_prefs_core::prefs::Prefs, slot: ft_prefs_core::table::Slot) -> ft_prefs_core::dnd::Press {
    checked(|g| g.check(&quiet(prefs), RULE, slot, &mut Desk))
}

fn checked(read: impl FnOnce(&mut Guard) -> (ft_prefs_core::dnd::Press, bool)) -> ft_prefs_core::dnd::Press {
    // The guard in use (it never is here: its borrows never span a call into the app) drops the press as unsettled
    // and posts without asking it, rather than panicking. Inside the borrow, after the reads: a WM_GUARD dropped while
    // the press read (a nested loop) is taken before the press's own request, in one `finish` (finding 1).
    let (press, ask) = GUARD.with(|g| match g.try_borrow_mut() {
        Ok(mut g) => {
            let (press, wants) = read(&mut g);
            (press, finish(&mut g, wants))
        }
        Err(_) => (ft_prefs_core::dnd::Press::Unsettled, Ask::Busy),
    });
    post_asked(ask);
    press
}

/// One evaluation: the posted one, and the one after every change of the table or of the two settings. `None`: the
/// guard was in use, and nothing was evaluated.
pub fn evaluate(
    prefs: &ft_prefs_core::prefs::Prefs,
    table: &mut ft_prefs_core::table::HotkeyTable,
    reg: &mut impl ft_prefs_core::table::Registrar,
) -> Option<ft_prefs_core::dnd::Evaluated> {
    // An unsettled evaluation posts nothing. The changes that unsettled it ask again only if they raised an event that
    // reaches us; with none (L3's silent branch: an elevated window, a foreground become none), nothing asks until the
    // next event, press, or change of the settings or the table.
    let (done, ask) = GUARD.with(|g| match g.try_borrow_mut() {
        Ok(mut g) => {
            let done = g.evaluate(&quiet(prefs), RULE, table, &mut Desk, reg);
            (Some(done), finish(&mut g, false))
        }
        Err(_) => (None, Ask::Nothing),
    });
    post_asked(ask);
    done
}

/// The posted evaluation did not run (the app state was in use: a nested loop inside a `with`). Only noted: the guard
/// is not borrowed and nothing is posted (a post here would be dispatched by the same nested loop: R4). `pending`
/// stays as it was, so no request is cancelled (R3); the next borrow of the guard asks again once.
pub fn not_evaluated() {
    DROPPED.with(|d| d.set(true));
}

/// For the state lines and the close line: the hooks installed now (foreground, window) and those whose removal was
/// refused; None while the guard is in use (never borrowed twice).
pub fn hooks() -> Option<(usize, usize)> {
    GUARD.with(|g| {
        let g = g.try_borrow().ok()?;
        Some((g.foreground_hook().is_some() as usize + g.window_hook().is_some() as usize, g.unresolved().len()))
    })
}

/// Asks for an evaluation from outside an event (a settings change, a table change): posts unless one is pending.
pub fn request() {
    let ask = GUARD.with(|g| match g.try_borrow_mut() {
        Ok(mut g) => finish(&mut g, true),
        Err(_) => Ask::Busy,
    });
    post_asked(ask);
}

/// 退出 and WM_DESTROY: every hook removed; no evaluation after it.
pub fn close() {
    CLOSED.with(|c| c.set(true));
    GUARD.with(|g| g.borrow_mut().close(&mut Desk));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A WM_GUARD dispatched by a nested loop while an outer evaluation or press holds the guard: noted without a
    /// borrow (no panic), cancelling nothing, and asked again once by the next borrow.
    /// Named limit L3 (the cloak steps of probe run 3): the window hook takes EVENT_OBJECT_LOCATIONCHANGE alone, for the
    /// tracked process only; the foreground hook takes the foreground event of every process; process 0 gets no hook.
    #[test]
    fn the_window_hook_takes_location_changes_only() {
        assert_eq!(hook_range(HookKind::Window(42)), Some((EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, 42)));
        assert_eq!(hook_range(HookKind::Foreground), Some((EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, 0)));
        assert_eq!(hook_range(HookKind::Window(0)), None);
    }

    #[test]
    fn a_dropped_evaluation_while_the_guard_is_in_use_does_not_panic() {
        GUARD.with(|g| assert!(g.borrow_mut().request()));
        GUARD.with(|g| {
            let _outer = g.borrow_mut();
            not_evaluated();
        });
        assert!(DROPPED.with(|d| d.get()), "noted while the guard was in use");
        assert!(GUARD.with(|g| g.borrow().pending()), "nothing cancelled");
        assert!(matches!(GUARD.with(|g| finish(&mut g.borrow_mut(), false)), Ask::Request), "asked again once");
        assert!(!DROPPED.with(|d| d.get()));
        assert!(matches!(GUARD.with(|g| finish(&mut g.borrow_mut(), false)), Ask::Nothing), "only once");
    }
}
