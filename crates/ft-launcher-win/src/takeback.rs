//! 抢回呼出快捷键 (off by default): when another program holds the summon hotkey, a low-level keyboard hook sees the
//! combination first, keeps it from that program and tells the launcher's window. The hook exists only while the person
//! has the switch on and the combination could not be registered; it compares each key-down with one combination and stores, logs and passes on nothing else.
//!
//! How the window is told: the taken key is replaced by one nobody uses, F24 or another of F13 to F23, pressed with the
//! modifiers that are down, and that combination is a hotkey of ours ([`RELAY_ID`]). A message posted from the hook
//! would bring the window up without the keyboard: a process may take the foreground when it "received the last input
//! event" (https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setforegroundwindow), and a key the
//! hook keeps is received by nobody. With no such key free the message is posted all the same.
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
//! Named limits: a window of an elevated program gives this program's hook no keys, and another program's hook may still
//! come first. A program that takes the combination by a hook of its own, without registering it, is not seen: the
//! registration here succeeds then, and this hook stays out.

use std::cell::Cell;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;

use ft_common::summon::Hotkey;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use ft_prefs_core::table::{HotkeyId, Registrar};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_CONTROL, VK_F13,
    VK_F24, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, PostMessageW, PostThreadMessageW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, HC_ACTION, HHOOK,
    KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL, WM_APP, WM_KEYDOWN, WM_QUIT, WM_SYSKEYDOWN, WM_TIMER,
};

use crate::util::log;

/// Posted to the launcher's window when no relay key was free: the combination was pressed and kept from the program in
/// front.
pub const WM_TAKEN: u32 = WM_APP + 34;
/// WM_HOTKEY's id for the relay: the highest a program may use (RegisterHotKey's page), far above the table's.
pub const RELAY_ID: u16 = HotkeyId::LAST;

const AGAIN_MS: u32 = 60_000;

/// The combination to take, packed; 0 takes nothing. Written by the launcher's thread, read by the hook's.
static WANTED: AtomicU32 = AtomicU32::new(0);
static TARGET: AtomicIsize = AtomicIsize::new(0);
/// The key that stands in for a taken one; 0: none is ours, the message is posted instead.
static RELAY: AtomicU32 = AtomicU32::new(0);

thread_local! {
    /// The hook's thread: the main keys that are down; more than one only when the combination changed meanwhile.
    static HELD: Cell<Vec<Held>> = const { Cell::new(Vec::new()) };
}

/// Never 0 for a combination with a main key.
pub fn pack(hk: Hotkey) -> u32 {
    u32::from(hk.virtual_key) | u32::from(hk.ctrl) << 16 | u32::from(hk.alt) << 17 | u32::from(hk.shift) << 18 | u32::from(hk.win) << 19
}

pub fn unpack(v: u32) -> Hotkey {
    let has = |bit: u32| v & (1 << bit) != 0;
    Hotkey { ctrl: has(16), alt: has(17), shift: has(18), win: has(19), virtual_key: v as u16 }
}

/// A main key from its first key-down to its release: all of it goes the way its first key-down went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Held {
    vk: u16,
    kept: bool,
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

/// One key event against the wanted combination. `pressed` is asked only for the wanted main key's first key-down.
fn judge(wanted: u32, held: &mut Vec<Held>, vk: u16, down: bool, pressed: impl FnOnce() -> Hotkey) -> Key {
    if let Some(i) = held.iter().position(|h| h.vk == vk) {
        let kept = held[i].kept;
        if !down {
            held.swap_remove(i);
        }
        return if kept { Key::Keep } else { Key::Pass };
    }
    if !down || wanted == 0 || unpack(wanted).virtual_key != vk {
        return Key::Pass;
    }
    let kept = pack(pressed()) == wanted;
    held.push(Held { vk, kept });
    if kept { Key::Take } else { Key::Pass }
}

fn is_down(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: a plain query.
    unsafe { GetAsyncKeyState(i32::from(vk.0)) < 0 }
}

unsafe extern "system" fn on_key(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION the system passes a KBDLLHOOKSTRUCT that lives through the call.
        let vk = unsafe { (*(lp.0 as *const KBDLLHOOKSTRUCT)).vkCode } as u16;
        let down = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let wanted = WANTED.load(Ordering::Relaxed);
        let mut held = HELD.with(Cell::take);
        let key = judge(wanted, &mut held, vk, down, || Hotkey {
            ctrl: is_down(VK_CONTROL),
            alt: is_down(VK_MENU),
            shift: is_down(VK_SHIFT),
            win: is_down(VK_LWIN) || is_down(VK_RWIN),
            virtual_key: vk,
        });
        HELD.with(|h| h.set(held));
        if key == Key::Take {
            let relay = RELAY.load(Ordering::Relaxed) as u16;
            if relay == 0 || !press(relay) {
                let target = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
                // SAFETY: posting numbers to our own window.
                let _ = unsafe { PostMessageW(Some(target), WM_TAKEN, WPARAM(0), LPARAM(0)) };
            }
        }
        if key != Key::Pass {
            return LRESULT(1);
        }
    }
    // SAFETY: handing the event on as it came.
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// `vk` down and up, with whatever modifiers are down.
fn press(vk: u16) -> bool {
    let key = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), dwFlags: flags, ..Default::default() } },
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

/// The hook's thread: says its id once the hook is in, then waits for the timer and the end.
fn hook_thread(ready: mpsc::Sender<Result<u32, String>>) {
    let mut hook = match put_in() {
        Ok(h) => h,
        Err(e) => {
            let _ = ready.send(Err(e.to_string()));
            return;
        }
    };
    let mut msg = MSG::default();
    // SAFETY: a thread timer and this thread's own message loop; no window is involved.
    unsafe {
        SetTimer(None, 0, AGAIN_MS, None);
        // The queue exists once a message function ran, so WM_QUIT posted after `ready` is not lost.
        let _ = ready.send(Ok(GetCurrentThreadId()));
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.message == WM_TIMER {
                // The new one first: there is no moment without a hook.
                match put_in() {
                    Ok(next) => take_out(std::mem::replace(&mut hook, next)),
                    Err(e) => log(&format!("hotkeys: the take-back hook could not be put in again ({e})")),
                }
            }
        }
    }
    take_out(hook);
}

/// The hook while the switch is on; dropping it takes the hook out.
pub struct TakeBack {
    id: u32,
    thread: Option<JoinHandle<()>>,
    hwnd: HWND,
    /// The relay as registered.
    relay: Option<Hotkey>,
}

impl TakeBack {
    /// Puts the hook in, for `hwnd`. It takes nothing until [`TakeBack::want`] names a combination.
    pub fn start(hwnd: HWND) -> Result<TakeBack, String> {
        TARGET.store(hwnd.0 as isize, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new().name("take-back".into()).spawn(move || hook_thread(tx)).map_err(|e| e.to_string())?;
        let id = rx.recv().map_err(|e| e.to_string())??;
        Ok(TakeBack { id, thread: Some(thread), hwnd, relay: None })
    }

    /// The combination taken from here on; `None`: every key passes. On the window's thread, whose hotkey the relay is.
    pub fn want(&mut self, hk: Option<Hotkey>) {
        let hk = hk.filter(|hk| may_take(*hk));
        match hk {
            Some(hk) => self.relay_for(hk),
            None => self.drop_relay(),
        }
        WANTED.store(hk.map_or(0, pack), Ordering::Relaxed);
    }

    /// The relay with `hk`'s modifiers, registered once for them.
    fn relay_for(&mut self, hk: Hotkey) {
        if self.relay.is_some_and(|r| relays(hk).any(|other| other == r)) {
            return;
        }
        self.drop_relay();
        let mut system = crate::hotkeys::System { hwnd: self.hwnd };
        self.relay = relay_id().and_then(|id| relays(hk).find(|r| system.register(id, *r).is_ok()));
        RELAY.store(self.relay.map_or(0, |r| u32::from(r.virtual_key)), Ordering::Relaxed);
        if self.relay.is_none() {
            log("hotkeys: no key is free to relay the summon hotkey; the window may come up without the keyboard");
        }
    }

    fn drop_relay(&mut self) {
        RELAY.store(0, Ordering::Relaxed);
        if self.relay.take().is_some() {
            if let Some(Err(e)) = relay_id().map(|id| crate::hotkeys::System { hwnd: self.hwnd }.unregister(id)) {
                log(&format!("hotkeys: the relay could not be released ({})", e.code));
            }
        }
    }
}

impl Drop for TakeBack {
    fn drop(&mut self) {
        self.want(None);
        // SAFETY: a message with no pointers to a thread this value started and has not joined.
        let told = unsafe { PostThreadMessageW(self.id, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_ok();
        if let Some(t) = self.thread.take().filter(|_| told) {
            let _ = t.join();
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
        let mut held = Vec::new();
        assert_eq!(judge(wanted, &mut held, 0x20, true, || ALT_SPACE), Key::Take);
        assert_eq!(judge(wanted, &mut held, 0x20, true, || panic!("a repeat asks nothing")), Key::Keep);
        // Another key while it is held passes, and so does the release of Alt.
        assert_eq!(judge(wanted, &mut held, 0x41, true, || panic!("not the main key")), Key::Pass);
        assert_eq!(judge(wanted, &mut held, 0xA4, false, || panic!("a release")), Key::Pass);
        assert_eq!(judge(0, &mut held, 0x20, false, || panic!("a release")), Key::Keep, "kept even when switched off meanwhile");
        assert_eq!(held, []);
        assert_eq!(judge(wanted, &mut held, 0x20, false, || panic!("a release")), Key::Pass);
    }

    /// Another combination is wanted while the first one's key is down: each key goes its own way to its release.
    #[test]
    fn a_change_of_the_combination_leaves_each_key_its_way() {
        let ctrl_b = Hotkey { ctrl: true, alt: false, shift: false, win: false, virtual_key: 0x42 };
        let mut held = Vec::new();
        assert_eq!(judge(pack(ALT_SPACE), &mut held, 0x20, true, || ALT_SPACE), Key::Take);
        let wanted = pack(ctrl_b);
        assert_eq!(judge(wanted, &mut held, 0x42, true, || Hotkey { ctrl: false, ..ctrl_b }), Key::Pass);
        assert_eq!(judge(wanted, &mut held, 0x20, true, || panic!("a repeat asks nothing")), Key::Keep);
        assert_eq!(judge(wanted, &mut held, 0x20, false, || panic!("a release")), Key::Keep);
        assert_eq!(judge(wanted, &mut held, 0x42, false, || panic!("a release")), Key::Pass);
        assert_eq!(held, []);
        assert_eq!(judge(wanted, &mut held, 0x42, true, || ctrl_b), Key::Take);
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

    #[test]
    fn every_other_key_and_combination_passes() {
        let wanted = pack(ALT_SPACE);
        let mut held = Vec::new();
        let bare = Hotkey { alt: false, ..ALT_SPACE };
        assert_eq!(judge(wanted, &mut held, 0x20, false, || panic!("a release")), Key::Pass);
        for pressed in [bare, Hotkey { ctrl: true, ..ALT_SPACE }, Hotkey { shift: true, ..ALT_SPACE }, Hotkey { win: true, ..ALT_SPACE }] {
            assert_eq!(judge(wanted, &mut held, 0x20, true, || pressed), Key::Pass, "{pressed:?}");
            // Alt goes down while the key repeats: the program in front has the press, so it gets the rest of it.
            assert_eq!(judge(wanted, &mut held, 0x20, true, || panic!("a repeat asks nothing")), Key::Pass);
            assert_eq!(judge(wanted, &mut held, 0x20, false, || panic!("a release")), Key::Pass);
        }
        assert_eq!(judge(wanted, &mut held, 0x20, true, || ALT_SPACE), Key::Take, "the next press is a new one");
        assert_eq!(judge(wanted, &mut held, 0x20, false, || panic!("a release")), Key::Keep);
        assert_eq!(judge(0, &mut held, 0x20, true, || panic!("nothing is wanted")), Key::Pass);
        assert_eq!(judge(wanted, &mut held, 0x41, true, || panic!("not the main key")), Key::Pass);
        assert_eq!(held, []);
    }
}
