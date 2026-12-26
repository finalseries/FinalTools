//! 抢回呼出快捷键 (off by default): when another program takes the summon hotkey, a low-level keyboard hook sees the
//! combination first, keeps it from that program and tells the launcher's window. The hook exists only while something needs
//! it ([`KeyHook`]); it compares each key-down with one combination and stores, logs and passes on nothing else.
//!
//! It is in whether or not the combination could be registered here: a program that takes it by a hook of its own registers
//! nothing, so the registration succeeds and its message never comes. The system asks the hook that was put in last first, so
//! this one is put in again each time a modifier of the combination goes down ([`leads`]): it is the first by the time the main
//! key comes, whenever the other program put its own in.
//!
//! How the window is told: the hook posts [`WM_TAKEN`]. That alone would bring the window up without the keyboard: a
//! process may take the foreground when it "received the last input event"
//! (https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setforegroundwindow), and a key the hook
//! keeps is received by nobody. So the window then registers a hotkey of its own ([`RELAY_ID`]) for one moment, F24 or
//! another of F13 to F23 with the modifiers that are down, presses that key itself and summons on its WM_HOTKEY. The hook lets the key through only while the modifiers are still
//! those of that hotkey, so no program gets a stray F24. Between
//! presses nothing but the summon is taken from anyone. When no such key is free or none comes back
//! ([`RELAY_MS`]), the summon goes on without it.
//!
//! What it rests on (pages opened 2026-12-23):
//! - "it may return a nonzero value to prevent the system from passing the message to the rest of the hook chain";
//!   "This hook is called in the context of the thread that installed it"; "Therefore, the thread that installed the
//!   hook must have a message loop"; "it should run the hooks on a dedicated thread"
//!   (https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc). So the hook has a thread of its own
//!   and its procedure only compares and posts.
//! - The same page: a hook that takes too long "is silently removed without being called" and "There is no way for the
//!   application to know whether the hook is removed". So it is put in again once a minute ([`AGAIN_MS`]), which also
//!   puts it in after hooks other programs added later.
//! - The same page: a key's asynchronous state is not yet updated inside the procedure. That is the key of the event;
//!   the modifiers went down in earlier events, so theirs is read with `GetAsyncKeyState`.
//!
//! 单按 Win 键呼出 (REQ-440, REQ-441; off by default) uses the same hook. [`wintap`] says which release of a Win key ends a tap;
//! such a release is kept, and [`release_masked`] puts it in again behind a key that does nothing ([`wintap::MASK`]), so that
//! the system does not open Start; all in one go and before the procedure answers, so that no key of the person's comes
//! between. Then the launcher is told, and gives the tap back where it is Start's after all ([`give_tap`]). While a hotkey field
//! records, the hook is in as well, for Start to stay closed.
//!
//! Named limits: a window of an elevated program gives this program's hook no keys. Another program's hook may still come
//! first for a combination without a modifier, when it keeps the modifier's press too, or when it goes in again at the same
//! press as this one does.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU8, Ordering};
use std::sync::{mpsc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ft_common::summon::Hotkey;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use ft_prefs_core::table::{HotkeyId, Registrar};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_CONTROL, VK_F13,
    VK_F24, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, KillTimer, PeekMessageW, PostMessageW, PostThreadMessageW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, HC_ACTION,
    HHOOK, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, MSG, PM_REMOVE, WH_KEYBOARD_LL, WM_APP, WM_KEYDOWN, WM_SYSKEYDOWN, WM_TIMER,
};

use crate::util::log;
use crate::wintap;

/// Posted to the launcher's window: the combination was pressed and kept from the program in front.
pub const WM_TAKEN: u32 = WM_APP + 34;
/// [`WM_TAKEN`]'s wParam: the relay key was stopped on its way, since the modifiers were no longer those of its hotkey.
pub const STRAYED: usize = 1;
/// [`WM_TAKEN`]'s wParam: it was a tap of the Win key that was kept, from the system. The lParam says when ([`tapped_at`]).
pub const TAPPED: usize = 2;
/// WM_HOTKEY's id for the relay: the highest a program may use (RegisterHotKey's page), far above the table's.
pub const RELAY_ID: u16 = HotkeyId::LAST;

/// The launcher's window: the relay key did not come back in [`RELAY_MS`].
pub const RELAY_TIMER: usize = 9;
const RELAY_MS: u32 = 200;

/// In `dwExtraInfo` of the relay key's events, so that the hook knows them.
const MARK: usize = 0x4654_524C;
/// The same for the release of a Win key and the key before it ([`release_masked`]).
const MASKED: usize = 0x4654_5754;
/// The same for a tap given back to the system ([`give_tap`]).
const GIVEN: usize = 0x4654_4754;

const AGAIN_MS: u32 = 60_000;
/// To the hook's thread: take nothing more, and go once the keys kept so far are up.
const WM_END: u32 = WM_APP + 1;
/// To the hook's thread: a modifier of the combination went down, so the hook went in again, before all others, and the older
/// one is to go.
const WM_FIRST: u32 = WM_APP + 2;
const ENDING_MS: u32 = 50;
/// A tap is given back this long after the hook kept it, and no later: Start would come out of nowhere.
const GIVE: Duration = Duration::from_secs(2);
/// A hook told to end stays this long after the last tap it kept, longer than [`GIVE`], so that it is in for every tap given back.
const STAY: Duration = Duration::from_secs(3);
/// A kept key that is held repeats sooner than this: the longest delay the keyboard's settings offer is a second
/// (https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-systemparametersinfow, SPI_SETKEYBOARDDELAY).
/// After more, its release was missed (the window in front was an elevated program's, say) and a press is a new one.
const SILENT: Duration = Duration::from_millis(1500);

/// The combination to take, packed; 0 takes nothing. Written by the launcher's thread, read by the hook's.
static WANTED: AtomicU32 = AtomicU32::new(0);
static TARGET: AtomicIsize = AtomicIsize::new(0);
/// The relay hotkey while it is registered, packed; else 0. Written by the launcher's thread, read by the hook's.
static RELAY: AtomicU32 = AtomicU32::new(0);
/// What the hook does with a tap of the Win key, a [`Taps`]. Written by the launcher's thread, read by the hook's.
static TAPS: AtomicU8 = AtomicU8::new(Taps::Pass as u8);
/// The Win keys the person has down, by the events the hook saw ([`wintap::held`]); 0: none. After a tap this is so at once, while the system may still have the
/// key as down until it has worked off the release that was put in. Written by the hook's thread, read by the launcher's.
static WIN_HELD: AtomicU8 = AtomicU8::new(0);
/// The relay key's press was stopped: its release is to be stopped as well.
static STOPPED: AtomicBool = AtomicBool::new(false);
/// The main keys that were kept and are down; more than one only when the combination changed meanwhile. One list for
/// every hook: one that is ending and one put in after it see the same press.
static KEPT: Mutex<Vec<Kept>> = Mutex::new(Vec::new());
/// The times in [`TAPPED`]'s lParam count from here.
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

thread_local! {
    /// The hook's thread was told to end.
    static ENDING: Cell<bool> = const { Cell::new(false) };
    /// What this thread has in, the last one last.
    static HOOKS: RefCell<Vec<HHOOK>> = const { RefCell::new(Vec::new()) };
    /// The event being handed on: while two of this thread's hooks are in, it comes to the older one as well.
    static PASSING: Cell<Option<Event>> = const { Cell::new(None) };
    /// The Win key that is down.
    static WIN: Cell<Option<wintap::Press>> = const { Cell::new(None) };
    /// When this thread kept a tap last and told of it. Its own: a hook put in later never makes an older one stay.
    static TAPPED_AT: Cell<Option<Instant>> = const { Cell::new(None) };
    /// The press of a tap given back was stopped: its release is to be stopped as well.
    static GIVEN_STOPPED: Cell<bool> = const { Cell::new(false) };
}

/// One key event, told from others by all that is said of it: which message, key, scan code, flags, time and mark.
type Event = (usize, u32, u32, u32, u32, usize);

/// Never 0 for a combination with a main key.
pub fn pack(hk: Hotkey) -> u32 {
    u32::from(hk.virtual_key) | u32::from(hk.ctrl) << 16 | u32::from(hk.alt) << 17 | u32::from(hk.shift) << 18 | u32::from(hk.win) << 19
}

pub fn unpack(v: u32) -> Hotkey {
    let has = |bit: u32| v & (1 << bit) != 0;
    Hotkey { ctrl: has(16), alt: has(17), shift: has(18), win: has(19), virtual_key: v as u16 }
}

/// A main key from the press that was taken to its release: its repeats and its release are kept as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kept {
    vk: u16,
    /// The press or its last repeat.
    last: Instant,
    /// Another key went down since: the keyboard repeats that one now, and this one no more.
    over: bool,
}

/// What the procedure does with one key event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Pass,
    /// Kept from every program, and nothing said: a repeat, or the release of a press that was taken.
    Keep,
    /// Kept, and the launcher told.
    Take,
}

/// One key event against the wanted combination. `before` is asked only for a key that was kept and for the wanted main
/// key, `pressed` only for the latter's key-down. `before`: the system has the key as down already, so a program got a
/// press of it, and the rest of that press is the program's. For the system a kept key is never down: then what was
/// kept is a press whose release was missed.
fn judge(wanted: u32, kept: &mut Vec<Kept>, vk: u16, down: bool, now: Instant, before: impl Fn() -> bool, pressed: impl FnOnce() -> Hotkey) -> Key {
    if down {
        kept.iter_mut().filter(|k| k.vk != vk).for_each(|k| k.over = true);
    }
    if let Some(i) = kept.iter().position(|k| k.vk == vk) {
        let ours = !before();
        if ours && down && !kept[i].over && now.duration_since(kept[i].last) < SILENT {
            kept[i].last = now;
            return Key::Keep;
        }
        kept.swap_remove(i);
        if ours && !down {
            return Key::Keep;
        }
    }
    if !down || wanted == 0 || unpack(wanted).virtual_key != vk || before() || pack(pressed()) != wanted {
        return Key::Pass;
    }
    kept.push(Kept { vk, last: now, over: false });
    Key::Take
}

/// A key that was kept is still down, as far as is known.
fn still_kept(kept: &[Kept], now: Instant) -> bool {
    kept.iter().any(|k| now.duration_since(k.last) < SILENT)
}

/// `vk` is a modifier of `wanted`, so its press may be the beginning of the combination.
fn leads(wanted: u32, vk: u16) -> bool {
    let hk = unpack(wanted);
    match VIRTUAL_KEY(vk) {
        VK_CONTROL | VK_LCONTROL | VK_RCONTROL => hk.ctrl,
        VK_MENU | VK_LMENU | VK_RMENU => hk.alt,
        VK_SHIFT | VK_LSHIFT | VK_RSHIFT => hk.shift,
        VK_LWIN | VK_RWIN => hk.win,
        _ => false,
    }
}

fn is_down(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: a plain query.
    unsafe { GetAsyncKeyState(i32::from(vk.0)) < 0 }
}

fn with_modifiers_down(virtual_key: u16) -> Hotkey {
    Hotkey {
        ctrl: is_down(VK_CONTROL),
        alt: is_down(VK_MENU),
        shift: is_down(VK_SHIFT),
        win: is_down(VK_LWIN) || is_down(VK_RWIN),
        virtual_key,
    }
}

/// Ctrl, Alt, Shift or the Win key that is not `win` is down.
fn others_down(win: u16) -> bool {
    [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN].into_iter().any(|vk| vk.0 != win && is_down(vk))
}

/// The person is at something else than the tap that was kept: a Win key is down again (`win_held`, [`WIN_HELD`]), or another
/// modifier is. The system's word on the Win key is not asked, as it may be from before the release of the tap.
fn busy(win_held: bool, down: impl Fn(VIRTUAL_KEY) -> bool) -> bool {
    win_held || [VK_CONTROL, VK_MENU, VK_SHIFT].into_iter().any(down)
}

/// Whether an event of a tap given back is to be stopped. The person may have pressed Win after [`give_tap`] looked and before
/// the event came: its release would let go of the key they hold. `stopped`: its press was.
/// Once the press is by, only the same key held by the person stops the release: nothing else would let go of it.
/// `modifiers`: Ctrl, Alt or Shift is down, which stops the press as well: Win with it would be a combination nobody pressed.
fn stops_given(stopped: bool, down: bool, held: u8, modifiers: impl FnOnce() -> bool) -> bool {
    if down {
        held != 0 || modifiers()
    } else {
        stopped || held & wintap::LEFT != 0
    }
}

/// The hook kept a tap within `time`.
fn tapped_within(at: Option<Instant>, now: Instant, time: Duration) -> bool {
    at.is_some_and(|at| now.duration_since(at) < time)
}

/// [`TAPPED`]'s lParam for a tap kept at `at`, in milliseconds.
fn tapped_lparam(at: Instant) -> LPARAM {
    LPARAM(at.duration_since(*START).as_millis() as isize)
}

/// When the hook kept the tap that [`TAPPED`]'s lParam tells of.
pub fn tapped_at(lp: LPARAM) -> Instant {
    *START + Duration::from_millis(lp.0.max(0) as u64)
}

/// One key event of the hook's own about the Win key, told from the person's by `mark`.
fn own_key(mark: usize, vk: u32, scan: u32, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk as u16), wScan: scan as u16, dwFlags: flags, dwExtraInfo: mark, ..Default::default() } },
    }
}

/// A tap that was kept, and is the system's after all: Win goes down and up once more, and Start opens. Not while the Win key or
/// another modifier is down again: the person is at something else. `at`: when the hook kept it.
pub fn give_tap(at: Instant) {
    if busy(WIN_HELD.load(Ordering::Relaxed) != 0, is_down) {
        return;
    }
    if !tapped_within(Some(at), Instant::now(), GIVE) {
        log("hotkeys: a tap of the Win key is not given back: too late");
        return;
    }
    let win = u32::from(VK_LWIN.0);
    let keys = [own_key(GIVEN, win, 0, KEYEVENTF_EXTENDEDKEY), own_key(GIVEN, win, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP)];
    let mut sent = put_in_keys(&keys);
    // The press alone would leave Win down for every key that follows.
    for _ in 0..3 {
        if sent == 1 {
            sent += put_in_keys(&keys[1..]);
        }
    }
    if sent != 2 {
        log(&format!("hotkeys: a tap of the Win key could not be given back ({sent} of 2 events)"));
    }
}

/// How many of `keys` the system took, from the first on.
fn put_in_keys(keys: &[INPUT]) -> u32 {
    // SAFETY: input structures the caller built.
    unsafe { SendInput(keys, std::mem::size_of::<INPUT>() as i32) }
}

/// The release of the Win key in `event`, put in again behind [`wintap::MASK`]. False: it was not, and the one that came is to
/// go on, so that the key never stays down.
fn release_masked(event: &KBDLLHOOKSTRUCT) -> bool {
    let extended = if event.flags.contains(LLKHF_EXTENDED) { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
    let mask = u32::from(wintap::MASK);
    let keys = [
        own_key(MASKED, mask, 0, KEYBD_EVENT_FLAGS(0)),
        own_key(MASKED, mask, 0, KEYEVENTF_KEYUP),
        own_key(MASKED, event.vkCode, event.scanCode, KEYEVENTF_KEYUP | extended),
    ];
    let sent = put_in_keys(&keys);
    if sent == 1 {
        // The key before it is not to stay down either.
        put_in_keys(&keys[1..2]);
    }
    sent == 3
}

fn tell(what: usize, lp: LPARAM) {
    let target = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
    // SAFETY: posting numbers to our own window.
    let _ = unsafe { PostMessageW(Some(target), WM_TAKEN, WPARAM(what), lp) };
}

/// The relay key on its way: a modifier that went up since its hotkey was registered would make it a plain F24 for the
/// program in front. It is stopped then, and the launcher told to go on without it.
fn stops_relay(relay: u32, down: bool, now: impl FnOnce() -> Hotkey) -> bool {
    if !down {
        return STOPPED.swap(false, Ordering::Relaxed);
    }
    let stops = relay == 0 || pack(now()) != relay;
    STOPPED.store(stops, Ordering::Relaxed);
    if stops {
        tell(STRAYED, LPARAM(0));
    }
    stops
}

unsafe extern "system" fn on_key(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION the system passes a KBDLLHOOKSTRUCT that lives through the call.
        let event = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        let whole: Event = (wp.0, event.vkCode, event.scanCode, event.flags.0, event.time, event.dwExtraInfo);
        if PASSING.get() == Some(whole) {
            // SAFETY: handing the event on as it came.
            return unsafe { CallNextHookEx(None, code, wp, lp) };
        }
        let vk = event.vkCode as u16;
        let down = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if event.dwExtraInfo == MARK {
            if stops_relay(RELAY.load(Ordering::Relaxed), down, || with_modifiers_down(vk)) {
                return LRESULT(1);
            }
            return hand_on(whole, code, wp, lp);
        }
        if event.dwExtraInfo == MASKED {
            return hand_on(whole, code, wp, lp);
        }
        if event.dwExtraInfo == GIVEN {
            let stop = stops_given(GIVEN_STOPPED.get(), down, WIN_HELD.load(Ordering::Relaxed), || busy(false, is_down));
            GIVEN_STOPPED.set(stop && down);
            return if stop { LRESULT(1) } else { hand_on(whole, code, wp, lp) };
        }
        // Whether taps are kept now or not: that may change while the key is down.
        let mut win = WIN.get();
        let now = Instant::now();
        let tap = wintap::judge(&mut win, vk, down, now, || is_down(VIRTUAL_KEY(vk)), || others_down(vk));
        WIN.set(win);
        WIN_HELD.store(wintap::held(WIN_HELD.load(Ordering::Relaxed), vk, down, tap), Ordering::Relaxed);
        let taps = if ENDING.get() { Taps::Pass as u8 } else { TAPS.load(Ordering::Relaxed) };
        if tap && taps != Taps::Pass as u8 && release_masked(event) {
            if taps == Taps::Tell as u8 {
                TAPPED_AT.set(Some(now));
                tell(TAPPED, tapped_lparam(now));
            }
            return LRESULT(1);
        }
        let wanted = if ENDING.get() { 0 } else { WANTED.load(Ordering::Relaxed) };
        // The state inside the procedure is from before this event (LowLevelKeyboardProc's page).
        let before = || is_down(VIRTUAL_KEY(vk));
        if down && leads(wanted, vk) && !before() {
            // From in here, while the system waits for the answer: the next key, however soon, comes to the new one. Where that
            // fails, the loop tries again.
            let _ = go_first();
            // SAFETY: a message with no pointers to this thread, whose loop it is.
            let _ = unsafe { PostThreadMessageW(GetCurrentThreadId(), WM_FIRST, WPARAM(0), LPARAM(0)) };
        }
        let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
        let key = judge(wanted, &mut kept, vk, down, Instant::now(), before, || with_modifiers_down(vk));
        drop(kept);
        if key == Key::Take {
            tell(0, LPARAM(0));
        }
        if key != Key::Pass {
            return LRESULT(1);
        }
        return hand_on(whole, code, wp, lp);
    }
    // SAFETY: handing the event on as it came.
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// On to the next hook, which may be an older one of this thread: that hands it on and judges it no more.
fn hand_on(event: Event, code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let outer = PASSING.replace(Some(event));
    // SAFETY: handing the event on as it came, from the procedure that was called with it.
    let answer = unsafe { CallNextHookEx(None, code, wp, lp) };
    PASSING.set(outer);
    answer
}

/// `vk` down and up, with whatever modifiers are down. False: it was not put in.
pub fn press(vk: u16) -> bool {
    let key = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), dwFlags: flags, dwExtraInfo: MARK, ..Default::default() } },
    };
    // SAFETY: two input structures built here.
    unsafe { SendInput(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)], std::mem::size_of::<INPUT>() as i32) == 2 }
}

fn put_in() -> windows::core::Result<HHOOK> {
    // SAFETY: a procedure of this module, for every thread of the desktop, called on this thread.
    unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), Some(GetModuleHandleW(None)?.into()), 0) }
}

fn take_out(hook: HHOOK) {
    // SAFETY: a hook this thread put in. It may be gone already (removed by the system): nothing is left to do then.
    let _ = unsafe { UnhookWindowsHookEx(hook) };
}

/// The hook goes in once more, before all others. Those of this thread that are in stay until [`take_out_older`].
fn go_first() -> windows::core::Result<()> {
    let hook = put_in()?;
    HOOKS.with_borrow_mut(|h| h.push(hook));
    Ok(())
}

/// Only the hook that was put in last stays. A key whose way through the hooks began before that one was in, and that has yet to
/// come to an older one, would come to neither: it is judged first. Looking for a message calls the hook for every key that
/// waits ("Dispatches incoming nonqueued messages",
/// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-peekmessagew).
fn take_out_older() {
    let mut msg = MSG::default();
    // SAFETY: this thread's own queue.
    while unsafe { PeekMessageW(&mut msg, None, WM_FIRST, WM_FIRST, PM_REMOVE) }.as_bool() {}
    let older = HOOKS.with_borrow_mut(|h| h.drain(..h.len().saturating_sub(1)).collect::<Vec<_>>());
    older.into_iter().for_each(take_out);
}

/// The hook's thread: says its id once the hook is in, then waits for the timer and the end. Told to end, it stays
/// until every key it kept is up (or silent for [`SILENT`]), so that no program gets the rest of a press it never saw begin, and
/// for [`STAY`] after a tap.
fn hook_thread(ready: mpsc::Sender<Result<u32, String>>) {
    if let Err(e) = go_first() {
        let _ = ready.send(Err(e.to_string()));
        return;
    }
    // From here the hook counts the Win keys; what is down already the system says.
    let down = |vk, bit| if is_down(vk) { bit } else { 0 };
    WIN_HELD.store(down(VK_LWIN, wintap::LEFT) | down(VK_RWIN, wintap::RIGHT), Ordering::Relaxed);
    let mut msg = MSG::default();
    // SAFETY: a thread timer and this thread's own message loop; no window is involved.
    unsafe {
        SetTimer(None, 0, AGAIN_MS, None);
        // The queue exists once a message function ran, so WM_END posted after `ready` is not lost.
        let _ = ready.send(Ok(GetCurrentThreadId()));
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.message == WM_END {
                ENDING.set(true);
                SetTimer(None, 0, ENDING_MS, None);
            }
            if ENDING.get() {
                let now = Instant::now();
                if !still_kept(&KEPT.lock().unwrap_or_else(PoisonError::into_inner), now) && !tapped_within(TAPPED_AT.get(), now, STAY) {
                    break;
                }
            } else if matches!(msg.message, WM_TIMER | WM_FIRST) {
                // The new one first: there is no moment without a hook. The press of a modifier has put it in already.
                if HOOKS.with_borrow(|h| h.len()) < 2 {
                    if let Err(e) = go_first() {
                        log(&format!("hotkeys: the take-back hook could not be put in again ({e})"));
                    }
                }
                take_out_older();
            }
        }
    }
    HOOKS.take().into_iter().for_each(take_out);
}

/// The hook, while 抢回呼出快捷键 or 单按 Win 键呼出 is on or a hotkey field records; dropping it ends the taking at once, and
/// takes the hook out as soon as no key it kept is down and no tap can be given back any more. Nothing waits for that.
pub struct KeyHook {
    id: u32,
    hwnd: HWND,
    /// It takes the summon's combination back, and is not in for the Win key alone.
    pub takes: bool,
    /// What is on its way to the summon.
    kept: wintap::Kept,
    /// The relay hotkey is registered, and its key on the way.
    waiting: bool,
}

impl KeyHook {
    /// Puts the hook in, for `hwnd`. It takes nothing until [`KeyHook::want`] names a combination or [`KeyHook::keep_taps`]
    /// is told to.
    pub fn start(hwnd: HWND) -> Result<KeyHook, String> {
        TARGET.store(hwnd.0 as isize, Ordering::Relaxed);
        LazyLock::force(&START);
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new().name("take-back".into()).spawn(move || hook_thread(tx)).map_err(|e| e.to_string())?;
        let id = rx.recv().map_err(|e| e.to_string())??;
        Ok(KeyHook { id, hwnd, takes: false, kept: wintap::Kept::default(), waiting: false })
    }

    /// The combination taken from here on; `None`: every key passes.
    pub fn want(&mut self, hk: Option<Hotkey>) {
        WANTED.store(hk.filter(|hk| may_take(*hk)).map_or(0, pack), Ordering::Relaxed);
    }

    /// What is done with a tap of the Win key from here on.
    pub fn keep_taps(&mut self, taps: Taps) {
        TAPS.store(taps as u8, Ordering::Relaxed);
    }

    /// After [`WM_TAKEN`], on the window's thread: a relay hotkey is ours from here to [`KeyHook::relayed`], and its key
    /// is to be [`press`]ed. `tap`: it was a tap of the Win key ([`TAPPED`]), kept then.
    pub fn relay(&mut self, tap: Option<Instant>) -> Relay {
        if self.waiting {
            self.kept = self.kept.and(tap);
            return Relay::OnTheWay;
        }
        self.kept = wintap::Kept::default().and(tap);
        // Whatever is down now: a modifier may be up again since the hook saw the press.
        let mut like = with_modifiers_down(unpack(WANTED.load(Ordering::Relaxed)).virtual_key);
        if tap.is_some() {
            // The system may not have the release of the tap yet.
            like.win = WIN_HELD.load(Ordering::Relaxed) != 0;
        }
        let mut system = crate::hotkeys::System { hwnd: self.hwnd };
        let Some(hk) = relay_id().and_then(|id| relays(like).find(|r| system.register(id, *r).is_ok())) else {
            log("hotkeys: no key is free to relay the summon hotkey; the window may come up without the keyboard");
            return Relay::None;
        };
        self.waiting = true;
        RELAY.store(pack(hk), Ordering::Relaxed);
        // SAFETY: a timer of the launcher's window, on its thread.
        unsafe { SetTimer(Some(self.hwnd), RELAY_TIMER, RELAY_MS, None) };
        Relay::Press(hk.virtual_key)
    }

    /// What was kept and is now with the launcher; told once.
    pub fn take_kept(&mut self) -> wintap::Kept {
        std::mem::take(&mut self.kept)
    }

    /// The relay's WM_HOTKEY or [`RELAY_TIMER`] came: the hotkey is given back. False: none was waited for.
    pub fn relayed(&mut self) -> bool {
        if !std::mem::take(&mut self.waiting) {
            return false;
        }
        RELAY.store(0, Ordering::Relaxed);
        // SAFETY: the timer set with the hotkey.
        let _ = unsafe { KillTimer(Some(self.hwnd), RELAY_TIMER) };
        if let Some(Err(e)) = relay_id().map(|id| crate::hotkeys::System { hwnd: self.hwnd }.unregister(id)) {
            log(&format!("hotkeys: the relay could not be released ({})", e.code));
        }
        true
    }
}

/// What the hook does with a tap of the Win key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Taps {
    /// It is the system's.
    Pass,
    /// It is kept and told ([`TAPPED`]). What becomes of it is the launcher's to say then, by the program that is in front at that
    /// moment.
    Tell,
    /// It is kept, and that is all: a hotkey field records, and hears of it by the key put in ([`wintap::MASK`]). Told, it could
    /// come to the launcher after the recording and be taken for one of now.
    Keep,
}

impl Taps {
    /// `records`: a hotkey field does; `on`: 单按 Win 键呼出.
    pub fn when(records: bool, on: bool) -> Taps {
        match (records, on) {
            (true, _) => Taps::Keep,
            (false, true) => Taps::Tell,
            (false, false) => Taps::Pass,
        }
    }
}

/// How a taken press goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relay {
    /// Press this key; its WM_HOTKEY is the summon.
    Press(u16),
    /// An earlier press's relay has yet to arrive, and is the summon.
    OnTheWay,
    /// The summon goes on as it is.
    None,
}

impl Drop for KeyHook {
    fn drop(&mut self) {
        self.want(None);
        self.keep_taps(Taps::Pass);
        // Its switch is off, or the program ends: a tap that was on its way is the system's again.
        if self.relayed() {
            if let Some(at) = self.kept.tap {
                give_tap(at);
            }
        }
        // SAFETY: a message with no pointers to a thread this value started.
        if let Err(e) = unsafe { PostThreadMessageW(self.id, WM_END, WPARAM(0), LPARAM(0)) } {
            log(&format!("hotkeys: the take-back hook could not be told to end ({e})"));
        }
    }
}

fn relay_id() -> Option<HotkeyId> {
    HotkeyId::from_message(i32::from(RELAY_ID))
}

/// The combinations that can stand in for `hk`: its modifiers with F24, then down to F13.
fn relays(hk: Hotkey) -> impl Iterator<Item = Hotkey> {
    (VK_F13.0..=VK_F24.0).rev().filter(move |vk| *vk != hk.virtual_key).map(move |virtual_key| Hotkey { virtual_key, ..hk })
}

/// Desktop-test builds never take the person's own Alt+Space, as they never register it (`hotkeys::System`).
fn may_take(hk: Hotkey) -> bool {
    !(cfg!(feature = "desktop-tests") && hk == Hotkey::DEFAULT)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALT_SPACE: Hotkey = Hotkey { ctrl: false, alt: true, shift: false, win: false, virtual_key: 0x20 };

    /// The events of one keyboard, a moment apart, and what the system then has as down.
    struct Keys {
        kept: Vec<Kept>,
        down: Vec<u16>,
        now: Instant,
    }

    impl Keys {
        fn new() -> Keys {
            Keys { kept: Vec::new(), down: Vec::new(), now: Instant::now() }
        }

        /// `modifiers`: those that are down.
        fn step(&mut self, wanted: u32, vk: u16, down: bool, modifiers: Hotkey) -> Key {
            self.now += Duration::from_millis(30);
            let before = self.down.contains(&vk);
            let key = judge(wanted, &mut self.kept, vk, down, self.now, || before, || Hotkey { virtual_key: vk, ..modifiers });
            if key == Key::Pass {
                self.down.retain(|k| *k != vk);
                self.down.extend(down.then_some(vk));
            }
            key
        }
    }

    const NONE: Hotkey = Hotkey { alt: false, ..ALT_SPACE };

    /// Win pressed between the look and the events: neither event of the tap reaches the system, also when the person's Win is
    /// up again by its release.
    #[test]
    fn a_tap_given_back_never_lets_go_of_a_win_key_that_is_held() {
        use wintap::{LEFT, RIGHT};
        let stops_given = |stopped, down, held| super::stops_given(stopped, down, held, || false);
        assert!(!stops_given(false, true, 0) && !stops_given(false, false, 0), "the tap goes to the system");
        for held in [LEFT, RIGHT, LEFT | RIGHT] {
            assert!(stops_given(false, true, held) && stops_given(true, false, held));
        }
        assert!(stops_given(true, false, 0), "a release whose press never came");
        assert!(stops_given(false, false, LEFT), "the same key pressed after the press of the tap: the person's release ends both");
        assert!(!stops_given(false, false, RIGHT), "the other key's release would leave this one down");
        assert!(super::stops_given(false, true, 0, || true), "Ctrl, Alt or Shift came before the press of the tap");
        assert!(!super::stops_given(false, false, 0, || true), "after it, Win still goes up");
    }

    /// A hook told to end is in for as long as a tap may be given back, the time the events need included.
    #[test]
    fn the_hook_outlives_a_tap_that_may_be_given_back() {
        let at = Instant::now();
        assert!(tapped_within(Some(at), at + GIVE - Duration::from_millis(1), GIVE));
        assert!(!tapped_within(Some(at), at + GIVE, GIVE) && tapped_within(Some(at), at + GIVE, STAY));
        assert!(!tapped_within(Some(at), at + STAY, STAY) && !tapped_within(None, at, STAY));
        assert!(STAY >= GIVE + Duration::from_secs(1));
    }

    /// REQ-414: a tap while a field records is the field's alone, whatever the switch says.
    #[test]
    fn a_tap_while_a_field_records_is_kept_and_not_told() {
        assert_eq!([(true, true), (true, false), (false, true), (false, false)].map(|(r, on)| Taps::when(r, on)), [Taps::Keep, Taps::Keep, Taps::Tell, Taps::Pass]);
    }

    /// Each tap has its own time: a later one does not make an old one good again.
    #[test]
    fn a_tap_is_told_with_its_own_time() {
        let first = *START + Duration::from_millis(1500);
        let second = first + GIVE;
        assert_eq!((tapped_at(tapped_lparam(first)), tapped_at(tapped_lparam(second))), (first, second));
        assert!(!tapped_within(Some(tapped_at(tapped_lparam(first))), second, GIVE));
        assert!(tapped_within(Some(tapped_at(tapped_lparam(second))), second, GIVE));
    }

    /// A tap goes back to the system although it still has the Win key as down: the release that was put in is on its way. Not
    /// while the person has pressed Win again, or holds another modifier.
    #[test]
    fn a_tap_is_given_back_before_the_system_has_its_release() {
        let late = |vk| vk == VK_LWIN || vk == VK_RWIN;
        assert!(!busy(false, late));
        assert!(busy(true, late) && busy(true, |_| false));
        for held in [VK_CONTROL, VK_MENU, VK_SHIFT] {
            assert!(busy(false, |vk| vk == held));
        }
    }

    /// The release is missed: after a silence no repeat leaves, the next press is judged anew, and an ending hook does
    /// not wait for it.
    #[test]
    fn a_missed_release_is_forgotten() {
        let wanted = pack(ALT_SPACE);
        for (next, says) in [(NONE, Key::Pass), (ALT_SPACE, Key::Take)] {
            let mut k = Keys::new();
            assert_eq!(k.step(wanted, 0x20, true, ALT_SPACE), Key::Take);
            assert!(still_kept(&k.kept, k.now));
            k.now += SILENT;
            assert!(!still_kept(&k.kept, k.now));
            assert_eq!(k.step(wanted, 0x20, true, next), says);
            assert_eq!(k.step(wanted, 0x20, false, next), if says == Key::Take { Key::Keep } else { Key::Pass });
            assert_eq!(k.kept, []);
        }
        // Another key was pressed since, so the first one repeats no more: its next key-down is a press at once.
        for (next, says) in [(NONE, Key::Pass), (ALT_SPACE, Key::Take)] {
            let mut k = Keys::new();
            assert_eq!(k.step(wanted, 0x20, true, ALT_SPACE), Key::Take);
            assert_eq!(k.step(wanted, 0xA4, true, NONE), Key::Pass);
            assert_eq!(k.step(wanted, 0x20, true, next), says);
        }
        // The hook went meanwhile and a program got a press of the key: its release is that program's.
        let mut k = Keys::new();
        assert_eq!(k.step(wanted, 0x20, true, ALT_SPACE), Key::Take);
        k.down.push(0x20);
        assert_eq!(k.step(wanted, 0x20, false, NONE), Key::Pass);
        assert_eq!(k.kept, []);
        // A release that comes late all the same is that of the kept press.
        let mut k = Keys::new();
        assert_eq!(k.step(wanted, 0x20, true, ALT_SPACE), Key::Take);
        k.now += 10 * SILENT;
        assert_eq!(k.step(wanted, 0x20, false, NONE), Key::Keep);
    }

    /// Space was down before the hook was in: the program in front has the press, and gets the rest of it.
    #[test]
    fn a_key_that_was_down_before_is_not_taken() {
        let wanted = pack(ALT_SPACE);
        let mut k = Keys::new();
        k.down.push(0x20);
        assert_eq!(k.step(wanted, 0x20, true, ALT_SPACE), Key::Pass);
        assert_eq!(k.step(wanted, 0x20, false, ALT_SPACE), Key::Pass);
        assert_eq!(k.step(wanted, 0x20, true, ALT_SPACE), Key::Take);
    }

    /// The relay key passes with its hotkey's modifiers alone; one that is stopped is stopped whole.
    #[test]
    fn a_relay_key_without_its_modifiers_is_stopped() {
        let relay = Hotkey { virtual_key: 0x87, ..ALT_SPACE };
        assert!(!stops_relay(pack(relay), true, || relay));
        assert!(!stops_relay(pack(relay), false, || panic!("a release")));
        for (hotkey, now) in [(pack(relay), Hotkey { alt: false, ..relay }), (0, relay)] {
            assert!(stops_relay(hotkey, true, || now));
            assert!(stops_relay(hotkey, false, || panic!("a release")));
            assert!(!stops_relay(hotkey, false, || panic!("a release")), "once");
        }
    }

    /// The hook goes to the front at the press of a modifier of the combination, on either side of the keyboard, and at no
    /// other key.
    #[test]
    fn a_modifier_of_the_combination_leads_to_it() {
        let modifiers = [[VK_CONTROL, VK_LCONTROL, VK_RCONTROL], [VK_MENU, VK_LMENU, VK_RMENU], [VK_SHIFT, VK_LSHIFT, VK_RSHIFT], [VK_LWIN, VK_LWIN, VK_RWIN]];
        for bits in 0..16usize {
            let has = |n: usize| bits & (1 << n) != 0;
            let hk = Hotkey { ctrl: has(0), alt: has(1), shift: has(2), win: has(3), virtual_key: 0x20 };
            for (n, keys) in modifiers.iter().enumerate() {
                assert!(keys.iter().all(|vk| leads(pack(hk), vk.0) == has(n)), "{hk:?} {keys:?}");
                assert!(keys.iter().all(|vk| !leads(0, vk.0)), "nothing is wanted");
            }
            assert!(!leads(pack(hk), 0x20) && !leads(pack(hk), 0x41));
        }
    }

    #[test]
    fn a_combination_comes_back_from_the_number_it_is_posted_as() {
        for bits in 0..16u8 {
            let hk = Hotkey { ctrl: bits & 1 != 0, alt: bits & 2 != 0, shift: bits & 4 != 0, win: bits & 8 != 0, virtual_key: 0x87 };
            assert_eq!(unpack(pack(hk)), hk);
            assert_ne!(pack(hk), 0);
        }
    }

    /// One press is told once; its repeats and its release stay with us, whatever the modifiers do meanwhile.
    #[test]
    fn a_taken_press_is_told_once_and_wholly_kept() {
        let wanted = pack(ALT_SPACE);
        let mut k = Keys::new();
        assert_eq!(k.step(wanted, 0x20, true, ALT_SPACE), Key::Take);
        // Held for long, it repeats all the time.
        for _ in 0..200 {
            assert_eq!(k.step(wanted, 0x20, true, ALT_SPACE), Key::Keep);
        }
        // Another key while it is held passes, and so does the release of Alt.
        assert_eq!(k.step(wanted, 0x41, true, ALT_SPACE), Key::Pass);
        assert_eq!(k.step(wanted, 0xA4, false, ALT_SPACE), Key::Pass);
        assert_eq!(k.step(0, 0x20, false, NONE), Key::Keep, "kept even when switched off meanwhile");
        assert_eq!(k.kept, []);
        assert_eq!(k.step(wanted, 0x20, false, NONE), Key::Pass);
    }

    /// Another combination is wanted while the first one's key is down: each key goes its own way to its release.
    #[test]
    fn a_change_of_the_combination_leaves_each_key_its_way() {
        let ctrl_b = Hotkey { ctrl: true, alt: false, shift: false, win: false, virtual_key: 0x42 };
        let wanted = pack(ctrl_b);
        let mut k = Keys::new();
        assert_eq!(k.step(pack(ALT_SPACE), 0x20, true, ALT_SPACE), Key::Take);
        assert_eq!(k.step(wanted, 0x42, true, NONE), Key::Pass);
        assert_eq!(k.step(wanted, 0x20, false, ctrl_b), Key::Keep);
        assert_eq!(k.step(wanted, 0x42, false, ctrl_b), Key::Pass);
        assert_eq!(k.kept, []);
        assert_eq!(k.step(wanted, 0x42, true, ctrl_b), Key::Take);
    }

    /// The relay keeps the modifiers, which are still down, and is never the combination it stands in for.
    #[test]
    fn a_relay_has_the_modifiers_of_what_it_stands_in_for() {
        let all: Vec<_> = relays(ALT_SPACE).collect();
        assert_eq!((all.len(), all[0].virtual_key), (12, 0x87));
        assert!(all.iter().all(|r| Hotkey { virtual_key: 0x20, ..*r } == ALT_SPACE));
        let f24 = Hotkey { virtual_key: 0x87, ..ALT_SPACE };
        assert!(relays(f24).all(|r| r != f24));
        assert!(relay_id().is_some());
    }

    /// The switch goes off and on again while the key is down: the hook that is ending (it wants nothing) and the new
    /// one share the press, whichever the system asks first, so it is told once and wholly kept.
    #[test]
    fn a_press_outlives_the_hook_that_took_it() {
        let wanted = pack(ALT_SPACE);
        for order in [[0, wanted], [wanted, 0]] {
            let mut k = Keys::new();
            assert_eq!(k.step(wanted, 0x20, true, ALT_SPACE), Key::Take);
            // The first hook that keeps an event ends its way.
            let mut both = |down: bool| {
                k.now += Duration::from_millis(30);
                order.iter().map(|w| judge(*w, &mut k.kept, 0x20, down, k.now, || false, || ALT_SPACE)).find(|key| *key != Key::Pass)
            };
            assert_eq!(both(true), Some(Key::Keep));
            assert_eq!(both(false), Some(Key::Keep));
            assert_eq!(both(true), Some(Key::Take), "the next press is the new hook's");
        }
    }

    #[test]
    fn every_other_key_and_combination_passes() {
        let wanted = pack(ALT_SPACE);
        let mut k = Keys::new();
        assert_eq!(k.step(wanted, 0x20, false, NONE), Key::Pass);
        for pressed in [NONE, Hotkey { ctrl: true, ..ALT_SPACE }, Hotkey { shift: true, ..ALT_SPACE }, Hotkey { win: true, ..ALT_SPACE }] {
            assert_eq!(k.step(wanted, 0x20, true, pressed), Key::Pass, "{pressed:?}");
            // Alt goes down while the key repeats: the program in front has the press, so it gets the rest of it.
            assert_eq!(k.step(wanted, 0x20, true, ALT_SPACE), Key::Pass);
            assert_eq!(k.step(wanted, 0x20, false, ALT_SPACE), Key::Pass);
        }
        assert_eq!(k.step(wanted, 0x20, true, ALT_SPACE), Key::Take, "the next press is a new one");
        assert_eq!(k.step(wanted, 0x20, false, ALT_SPACE), Key::Keep);
        assert_eq!(k.step(0, 0x20, true, ALT_SPACE), Key::Pass, "nothing is wanted");
        assert_eq!(k.step(wanted, 0x41, true, ALT_SPACE), Key::Pass);
        assert_eq!(k.kept, []);
    }
}
