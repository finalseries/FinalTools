//! Test builds only. A probe window for the desktop tests.
//!
//! `ft-probe editor <title> <x> <y>`: stands in for a plain text editor. Its input box has no input method, so
//! injected letters become text. Posting it `WM_APP + 1` with a window handle in `wParam` asks it to give that
//! window the foreground, which it may do while it has the foreground itself.
//!
//! `ft-probe fullscreen <title>`: 04's full-screen program (K-412), and, in shape 0, the program on the
//! do-not-summon list (K-416): a popup window over the primary monitor, Per-Monitor v2 aware, with its own class
//! (`FtFull`) and window procedure. `WM_APP + 2` to it changes its shape: wParam 0 a framed window over a quarter of
//! the monitor (not full screen), 1 full screen in place, 2 maximized and framed; `WM_APP + 1` gives the foreground
//! as in every mode. With `FT_PROBE_LOG` naming a file it appends a line there, with the time in seconds since
//! 1970, for its key-downs (`probe: key {vk}`), its activation changes (`probe: activate 0|1`), its focus changes
//! (`probe: focus 0|1`) and each shape taken (`probe: shape {n}`). Lines carry key codes, never text.
//!
//! Any other arguments: stands in for a launched app. When `FT_PROBE_RECORD` names a file, it writes its start
//! directory and arguments there first, then shows a window titled `ft-probe target` for 20 seconds.
#![windows_subsystem = "windows"]

use ft_launcher_win::windows::core::{w, HSTRING, PCWSTR};
use ft_launcher_win::windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use ft_launcher_win::windows::Win32::Graphics::Gdi::{COLOR_WINDOW, HBRUSH};
use ft_launcher_win::windows::Win32::System::LibraryLoader::GetModuleHandleW;
use ft_launcher_win::windows::Win32::UI::Input::Ime::{ImmAssociateContext, HIMC};
use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("FtProbe");
const FULL_CLASS: PCWSTR = w!("FtFull");
const WM_GIVE_FOREGROUND: u32 = WM_APP + 1;
const WM_PROBE_SHAPE: u32 = WM_APP + 2;
const CLOSE_TIMER: usize = 1;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or("");
    if mode == "editor" {
        let title = args.get(1).cloned().unwrap_or_else(|| "ft-probe editor".to_string());
        let x = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(120);
        let y = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(120);
        window(&title, x, y, true);
    } else if mode == "fullscreen" {
        let title = args.get(1).cloned().unwrap_or_else(|| "ft-probe fullscreen".to_string());
        fullscreen(&title);
    } else {
        if let Ok(record) = std::env::var("FT_PROBE_RECORD") {
            let cwd = std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default();
            let _ = std::fs::write(record, format!("cwd\t{cwd}\nargs\t{}\n", args.join("\t")));
        }
        window("ft-probe target", 200, 200, false);
    }
}

/// The probe's window: an editor (topmost, with a one-line text box without an input method) or the stand-in for a
/// launched app, which closes itself after 20 seconds.
fn window(title: &str, x: i32, y: i32, editor: bool) {
    // SAFETY: a window of this test process and its message loop.
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None).expect("module").into();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc_),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as usize as *mut _),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let ex = if editor { WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) };
        let hwnd = CreateWindowExW(ex, CLASS, &HSTRING::from(title), WS_OVERLAPPEDWINDOW | WS_VISIBLE, x, y, 460, 180, None, None, Some(instance), None)
            .expect("probe window");
        let edit = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            w!("EDIT"),
            w!(""),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            10,
            10,
            400,
            30,
            Some(hwnd),
            None,
            Some(instance),
            None,
        )
        .expect("probe edit");
        ImmAssociateContext(edit, HIMC::default());
        let _ = SetFocus(Some(edit));
        if !editor {
            SetTimer(Some(hwnd), CLOSE_TIMER, 20_000, None);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: messages of this process's own window.
    unsafe {
        match msg {
            WM_SETFOCUS => {
                if let Ok(edit) = FindWindowExW(Some(hwnd), None, PCWSTR::null(), PCWSTR::null()) {
                    let _ = SetFocus(Some(edit));
                }
                LRESULT(0)
            }
            WM_GIVE_FOREGROUND => LRESULT(SetForegroundWindow(HWND(wp.0 as *mut _)).0 as isize),
            WM_TIMER => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// 04's full-screen program: a popup over the primary monitor, full screen from the start. Per-Monitor v2 aware, so
/// the monitor's rectangle and the window's are the same physical pixels; if that awareness cannot be set it exits
/// with status 2 and says why on stderr.
fn fullscreen(title: &str) {
    use ft_launcher_win::windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    // SAFETY: a plain call, made once before this process creates any window.
    if let Err(e) = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) } {
        eprintln!("ft-probe fullscreen: Per-Monitor v2 awareness could not be set: {e}");
        std::process::exit(2);
    }
    // SAFETY: a window of this test process and its message loop.
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None).expect("module").into();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(fullscreen_proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as usize as *mut _),
            lpszClassName: FULL_CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let m = primary_monitor();
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), FULL_CLASS, &HSTRING::from(title), WS_POPUP | WS_VISIBLE, m.left, m.top, m.right - m.left, m.bottom - m.top, None, None, Some(instance), None)
            .expect("full-screen window");
        plog(&format!("probe: full {:#x}", hwnd.0 as usize));
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// The primary monitor's rectangle, in physical pixels.
fn primary_monitor() -> ft_launcher_win::windows::Win32::Foundation::RECT {
    use ft_launcher_win::windows::Win32::Foundation::{POINT, RECT};
    use ft_launcher_win::windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY};
    // SAFETY: plain queries; the structure outlives the call.
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            mi.rcMonitor
        } else {
            RECT { left: 0, top: 0, right: 1280, bottom: 720 }
        }
    }
}

/// Puts the full-screen fixture in shape `n`: 0 framed over a quarter of the monitor, 1 full screen in place, 2
/// maximized and framed.
fn shape(hwnd: HWND, n: usize) {
    // SAFETY: style and place changes of this process's own window.
    unsafe {
        let m = primary_monitor();
        match n {
            1 => {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE).0 as isize);
                let _ = SetWindowPos(hwnd, None, m.left, m.top, m.right - m.left, m.bottom - m.top, SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOACTIVATE);
            }
            2 => {
                SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_VISIBLE).0 as isize);
                let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            }
            _ => {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_VISIBLE).0 as isize);
                let (w, h) = ((m.right - m.left) / 2, (m.bottom - m.top) / 2);
                let _ = SetWindowPos(hwnd, None, m.left + w / 4, m.top + h / 4, w, h, SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
    }
    plog(&format!("probe: shape {n}"));
}

unsafe extern "system" fn fullscreen_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_KEYDOWN | WM_SYSKEYDOWN => plog(&format!("probe: key {}", wp.0)),
        WM_ACTIVATE => plog(&format!("probe: activate {}", u8::from(wp.0 & 0xFFFF != 0))),
        WM_SETFOCUS => plog("probe: focus 1"),
        WM_KILLFOCUS => plog("probe: focus 0"),
        _ => {}
    }
    // SAFETY: messages of this process's own window.
    unsafe {
        match msg {
            WM_PROBE_SHAPE => {
                shape(hwnd, wp.0);
                LRESULT(1)
            }
            WM_GIVE_FOREGROUND => LRESULT(SetForegroundWindow(HWND(wp.0 as *mut _)).0 as isize),
            // F10 and Alt would open a system menu loop that holds the keys; a game takes them as keys.
            WM_SYSKEYDOWN | WM_SYSKEYUP | WM_SYSCHAR => LRESULT(0),
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// The log `FT_PROBE_LOG` names, read once.
fn probe_log() -> Option<&'static std::path::Path> {
    static LOG: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    LOG.get_or_init(|| std::env::var_os("FT_PROBE_LOG").map(std::path::PathBuf::from)).as_deref()
}

/// Appends a line to the probe's log, with the time in seconds since 1970.
fn plog(text: &str) {
    use std::io::Write;
    let Some(path) = probe_log() else { return };
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{t:.6} {text}");
    }
}
