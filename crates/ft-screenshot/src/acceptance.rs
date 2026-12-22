//! Only compiled into the acceptance helper. All images are synthetic.
mod ocr;

use crate::{now, register, report, session_message, Session};
use ft_shot_core::{
    notice::Notice,
    settings::Settings,
    wire::{Action, FromHelper, State},
};
pub use ocr::entries;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{COLORREF, EXCEPTION_ACCESS_VIOLATION, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{Dwm::DwmFlush, Gdi::*},
        System::{
            Diagnostics::Debug::RaiseException, LibraryLoader::GetModuleHandleW, Threading::Sleep,
        },
        UI::{Input::KeyboardAndMouse::VK_ESCAPE, WindowsAndMessaging::*},
    },
};

const OVERLAY: PCWSTR = w!("FinalTools.Screenshot.Overlay");
const PIN: PCWSTR = w!("FinalTools.Screenshot.Pin");
const CANCEL: u32 = WM_APP + 2;
const EXPORT: u32 = WM_APP + 3;
const HIDE: u32 = WM_APP + 4;
const MARKER: &str = "FT-SHOT-TEST-ACTIONS";
static STOPPED: AtomicBool = AtomicBool::new(false);

pub fn heartbeat_stopped() -> bool {
    STOPPED.load(Ordering::Acquire)
}

pub fn init() -> windows::core::Result<()> {
    std::hint::black_box(MARKER);
    if std::env::args_os().skip(1).any(|s| s == "--crash-on-start") {
        // Exercise the native filter before hello without dereferencing an invalid pointer.
        // https://learn.microsoft.com/en-us/windows/win32/api/errhandlingapi/nf-errhandlingapi-raiseexception
        unsafe { RaiseException(EXCEPTION_ACCESS_VIOLATION.0 as u32, 0, None) };
    }
    register(OVERLAY, Some(overlay_proc))?;
    register(PIN, Some(pin_proc))
}

/// Takes the place of the clipboard: a synthetic picture with a transparent
/// half, or the fault named with `--clipboard=`.
pub fn clipboard() -> crate::source::Reader {
    use ft_shot_core::{notice::PinError, source::Pixels};
    use std::{sync::Arc, time::Duration};
    let failed = |reason| Err(Notice::PinFailed { reason });
    let fault = std::env::args().find_map(|a| a.strip_prefix("--clipboard=").map(str::to_owned));
    Arc::new(move || {
        match fault.as_deref() {
            Some("slow") => std::thread::sleep(Duration::from_secs(2)),
            Some("none") => return failed(PinError::NoImage),
            Some("busy") => return failed(PinError::ClipboardUnreadable),
            _ => {}
        }
        let pixel = |i: usize| {
            [
                i as u8,
                (i / 400) as u8,
                90,
                if i % 400 < 200 { 0 } else { 255 },
            ]
        };
        let bgra = (0..400 * 300).flat_map(pixel).collect();
        let reduced = fault.as_deref() == Some("deep");
        Pixels::new(400, 300, bgra, reduced).map_err(|_| Notice::OutOfMemory)
    })
}

/// The real dialog in the folder of `--files=`, with a state of its own.
/// The walk or test that opens it clears that afterwards.
pub fn file_dialog() -> crate::source::dialog::Setup {
    let folder = std::env::args().find_map(|a| a.strip_prefix("--files=").map(Into::into));
    crate::source::dialog::Setup {
        client: windows::core::GUID::from_u128(0x0f7e57f1_1e5d_4a10_b0c5_5c0e09f3f11e),
        folder,
    }
}

/// With `--lose-file`, no file is opened before the walk has deleted it.
pub fn lose_file(path: &std::path::Path) {
    let start = std::time::Instant::now();
    while std::env::args().any(|a| a == "--lose-file")
        && path.exists()
        && start.elapsed() < std::time::Duration::from_secs(5)
    {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[derive(Default)]
pub struct Screen {
    overlay: Option<(HWND, HWND)>,
    fail_allocation: bool,
    unexported_marks: bool,
    pins: Vec<(HWND, bool)>,
    capture_hidden: Vec<HWND>,
    ocr: Option<ocr::Walk>,
}

impl Screen {
    pub fn hide_for_capture(&mut self) {
        for &(h, hidden) in &self.pins {
            if !hidden && unsafe { IsWindowVisible(h) }.as_bool() {
                self.capture_hidden.push(h);
                unsafe {
                    let _ = ShowWindow(h, SW_HIDE);
                }
            }
        }
    }

    pub fn restore_after_capture(&mut self) {
        for h in self.capture_hidden.drain(..) {
            if self.pins.contains(&(h, false)) {
                unsafe {
                    let _ = ShowWindow(h, SW_SHOWNA);
                }
            }
        }
    }

    /// Recognition runs on the synthetic picture named on the command line.
    pub fn install(&mut self, control: HWND) {
        self.ocr = Some(ocr::Walk::new(control));
    }

    pub fn prompt_message(&self, msg: &MSG) -> bool {
        self.ocr.as_ref().is_some_and(|o| o.prompt_message(msg))
    }

    pub fn poll(&mut self, now: u64) -> bool {
        self.ocr.as_mut().is_some_and(|o| o.poll(now))
    }

    pub fn state(&self) -> State {
        let state = State {
            overlay: self.overlay.is_some(),
            unexported_marks: self.unexported_marks,
            overlay_window: self.overlay.map(|(h, _)| h.0 as u64),
            pins: self.pins.len() as u32,
            hidden_pins: self.pins.iter().filter(|(_, hidden)| *hidden).count() as u32,
            ..State::default()
        };
        self.ocr.as_ref().map_or(state, |o| o.merge_state(state))
    }

    /// With `--capture-fails` no capture opens, as if the screens could not be read.
    pub fn opened<T>(&self, opened: Result<Option<T>, Notice>) -> Result<Option<T>, Notice> {
        if std::env::args().any(|arg| arg == "--capture-fails") {
            return Err(Notice::CaptureFailed);
        }
        opened
    }

    /// The walk on synthetic pictures takes the place of the capture.
    pub fn replaces(&self, action: Action) -> bool {
        action == Action::Ocr && !ocr::captures()
    }

    pub fn run(&mut self, action: Action, origin: u64, settings: &Settings, session: &mut Session) {
        if self.overlay.is_some() {
            return;
        }
        if let (Action::Ocr, Some(ocr)) = (action, &mut self.ocr) {
            ocr.run(origin, settings);
            return;
        }
        match action {
            Action::TestOverlay
            | Action::TestFailAllocation
            | Action::TestHangUi
            | Action::TestHangProcess
            | Action::TestCrash => {}
            _ => return,
        }
        let Ok(hwnd) = show_overlay() else {
            report(FromHelper::Notice(Notice::OutOfMemory));
            return;
        };
        self.overlay = Some((hwnd, HWND(origin as *mut _)));
        self.fail_allocation = action == Action::TestFailAllocation;
        if action == Action::TestHangProcess {
            STOPPED.store(true, Ordering::Release);
        }
        if let Some(message) = session.observe(now(), self.state()) {
            report(message);
        }
        match action {
            Action::TestCrash => panic!("test"),
            Action::TestHangProcess | Action::TestHangUi => loop {
                unsafe { Sleep(1000) };
            },
            _ => {}
        }
    }

    pub fn event(&mut self, msg: &MSG) {
        if let (ocr::CANCEL, Some(ocr)) = (msg.message, &mut self.ocr) {
            ocr.cancel();
            return;
        }
        // In the synthetic overlay a right click stands for one unsaved annotation (SC-REQ-120 A).
        if msg.message == WM_RBUTTONUP && self.overlay.is_some_and(|(h, _)| h == msg.hwnd) {
            self.unexported_marks = true;
            return;
        }
        if !matches!(msg.message, CANCEL | EXPORT | HIDE) {
            return;
        }
        if let Some((window, origin)) = self.overlay.filter(|(h, _)| *h == msg.hwnd) {
            if msg.message == EXPORT {
                if self.fail_allocation || self.pins.try_reserve(1).is_err() {
                    report(FromHelper::Notice(Notice::OutOfMemory));
                    return;
                }
                match show_pin() {
                    Ok(pin) => self.pins.push((pin, false)),
                    Err(_) => {
                        report(FromHelper::Notice(Notice::OutOfMemory));
                        return;
                    }
                }
            }
            // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setforegroundwindow
            unsafe {
                if GetForegroundWindow() == window && IsWindow(Some(origin)).as_bool() {
                    let _ = SetForegroundWindow(origin);
                }
                let _ = DestroyWindow(window);
            }
            self.overlay = None;
            self.unexported_marks = false;
        } else if let Some(i) = self.pins.iter().position(|(h, _)| *h == msg.hwnd) {
            if msg.message == HIDE {
                self.pins[i].1 = true;
                let _ = unsafe { ShowWindow(msg.hwnd, SW_HIDE) };
            } else {
                self.pins.swap_remove(i);
                let _ = unsafe { DestroyWindow(msg.hwnd) };
            }
        }
    }
}

fn show_overlay() -> windows::core::Result<HWND> {
    unsafe {
        DwmFlush()?;
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let height = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            OVERLAY,
            w!("截图测试"),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(GetModuleHandleW(None)?.into()),
            None,
        )?;
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        // Report coverage after the first paint and the compositor barrier.
        if !UpdateWindow(hwnd).as_bool() || DwmFlush().is_err() {
            let _ = DestroyWindow(hwnd);
            return Err(windows::core::Error::from_thread());
        }
        Ok(hwnd)
    }
}

fn show_pin() -> windows::core::Result<HWND> {
    // https://learn.microsoft.com/en-us/windows/win32/winmsg/extended-window-styles
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            PIN,
            w!("测试贴图"),
            WS_POPUP,
            64,
            64,
            320,
            180,
            None,
            None,
            Some(GetModuleHandleW(None)?.into()),
            None,
        )?;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        Ok(hwnd)
    }
}

fn button() -> RECT {
    // Center on the primary display even if the virtual desktop has gaps.
    let (left, top, right, bottom) = ft_shot_core::wire::TEST_PIN_BUTTON;
    unsafe {
        let x = GetSystemMetrics(SM_CXSCREEN) / 2 - GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_CYSCREEN) / 2 - GetSystemMetrics(SM_YVIRTUALSCREEN);
        RECT {
            left: x + left,
            top: y + top,
            right: x + right,
            bottom: y + bottom,
        }
    }
}

fn paint(hwnd: HWND, pin: bool) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let brush = CreateSolidBrush(COLORREF(if pin { 0xb8efe5 } else { 0x433429 }));
        FillRect(dc, &ps.rcPaint, brush);
        let _ = DeleteObject(brush.into());
        SetBkMode(dc, TRANSPARENT);
        let flags = DT_SINGLELINE | DT_CENTER | DT_VCENTER;
        if pin {
            let mut rect = RECT::default();
            let _ = GetClientRect(hwnd, &mut rect);
            let mut label: Vec<_> = "测试贴图 · 左键关闭 · 右键收起".encode_utf16().collect();
            DrawTextW(dc, &mut label, &mut rect, flags);
        } else {
            let mut rect = button();
            let brush = CreateSolidBrush(COLORREF(0xb8efe5));
            FillRect(dc, &rect, brush);
            let _ = DeleteObject(brush.into());
            let mut label: Vec<_> = "输出为贴图".encode_utf16().collect();
            DrawTextW(dc, &mut label, &mut rect, flags);
            rect.top -= 60;
            rect.bottom -= 60;
            SetTextColor(dc, COLORREF(0xffffff));
            let mut hint: Vec<_> = "截图测试 · Esc 取消".encode_utf16().collect();
            DrawTextW(dc, &mut hint, &mut rect, flags);
        }
        let _ = EndPaint(hwnd, &ps);
    }
}

unsafe extern "system" fn overlay_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let event = match m {
        WM_KEYDOWN if w.0 == VK_ESCAPE.0 as usize => CANCEL,
        WM_LBUTTONUP => {
            let r = button();
            let x = l.0 as u16 as i32;
            let y = (l.0 >> 16) as u16 as i32;
            if !(r.left..r.right).contains(&x) || !(r.top..r.bottom).contains(&y) {
                return LRESULT(0);
            }
            EXPORT
        }
        WM_CLOSE => CANCEL,
        WM_PAINT => {
            paint(h, false);
            return LRESULT(0);
        }
        _ => return session_message(h, m, w, l),
    };
    let _ = PostMessageW(Some(h), event, WPARAM(0), LPARAM(0));
    LRESULT(0)
}

unsafe extern "system" fn pin_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_PAINT => paint(h, true),
        WM_CLOSE | WM_LBUTTONUP | WM_RBUTTONUP => {
            let event = if m == WM_RBUTTONUP { HIDE } else { CANCEL };
            let _ = PostMessageW(Some(h), event, WPARAM(0), LPARAM(0));
        }
        _ => return session_message(h, m, w, l),
    }
    LRESULT(0)
}
