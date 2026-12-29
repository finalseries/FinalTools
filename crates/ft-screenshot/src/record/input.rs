//! 按鍵提示 and 滑鼠標示 (SC-REQ-1129 to 1136). While it records and a switch is
//! on, the input of all programs is read by Raw Input, which can neither hold
//! nor change it. It goes into what is drawn here and nowhere else. The windows
//! take no input. The film gets the same from [`Over`], or from the screen where
//! Windows can not leave a window out. All of it is on a thread of its own, so
//! that it stays smooth whatever the bar does.
use super::{
    bar::Hint,
    job::{lock, now},
    left_out,
    over::{Of, Over, Sheet},
};
use crate::{
    pin_window::{upload, Class, Window},
    scroll::bar::sized,
};
use ft_common::summon::Hotkey;
use ft_shot_core::{
    notice::Notice,
    record::{Key, Keyboard, Keys, Marks, Press, Shown, Way, SECOND},
    region::{DesktopRect, Monitor, Point},
};
use std::{
    mem::size_of,
    sync::{Arc, Mutex},
    thread::{Builder, JoinHandle},
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::Threading::INFINITE,
        UI::{
            Input::{KeyboardAndMouse::*, *},
            WindowsAndMessaging::*,
        },
    },
};

const CLASS: PCWSTR = w!("FinalTools.Screenshot.Record.Input");
/// From one picture of the marks to the next.
const FRAME: u64 = SECOND / 60;
/// So long without input, and what is held is looked at again.
const QUIET: u64 = SECOND / 2;

/// What is to be read and shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    pub keys: Option<Shown>,
    pub pointer: bool,
    /// Where the bar is, its panel and its notes. What is done on them is not
    /// shown (SC-REQ-1135).
    pub bars: [Option<DesktopRect>; 3],
}

#[derive(Default)]
struct Shared {
    wanted: Wanted,
    over: bool,
    /// Windows does not give the input.
    deaf: bool,
}

/// Shows nothing until it is told to. Gone, and its windows with it, once it is
/// dropped.
pub struct Input {
    shared: Arc<Mutex<Shared>>,
    /// The window that hears it, as a number, for it belongs to the thread.
    ear: isize,
    thread: Option<JoinHandle<()>>,
}

impl Input {
    /// `ends` are the shortcuts that end the recording. Without `over` the film
    /// has the windows themselves in it.
    pub fn new(
        region: DesktopRect,
        on: Monitor,
        ends: Vec<Hotkey>,
        over: Option<Arc<Over>>,
    ) -> Result<Self, Notice> {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (mine, (made, there)) = (shared.clone(), std::sync::mpsc::channel());
        let thread = Builder::new().name("shot-input".into()).spawn(move || {
            let painter = Painter::new(region, on, ends, over);
            let _ = made.send(painter.as_ref().map(|p| p.hint.hwnd().0 as isize).ok());
            if let Ok(mut painter) = painter {
                painter.run(&mine);
            }
        });
        let thread = thread.map_err(|_| Notice::OutOfMemory)?;
        let ear = there.recv().ok().flatten().ok_or(Notice::OutOfMemory)?;
        Ok(Self {
            shared,
            ear,
            thread: Some(thread),
        })
    }

    pub fn want(&self, wanted: Wanted) {
        let mut shared = lock(&self.shared);
        if shared.wanted != wanted {
            shared.wanted = wanted;
            drop(shared);
            self.wake();
        }
    }

    pub fn deaf(&self) -> bool {
        lock(&self.shared).deaf
    }

    fn wake(&self) {
        let ear = HWND(self.ear as *mut _);
        // SAFETY: it only names a window. The thread looks what is wanted.
        let _ = unsafe { PostMessageW(Some(ear), WM_NULL, WPARAM(0), LPARAM(0)) };
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        lock(&self.shared).over = true;
        self.wake();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

const KEYBOARD: u16 = 6;
const MOUSE: u16 = 2;

/// Begins or ends the reading of a kind of device for this process.
// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-registerrawinputdevices
fn listen(usage: u16, ear: Option<HWND>) -> bool {
    let device = RAWINPUTDEVICE {
        // The generic desktop controls.
        usUsagePage: 1,
        usUsage: usage,
        dwFlags: if ear.is_some() {
            RIDEV_INPUTSINK
        } else {
            RIDEV_REMOVE
        },
        hwndTarget: ear.unwrap_or_default(),
    };
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }.is_ok()
}

struct Painter {
    region: DesktopRect,
    on: Monitor,
    ends: Vec<Hotkey>,
    over: Option<Arc<Over>>,
    bars: [Option<DesktopRect>; 3],
    keys: Option<Keys>,
    marks: Option<Marks>,
    /// Hears the input as well.
    hint: Window,
    trail: Window,
    /// The hint that is on the screen, and how strong.
    shown: Option<(Hint, Point, u8)>,
    trailing: bool,
    /// When there was something of the keys and of the mouse.
    typed: u64,
    moved: u64,
    /// The devices Windows does not let it read.
    deaf: [bool; 2],
}

impl Painter {
    fn new(
        region: DesktopRect,
        on: Monitor,
        ends: Vec<Hotkey>,
        over: Option<Arc<Over>>,
    ) -> Result<Self, Notice> {
        static REGISTERED: Class = Class::new();
        REGISTERED.register(CLASS, Some(proc))?;
        let window = || Window::new(CLASS, WS_EX_TOPMOST | WS_EX_TRANSPARENT);
        let (hint, trail) = (window()?, window()?);
        // Never twice in the film, and never missing.
        if over.is_some() && !(left_out(&hint) && left_out(&trail)) {
            return Err(Notice::RecordFailed);
        }
        Ok(Self {
            region,
            on,
            ends,
            over,
            bars: [None; 3],
            keys: None,
            marks: None,
            hint,
            trail,
            shown: None,
            trailing: false,
            typed: 0,
            moved: 0,
            deaf: [false; 2],
        })
    }

    fn run(&mut self, shared: &Mutex<Shared>) {
        let mut wanted = Wanted::default();
        let mut next = 0;
        loop {
            let (now_wanted, over) = {
                let shared = lock(shared);
                (shared.wanted, shared.over)
            };
            if over {
                break;
            }
            if now_wanted != wanted {
                self.follow(wanted, now_wanted);
                lock(shared).deaf = self.deaf.contains(&true);
                wanted = now_wanted;
            }
            let mut msg = MSG::default();
            // SAFETY: the messages of this thread, whose windows are here.
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_INPUT {
                        self.hear(HRAWINPUT(msg.lParam.0 as *mut _));
                    }
                    DispatchMessageW(&msg);
                }
            }
            let time = now();
            let listens = self.keys.is_some() || self.marks.is_some();
            if time.saturating_sub(self.typed) > QUIET {
                self.sync_keys(time);
            }
            if time.saturating_sub(self.moved) > QUIET {
                self.sync_marks(time);
            }
            if time >= next {
                // The film is worth more than a mark. The next one is tried again.
                let _ = self.show_hint(time);
                let _ = self.show_marks(time);
                // What comes while nothing is shown is not to wait for its turn.
                let shows = self.shown.is_some() || self.trailing;
                next = if shows { time + FRAME } else { 0 };
            }
            {
                // The message that said so can be among those above. One that
                // comes after this look ends the wait.
                let shared = lock(shared);
                if shared.over || shared.wanted != wanted {
                    continue;
                }
            }
            let wait = if self.shown.is_some() || self.trailing {
                (next.saturating_sub(now()) / 10_000).max(1) as u32
            } else if listens {
                500
            } else {
                INFINITE
            };
            unsafe {
                MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
        }
        self.follow(wanted, Wanted::default());
    }

    fn follow(&mut self, before: Wanted, wanted: Wanted) {
        self.bars = wanted.bars;
        if wanted.keys != before.keys {
            self.keys = wanted.keys.map(|shown| Keys::new(shown, self.ends.clone()));
            self.deaf[0] = !listen(KEYBOARD, wanted.keys.map(|_| self.hint.hwnd()));
            // What is held already belongs to what comes next.
            self.sync_keys(now());
        }
        if wanted.pointer != before.pointer {
            let marks = || Marks::new(self.region, self.on.dpi);
            self.marks = wanted.pointer.then(marks);
            self.deaf[1] = !listen(MOUSE, wanted.pointer.then_some(self.hint.hwnd()));
            self.sync_marks(now());
        }
    }

    fn sync_keys(&mut self, now: u64) {
        self.typed = now;
        if let Some(keys) = &mut self.keys {
            keys.sync(now, down);
        }
    }

    fn sync_marks(&mut self, now: u64) {
        self.moved = now;
        if let Some(marks) = &mut self.marks {
            // These are the buttons of the device, whichever way they are used.
            let swapped = swapped();
            marks.sync(now, |press| {
                down(match (press, swapped) {
                    (Press::Left, false) | (Press::Right, true) => VK_LBUTTON.0,
                    (Press::Right, false) | (Press::Left, true) => VK_RBUTTON.0,
                    (Press::Middle, _) => VK_MBUTTON.0,
                })
            });
        }
    }

    // https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getrawinputdata
    fn hear(&mut self, handle: HRAWINPUT) {
        let mut input = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        // SAFETY: that much room is there, and enough for a key or a mouse. Of
        // what is read only the part for its kind is looked at.
        unsafe {
            let header = size_of::<RAWINPUTHEADER>() as u32;
            let to = Some((&raw mut input).cast());
            let read = GetRawInputData(handle, RID_INPUT, to, &mut size, header);
            if read == 0 || read == u32::MAX {
                return;
            }
            let time = now();
            if input.header.dwType == RIM_TYPEKEYBOARD.0 {
                self.typed = time;
                self.key(&input.data.keyboard);
            } else if input.header.dwType == RIM_TYPEMOUSE.0 {
                self.moved = time;
                let mouse = &input.data.mouse;
                let buttons = mouse.Anonymous.Anonymous;
                self.pointer(
                    u32::from(buttons.usButtonFlags),
                    buttons.usButtonData as i16,
                );
            }
        }
    }

    // https://learn.microsoft.com/windows/win32/api/winuser/ns-winuser-rawkeyboard
    fn key(&mut self, raw: &RAWKEYBOARD) {
        let Some(keys) = &mut self.keys else { return };
        let flags = u32::from(raw.Flags);
        let extended = flags & RI_KEY_E0 != 0;
        let shift = raw.VKey == VK_SHIFT.0;
        // A part of a longer code, and the Shift some keys bring with them.
        if raw.VKey == 0xFF || (shift && extended) {
            return;
        }
        let key = Key::new(
            raw.VKey,
            if shift {
                raw.MakeCode == 0x36
            } else {
                extended
            },
        );
        if flags & RI_KEY_BREAK != 0 {
            keys.release(key, self.typed);
        } else {
            keys.press(key, self.typed, &keyboard());
        }
    }

    fn pointer(&mut self, flags: u32, turn: i16) {
        let mut at = POINT::default();
        let Some(marks) = &mut self.marks else { return };
        if unsafe { GetCursorPos(&mut at) }.is_err() {
            return;
        }
        let at = Point { x: at.x, y: at.y };
        let own = self.bars.iter().flatten().any(|bar| bar.contains(at));
        let (first, second) = if swapped() {
            (Press::Right, Press::Left)
        } else {
            (Press::Left, Press::Right)
        };
        marks.moved(at, self.moved);
        for (press, down, up) in [
            (first, RI_MOUSE_LEFT_BUTTON_DOWN, RI_MOUSE_LEFT_BUTTON_UP),
            (second, RI_MOUSE_RIGHT_BUTTON_DOWN, RI_MOUSE_RIGHT_BUTTON_UP),
            (
                Press::Middle,
                RI_MOUSE_MIDDLE_BUTTON_DOWN,
                RI_MOUSE_MIDDLE_BUTTON_UP,
            ),
        ] {
            if flags & down != 0 {
                marks.press(press, at, own, self.moved);
            }
            if flags & up != 0 {
                marks.release(press, self.moved);
            }
        }
        let way = match turn {
            0 => return,
            _ if flags & RI_MOUSE_WHEEL != 0 => [Way::Down, Way::Up],
            _ if flags & RI_MOUSE_HWHEEL != 0 => [Way::Left, Way::Right],
            _ => return,
        };
        marks.turned(way[usize::from(turn > 0)], at, own, self.moved);
    }

    fn film(&self, of: Of, sheet: impl FnOnce() -> Option<Sheet>) {
        if let Some(over) = &self.over {
            over.lay(of, sheet());
        }
    }

    fn show_hint(&mut self, now: u64) -> Result<(), Notice> {
        let seen = self.keys.as_ref().and_then(|keys| keys.seen(now));
        let Some(seen) = seen else {
            if self.shown.take().is_some() {
                self.hint.hide();
                self.film(Of::Keys, || None);
            }
            return Ok(());
        };
        let strength = (seen.strength * 255.) as u8;
        let same = |hint: &Hint| hint.names == seen.names && hint.times == seen.times;
        let old = self.shown.take_if(|(hint, ..)| !same(hint));
        let hidden = old.is_none() && self.shown.is_none();
        if let Some((hint, at, shown)) = &mut self.shown {
            if *shown != strength {
                hint.upload(self.hint.hwnd(), *at, strength)?;
                *shown = strength;
                let sheet = hint.sheet(*at, strength);
                self.film(Of::Keys, || Some(sheet));
            }
            return Ok(());
        }
        let hint = Hint::new(seen.names, seen.times, self.region, self.on.dpi)?;
        let at = hint.place(self.region, self.bars, self.on.dpi);
        hint.upload(self.hint.hwnd(), at, strength)?;
        self.film(Of::Keys, || Some(hint.sheet(at, strength)));
        self.shown = Some((hint, at, strength));
        if hidden {
            self.hint.show(true)?;
        }
        Ok(())
    }

    fn show_marks(&mut self, now: u64) -> Result<(), Notice> {
        let area = self.marks.as_mut().and_then(|marks| marks.bounds(now));
        let Some((area, marks)) = area.zip(self.marks.as_ref()) else {
            if std::mem::take(&mut self.trailing) {
                self.trail.hide();
                self.film(Of::Pointer, || None);
            }
            return Ok(());
        };
        let pixels = marks.paint(area, now);
        let size = (area.width(), area.height());
        let origin = POINT {
            x: area.left,
            y: area.top,
        };
        upload(self.trail.hwnd(), size, &pixels, origin, 255)?;
        if !std::mem::replace(&mut self.trailing, true) {
            self.trail.show(true)?;
        }
        self.film(Of::Pointer, || {
            Some(Sheet {
                at: area,
                pixels,
                strength: 255,
            })
        });
        Ok(())
    }
}

impl Hint {
    fn upload(&self, window: HWND, at: Point, strength: u8) -> Result<(), Notice> {
        let r = sized(at.x, at.y, self.size);
        let origin = POINT {
            x: r.left,
            y: r.top,
        };
        upload(window, self.size, &self.pixels, origin, strength)
    }

    fn sheet(&self, at: Point, strength: u8) -> Sheet {
        Sheet {
            at: sized(at.x, at.y, self.size),
            pixels: self.pixels.clone(),
            strength,
        }
    }
}

fn down(code: u16) -> bool {
    unsafe { GetAsyncKeyState(code.into()) < 0 }
}

/// The left button is on the right.
fn swapped() -> bool {
    unsafe { GetSystemMetrics(SM_SWAPBUTTON) != 0 }
}

/// The layout of the program in front.
fn layout() -> HKL {
    unsafe { GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), None)) }
}

fn keyboard() -> Keyboard<'static> {
    Keyboard {
        types: &types,
        letter: &letter,
    }
}

// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-tounicodeex
fn types(code: u16, shift: bool) -> bool {
    let mut state = [0u8; 256];
    for key in [VK_CONTROL, VK_MENU, VK_LCONTROL, VK_RMENU] {
        state[usize::from(key.0)] = 0x80;
    }
    if shift {
        state[usize::from(VK_SHIFT.0)] = 0x80;
    }
    let mut text = [0u16; 8];
    /// Leaves an accent that waits for its letter where it is.
    const KEEP: u32 = 4;
    let layout = layout();
    // Below zero is an accent.
    unsafe {
        let scan = MapVirtualKeyExW(code.into(), MAPVK_VK_TO_VSC, Some(layout));
        let count = ToUnicodeEx(code.into(), scan, &state, &mut text, KEEP, Some(layout));
        count < 0 || (count > 0 && text[0] >= 0x20)
    }
}

// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-mapvirtualkeyexw
fn letter(code: u16) -> Option<char> {
    let found = unsafe { MapVirtualKeyExW(code.into(), MAPVK_VK_TO_CHAR, Some(layout())) };
    // The highest bit marks an accent.
    char::from_u32(found & 0xFFFF).filter(|c| *c != '\0')
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_CLOSE => LRESULT(0),
        _ => unsafe { crate::session_message(h, m, w, l) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: Monitor = Monitor {
        rect: REGION,
        dpi: 96,
    };
    const REGION: DesktopRect = DesktopRect {
        left: 0,
        top: 0,
        right: 640,
        bottom: 480,
    };

    /// What this process is told of all programs.
    fn listening() -> Vec<u16> {
        let mut devices = [RAWINPUTDEVICE::default(); 4];
        let mut count = devices.len() as u32;
        let size = size_of::<RAWINPUTDEVICE>() as u32;
        let to = Some(devices.as_mut_ptr());
        // SAFETY: there is room for as many as it is told.
        let found = unsafe { GetRegisteredRawInputDevices(to, &mut count, size) };
        let found = devices.iter().take(found.min(4) as usize);
        let mut usages: Vec<_> = found.map(|device| device.usUsage).collect();
        usages.sort_unstable();
        usages
    }

    /// SC-REQ-1136.
    #[test]
    fn nothing_is_read_unless_it_is_wanted() {
        let input = Input::new(REGION, ON, Vec::new(), None).unwrap();
        let after = |wanted: Wanted, usages: &[u16]| {
            input.want(wanted);
            let end = now() + 5 * SECOND;
            while listening() != usages {
                assert!(now() < end, "{wanted:?} {:?}", listening());
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(!input.deaf());
        };
        assert!(listening().is_empty());
        let keys = Wanted {
            keys: Some(Shown::Shortcuts),
            ..Wanted::default()
        };
        let both = Wanted {
            pointer: true,
            ..keys
        };
        after(keys, &[KEYBOARD]);
        after(both, &[MOUSE, KEYBOARD]);
        after(Wanted { keys: None, ..both }, &[MOUSE]);
        after(Wanted::default(), &[]);
        after(both, &[MOUSE, KEYBOARD]);
        drop(input);
        assert!(listening().is_empty());
        // However soon after the last word it has to end.
        for n in 0..200 {
            let input = Input::new(REGION, ON, Vec::new(), None).unwrap();
            for turn in 0..n % 4 {
                input.want(if turn % 2 == 0 { both } else { keys });
            }
        }
        assert!(listening().is_empty());
    }

    #[test]
    fn keys_are_told_apart_as_the_keyboard_sends_them() {
        let mut painter = Painter::new(REGION, ON, Vec::new(), None).unwrap();
        painter.keys = Some(Keys::new(Shown::All, Vec::new()));
        painter.typed = SECOND;
        let mut press = |code: VIRTUAL_KEY, make: u16, flags: u32| {
            painter.key(&RAWKEYBOARD {
                MakeCode: make,
                Flags: flags as u16,
                VKey: code.0,
                ..Default::default()
            });
            let seen = painter.keys.as_ref().unwrap().seen(SECOND);
            seen.map(|seen| seen.names.join(" + ")).unwrap_or_default()
        };
        assert_eq!(press(VK_CONTROL, 0x1D, RI_KEY_E0), "");
        assert_eq!(press(VK_S, 0x1F, 0), "Ctrl + S");
        press(VK_S, 0x1F, RI_KEY_BREAK);
        // The other Ctrl key is still up.
        press(VK_CONTROL, 0x1D, RI_KEY_BREAK);
        assert_eq!(press(VK_T, 0x14, 0), "Ctrl + T");
        press(VK_T, 0x14, RI_KEY_BREAK);
        press(VK_CONTROL, 0x1D, RI_KEY_E0 | RI_KEY_BREAK);
        // An arrow brings a Shift of its own, and one key can have two codes.
        press(VK_SHIFT, 0x2A, RI_KEY_E0);
        press(VIRTUAL_KEY(0xFF), 0x45, 0);
        assert_eq!(press(VK_LEFT, 0x4B, RI_KEY_E0), "\u{2190}");
        assert_eq!(press(VK_SHIFT, 0x36, 0), "\u{2190}");
        assert_eq!(press(VK_A, 0x1E, 0), "Shift + A");
    }

    /// SC-REQ-1129, 1134: for as long as it is on the screen.
    #[test]
    fn the_film_gets_the_hint_that_is_shown() {
        if !crate::scroll::can_leave_out() {
            eprintln!("NOT RUN: Windows can not leave a window out here");
            return;
        }
        let away = |r: DesktopRect| DesktopRect {
            left: r.left - 20_000,
            top: r.top - 20_000,
            right: r.right - 20_000,
            bottom: r.bottom - 20_000,
        };
        let (region, over) = (away(REGION), Arc::new(Over::default()));
        let on = Monitor { rect: region, ..ON };
        let mut painter = Painter::new(region, on, Vec::new(), Some(over.clone())).unwrap();
        painter.keys = Some(Keys::new(Shown::Shortcuts, Vec::new()));
        painter.typed = SECOND;
        let f5 = |flags: u32| RAWKEYBOARD {
            MakeCode: 0x3F,
            Flags: flags as u16,
            VKey: VK_F5.0,
            ..Default::default()
        };
        painter.key(&f5(0));
        painter.key(&f5(RI_KEY_BREAK));
        painter.show_hint(SECOND).unwrap();
        let sheet = over.sheet(Of::Keys).unwrap();
        assert_eq!(sheet.at.intersection(region), Some(sheet.at));
        assert_eq!(sheet.strength, 255);
        painter.show_hint(4 * SECOND).unwrap();
        assert!(over.sheet(Of::Keys).is_none());
        assert!(over.sheet(Of::Pointer).is_none());
    }
}
