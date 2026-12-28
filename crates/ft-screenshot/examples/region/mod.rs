//! Run only on an idle, locked test desktop with the matching binaries.
mod outputs;
use super::{ms, Action, Child, Command, Duration, FromHelper, Host, Instant, Stdio};
use ft_shot_core::{notice::Notice, wire::State};
pub(super) use outputs::{verify, windows};
use std::{
    io::{BufRead, BufReader},
    sync::mpsc,
    thread,
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
    Graphics::{Dwm::DwmFlush, Gdi::*},
    System::WindowsProgramming::QueryUnbiasedInterruptTime,
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

// Read only the change counter, without opening or reading the clipboard.
#[link(name = "user32")]
unsafe extern "system" {
    fn GetClipboardSequenceNumber() -> u32;
}

struct Fixture(Child, HWND);
impl Drop for Fixture {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn fixture() -> Fixture {
    launch(&["--fixture"]).0
}

/// The pattern program prints the windows that it made in one line.
fn launch(args: &[&str]) -> (Fixture, Vec<HWND>) {
    let exe = std::env::current_exe()
        .unwrap()
        .with_file_name("shot-pattern.exe");
    let mut child = Command::new(exe)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let out = child.stdout.take().unwrap();
    let mut guard = Fixture(child, HWND::default());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(BufReader::new(out).lines().next());
    });
    let line = rx
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .expect("pattern unavailable")
        .unwrap();
    let windows: Vec<_> = line
        .split(' ')
        .map(|n| HWND(n.parse::<usize>().unwrap() as *mut _))
        .collect();
    for &h in &windows {
        check_owner(h, guard.0.id());
    }
    guard.1 = windows[0];
    (guard, windows)
}

fn check_owner(h: HWND, pid: u32) {
    let mut owner = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut owner)) };
    assert_eq!(owner, pid);
}

fn send(h: HWND, m: u32, w: usize, l: isize) -> isize {
    let mut value = 0;
    let result = unsafe {
        SendMessageTimeoutW(
            h,
            m,
            WPARAM(w),
            LPARAM(l),
            SMTO_ABORTIFHUNG,
            2000,
            Some(&mut value),
        )
    };
    assert_ne!(result.0, 0, "unresponsive fixture or helper");
    value as isize
}

fn read(h: HWND, index: usize) -> isize {
    send(h, WM_APP + 40, index, 0)
}
fn rect(h: HWND, first: usize) -> [i32; 4] {
    std::array::from_fn(|i| read(h, first + i) as i32)
}
fn mouse(h: HWND, m: u32, x: i32, y: i32) {
    let held = usize::from(m != WM_LBUTTONUP);
    send(h, m, held, ((y as u16 as isize) << 16) | x as u16 as isize);
}

fn coverage(h: HWND) {
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r) }.unwrap();
    let monitor = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONULL) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    assert!(unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool());
    assert_eq!(r, info.rcMonitor);
    for (x, y) in [
        (r.left, r.top),
        (r.left, r.bottom - 1),
        (r.right - 1, r.top),
        (r.right - 1, r.bottom - 1),
        (r.left.midpoint(r.right), r.top.midpoint(r.bottom)),
    ] {
        assert_eq!(unsafe { WindowFromPoint(POINT { x, y }) }, h);
    }
}

fn exercise(h: HWND, pattern: &Fixture) {
    let mut screen = RECT::default();
    unsafe { GetWindowRect(h, &mut screen) }.unwrap();
    let (x, y) = (screen.left + 100, screen.top + 100);
    assert_eq!(read(h, 9), 0, "fixture mismatch");
    check_owner(pattern.1, pattern.0.id());
    assert_eq!(send(pattern.1, WM_APP, 1, 0), 1);
    unsafe { DwmFlush() }.unwrap();
    assert_eq!(read(h, 9), 0, "a repaint changed the frozen image");
    assert_eq!(send(pattern.1, WM_APP, 0, 0), 1);
    send(h, WM_KEYDOWN, VK_RETURN.0 as usize, 0);
    mouse(h, WM_LBUTTONDBLCLK, 100, 100);
    mouse(h, WM_LBUTTONDOWN, 100, 100);
    mouse(h, WM_LBUTTONUP, 100, 100);
    assert_eq!(read(h, 0), 0);
    mouse(h, WM_LBUTTONDOWN, 100, 100);
    mouse(h, WM_MOUSEMOVE, 200, 200);
    assert_eq!(rect(h, 13), [0; 4]);
    // Capture can cause an extra move at the real cursor with no button held.
    send(h, WM_MOUSEMOVE, 0, (301 << 16) | 302);
    assert_eq!(rect(h, 1), [x, y, x + 100, y + 100]);
    mouse(h, WM_LBUTTONUP, 200, 200);
    let bar = rect(h, 13);
    assert!(bar[1] > y + 100 && bar[2] > bar[0]);
    assert_eq!(rect(h, 5)[3], y);
    // Check physical pixel locations on the helper's own surface only.
    unsafe {
        send(h, WM_PAINT, 0, 0);
        let dc = GetDC(Some(h));
        assert!(!dc.is_invalid());
        let colors = [99, 100, 101, 198, 199, 200].map(|i| GetPixel(dc, i, 130).0);
        ReleaseDC(Some(h), dc);
        assert_eq!(colors[1], 0xf0c828);
        assert_eq!(colors[4], 0xf0c828);
        for i in [0, 2, 3, 5] {
            assert_ne!(colors[i], 0xf0c828);
        }
    }
    mouse(h, WM_LBUTTONDOWN, 150, 150);
    mouse(h, WM_LBUTTONUP, 160, 155);
    assert_eq!(rect(h, 13)[1], bar[1] + 5);
    assert_eq!(rect(h, 1), [x + 10, y + 5, x + 110, y + 105]);
    mouse(h, WM_LBUTTONDOWN, 209, 204);
    mouse(h, WM_LBUTTONUP, 219, 214);
    assert_eq!(rect(h, 1), [x + 10, y + 5, x + 120, y + 115]);
    send(h, WM_KEYDOWN, VK_RIGHT.0 as usize, 0);
    send(h, WM_APP + 41, VK_DOWN.0 as usize, 2);
    assert_eq!(rect(h, 1), [x + 11, y + 5, x + 121, y + 116]);
    mouse(h, WM_LBUTTONDOWN, 300, 100);
    mouse(h, WM_LBUTTONUP, 301, 150);
    send(h, WM_APP + 41, VK_LEFT.0 as usize, 2);
    assert_eq!(rect(h, 1), [x + 200, y, x + 201, y + 50]);
    send(h, WM_APP + 41, VK_A.0 as usize, 1);
    let mut cursor = POINT::default();
    unsafe { GetCursorPos(&mut cursor) }.unwrap();
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    assert!(
        unsafe { GetMonitorInfoW(MonitorFromPoint(cursor, MONITOR_DEFAULTTONULL), &mut info) }
            .as_bool()
    );
    let r = info.rcMonitor;
    assert_eq!(rect(h, 1), [r.left, r.top, r.right, r.bottom]);
    assert_eq!(rect(h, 5)[1], r.top);
    if read(h, 10) == 1 {
        send(h, WM_KEYDOWN, VK_RIGHT.0 as usize, 0);
        assert_eq!(rect(h, 1), [r.left, r.top, r.right, r.bottom]);
    }
    assert_eq!(read(h, 9), 0);
}

fn stats(name: &str, mut values: Vec<f64>, limit: f64) {
    values.sort_by(f64::total_cmp);
    println!(
        "{name} n=20 median={:.2} p95={:.2} max={:.2} ms",
        (values[9] + values[10]) / 2.,
        values[18],
        values[19]
    );
    assert!(values[19] <= limit);
}

fn clock() -> u64 {
    let mut time = 0;
    assert!(unsafe { QueryUnbiasedInterruptTime(&mut time) }.as_bool());
    time / 10000
}

pub(super) fn measure(release: bool) {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }.unwrap();
    let pattern = fixture();
    let mut cold = Vec::new();
    let mut warm = Vec::new();
    let mut freeze = Vec::new();
    let mut focus = Vec::new();
    let mut changed = Vec::new();
    for i in 0..20 {
        let start = Instant::now();
        let mut host = Host::ready();
        for first in [true, false] {
            check_owner(pattern.1, pattern.0.id());
            assert_eq!(
                unsafe { GetForegroundWindow() },
                pattern.1,
                "pattern lost foreground"
            );
            let before = clock();
            let sequence = unsafe { GetClipboardSequenceNumber() };
            assert_ne!(sequence, 0);
            let sent = host.run(Action::Capture);
            let h = host.overlay();
            if first {
                cold.push(ms(start));
            } else {
                warm.push(ms(sent));
            }
            assert_eq!(unsafe { GetForegroundWindow() }, h);
            coverage(h);
            let mut windows = vec![h];
            if release {
                assert_eq!(read(h, 10), 0);
            } else {
                if first {
                    freeze.push((read(h, 12) as u64 - before) as f64);
                }
                let count = read(h, 10);
                assert!(count > 0);
                windows.clear();
                for j in 0..count {
                    let pane = HWND(send(h, WM_APP + 40, 11, j) as *mut _);
                    check_owner(pane, host.child.id());
                    coverage(pane);
                    windows.push(pane);
                }
                if first && i < 5 {
                    exercise(h, &pattern);
                }
                host.run(Action::Capture);
                host.run(Action::TogglePins);
                host.run(Action::ClosePins);
                // The heartbeat reader posts each preceding RUN before Pong.
                host.send(super::ToHelper::Ping {});
                assert_eq!(host.next(), FromHelper::Pong {});
                // Same geometry and DPI must survive a broadcast.
                send(h, WM_DISPLAYCHANGE, 0, 0);
                assert_eq!(read(h, 10), count);
            }
            let change = !release && !first;
            if release && !first {
                // Locking the computer ends nothing (SC-EDGE-109).
                let lock = WTS_SESSION_LOCK as usize;
                send(h, WM_WTSSESSION_CHANGE, lock, 0);
                assert!(unsafe { IsWindow(Some(h)) }.as_bool());
            }
            let end = Instant::now();
            let (message, key) = if change {
                (WM_APP + 42, 0)
            } else {
                (WM_KEYDOWN, VK_ESCAPE.0 as usize)
            };
            unsafe { PostMessageW(Some(h), message, WPARAM(key), LPARAM(0)) }.unwrap();
            if change {
                assert_eq!(
                    host.next(),
                    FromHelper::Notice(Notice::DisplayChanged {
                        discarded_marks: false
                    })
                );
            }
            assert_eq!(host.next(), FromHelper::State(State::default()));
            assert_eq!(unsafe { GetClipboardSequenceNumber() }, sequence);
            assert!(windows
                .iter()
                .all(|&h| !unsafe { IsWindow(Some(h)) }.as_bool()));
            if change {
                changed.push(ms(end));
            }
            while unsafe { GetForegroundWindow() } != pattern.1 && ms(end) < 500.0 {
                thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(unsafe { GetForegroundWindow() }, pattern.1);
            if first {
                focus.push(ms(end));
            }
        }
    }
    stats("cold", cold, 500.);
    stats("warm", warm, 500.);
    stats("focus", focus, 500.);
    if !release {
        stats("freeze", freeze, 500.);
        stats("display", changed, 1000.);
    }
}
