use super::*;
use ft_shot_core::{
    settings::{Context, Selection, Settings},
    wire::ToHelper,
};
use windows::core::w;

mod real_pins;
mod saves;

fn capture(host: &mut Host, selection: Selection, hide_pins: bool) -> HWND {
    capture_with(host, selection, hide_pins, true)
}

fn capture_with(host: &mut Host, selection: Selection, hide_pins: bool, topmost: bool) -> HWND {
    let mut settings = Settings::defaults(&Context {
        pictures: r"C:\Pictures",
        installed: &|_| false,
    });
    settings.selection = selection;
    settings.hide_pins = hide_pins;
    settings.topmost = topmost;
    let trigger = unsafe { GetForegroundWindow() };
    let _ = unsafe { AllowSetForegroundWindow(host.child.id()) };
    host.send(ToHelper::Run {
        action: Action::Capture,
        trigger_window: trigger.0 as u64,
        settings: Box::new(settings),
    });
    host.overlay()
}

fn own_window(host: &Host, class: windows::core::PCWSTR) -> HWND {
    let mut after = None;
    loop {
        let h = unsafe { FindWindowExW(None, after, class, None) }.expect("expected helper window");
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        if pid == host.child.id() {
            return h;
        }
        after = Some(h);
    }
}

fn state(host: &Host, pins: u32, hidden_pins: u32, results: u32) {
    assert_eq!(
        host.next(),
        FromHelper::State(State {
            pins,
            hidden_pins,
            results,
            ..State::default()
        })
    );
}

fn result(host: &Host, pattern: &Fixture, action: isize, expected: [i32; 4], pins: u32) {
    let hidden = u32::from(pins != 0);
    state(host, pins, hidden, 1);
    let h = own_window(host, w!("FinalTools.Screenshot.Result"));
    let mut r = RECT::default();
    let mut origin = POINT::default();
    unsafe {
        GetClientRect(h, &mut r).unwrap();
        assert!(ClientToScreen(h, &mut origin).as_bool());
        assert_eq!(GetForegroundWindow(), pattern.1);
    }
    assert_eq!(
        [origin.x, origin.y, origin.x + r.right, origin.y + r.bottom],
        expected
    );
    assert_eq!(read(h, 0), r.right as isize);
    assert_eq!(read(h, 1), r.bottom as isize);
    assert_eq!(read(h, 2), 0, "cropped pattern mismatch");
    assert_eq!(read(h, 3), action);
    mouse(h, WM_LBUTTONUP, 0, 0);
    state(host, pins, hidden, 0);
    assert!(!unsafe { IsWindow(Some(h)) }.as_bool());
}

fn origin(h: HWND) -> [i32; 2] {
    let mut origin = POINT::default();
    assert!(unsafe { ClientToScreen(h, &mut origin) }.as_bool());
    [origin.x, origin.y]
}

fn draw(h: HWND, width: i32) {
    mouse(h, WM_LBUTTONDOWN, 100, 100);
    mouse(h, WM_LBUTTONUP, 100 + width, 150);
}

fn button(h: HWND, index: i32) {
    let [left, top, right, bottom] = rect(h, 13);
    assert!(right > left && bottom > top);
    let [x, y] = origin(h);
    let (x, y) = (
        left + (right - left) * (index * 2 + 1) / 8 - x,
        top.midpoint(bottom) - y,
    );
    mouse(h, WM_LBUTTONDOWN, x, y);
    mouse(h, WM_LBUTTONUP, x, y);
}

fn pins(host: &mut Host, pattern: &Fixture) {
    let mut pins = Vec::new();
    for i in 0..2 {
        host.run(Action::TestOverlay);
        super::super::export(host.overlay());
        state(host, i + 1, i, 0);
        let pin = own_window(host, w!("FinalTools.Screenshot.Pin"));
        if i == 0 {
            mouse(pin, WM_RBUTTONUP, 5, 5);
            state(host, 1, 1, 0);
        }
        pins.push(pin);
    }
    assert_ne!(pins[0], pins[1]);
    let saved = origin(pins[1]);
    // The foreground pattern is also topmost. Put the helper's own
    // synthetic pin above it before asserting anything about visibility.
    check_owner(pins[1], host.child.id());
    unsafe {
        SetWindowPos(
            pins[1],
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE,
        )
        .unwrap();
        DwmFlush().unwrap();
        assert_eq!(
            WindowFromPoint(POINT {
                x: saved[0] + 10,
                y: saved[1] + 10
            }),
            pins[1],
            "fixture must not cover the visible test pin"
        );
    }
    for i in 0..4 {
        let h = capture(host, Selection::Toolbar, i != 0);
        assert_eq!(unsafe { IsWindowVisible(pins[1]) }.as_bool(), i == 0);
        assert_eq!(read(h, 9) == 0, i != 0);
        match i {
            0 | 1 => {
                send(h, WM_KEYDOWN, VK_ESCAPE.0 as usize, 0);
                state(host, 2, 1, 0);
            }
            2 => {
                send(h, WM_APP + 42, 0, 0);
                assert_eq!(
                    host.next(),
                    FromHelper::Notice(Notice::DisplayChanged {
                        discarded_marks: false
                    })
                );
                state(host, 2, 1, 0);
            }
            _ => {
                draw(h, 120);
                let expected = rect(h, 1);
                button(h, 1);
                result(host, pattern, 2, expected, 2);
            }
        }
        assert!(!unsafe { IsWindowVisible(pins[0]) }.as_bool());
        assert!(unsafe { IsWindowVisible(pins[1]) }.as_bool());
        assert_eq!(origin(pins[1]), saved);
        assert_eq!(unsafe { GetForegroundWindow() }, pattern.1);
    }
}

fn release_checks(host: &mut Host) {
    let h = capture(host, Selection::Toolbar, false);
    draw(h, 400);
    let dpi = unsafe { GetDpiForWindow(h) } as i32;
    let px = |n: i32| (n * dpi + 48) / 96;
    let y = 150 + px(25);
    send(h, WM_KEYDOWN, VK_RETURN.0 as usize, 0);
    mouse(h, WM_LBUTTONDBLCLK, 250, 125);
    for i in [0, 3] {
        let x = 500 - px(217 - i * 62);
        check_owner(h, host.child.id());
        mouse(h, WM_LBUTTONDOWN, x, y);
        mouse(h, WM_LBUTTONUP, x, y);
        if i < 3 {
            assert!(unsafe { IsWindowVisible(h) }.as_bool());
        }
    }
    state(host, 0, 0, 0);
    let h = capture(host, Selection::Copy, false);
    draw(h, 120);
    send(h, WM_KEYDOWN, VK_ESCAPE.0 as usize, 0);
    state(host, 0, 0, 0);
}

fn run_checks(host: &mut Host, pattern: &Fixture) {
    use Selection::*;
    for (action, id) in [(Copy, 1), (Save, 2), (Pin, 3)] {
        let h = capture(host, action, false);
        let [x, y] = origin(h);
        mouse(h, WM_LBUTTONDOWN, 100, 100);
        assert_eq!(rect(h, 13), [0; 4]);
        mouse(h, WM_LBUTTONUP, 220, 150);
        result(host, pattern, id, [x + 100, y + 100, x + 220, y + 150], 0);
    }
    for case in 0..8 {
        let h = capture(host, Toolbar, false);
        draw(h, if case == 4 { 1 } else { 120 });
        if case == 5 {
            send(h, WM_APP + 41, VK_A.0 as usize, 1);
        }
        let expected = rect(h, 1);
        let bar = rect(h, 13);
        assert!(bar[2] > bar[0]);
        match case {
            0..=2 => button(h, case),
            3 => mouse(h, WM_LBUTTONDBLCLK, 150, 125),
            4 => {
                send(h, WM_KEYDOWN, VK_RETURN.0 as usize, 0);
            }
            5 => {
                assert!(bar[3] <= expected[3]);
                button(h, 0);
            }
            6 => {
                send(h, WM_APP + 43, 0, 0);
                button(h, 2);
                assert_eq!(host.next(), FromHelper::Notice(Notice::OutOfMemory));
                assert_eq!(rect(h, 1), expected);
                assert_eq!(rect(h, 13), bar);
                button(h, 0);
            }
            _ => {
                button(h, 3);
                state(host, 0, 0, 0);
                continue;
            }
        }
        result(
            host,
            pattern,
            if case < 3 { case as isize + 1 } else { 1 },
            expected,
            0,
        );
    }
    pins(host, pattern);
}

pub(crate) fn verify(release: bool) {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }.unwrap();
    let pattern = fixture();
    let mut host = Host::ready();
    let before = unsafe { GetClipboardSequenceNumber() };
    assert_ne!(before, 0);
    if release {
        release_checks(&mut host);
        saves::verify(&mut host, &pattern);
        real_pins::verify(&mut host, &pattern);
    } else {
        run_checks(&mut host, &pattern)
    }
    assert_eq!(unsafe { GetClipboardSequenceNumber() }, before);
    println!("R4 outputs release={release}, clipboard sequence unchanged");
}
