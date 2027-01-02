//! 窗口置顶 on Windows (03's 2.11): what `ft_actions_core::on_top` decides is asked of the system here, and the windows
//! kept on top are followed so that their borders stay around them.
//!
//! Nothing is looked at on a timer. Windows tells of what happens to a window (`SetWinEventHook`, out of context, so on
//! this thread's message loop): of the windows of the programs in question, and of the order of all windows, which is told
//! under the program that changed it and not under the one whose window it is. With the border switched off only the closing
//! of a window and the order are told. With no window kept there is no hook, but one while the launcher shows: for the
//! closing of windows of the one thread whose window was in front (SAFE-313).
//!
//! A change is asked for with `SWP_ASYNCWINDOWPOS`: a program that hangs holds up neither this thread nor the end of ours.

mod border;

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use ft_actions_core::action::Failure;
use ft_actions_core::on_top::{Answer, Desk, OnTop, Target, To};
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, E_ACCESSDENIED, FILETIME, HANDLE, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_VISIBLE_FRAME_BORDER_THICKNESS, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::Security::{GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenIntegrityLevel, TOKEN_MANDATORY_LABEL, TOKEN_QUERY};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::theme::Rgb;
use crate::util::{guarded, log};
use border::{Border, Ring};

/// How long a window has to do what it was asked. Its program may be busy, and nobody waits longer for a notice.
pub const ANSWERS_WITHIN: Duration = Duration::from_secs(1);

/// How long the end of the program waits for the windows it lets go.
const LET_GO_WITHIN: Duration = Duration::from_millis(200);

/// The system's side of [`OnTop`].
struct System;

impl Desk for System {
    fn target(&self, window: isize) -> Option<Target> {
        let mut process = 0;
        // SAFETY: a plain query; the number outlives it.
        let thread = unsafe { GetWindowThreadProcessId(hwnd(window), Some(&mut process)) };
        (thread != 0).then(|| Target { window, process, thread, started: started(process) })
    }

    fn is_on_top(&self, window: isize) -> bool {
        // SAFETY: a plain query; a window that is gone has no style.
        unsafe { GetWindowLongPtrW(hwnd(window), GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 }
    }

    fn owner(&self, window: isize) -> Option<isize> {
        owner_of(hwnd(window))
    }

    fn family(&self, window: isize) -> Result<Vec<(Target, isize)>, Failure> {
        let mut owned: Vec<(isize, isize)> = Vec::new();
        // SAFETY: the callback runs inside the call alone, with this list.
        unsafe { EnumWindows(Some(add_owned), LPARAM(&raw mut owned as isize)) }.map_err(|e| {
            log(&format!("on top: the windows could not be listed, {:#010x}", e.code().0));
            Failure::Refused
        })?;
        // The lowest first: each that is asked goes over those before it.
        owned.reverse();
        Ok(owned_by(window, owned).into_iter().filter_map(|(w, owner)| Some((self.target(w)?, owner))).collect())
    }

    fn ask(&mut self, window: isize, to: To) -> Result<(), Failure> {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
        // SAFETY: only the order of the windows is asked for (SAFE-312).
        let place = |at, more| unsafe { SetWindowPos(hwnd(window), Some(at), 0, 0, 0, 0, flags | more) };
        // With its owners and what those own, a window takes down those that are on top by themselves. And where one that it owns
        // is on top already, it does not go there: the call succeeds and nothing happens (measured on Windows 11).
        let alone = if to == To::UnderWithOwners { SET_WINDOW_POS_FLAGS(0) } else { SWP_NOOWNERZORDER };
        // Nor does one whose program may not take the foreground, and whose place was never asked for. After this it does.
        let first = if to == To::Over && self.is_on_top(window) { Ok(()) } else { place(HWND_NOTOPMOST, alone) };
        let asked = first.and_then(|()| if to == To::Over { place(HWND_TOPMOST, alone) } else { Ok(()) });
        asked.map_err(|e| {
            log(&format!("on top: refused with {:#010x}", e.code().0));
            if e.code() == E_ACCESSDENIED || outranks(hwnd(window)) { Failure::Elevated } else { Failure::Refused }
        })
    }
}

/// Of all windows that are owned, each with its owner, those that `window` owns, itself or through another. In the order
/// given, but one that lies under its owner comes after it.
fn owned_by(window: isize, mut owned: Vec<(isize, isize)>) -> Vec<(isize, isize)> {
    let mut family: Vec<(isize, isize)> = Vec::new();
    while let Some(next) = owned.iter().position(|(_, owner)| *owner == window || family.iter().any(|(w, _)| w == owner)) {
        family.push(owned.remove(next));
    }
    family
}

/// The window that owns `window`.
fn owner_of(window: HWND) -> Option<isize> {
    // SAFETY: a plain query; a window that is gone has none.
    unsafe { GetWindow(window, GW_OWNER) }.ok().map(|w| w.0 as isize).filter(|w| *w != 0)
}

/// Adds a window that is owned to the list, with its owner.
unsafe extern "system" fn add_owned(window: HWND, list: LPARAM) -> BOOL {
    // SAFETY: the list that `family` gave, which nothing else uses meanwhile.
    let list = unsafe { &mut *(list.0 as *mut Vec<(isize, isize)>) };
    list.extend(owner_of(window).map(|owner| (window.0 as isize, owner)));
    true.into()
}

fn hwnd(window: isize) -> HWND {
    HWND(window as *mut _)
}

/// A process handle for questions only.
struct Process(HANDLE);

impl Process {
    fn open(id: u32) -> Option<Process> {
        // SAFETY: a handle for questions, closed once.
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) }.ok().map(Process)
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: made by `open`, and closed here alone.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// When process `id` started; 0 where that is not told.
fn started(id: u32) -> u64 {
    let Some(process) = Process::open(id) else { return 0 };
    let [mut from, mut a, mut b, mut c] = [FILETIME::default(); 4];
    // SAFETY: plain queries into locals that outlive them.
    match unsafe { GetProcessTimes(process.0, &mut from, &mut a, &mut b, &mut c) } {
        Ok(()) => u64::from(from.dwHighDateTime) << 32 | u64::from(from.dwLowDateTime),
        Err(_) => 0,
    }
}

/// How much the system trusts a process (Mandatory Integrity Control); `None` where it does not say.
fn integrity(process: HANDLE) -> Option<u32> {
    let mut token = HANDLE::default();
    // SAFETY: the token is closed below; the buffer is aligned for the label, and its size in bytes is given. The label's SID
    // lies in the buffer, and its last part is the level.
    unsafe {
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let token = Process(token);
        let (mut label, mut size) = ([0u64; 16], 0);
        GetTokenInformation(token.0, TokenIntegrityLevel, Some(label.as_mut_ptr().cast()), size_of_val(&label) as u32, &mut size).ok()?;
        let sid = (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        let last = (*GetSidSubAuthorityCount(sid)).checked_sub(1)?;
        Some(*GetSidSubAuthority(sid, u32::from(last)))
    }
}

/// Whether `window` is of a process the system trusts more than this one, and so cannot be moved by it (REQ-367). One that
/// does not even tell is taken for such a one.
fn outranks(window: HWND) -> bool {
    let mut id = 0;
    // SAFETY: plain queries. The handle of this process needs no closing.
    let ours = unsafe {
        if GetWindowThreadProcessId(window, Some(&mut id)) == 0 {
            return false;
        }
        integrity(GetCurrentProcess())
    };
    Process::open(id).and_then(|p| integrity(p.0)).is_none_or(|theirs| Some(theirs) > ours)
}

/// Waits for `windows` to be over the others, or not, for [`ANSWERS_WITHIN`] at most. Not on the window thread.
pub fn wait(windows: &[isize], on: bool) {
    let until = Instant::now() + ANSWERS_WITHIN;
    while windows.iter().any(|w| System.is_on_top(*w) != on) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Whether `window` is over the others now, whoever put it there.
fn is_on_top(window: HWND) -> bool {
    System.is_on_top(window.0 as isize)
}

/// The title of a window, asked of the system and not of its program; empty when it has none.
pub fn title_of(window: HWND) -> String {
    // What is shown is cut long before this.
    let mut buf = [0u16; 512];
    // SAFETY: a plain query into a buffer that outlives it.
    let n = unsafe { GetWindowTextW(window, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..n])
}

/// What Windows is asked to tell of.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Told {
    /// Which window is in front, of every program.
    Front,
    /// The order of the windows, whichever program changed it.
    Order,
    /// A window of this process closed, and of this thread of it.
    Closed(u32, u32),
    /// All that moves, shows or hides one of it.
    Changes(u32),
}

impl Told {
    fn events(self) -> &'static [(u32, u32)] {
        match self {
            Told::Front => &[(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND)],
            Told::Order => &[(EVENT_OBJECT_REORDER, EVENT_OBJECT_REORDER)],
            Told::Closed(..) => &[(EVENT_OBJECT_DESTROY, EVENT_OBJECT_DESTROY)],
            Told::Changes(_) => &[
                (EVENT_OBJECT_SHOW, EVENT_OBJECT_HIDE),
                (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
                (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
            ],
        }
    }
}

/// It is told for as long as this lives.
struct Watch {
    told: Told,
    hooks: Vec<HWINEVENTHOOK>,
}

#[cfg(test)]
thread_local! {
    /// Windows gives this thread no hook.
    static NO_HOOK: Cell<bool> = const { Cell::new(false) };
}

impl Watch {
    /// `None` where Windows does not tell all of it.
    fn new(told: Told) -> Option<Watch> {
        let (process, thread) = match told {
            Told::Front | Told::Order => (0, 0),
            Told::Closed(process, thread) => (process, thread),
            Told::Changes(process) => (process, 0),
        };
        #[cfg(test)]
        if NO_HOOK.get() {
            return None;
        }
        let mut watch = Watch { told, hooks: Vec::new() };
        for &(first, last) in told.events() {
            // SAFETY: out of context, on this thread, which has a message loop and takes it out again.
            let hook = unsafe { SetWinEventHook(first, last, None, Some(on_event), process, thread, WINEVENT_OUTOFCONTEXT) };
            if hook.is_invalid() {
                log("on top: a window cannot be followed");
                return None;
            }
            watch.hooks.push(hook);
        }
        Some(watch)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        for hook in &self.hooks {
            // SAFETY: this thread put it in.
            unsafe {
                let _ = UnhookWinEvent(*hook);
            }
        }
    }
}

/// What 窗口置顶 may be for. Each is followed from the moment it was chosen, because the same program can have another
/// window with its handle, and only its closing tells those apart (SAFE-313).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Chosen {
    /// The window in front when the launcher came up, until it hides.
    AtSummon,
    /// The one in front at the press of the command hotkey, until what it runs is done.
    AtPress,
    /// The one of those two that it runs for, from before the launcher hides.
    ToRun,
}

struct State {
    top: OnTop,
    chosen: Vec<(Chosen, Target)>,
    /// By window.
    borders: Vec<(isize, Border)>,
    watches: Vec<Watch>,
    /// 置顶窗口的边框.
    bordered: bool,
    colour: Rgb,
}

thread_local! {
    /// Apart from the app's state: an event can come inside any wait of this thread.
    static STATE: RefCell<State> = const {
        RefCell::new(State { top: OnTop::new(), chosen: Vec::new(), borders: Vec::new(), watches: Vec::new(), bordered: true, colour: Rgb(0, 0x78, 0xD4) })
    };
    /// Something happened while the state was in use: everything is looked at once more.
    static MISSED: Cell<bool> = const { Cell::new(false) };
    /// The windows that closed in that time. Looking again does not tell it (SAFE-313).
    static CLOSED: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| {
        let Ok(mut s) = s.try_borrow_mut() else {
            MISSED.set(true);
            return None;
        };
        let r = f(&mut s);
        if MISSED.take() {
            CLOSED.take().into_iter().for_each(|w| s.closed(w));
            s.top.reordered(&System);
            s.follow_all();
        }
        Some(r)
    })
}

impl State {
    /// The windows kept have changed, or whether they have borders has: the hooks and the borders do as well.
    fn follow_all(&mut self) {
        let kept: Vec<Target> = self.top.windows().collect();
        let bordered = self.bordered && border::possible();
        let chosen = self.chosen.iter().map(|(_, t)| *t);
        let mut wanted: Vec<Told> = self.top.followed().chain(chosen).map(|t| Told::Closed(t.process, t.thread)).collect();
        if !kept.is_empty() {
            wanted.push(Told::Order);
        }
        if bordered && !kept.is_empty() {
            wanted.push(Told::Front);
            wanted.extend(kept.iter().map(|t| Told::Changes(t.process)));
        }
        self.watches.retain(|w| wanted.contains(&w.told));
        for told in wanted {
            self.watch(told);
        }
        self.borders.retain(|(w, _)| bordered && kept.iter().any(|t| t.window == *w));
        for t in kept {
            self.follow(t.window);
        }
    }

    /// `target` is what `as_what` is for from now on; `None`: nothing.
    fn choose(&mut self, as_what: Chosen, target: Option<Target>) {
        let was = self.chosen.len();
        self.chosen.retain(|(c, _)| *c != as_what);
        self.chosen.extend(target.map(|t| (as_what, t)));
        if was + self.chosen.len() > 0 {
            self.follow_all();
        }
    }

    fn chosen(&self, as_what: Chosen) -> Option<Target> {
        self.chosen.iter().find(|(c, _)| *c == as_what).map(|(_, t)| *t)
    }

    fn closed(&mut self, window: isize) {
        self.top.closed(window);
        self.chosen.retain(|(_, t)| t.window != window);
    }

    /// Whether that is told. Where it is not, the next change of anything tries again.
    fn watch(&mut self, told: Told) -> bool {
        if !self.watches.iter().any(|w| w.told == told) {
            self.watches.extend(Watch::new(told));
        }
        self.watches.iter().any(|w| w.told == told)
    }

    /// Whether the closing of `target` is told (SAFE-313).
    fn hears_of(&mut self, target: Target) -> bool {
        self.watch(Told::Closed(target.process, target.thread))
    }

    /// The border of `window`, if it is kept, is around it as it is now.
    fn follow(&mut self, window: isize) {
        if !self.bordered || !border::possible() || !self.top.windows().any(|t| t.window == window) {
            return;
        }
        let ring = ring_of(hwnd(window));
        let at = match self.borders.iter().position(|(w, _)| *w == window) {
            Some(at) => at,
            None if ring.is_none() => return,
            None => match Border::new() {
                Some(border) => {
                    // With none there was nobody to hear that it changed.
                    if self.borders.is_empty() {
                        self.colour = accent();
                    }
                    self.borders.push((window, border));
                    self.borders.len() - 1
                }
                None => return log("on top: no border, it could not be left out of pictures"),
            },
        };
        let border = &mut self.borders[at].1;
        match ring {
            Some(ring) => border.show(&ring, self.colour, hwnd(window)),
            None => border.hide(),
        }
    }

    fn happened(&mut self, event: u32, window: isize, whole: bool) {
        match event {
            // The order of all windows, or of the parts of one.
            EVENT_SYSTEM_FOREGROUND | EVENT_OBJECT_REORDER => {
                // SAFETY: a plain query.
                if event == EVENT_OBJECT_REORDER && hwnd(window) != unsafe { GetDesktopWindow() } {
                    return;
                }
                if self.top.reordered(&System) {
                    self.follow_all();
                } else {
                    for at in 0..self.borders.len() {
                        self.follow(self.borders[at].0);
                    }
                }
            }
            _ if !whole || !self.top.followed().chain(self.chosen.iter().map(|(_, t)| *t)).any(|t| t.window == window) => {}
            EVENT_OBJECT_DESTROY => {
                self.closed(window);
                self.follow_all();
            }
            _ => self.follow(window),
        }
    }
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, window: HWND, object: i32, child: i32, _: u32, _: u32) {
    guarded("a window event", || {
        let whole = object == OBJID_WINDOW.0 && child == CHILDID_SELF as i32;
        let heard = with(|s| s.happened(event, window.0 as isize, whole));
        if heard.is_none() && whole && event == EVENT_OBJECT_DESTROY {
            CLOSED.with_borrow_mut(|c| c.push(window.0 as isize));
        }
    });
}

/// One value of a window that the desktop's compositor knows.
fn composed<T: Default>(window: HWND, what: DWMWINDOWATTRIBUTE) -> Option<T> {
    let mut value = T::default();
    // SAFETY: a plain query into a local of the size given.
    unsafe { DwmGetWindowAttribute(window, what, (&raw mut value).cast(), size_of::<T>() as u32) }.ok()?;
    Some(value)
}

/// The border `window` has now; `None` while it shows none (REQ-364): minimised, hidden, on another desktop or all over
/// the screen.
fn ring_of(window: HWND) -> Option<Ring> {
    // SAFETY: plain queries of a window that may go at any time; each that fails ends this.
    let (style, screen) = unsafe {
        if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() || !is_on_top(window) {
            return None;
        }
        (WINDOW_STYLE(GetWindowLongPtrW(window, GWL_STYLE) as u32), MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST))
    };
    if composed::<u32>(window, DWMWA_CLOAKED)? != 0 {
        return None;
    }
    let frame = composed::<RECT>(window, DWMWA_EXTENDED_FRAME_BOUNDS)?;
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (mut dpi, mut same) = (96, 96);
    // SAFETY: as above, into locals.
    unsafe {
        GetMonitorInfoW(screen, &mut info).ok().ok()?;
        let _ = GetDpiForMonitor(screen, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
    }
    let all = info.rcMonitor;
    if frame.left <= all.left && frame.top <= all.top && frame.right >= all.right && frame.bottom >= all.bottom {
        return None;
    }
    // Only Windows 11 says how thick the line is that it draws around a window, and only it makes the corners round.
    let round = style.contains(WS_CAPTION) && composed::<u32>(window, DWMWA_VISIBLE_FRAME_BORDER_THICKNESS).is_some();
    Ring::around(frame, info.rcWork, dpi, round)
}

/// `window` is what `as_what` is for, as it is now; `None`: that is over.
pub fn choose(as_what: Chosen, window: Option<HWND>) {
    with(|s| {
        let target = window.and_then(|w| System.target(w.0 as isize));
        s.choose(as_what, target);
        // It is followed from here. One that closed before this was not, and one that cannot be followed is none.
        if target.is_some_and(|t| !s.hears_of(t) || System.target(t.window) != Some(t)) {
            s.choose(as_what, None);
        }
    });
}

/// 窗口置顶 runs for what `from` is for. That stays followed though `from` ends when the launcher hides.
pub fn run_for(from: Chosen) {
    with(|s| s.choose(Chosen::ToRun, s.chosen(from)));
}

/// What `as_what` is for, unless it closed since.
pub fn chosen(as_what: Chosen) -> Option<Target> {
    with(|s| s.chosen(as_what)).flatten().filter(|t| System.target(t.window) == Some(*t))
}

/// Lets Windows tell what it has to tell this thread: a closing waits until the thread looks at its messages.
pub fn hear() {
    let mut msg = MSG::default();
    // SAFETY: looks at this thread's queue and takes nothing out.
    unsafe {
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
    }
}

/// REQ-362: whether 窗口置顶 would put `target` on top now, or let it go. The same that [`toggle`] goes by.
pub fn next(target: Target) -> bool {
    with(|s| s.top.next(&System, target)).unwrap_or(true)
}

/// REQ-361, with `ticket`: [`answer`] says what became of it. What [`wait`] is to wait for.
pub fn toggle(ticket: u64, target: Target) -> Result<(Vec<isize>, bool), Failure> {
    with(|s| {
        // Before it is looked at, so that there is no moment at which it can close and nothing tells.
        let asked = if s.hears_of(target) { s.top.toggle(&mut System, ticket, target) } else { Err(Failure::Refused) };
        s.follow_all();
        asked?;
        s.top.waits_for(ticket).ok_or(Failure::Refused)
    })
    .unwrap_or(Err(Failure::Refused))
}

/// REQ-363, likewise. `None` when this program keeps no window on top.
pub fn unpin_all(ticket: u64) -> Option<(Vec<isize>, bool)> {
    with(|s| {
        let asked = s.top.unpin_all(&mut System, ticket);
        s.follow_all();
        asked.then(|| s.top.waits_for(ticket)).flatten()
    })
    .flatten()
}

/// What became of what was asked with `ticket`, once the wait for it is over; `None` for any other ticket.
pub fn answer(ticket: u64) -> Option<Answer> {
    with(|s| {
        let windows = s.top.waits_for(ticket)?.0;
        let answer = s.top.answer(&mut System, ticket)?;
        s.follow_all();
        // Should the system take what was asked and not say that it will not do it.
        Some(match answer {
            Answer::Failed(Failure::Refused) if windows.iter().any(|w| outranks(hwnd(*w))) => Answer::Failed(Failure::Elevated),
            answer => answer,
        })
    })
    .flatten()
}

/// 置顶窗口的边框 is this now.
pub fn set_bordered(on: bool) {
    with(|s| {
        if std::mem::replace(&mut s.bordered, on) != on {
            s.follow_all();
        }
    });
}

/// The displays, or the system's colours, may have changed.
pub fn refresh() {
    with(|s| {
        // A window that had none, all over its display, may have one on a larger display.
        if s.bordered && s.top.windows().next().is_some() {
            s.colour = accent();
            s.follow_all();
        }
    });
}

/// REQ-366: the program ends. Nothing of it stays on any window.
pub fn release() {
    let until = Instant::now() + LET_GO_WITHIN;
    // From here on only their closing is followed.
    with(|s| {
        s.top.release(&mut System);
        s.follow_all();
    });
    // While many windows change their order at once, the system now and then says yes to one of them and does nothing
    // (measured). Nobody is there to ask again later.
    while with(|s| s.top.still_there(&System)) == Some(true) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
        hear();
        with(|s| s.top.release_again(&mut System));
    }
    with(|s| {
        s.top = OnTop::new();
        s.follow_all();
    });
}

/// The system's accent colour, or Windows' own blue where it does not say. A test build has that blue.
fn accent() -> Rgb {
    const BLUE: Rgb = Rgb(0, 0x78, 0xD4);
    #[cfg(feature = "desktop-tests")]
    return BLUE;
    #[cfg(not(feature = "desktop-tests"))]
    {
        use std::sync::OnceLock;
        use windows::Win32::System::Com::CoIncrementMTAUsage;
        use windows::UI::ViewManagement::{UIColorType, UISettings};
        // What makes these objects is kept from the first time on, and is gone with COM itself when the last thread that
        // uses COM leaves it. This keeps COM for as long as the program runs.
        static KEEPS: OnceLock<bool> = OnceLock::new();
        // SAFETY: no thread changes its own kind by it; it is never given back.
        if !KEEPS.get_or_init(|| unsafe { CoIncrementMTAUsage() }.is_ok()) {
            return BLUE;
        }
        UISettings::new().and_then(|s| s.GetColorValue(UIColorType::Accent)).map_or(BLUE, |c| Rgb(c.R, c.G, c.B))
    }
}

/// Test builds only: the windows kept on top, each with the strips of its border that show, for the state file.
#[cfg(feature = "desktop-tests")]
pub fn state_lines() -> String {
    with(|s| {
        let strips = |w: isize| s.borders.iter().find(|(b, _)| *b == w).map(|(_, b)| b.strips()).unwrap_or_default();
        let line = |t: Target| {
            let at: Vec<String> = strips(t.window).iter().map(|(h, r)| format!("{}:{},{},{},{}", h.0 as isize, r.left, r.top, r.right, r.bottom)).collect();
            format!("on_top\t{}\t{}\n", t.window, at.join("\t"))
        };
        s.top.windows().map(line).collect()
    })
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard, PoisonError};
    use windows::core::w;
    use windows::Win32::Foundation::WPARAM;
    use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

    /// A window far off every screen, never in front.
    struct Shown(HWND);

    /// One test at a time has windows: many that change their order at once lose a change now and then.
    fn alone() -> MutexGuard<'static, ()> {
        static ONE: Mutex<()> = Mutex::new(());
        ONE.lock().unwrap_or_else(PoisonError::into_inner)
    }

    impl Shown {
        fn new() -> Shown {
            // SAFETY: a class of Windows' own, and a window destroyed on this thread when dropped. The thread sees the
            // pixels of the screen, as the program does.
            Shown(unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!("置顶 test"), WS_POPUP | WS_VISIBLE, -12_000, 100, 200, 120, None, None, None, None).unwrap()
            })
        }

        /// Over `owner`, as Windows keeps it.
        fn owned_by(owner: &Shown) -> Shown {
            // SAFETY: as above. It goes with its owner at the latest.
            Shown(unsafe { CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!("置顶 test"), WS_POPUP | WS_VISIBLE, -12_000, 100, 90, 60, Some(owner.0), None, None, None).unwrap() })
        }

        fn id(&self) -> isize {
            self.0 .0 as isize
        }

        fn place(&self, x: i32, y: i32, wide: i32, high: i32) {
            // SAFETY: our own window.
            unsafe { SetWindowPos(self.0, None, x, y, wide, high, SWP_NOZORDER | SWP_NOACTIVATE) }.unwrap();
        }
    }

    impl Drop for Shown {
        fn drop(&mut self) {
            close_window(self.0);
        }
    }

    fn close_window(w: HWND) {
        // SAFETY: a window of this thread, or none any more.
        unsafe {
            let _ = DestroyWindow(w);
        }
    }

    /// The events come with the messages of this thread.
    fn until(what: &str, is: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !is() {
            assert!(Instant::now() < end, "{what}");
            let mut msg = MSG::default();
            // SAFETY: this thread's own queue.
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn strips(window: isize) -> Vec<(HWND, RECT)> {
        with(|s| s.borders.iter().find(|(w, _)| *w == window).map(|(_, b)| b.strips())).flatten().unwrap_or_default()
    }

    /// What the strips take up together.
    fn around(window: isize) -> Option<RECT> {
        strips(window).into_iter().map(|s| s.1).reduce(|a, b| RECT { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) })
    }

    /// The border is the window's frame and a little more on each side; where Windows cannot have one there is none.
    fn fits(window: &Shown) -> bool {
        if !border::possible() {
            return strips(window.id()).is_empty();
        }
        let frame = composed::<RECT>(window.0, DWMWA_EXTENDED_FRAME_BOUNDS).unwrap();
        around(window.id()).is_some_and(|r| {
            let out = frame.left - r.left;
            (1..=8).contains(&out) && r == RECT { left: frame.left - out, top: frame.top - out, right: frame.right + out, bottom: frame.bottom + out }
        })
    }

    fn hooks() -> usize {
        with(|s| s.watches.iter().map(|w| w.hooks.len()).sum()).unwrap()
    }

    fn toggled(ticket: u64, window: &Shown) -> Option<Answer> {
        let (windows, on) = toggle(ticket, System.target(window.id()).unwrap()).unwrap();
        wait(&windows, on);
        answer(ticket)
    }

    #[test]
    fn k_57_the_border_follows_its_window_and_takes_nothing() {
        let _alone = alone();
        let window = Shown::new();
        assert_eq!(toggled(1, &window), Some(Answer::Changed { window: window.id(), on: true }));
        assert!(is_on_top(window.0) && fits(&window), "{:?}", around(window.id()));
        for (strip, at) in strips(window.id()) {
            let mut affinity = 0;
            // SAFETY: plain queries of our own window.
            let (style, now) = unsafe {
                GetWindowDisplayAffinity(strip, &mut affinity).unwrap();
                let mut now = RECT::default();
                GetWindowRect(strip, &mut now).unwrap();
                (WINDOW_EX_STYLE(GetWindowLongPtrW(strip, GWL_EXSTYLE) as u32), now)
            };
            assert!(style.contains(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST));
            assert_eq!((affinity, now), (WDA_EXCLUDEFROMCAPTURE.0, at));
        }
        window.place(-11_000, 300, 200, 120);
        until("it moved", || fits(&window));
        window.place(-11_000, 300, 500, 400);
        until("it was made larger", || fits(&window));
        // SAFETY: our own window, here and below.
        unsafe {
            let _ = ShowWindow(window.0, SW_HIDE);
        }
        until("it was hidden", || strips(window.id()).is_empty());
        unsafe {
            let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);
        }
        until("it came back", || fits(&window));
        assert_eq!(toggled(2, &window), Some(Answer::Changed { window: window.id(), on: false }));
        assert!(!is_on_top(window.0) && strips(window.id()).is_empty() && hooks() == 0);
    }

    /// Whatever is over a window is over its border (REQ-365).
    #[test]
    fn req_365_the_border_stands_right_over_its_window() {
        let _alone = alone();
        let (lower, upper) = (Shown::new(), Shown::new());
        for (ticket, w) in [(1, &lower), (2, &upper)] {
            toggled(ticket, w);
        }
        let order = |w: &Shown| {
            // SAFETY: a plain query; this thread's windows stay while it looks.
            let above = |w: &HWND| unsafe { GetWindow(*w, GW_HWNDPREV) }.ok().filter(|w| !w.is_invalid());
            let own: Vec<HWND> = strips(w.id()).into_iter().map(|s| s.0).collect();
            let over: Vec<HWND> = std::iter::successors(above(&w.0), above).take(own.len()).collect();
            own.len() == if border::possible() { 4 } else { 0 } && own.iter().all(|s| over.contains(s))
        };
        // The windows of other tests come and go among them.
        until("both have theirs", || order(&lower) && order(&upper));
        // SAFETY: our own window.
        unsafe { SetWindowPos(lower.0, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) }.unwrap();
        until("the lower one was brought up", || order(&lower) && order(&upper));
        release();
    }

    #[test]
    fn req_364_the_switch_takes_the_border_away_and_brings_it_back() {
        let _alone = alone();
        let window = Shown::new();
        toggled(1, &window);
        set_bordered(false);
        assert!(strips(window.id()).is_empty() && is_on_top(window.0));
        assert_eq!(hooks(), 2, "only its closing and the order are told");
        set_bordered(true);
        assert!(fits(&window));
        release();
    }

    #[test]
    fn safe_313_a_window_that_closes_is_let_go_of() {
        let _alone = alone();
        let (window, other) = (Shown::new(), Shown::new());
        toggled(1, &window);
        toggled(2, &other);
        close_window(window.0);
        until("it closed", || with(|s| s.top.windows().count()) == Some(1));
        assert!(strips(window.id()).is_empty() && fits(&other));
        let (windows, on) = unpin_all(3).unwrap();
        // After it come Windows' own, for typing, that it owns.
        assert_eq!((windows[0], on), (other.id(), false));
        wait(&windows, on);
        assert_eq!(answer(3), Some(Answer::Unpinned { done: 1, stuck: 0 }));
        assert_eq!(unpin_all(4), None);
    }

    /// The launcher came up in front of it, and it closed before Enter. The next window of the same program has its handle: no
    /// look at it tells that.
    #[test]
    fn safe_313_the_chosen_window_is_followed_while_the_launcher_shows() {
        let _alone = alone();
        let window = Shown::new();
        // SAFETY: what Windows would say, of a window that is still there.
        let told = || unsafe { on_event(HWINEVENTHOOK::default(), EVENT_OBJECT_DESTROY, window.0, OBJID_WINDOW.0, CHILDID_SELF as i32, 0, 0) };
        choose(Chosen::AtSummon, Some(window.0));
        assert_eq!((chosen(Chosen::AtSummon).map(|t| t.window), hooks()), (Some(window.id()), 1));
        told();
        assert_eq!((chosen(Chosen::AtSummon), hooks()), (None, 0));
        // It hides: nothing is followed while it is away.
        choose(Chosen::AtSummon, Some(window.0));
        choose(Chosen::AtSummon, None);
        assert_eq!(hooks(), 0);
        // What it runs for stays followed when it hides.
        choose(Chosen::AtSummon, Some(window.0));
        run_for(Chosen::AtSummon);
        choose(Chosen::AtSummon, None);
        assert_eq!(hooks(), 1);
        told();
        assert_eq!((chosen(Chosen::ToRun), hooks()), (None, 0));
    }

    #[test]
    fn req_361_windows_keep_their_order_whoever_owns_them() {
        // 1 owns 11 and 13, and 11 owns 12, which lies between them.
        assert_eq!(owned_by(1, vec![(11, 1), (12, 11), (21, 2), (13, 1)]), [(11, 1), (12, 11), (13, 1)]);
        assert_eq!(owned_by(1, vec![(12, 11), (13, 1), (11, 1)]), [(13, 1), (11, 1), (12, 11)], "one that lies under its owner");
        assert_eq!(owned_by(11, vec![(11, 1), (12, 11), (13, 1)]), [(12, 11)]);
        assert_eq!(owned_by(5, vec![(6, 7), (7, 6)]), [], "none of its own");
    }

    /// The next one with its handle could not be told from it.
    #[test]
    fn safe_313_a_window_that_cannot_be_followed_is_not_chosen_or_asked() {
        let _alone = alone();
        let window = Shown::new();
        let target = System.target(window.id()).unwrap();
        NO_HOOK.set(true);
        choose(Chosen::AtSummon, Some(window.0));
        assert_eq!((chosen(Chosen::AtSummon), toggle(1, target)), (None, Err(Failure::Refused)));
        NO_HOOK.set(false);
        assert!(!is_on_top(window.0) && hooks() == 0);
        // What failed is not kept as if it told something.
        choose(Chosen::AtSummon, Some(window.0));
        assert_eq!((chosen(Chosen::AtSummon), hooks()), (Some(target), 1));
        choose(Chosen::AtSummon, None);
    }

    /// A tool window that its own program keeps on top, and one that is there only because of its owner.
    #[test]
    fn safe_313_a_tool_window_on_top_by_itself_stays_there() {
        let _alone = alone();
        for way in 0..3 {
            let main = Shown::new();
            let (float, plain) = (Shown::owned_by(&main), Shown::owned_by(&main));
            let of_float = Shown::owned_by(&float);
            // SAFETY: our own window.
            unsafe { SetWindowPos(float.0, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) }.unwrap();
            let tops = || [&main, &float, &of_float, &plain].map(|w| is_on_top(w.0));
            assert_eq!(tops(), [false, true, true, false]);
            assert_eq!(toggled(1, &main), Some(Answer::Changed { window: main.id(), on: true }));
            assert_eq!(tops(), [true; 4]);
            let late = Shown::owned_by(&plain);
            assert!(is_on_top(late.0), "Windows puts it over its owner");
            match way {
                0 => assert_eq!(toggled(2, &main), Some(Answer::Changed { window: main.id(), on: false })),
                1 => {
                    let (windows, on) = unpin_all(2).unwrap();
                    wait(&windows, on);
                    assert_eq!(answer(2), Some(Answer::Unpinned { done: 1, stuck: 0 }));
                }
                _ => release(),
            }
            assert_eq!((tops(), is_on_top(late.0)), ([false, true, true, false], false), "way {way}");
            assert_eq!(hooks(), 0);
        }
    }

    /// The windows of another program do what they are asked on their own thread. One of them is on top by itself, and with that
    /// Windows was measured to leave its owner where it was. None may be behind the one that owns it.
    #[test]
    fn req_361_a_window_of_another_thread_goes_on_top_under_its_tool_windows() {
        let _alone = alone();
        for by_itself in [false, true] {
            let (tell, told) = std::sync::mpsc::channel();
            let there = std::thread::spawn(move || {
                let main = Shown::new();
                let (plain, tool) = (Shown::owned_by(&main), Shown::owned_by(&main));
                if by_itself {
                    // SAFETY: a window of this thread.
                    unsafe { SetWindowPos(tool.0, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) }.unwrap();
                }
                tell.send([main.id(), plain.id(), tool.id()]).unwrap();
                let mut msg = MSG::default();
                // SAFETY: this thread's own queue, until it is told to end.
                while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
                    unsafe { DispatchMessageW(&msg) };
                }
            });
            let [main, plain, tool] = told.recv().unwrap();
            let target = System.target(main).unwrap();
            let press = |ticket| {
                let (windows, on) = toggle(ticket, target).unwrap();
                wait(&windows, on);
                answer(ticket)
            };
            let tops = || [main, plain, tool].map(|w| System.is_on_top(w));
            assert_eq!(press(1), Some(Answer::Changed { window: main, on: true }), "{by_itself}");
            until("those it owns are over it", || {
                // SAFETY: a plain query.
                let above = |w: &HWND| unsafe { GetWindow(*w, GW_HWNDPREV) }.ok().filter(|w| !w.is_invalid());
                let over: Vec<isize> = std::iter::successors(above(&hwnd(main)), above).map(|w| w.0 as isize).collect();
                tops() == [true; 3] && over.contains(&plain) && over.contains(&tool)
            });
            assert_eq!(press(2), Some(Answer::Changed { window: main, on: false }));
            until("only what was there by itself is", || tops() == [false, false, by_itself]);
            // SAFETY: it ends that loop.
            unsafe { PostThreadMessageW(target.thread, WM_QUIT, WPARAM(0), LPARAM(0)) }.unwrap();
            there.join().unwrap();
        }
    }

    /// Nothing but the closing tells it from the next window of the same program with the same handle.
    #[test]
    fn safe_313_a_window_is_followed_from_before_it_is_asked() {
        let _alone = alone();
        let (window, its) = (Shown::new(), Shown::new());
        // SAFETY: our own window.
        unsafe { SetWindowPos(its.0, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) }.unwrap();
        for (ticket, w, on) in [(1, &window, true), (2, &its, false)] {
            let was = System.target(w.id()).unwrap();
            assert_eq!(toggle(ticket, was).unwrap().1, on);
            assert!(hooks() > 0);
            close_window(w.0);
            until("it closed", || with(|s| s.top.followed().any(|t| t == was)) == Some(false));
            assert_eq!(answer(ticket), Some(Answer::Failed(Failure::NoWindow)));
            assert_eq!(hooks(), 0);
            assert_eq!(toggle(3, was), Err(Failure::NoWindow), "chosen before it closed");
            assert_eq!(hooks(), 0);
        }
    }

    #[test]
    fn safe_313_a_closing_told_while_the_state_is_in_use_is_not_lost() {
        let _alone = alone();
        let window = Shown::new();
        toggled(1, &window);
        // SAFETY: what Windows would say, of a window that is still there: no look at it tells that it is another one.
        with(|_| unsafe { on_event(HWINEVENTHOOK::default(), EVENT_OBJECT_DESTROY, window.0, OBJID_WINDOW.0, CHILDID_SELF as i32, 0, 0) });
        assert_eq!((with(|s| s.top.windows().count()), hooks()), (Some(0), 0));
    }

    /// With the border off too: otherwise it would be let go of again when its own program has put it back (REQ-363).
    #[test]
    fn req_363_a_window_somebody_else_lets_go_is_no_longer_ours() {
        let _alone = alone();
        let place = |w: &Shown, at| {
            // SAFETY: our own window.
            unsafe { SetWindowPos(w.0, Some(at), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) }.unwrap();
        };
        for bordered in [true, false] {
            let window = Shown::new();
            set_bordered(bordered);
            toggled(1, &window);
            place(&window, HWND_NOTOPMOST);
            until("it was let go", || with(|s| s.top.windows().count()) == Some(0));
            assert_eq!(hooks(), 0);
            place(&window, HWND_TOPMOST);
            assert_eq!(unpin_all(2), None);
            assert!(is_on_top(window.0));
        }
        set_bordered(true);
    }

    /// It had no border when the displays changed, so there was none to change.
    #[test]
    fn k_57_a_change_of_the_displays_is_looked_at_without_a_border_too() {
        let _alone = alone();
        let window = Shown::new();
        toggled(1, &window);
        with(|s| s.borders.clear());
        refresh();
        assert!(fits(&window));
        release();
    }

    /// The end waits a moment for its windows. One that closes in that time is not looked for by its handle again.
    #[test]
    fn safe_313_a_closing_is_heard_while_the_program_ends() {
        let _alone = alone();
        let window = Shown::new();
        toggled(1, &window);
        with(|s| {
            s.top.release(&mut System);
            s.follow_all();
        });
        // Windows gives it windows of its own for typing, which are on top because it is.
        assert_eq!((hooks(), strips(window.id()).len(), with(|s| s.top.followed().any(|t| t.window == window.id()))), (1, 0, Some(true)));
        close_window(window.0);
        let mut msg = MSG::default();
        // SAFETY: as the end does.
        unsafe {
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        }
        assert_eq!((hooks(), with(|s| s.top.followed().count())), (0, Some(0)));
    }

    #[test]
    fn k_59_the_end_leaves_nothing_on_any_window() {
        let _alone = alone();
        let (ours, its) = (Shown::new(), Shown::new());
        // SAFETY: our own windows, here and below.
        unsafe { SetWindowPos(its.0, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) }.unwrap();
        let place = |w: &Shown| {
            let mut r = RECT::default();
            unsafe { GetWindowRect(w.0, &mut r) }.unwrap();
            r
        };
        let was = place(&ours);
        toggled(1, &ours);
        release();
        assert_eq!((is_on_top(ours.0), place(&ours), hooks()), (false, was, 0));
        assert!(strips(ours.id()).is_empty());
        assert!(is_on_top(its.0), "it was put there by somebody else");
    }

    /// Threads of the program use COM and leave it again. The colour can still be read then.
    #[test]
    #[cfg(not(feature = "desktop-tests"))]
    fn req_364_the_colour_can_be_read_after_every_other_thread_has_left_com() {
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
        let first = std::thread::spawn(|| {
            // SAFETY: a balanced pair on a thread of its own.
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
            let colour = accent();
            unsafe { CoUninitialize() };
            colour
        });
        let first = first.join().unwrap();
        assert!(std::thread::spawn(accent).join().unwrap() == first);
    }

    #[test]
    fn req_367_a_process_trusted_no_more_than_this_one_does_not_outrank_it() {
        let _alone = alone();
        let window = Shown::new();
        assert!(!outranks(window.0));
        // SAFETY: a plain query; the handle of this process needs no closing.
        assert!(integrity(unsafe { GetCurrentProcess() }).is_some_and(|i| i >= 0x1000));
        assert_eq!(System.target(0x7FFF_FFF0), None);
    }
}
